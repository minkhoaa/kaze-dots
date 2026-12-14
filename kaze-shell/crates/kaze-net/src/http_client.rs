use std::any::Any;
use std::collections::HashMap;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use kaze_core::core::{deferred_call::DeferredCall, log::Logger, poll_source::PollFd};
use libc::{c_char, c_void};
use tempfile::NamedTempFile;
use zeroize::{Zeroize, Zeroizing};

use crate::curl::{self, Easy, Handle, LongOption, Multi, Stable, StringOption};

const LOG: Logger<'_> = Logger::new("http");
const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;
const MAX_HEADER_BYTES: usize = 256 * 1024;
const HTTP_AUTH_BASIC: libc::c_long = 1;
const CURL_PROTOCOL_HTTPS: libc::c_long = 1 << 1;

pub fn allows_authenticated_url(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty()
        || authority.contains('@')
        || url
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\')
    {
        return false;
    }
    match scheme {
        "https" => true,
        "http" => {
            const LOOPBACK_HOSTS: [&str; 3] = ["127.0.0.1", "localhost", "[::1]"];
            LOOPBACK_HOSTS.contains(&authority)
                || authority.rsplit_once(':').is_some_and(|(host, port)| {
                    LOOPBACK_HOSTS.contains(&host)
                        && port.bytes().all(|byte| byte.is_ascii_digit())
                        && port.parse::<u16>().is_ok_and(|port| port != 0)
                })
        }
        _ => false,
    }
}

fn requires_https_redirects(url: &str, has_basic_auth: bool) -> bool {
    has_basic_auth
        || url
            .trim_start()
            .split_once(':')
            .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("https"))
}

#[derive(Clone, Default, Eq, PartialEq)]
pub struct HttpTlsClientCert {
    pub client_cert_path: PathBuf,
    pub client_key_path: PathBuf,
}

#[derive(Clone, Eq, PartialEq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<String>,
    pub body: Vec<u8>,
    pub follow_redirects: bool,
    pub allow_redirect_auth: bool,
    pub allow_insecure_tls: bool,
    pub fresh_connection: bool,
    pub basic_username: String,
    pub basic_password: Zeroizing<String>,
    pub tls_client_cert: Option<HttpTlsClientCert>,
}

impl Default for HttpRequest {
    fn default() -> Self {
        Self {
            method: String::from("GET"),
            url: String::new(),
            headers: Vec::new(),
            body: Vec::new(),
            follow_redirects: false,
            allow_redirect_auth: false,
            allow_insecure_tls: false,
            fresh_connection: false,
            basic_username: String::new(),
            basic_password: Zeroizing::default(),
            tls_client_cert: None,
        }
    }
}

impl Zeroize for HttpRequest {
    fn zeroize(&mut self) {
        self.basic_username.zeroize();
        self.basic_password.zeroize();
        self.headers.zeroize();
        self.body.zeroize();
    }
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            ..Self::default()
        }
    }
}

#[derive(Debug, Default, Eq, PartialEq)]
pub struct HttpResponse {
    pub transport_ok: bool,
    pub timed_out: bool,
    pub status: u16,
    pub effective_url: String,
    pub body: Vec<u8>,
    pub headers: HashMap<String, Vec<u8>>,
}

#[derive(Debug, Default, Clone, Copy, Eq, PartialEq)]
pub struct HttpStreamResult {
    pub transport_ok: bool,
    pub status: u16,
}

pub type StreamId = u64;
type Completion = Box<dyn FnOnce(bool) + Send>;
type ResponseCallback = Box<dyn FnOnce(HttpResponse) + Send>;
type DataCallback = Box<dyn FnMut(&[u8])>;
type CloseCallback = Box<dyn FnOnce(HttpStreamResult) + Send>;

struct DownloadAttempt {
    remaining: std::vec::IntoIter<String>,
    completion: Completion,
}

struct Download {
    destination: PathBuf,
    part: NamedTempFile,
    primary: DownloadAttempt,
    duplicates: Vec<DownloadAttempt>,
}

struct Stream {
    id: StreamId,
    on_data: DataCallback,
    on_close: CloseCallback,
    panic: Option<Box<dyn Any + Send>>,
}

#[derive(Default)]
struct ResponseBuffer {
    body: Vec<u8>,
    headers: HashMap<String, Vec<u8>>,
    header_bytes: usize,
}

impl ResponseBuffer {
    fn capture_header(&mut self, line: &[u8]) -> bool {
        if line.len() > MAX_HEADER_BYTES - self.header_bytes {
            return false;
        }
        if line.starts_with(b"HTTP/") {
            self.headers.clear();
            self.header_bytes = 0;
        } else if let Some(colon) = line.iter().position(|&byte| byte == b':') {
            let Ok(name) = std::str::from_utf8(&line[..colon]) else {
                return true;
            };
            let value = line[colon + 1..].trim_ascii();
            let name = name.to_ascii_lowercase();
            self.header_bytes += name.len() + value.len();
            if let Some(old) = self.headers.insert(name.clone(), value.to_vec()) {
                self.header_bytes -= name.len() + old.len();
            }
        }
        true
    }
}

enum Output {
    Request(ResponseBuffer, ResponseCallback),
    Post {
        received: usize,
        completion: Completion,
    },
    Download(Download),
    Stream(Stream),
}

impl Output {
    fn write(&mut self, bytes: &[u8]) -> bool {
        match self {
            Self::Request(response, _) => {
                if bytes.len() > MAX_RESPONSE_BYTES - response.body.len() {
                    return false;
                }
                response.body.extend_from_slice(bytes);
                true
            }
            Self::Post { received, .. } => {
                if bytes.len() > MAX_RESPONSE_BYTES - *received {
                    return false;
                }
                *received += bytes.len();
                true
            }
            Self::Download(download) => download.part.as_file_mut().write_all(bytes).is_ok(),
            Self::Stream(stream) => {
                match panic::catch_unwind(AssertUnwindSafe(|| (stream.on_data)(bytes))) {
                    Ok(()) => true,
                    Err(payload) => {
                        stream.panic = Some(payload);
                        false
                    }
                }
            }
        }
    }

    fn configure(
        &self,
        easy: &mut Easy,
        mut request: Zeroizing<HttpRequest>,
        ca_path: &Path,
    ) -> Result<(), curl::Code> {
        let has_basic_auth =
            !request.basic_username.is_empty() || !request.basic_password.is_empty();
        if has_basic_auth && !allows_authenticated_url(&request.url) {
            return Err(curl::BAD_FUNCTION_ARGUMENT);
        }
        easy.set_common()?;
        easy.set_long(LongOption::DisallowUsernameInUrl, 1)?;
        easy.set_string(StringOption::Url, request.url.as_bytes())?;
        if !ca_path.as_os_str().is_empty() {
            easy.set_string(StringOption::CaInfo, ca_path.as_os_str().as_bytes())?;
        }
        match self {
            Self::Post { .. } => {
                easy.set_long(LongOption::ConnectTimeout, 5)?;
                easy.set_long(LongOption::Timeout, 10)?;
                easy.set_long(LongOption::FailOnError, 1)?;
                easy.set_max_size(MAX_RESPONSE_BYTES as i64)?;
            }
            Self::Download(_) => {
                easy.set_long(LongOption::ConnectTimeout, 10)?;
                easy.set_long(LongOption::Timeout, 30)?;
                easy.set_long(LongOption::FailOnError, 1)?;
                request.follow_redirects = true;
            }
            Self::Request(_, _) => {
                easy.set_long(LongOption::ConnectTimeout, 10)?;
                easy.set_long(LongOption::Timeout, 30)?;
                easy.set_max_size(MAX_RESPONSE_BYTES as i64)?;
            }
            Self::Stream(_) => easy.set_long(LongOption::ConnectTimeout, 10)?,
        }
        if request.allow_insecure_tls {
            easy.set_long(LongOption::SslVerifyPeer, 0)?;
            easy.set_long(LongOption::SslVerifyHost, 0)?;
        }
        if let Some(cert) = &request.tls_client_cert {
            easy.set_string(
                StringOption::SslCert,
                cert.client_cert_path.as_os_str().as_bytes(),
            )?;
            easy.set_string(
                StringOption::SslKey,
                cert.client_key_path.as_os_str().as_bytes(),
            )?;
        }
        if request.follow_redirects {
            if requires_https_redirects(&request.url, has_basic_auth) {
                easy.set_long(LongOption::RedirProtocols, CURL_PROTOCOL_HTTPS)?;
            }
            easy.set_long(LongOption::FollowLocation, 1)?;
            if request.allow_redirect_auth {
                easy.set_long(LongOption::UnrestrictedAuth, 1)?;
            }
        }
        if request.fresh_connection {
            easy.set_long(LongOption::FreshConnect, 1)?;
            easy.set_long(LongOption::ForbidReuse, 1)?;
        }
        if has_basic_auth {
            if request.url.starts_with("http://") {
                easy.set_string(StringOption::Proxy, b"")?;
            }
            easy.set_long(LongOption::HttpAuth, HTTP_AUTH_BASIC)?;
            easy.set_string(StringOption::Username, request.basic_username.as_bytes())?;
            easy.set_string(StringOption::Password, request.basic_password.as_bytes())?;
        }
        match request.method.as_str() {
            "POST" => easy.set_long(LongOption::Post, 1)?,
            "HEAD" => easy.set_long(LongOption::NoBody, 1)?,
            "GET" if request.body.is_empty() => {}
            custom => easy.set_string(StringOption::CustomRequest, custom.as_bytes())?,
        }
        if request.method == "POST" || (request.method != "HEAD" && !request.body.is_empty()) {
            easy.set_upload(std::mem::take(&mut request.body))?;
        }
        easy.set_headers(&request.headers)
    }
}

unsafe extern "C" fn receive_body(
    data: *mut c_char,
    size: usize,
    count: usize,
    context: *mut c_void,
) -> usize {
    if data.is_null() || context.is_null() {
        return 0;
    }
    let Some(length) = size.checked_mul(count) else {
        return 0;
    };
    if length == 0 {
        return 0;
    }
    let data = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), length) };
    let output = unsafe { &mut *context.cast::<Output>() };
    if output.write(data) {
        length
    } else {
        0
    }
}

unsafe extern "C" fn receive_header(
    data: *mut c_char,
    size: usize,
    count: usize,
    context: *mut c_void,
) -> usize {
    if data.is_null() || context.is_null() {
        return 0;
    }
    let Some(length) = size.checked_mul(count) else {
        return 0;
    };
    if length == 0 {
        return 0;
    }
    let data = unsafe { std::slice::from_raw_parts(data.cast::<u8>(), length) };
    let output = unsafe { &mut *context.cast::<Output>() };
    if let Output::Request(response, _) = output {
        if response.capture_header(data) {
            return length;
        }
    }
    0
}

struct Transfer {
    easy: Easy,
    output: Stable<Output>,
}

pub struct HttpClient {
    multi: Option<Multi>,
    ca_bundle_path: PathBuf,
    offline: bool,
    transfers: HashMap<Handle, Transfer>,
    downloads: HashMap<PathBuf, Handle>,
    streams: HashMap<StreamId, Handle>,
    next_stream_id: StreamId,
    poll_count: usize,
    last_service: Option<Instant>,
}

impl Default for HttpClient {
    fn default() -> Self {
        Self::new(PathBuf::new())
    }
}

impl HttpClient {
    pub fn new(ca_bundle_path: impl Into<PathBuf>) -> Self {
        let multi = Multi::new();
        if multi.is_none() {
            LOG.warn(format_args!("could not initialize libcurl"));
        }
        Self {
            multi,
            ca_bundle_path: ca_bundle_path.into(),
            offline: false,
            transfers: HashMap::new(),
            downloads: HashMap::new(),
            streams: HashMap::new(),
            next_stream_id: 1,
            poll_count: 0,
            last_service: None,
        }
    }

    pub fn set_offline_mode(&mut self, offline: bool) {
        self.offline = offline;
    }

    pub fn download(
        &mut self,
        url: impl Into<String>,
        destination: impl AsRef<Path>,
        completion: impl FnOnce(bool) + Send + 'static,
    ) {
        let attempt = DownloadAttempt {
            remaining: Vec::new().into_iter(),
            completion: Box::new(completion),
        };
        if let Err(completion) = self.queue_download(url.into(), destination.as_ref(), attempt) {
            DeferredCall::call_later(move || completion(false));
        }
    }

    pub fn download_sequential(
        &mut self,
        urls: Vec<String>,
        destination: impl AsRef<Path>,
        completion: impl FnOnce(bool) + Send + 'static,
    ) {
        let mut urls = urls.into_iter();
        let Some(url) = urls.next() else {
            DeferredCall::call_later(move || completion(false));
            return;
        };
        let attempt = DownloadAttempt {
            remaining: urls,
            completion: Box::new(completion),
        };
        if let Err(completion) = self.queue_download(url, destination.as_ref(), attempt) {
            DeferredCall::call_later(move || completion(false));
        }
    }

    pub fn post(
        &mut self,
        url: impl Into<String>,
        body: impl Into<Vec<u8>>,
        content_type: &str,
        completion: impl FnOnce(bool) + Send + 'static,
    ) {
        let request = HttpRequest {
            method: String::from("POST"),
            url: url.into(),
            headers: vec![format!("Content-Type: {content_type}")],
            body: body.into(),
            ..HttpRequest::default()
        };
        let output = Output::Post {
            received: 0,
            completion: Box::new(completion),
        };
        if let Err(output) = self.submit(request.into(), output) {
            if let Output::Post { completion, .. } = output.into_inner() {
                DeferredCall::call_later(move || completion(false));
            }
        }
    }

    pub fn request(
        &mut self,
        request: impl Into<Zeroizing<HttpRequest>>,
        callback: impl FnOnce(HttpResponse) + Send + 'static,
    ) {
        let output = Output::Request(ResponseBuffer::default(), Box::new(callback));
        if let Err(output) = self.submit(request.into(), output) {
            if let Output::Request(_, callback) = output.into_inner() {
                DeferredCall::call_later(move || callback(HttpResponse::default()));
            }
        }
    }

    pub fn start_stream(
        &mut self,
        request: HttpRequest,
        on_data: impl FnMut(&[u8]) + 'static,
        on_close: impl FnOnce(HttpStreamResult) + Send + 'static,
    ) -> StreamId {
        let id = self.next_stream_id;
        let output = Output::Stream(Stream {
            id,
            on_data: Box::new(on_data),
            on_close: Box::new(on_close),
            panic: None,
        });
        match self.submit(request.into(), output) {
            Ok(handle) => {
                self.streams.insert(id, handle);
                self.next_stream_id = id.checked_add(1).expect("stream IDs exhausted");
                id
            }
            Err(output) => {
                if let Output::Stream(stream) = output.into_inner() {
                    let on_close = stream.on_close;
                    DeferredCall::call_later(move || on_close(HttpStreamResult::default()));
                }
                0
            }
        }
    }

    pub fn cancel_stream(&mut self, id: StreamId) {
        if let Some(handle) = self.streams.remove(&id) {
            self.remove(handle);
        }
    }

    pub fn add_poll_fds(&mut self, fds: &mut Vec<PollFd>) {
        let start = fds.len();
        if !self.transfers.is_empty() {
            if let Some(multi) = &self.multi {
                multi.append_poll_fds(fds);
            }
        }
        self.poll_count = fds.len() - start;
    }

    pub fn timeout_ms(&self) -> i32 {
        if self.transfers.is_empty() {
            -1
        } else {
            self.multi.as_ref().map_or(-1, Multi::timeout_ms)
        }
    }

    pub fn dispatch(&mut self, fds: &[PollFd], start: usize) {
        if self.transfers.is_empty() {
            return;
        }
        let Some(multi) = &mut self.multi else {
            return;
        };
        let began = Instant::now();
        if let Some(last) = self.last_service {
            let gap = began.duration_since(last);
            if gap >= Duration::from_secs(5) {
                LOG.warn(format_args!(
                    "http client was not serviced for {:.1}ms",
                    gap.as_secs_f64() * 1000.0
                ));
            }
        }
        let result = fds
            .get(start..)
            .map_or(Ok(()), |fds| {
                fds.iter()
                    .take(self.poll_count)
                    .try_for_each(|fd| multi.service_socket(fd))
            })
            .and_then(|()| multi.service_timer());
        self.last_service = Some(Instant::now());
        let elapsed = began.elapsed();
        if elapsed >= Duration::from_secs(1) {
            LOG.warn(format_args!(
                "libcurl dispatch took {:.1}ms",
                elapsed.as_secs_f64() * 1000.0
            ));
        } else if elapsed >= Duration::from_millis(50) {
            LOG.debug(format_args!(
                "libcurl dispatch took {:.1}ms",
                elapsed.as_secs_f64() * 1000.0
            ));
        }
        if let Err(code) = result {
            LOG.warn(format_args!(
                "libcurl dispatch failed: {}",
                curl::multi_error(code).to_string_lossy()
            ));
            self.fail_all();
        } else {
            while let Some((handle, result)) = self.multi.as_mut().and_then(Multi::next_done) {
                if let Some(transfer) = self.remove(handle) {
                    self.finish(transfer, Some(result));
                }
            }
        }
    }

    fn submit(
        &mut self,
        request: Zeroizing<HttpRequest>,
        output: Output,
    ) -> Result<Handle, Stable<Output>> {
        let output = Stable::new(output);
        if self.offline {
            return Err(output);
        }
        let (Some(multi), Some(mut easy)) = (&mut self.multi, Easy::new()) else {
            return Err(output);
        };
        let target = output.as_ptr().cast::<c_void>();
        let configured = output
            .get()
            .configure(&mut easy, request, &self.ca_bundle_path)
            .and_then(|()| unsafe { easy.set_writer(receive_body, target) })
            .and_then(|()| {
                if matches!(output.get(), Output::Request(..)) {
                    unsafe { easy.set_header_writer(receive_header, target) }
                } else {
                    Ok(())
                }
            });
        if let Err(code) = configured {
            LOG.warn(format_args!(
                "could not configure HTTP transfer: {}",
                curl::easy_error(code).to_string_lossy()
            ));
            drop(easy);
            return Err(output);
        }
        let handle = easy.handle();
        if let Err(code) = multi.add(&easy) {
            LOG.warn(format_args!(
                "could not queue HTTP transfer: {}",
                curl::multi_error(code).to_string_lossy()
            ));
            drop(easy);
            return Err(output);
        }
        if self.transfers.is_empty() {
            self.last_service = Some(Instant::now());
        }
        self.transfers.insert(handle, Transfer { easy, output });
        Ok(handle)
    }

    fn queue_download(
        &mut self,
        mut url: String,
        destination: &Path,
        mut attempt: DownloadAttempt,
    ) -> Result<(), Completion> {
        if self.offline {
            return Err(attempt.completion);
        }
        if let Some(transfer) = self
            .downloads
            .get(destination)
            .and_then(|handle| self.transfers.get_mut(handle))
        {
            if let Output::Download(download) = transfer.output.get_mut() {
                download.duplicates.push(attempt);
                return Ok(());
            }
        }
        let Some(filename) = destination.file_name() else {
            return Err(attempt.completion);
        };
        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map_or(Path::new("."), |path| path);
        loop {
            let part = match tempfile::Builder::new()
                .prefix(filename)
                .suffix(".part")
                .tempfile_in(parent)
            {
                Ok(part) => part,
                Err(error) => {
                    LOG.warn(format_args!("could not create a download file: {error}"));
                    return Err(attempt.completion);
                }
            };
            let output = Output::Download(Download {
                destination: destination.to_owned(),
                part,
                primary: attempt,
                duplicates: Vec::new(),
            });
            match self.submit(HttpRequest::get(url).into(), output) {
                Ok(handle) => {
                    self.downloads.insert(destination.to_owned(), handle);
                    return Ok(());
                }
                Err(output) => {
                    let Output::Download(Download { primary, .. }) = output.into_inner() else {
                        unreachable!()
                    };
                    attempt = primary;
                    let Some(next) = attempt.remaining.next() else {
                        return Err(attempt.completion);
                    };
                    url = next;
                }
            }
        }
    }

    fn remove(&mut self, handle: Handle) -> Option<Transfer> {
        let transfer = self.transfers.remove(&handle)?;
        if let Some(multi) = &mut self.multi {
            if let Err(code) = multi.remove(&transfer.easy) {
                LOG.warn(format_args!(
                    "could not detach HTTP transfer: {}",
                    curl::multi_error(code).to_string_lossy()
                ));
                self.fail_all();
            }
        }
        if self.transfers.is_empty() {
            self.last_service = None;
        }
        Some(transfer)
    }

    fn shutdown_multi(&mut self) {
        if let Some(mut multi) = self.multi.take() {
            for transfer in self.transfers.values() {
                if let Err(code) = multi.remove(&transfer.easy) {
                    LOG.warn(format_args!(
                        "could not detach HTTP transfer during cleanup: {}",
                        curl::multi_error(code).to_string_lossy()
                    ));
                }
            }
        }
    }

    fn fail_all(&mut self) {
        self.shutdown_multi();
        self.multi = Multi::new();
        self.last_service = None;
        self.poll_count = 0;
        for transfer in std::mem::take(&mut self.transfers).into_values() {
            self.finish(transfer, None);
        }
    }

    fn finish(&mut self, transfer: Transfer, result: Option<curl::Code>) {
        let Transfer { easy, output } = transfer;
        let transport_ok = result == Some(0);
        let status = easy.status();
        let effective_url = if matches!(output.get(), Output::Request(..)) {
            easy.effective_url()
        } else {
            String::new()
        };
        drop(easy);
        if let Some(code) = result.filter(|&code| code != 0) {
            LOG.warn(format_args!(
                "HTTP transfer failed ({code}, HTTP {status}): {}",
                curl::easy_error(code).to_string_lossy()
            ));
        }
        match output.into_inner() {
            Output::Request(response, callback) => callback(HttpResponse {
                transport_ok,
                timed_out: result == Some(curl::OPERATION_TIMED_OUT),
                status,
                effective_url,
                body: response.body,
                headers: response.headers,
            }),
            Output::Post { completion, .. } => completion(transport_ok),
            Output::Stream(stream) => {
                self.streams.remove(&stream.id);
                if let Some(payload) = stream.panic {
                    panic::resume_unwind(payload);
                }
                (stream.on_close)(HttpStreamResult {
                    transport_ok,
                    status,
                });
            }
            Output::Download(download) => self.finish_download(download, transport_ok),
        }
    }

    fn finish_download(&mut self, download: Download, transport_ok: bool) {
        let Download {
            destination,
            part,
            primary,
            duplicates,
        } = download;
        self.downloads.remove(&destination);
        let success = if transport_ok {
            match part.persist(&destination) {
                Ok(_) => true,
                Err(error) => {
                    LOG.warn(format_args!("could not install download: {}", error.error));
                    false
                }
            }
        } else {
            drop(part);
            false
        };
        for mut attempt in std::iter::once(primary).chain(duplicates) {
            if success {
                (attempt.completion)(true);
            } else if let Some(next) = attempt.remaining.next() {
                if let Err(completion) = self.queue_download(next, &destination, attempt) {
                    DeferredCall::call_later(move || completion(false));
                }
            } else {
                (attempt.completion)(false);
            }
        }
    }
}

impl Drop for HttpClient {
    fn drop(&mut self) {
        self.shutdown_multi();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HttpClientPollSource;
    use kaze_core::core::poll_source::PollSource;
    use std::sync::mpsc;

    #[test]
    fn request_scrubs_credentials_headers_and_body() {
        let mut request = HttpRequest {
            basic_username: "alice".into(),
            basic_password: Zeroizing::new("secret".into()),
            headers: vec!["Authorization: Bearer token".into()],
            body: b"refresh_token=secret".to_vec(),
            ..HttpRequest::default()
        };
        request.zeroize();
        assert!(request.basic_username.is_empty());
        assert!(request.basic_password.is_empty());
        assert!(request.headers.is_empty());
        assert!(request.body.is_empty());
    }

    #[test]
    fn multi_teardown_fails_pending_transfers_and_allows_new_requests() {
        let mut client = HttpClient::default();
        let (send, receive) = mpsc::channel();
        let request = HttpRequest::get("https://example.com/");
        for _ in 0..2 {
            let send = send.clone();
            client.request(request.clone(), move |response| {
                send.send(response.transport_ok).expect("request result");
            });
        }
        assert_eq!(client.transfers.len(), 2);
        client.fail_all();
        assert_eq!(receive.try_iter().collect::<Vec<_>>(), [false, false]);
        assert_eq!(client.timeout_ms(), -1);
        client.request(request, |_| {});
        assert_eq!(client.transfers.len(), 1);
    }

    #[test]
    fn basic_auth_requires_https_or_loopback() -> Result<(), curl::Code> {
        let output = Output::Request(ResponseBuffer::default(), Box::new(|_| {}));
        for (url, valid) in [
            ("http://example.com/dav/", false),
            ("http://localhost.evil.com/dav/", false),
            ("http://127.0.0.1.evil.com/dav/", false),
            ("http://user@127.0.0.1/dav/", false),
            ("http://localhost:/dav/", false),
            ("http://localhost:65536/dav/", false),
            ("http://localhost/dav/\n", false),
            ("http://localhost/dav/\u{a0}", false),
            ("http://localhost\\evil.com/dav/", false),
            ("https://example.com/dav/", true),
            ("http://127.0.0.1:8080/dav/", true),
            ("http://localhost/dav/", true),
            ("http://[::1]:8080/dav/", true),
        ] {
            let request = HttpRequest {
                basic_password: Zeroizing::new("secret".into()),
                ..HttpRequest::get(url)
            };
            let mut easy = Easy::new().ok_or(curl::BAD_FUNCTION_ARGUMENT)?;
            let expected = if valid {
                Ok(())
            } else {
                Err(curl::BAD_FUNCTION_ARGUMENT)
            };
            assert_eq!(
                output.configure(&mut easy, Zeroizing::new(request), Path::new("")),
                expected,
                "{url:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn redirects_require_https_after_https_or_with_basic_auth() {
        assert!(requires_https_redirects("https://example.com/dav/", false));
        assert!(requires_https_redirects("HTTPS://example.com/dav/", false));
        assert!(requires_https_redirects("http://127.0.0.1:8080/dav/", true));
        assert!(!requires_https_redirects("http://example.com/dav/", false));
    }

    #[test]
    fn download_failure_is_shared_without_leaving_partial_files() -> std::io::Result<()> {
        let directory = tempfile::tempdir()?;
        let destination = directory.path().join("download");
        std::fs::write(&destination, b"existing")?;
        let (send, receive) = mpsc::channel();
        let (first, second) = (send.clone(), send);
        let mut client = HttpClient::default();
        client.download("file:///not-allowed", &destination, move |ok| {
            first.send(ok).expect("first result");
        });
        client.download("file:///not-allowed", &destination, move |ok| {
            second.send(ok).expect("second result");
        });
        assert_eq!(client.transfers.len(), 1);
        let mut source = HttpClientPollSource::new(&mut client);
        assert_eq!(source.poll_timeout_ms(), 0);
        let mut fds = Vec::new();
        source.append_poll_fds(&mut fds);
        source.dispatch(&fds, 0);
        assert_eq!(source.poll_timeout_ms(), -1);
        assert_eq!(receive.try_iter().collect::<Vec<_>>(), [false, false]);
        assert_eq!(std::fs::read(&destination)?, b"existing");
        assert_eq!(std::fs::read_dir(directory.path())?.count(), 1);
        Ok(())
    }

    #[test]
    fn captures_final_response_headers_and_limits_header_memory() {
        let mut response = ResponseBuffer::default();
        assert!(response.capture_header(b"HTTP/1.1 301 Moved\r\n"));
        assert!(response.capture_header(b"Location: other\r\n"));
        assert!(response.capture_header(b"HTTP/1.1 200 OK\r\n"));
        assert!(response.capture_header(b"X-Example: first\r\n"));
        assert!(response.capture_header(b"x-example: \tlast\r\n"));
        assert_eq!(response.headers.len(), 1);
        assert_eq!(response.headers["x-example"], b"last");
        assert_eq!(response.header_bytes, b"x-examplelast".len());
        assert!(!response.capture_header(&vec![b'x'; MAX_HEADER_BYTES]));
    }

    #[test]
    fn curl_callbacks_reject_null_pointers_safely() {
        let mut byte = b'a' as c_char;
        let mut output = Output::Request(ResponseBuffer::default(), Box::new(|_| {}));
        let out_ptr = (&mut output as *mut Output).cast::<c_void>();
        unsafe {
            assert_eq!(receive_body(std::ptr::null_mut(), 1, 4, out_ptr), 0);
            assert_eq!(receive_body(&mut byte, 1, 1, std::ptr::null_mut()), 0);
            assert_eq!(receive_header(std::ptr::null_mut(), 1, 4, out_ptr), 0);
            assert_eq!(receive_header(&mut byte, 1, 1, std::ptr::null_mut()), 0);
        }
    }
}
