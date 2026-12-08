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

use crate::curl::{self, Easy, Handle, Multi, Stable};

const LOG: Logger<'_> = Logger::new("http");
const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;
const MAX_HEADER_BYTES: usize = 256 * 1024;
const HTTP_AUTH_BASIC: libc::c_long = 1;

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
    pub basic_password: String,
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
            basic_password: String::new(),
            tls_client_cert: None,
        }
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
        mut request: HttpRequest,
        ca_path: &Path,
    ) -> Result<(), curl::Code> {
        easy.set_common()?;
        easy.set_string(curl::URL, request.url.as_bytes())?;
        if !ca_path.as_os_str().is_empty() {
            easy.set_string(curl::CA_INFO, ca_path.as_os_str().as_bytes())?;
        }
        match self {
            Self::Post { .. } => {
                easy.set_long(curl::CONNECT_TIMEOUT, 5)?;
                easy.set_long(curl::TIMEOUT, 10)?;
                easy.set_long(curl::FAIL_ON_ERROR, 1)?;
                easy.set_max_size(MAX_RESPONSE_BYTES as i64)?;
            }
            Self::Download(_) => {
                easy.set_long(curl::CONNECT_TIMEOUT, 10)?;
                easy.set_long(curl::TIMEOUT, 30)?;
                easy.set_long(curl::FAIL_ON_ERROR, 1)?;
                request.follow_redirects = true;
            }
            Self::Request(_, _) => {
                easy.set_long(curl::CONNECT_TIMEOUT, 10)?;
                easy.set_long(curl::TIMEOUT, 30)?;
                easy.set_max_size(MAX_RESPONSE_BYTES as i64)?;
            }
            Self::Stream(_) => easy.set_long(curl::CONNECT_TIMEOUT, 10)?,
        }
        if request.allow_insecure_tls {
            easy.set_long(curl::SSL_VERIFY_PEER, 0)?;
            easy.set_long(curl::SSL_VERIFY_HOST, 0)?;
        }
        if let Some(cert) = request.tls_client_cert {
            easy.set_string(curl::SSL_CERT, cert.client_cert_path.as_os_str().as_bytes())?;
            easy.set_string(curl::SSL_KEY, cert.client_key_path.as_os_str().as_bytes())?;
        }
        if request.follow_redirects {
            easy.set_long(curl::FOLLOW_LOCATION, 1)?;
            if request.allow_redirect_auth {
                easy.set_long(curl::UNRESTRICTED_AUTH, 1)?;
            }
        }
        if request.fresh_connection {
            easy.set_long(curl::FRESH_CONNECT, 1)?;
            easy.set_long(curl::FORBID_REUSE, 1)?;
        }
        if !request.basic_username.is_empty() || !request.basic_password.is_empty() {
            easy.set_long(curl::HTTP_AUTH, HTTP_AUTH_BASIC)?;
            easy.set_string(curl::USERNAME, request.basic_username.as_bytes())?;
            easy.set_string(curl::PASSWORD, request.basic_password.as_bytes())?;
        }
        match request.method.as_str() {
            "POST" => easy.set_long(curl::POST, 1)?,
            "HEAD" => easy.set_long(curl::NO_BODY, 1)?,
            "GET" if request.body.is_empty() => {}
            custom => easy.set_string(curl::CUSTOM_REQUEST, custom.as_bytes())?,
        }
        if request.method == "POST" || (request.method != "HEAD" && !request.body.is_empty()) {
            easy.set_upload(request.body)?;
        }
        easy.set_headers(request.headers)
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
        if self.offline {
            DeferredCall::call_later(move || completion(false));
            return;
        }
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
        if let Err(output) = self.submit(request, output) {
            if let Output::Post { completion, .. } = output.into_inner() {
                DeferredCall::call_later(move || completion(false));
            }
        }
    }

    pub fn request(
        &mut self,
        request: HttpRequest,
        callback: impl FnOnce(HttpResponse) + Send + 'static,
    ) {
        if self.offline {
            DeferredCall::call_later(move || callback(HttpResponse::default()));
            return;
        }
        let output = Output::Request(ResponseBuffer::default(), Box::new(callback));
        if let Err(output) = self.submit(request, output) {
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
        if self.offline {
            DeferredCall::call_later(move || on_close(HttpStreamResult::default()));
            return 0;
        }
        let id = self.next_stream_id;
        let output = Output::Stream(Stream {
            id,
            on_data: Box::new(on_data),
            on_close: Box::new(on_close),
            panic: None,
        });
        match self.submit(request, output) {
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
            let handles: Vec<_> = self.transfers.keys().copied().collect();
            for handle in handles {
                self.finish(handle, None);
            }
        } else {
            while let Some((handle, result)) = self.multi.as_mut().and_then(Multi::next_done) {
                self.finish(handle, Some(result));
            }
        }
    }

    fn submit(&mut self, request: HttpRequest, output: Output) -> Result<Handle, Stable<Output>> {
        let output = Stable::new(output);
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
        if let Err(code) = multi.add(handle) {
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
            match self.submit(HttpRequest::get(url), output) {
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
            multi.remove(handle);
        }
        if self.transfers.is_empty() {
            self.last_service = None;
        }
        Some(transfer)
    }

    fn finish(&mut self, handle: Handle, result: Option<curl::Code>) {
        let Some(Transfer { easy, output }) = self.remove(handle) else {
            return;
        };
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
        if let Some(multi) = &mut self.multi {
            for &handle in self.transfers.keys() {
                multi.remove(handle);
            }
        }
        self.transfers.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HttpClientPollSource;
    use kaze_core::core::poll_source::PollSource;
    use std::sync::mpsc;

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
