use crate::{ical_parser::normalize_color, sync_failure::SyncFailure, CalendarSource};
use kaze_net::{
    http_client::{allows_authenticated_url, HttpRequest, HttpResponse, HttpTlsClientCert},
    uri::decode_component,
};
use kaze_security::SecureBuffer;
use std::{
    ffi::{c_char, c_int, c_void, CStr},
    ptr::{self, NonNull},
    sync::Arc,
};

#[link(name = "xml2")]
extern "C" {
    fn xmlReaderForMemory(
        buffer: *const u8,
        count: c_int,
        url: *const c_char,
        encoding: *const c_char,
        options: c_int,
    ) -> *mut c_void;
    fn xmlFreeTextReader(reader: *mut c_void);
    fn xmlTextReaderRead(reader: *mut c_void) -> c_int;
    fn xmlTextReaderNodeType(reader: *mut c_void) -> c_int;
    fn xmlTextReaderIsEmptyElement(reader: *mut c_void) -> c_int;
    fn xmlTextReaderConstLocalName(reader: *mut c_void) -> *const c_char;
    fn xmlTextReaderConstNamespaceUri(reader: *mut c_void) -> *const c_char;
    fn xmlTextReaderConstValue(reader: *mut c_void) -> *const c_char;
    fn xmlTextReaderMoveToAttribute(reader: *mut c_void, name: *const c_char) -> c_int;
    fn xmlTextReaderMoveToElement(reader: *mut c_void) -> c_int;
}

struct Reader(NonNull<c_void>);
impl Drop for Reader {
    fn drop(&mut self) {
        unsafe { xmlFreeTextReader(self.0.as_ptr()) };
    }
}

#[derive(Default)]
pub(crate) struct XmlNode {
    pub(crate) name: String,
    ns: String,
    pub(crate) text: String,
    attribute_name: String,
    pub(crate) children: Vec<XmlNode>,
}

impl XmlNode {
    pub(crate) fn child(&self, name: &str) -> Option<&XmlNode> {
        self.children.iter().find(|n| n.name == name)
    }
    pub(crate) fn is_dav(&self) -> bool {
        self.ns == "DAV:" || self.ns.is_empty()
    }
    pub(crate) fn is_caldav(&self) -> bool {
        self.ns == "urn:ietf:params:xml:ns:caldav" || self.ns.is_empty()
    }
    fn nested(&self, name: &str) -> Option<&XmlNode> {
        if self.name == name {
            Some(self)
        } else {
            self.children.iter().find_map(|child| child.nested(name))
        }
    }
}

fn string(raw: *const c_char) -> String {
    if raw.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned()
    }
}

pub(crate) fn parse_xml(body: &[u8]) -> Result<XmlNode, SyncFailure> {
    const OPTIONS: c_int = 2048 | 32 | 64;
    let size = c_int::try_from(body.len())
        .ok()
        .filter(|&len| len <= 32 * 1024 * 1024)
        .ok_or(SyncFailure::InvalidResponse)?;
    let reader = Reader(
        NonNull::new(unsafe {
            xmlReaderForMemory(body.as_ptr(), size, ptr::null(), ptr::null(), OPTIONS)
        })
        .ok_or(SyncFailure::InvalidResponse)?,
    );
    let r = reader.0.as_ptr();
    let mut stack = vec![XmlNode::default()];
    let mut nodes = 0u32;
    let mut text_bytes = 0usize;
    loop {
        match unsafe { xmlTextReaderRead(r) } {
            0 => break,
            1 => {}
            _ => return Err(SyncFailure::InvalidResponse),
        }
        match unsafe { xmlTextReaderNodeType(r) } {
            1 => {
                nodes += 1;
                if stack.len() > 64 || nodes > 200_000 {
                    return Err(SyncFailure::InvalidResponse);
                }
                let name = string(unsafe { xmlTextReaderConstLocalName(r) });
                let ns = string(unsafe { xmlTextReaderConstNamespaceUri(r) });
                let empty = unsafe { xmlTextReaderIsEmptyElement(r) } == 1;
                let mut node = XmlNode {
                    name,
                    ns,
                    ..Default::default()
                };
                if unsafe { xmlTextReaderMoveToAttribute(r, c"name".as_ptr()) } == 1 {
                    node.attribute_name = string(unsafe { xmlTextReaderConstValue(r) });
                    unsafe { xmlTextReaderMoveToElement(r) };
                }
                if empty {
                    stack
                        .last_mut()
                        .ok_or(SyncFailure::InvalidResponse)?
                        .children
                        .push(node);
                } else {
                    stack.push(node);
                }
            }
            15 => {
                let node = stack.pop().ok_or(SyncFailure::InvalidResponse)?;
                stack
                    .last_mut()
                    .ok_or(SyncFailure::InvalidResponse)?
                    .children
                    .push(node);
            }
            3 | 4 | 13 | 14 => {
                let text = string(unsafe { xmlTextReaderConstValue(r) });
                text_bytes += text.len();
                if text_bytes > 32 * 1024 * 1024 {
                    return Err(SyncFailure::InvalidResponse);
                }
                stack
                    .last_mut()
                    .ok_or(SyncFailure::InvalidResponse)?
                    .text
                    .push_str(&text);
            }
            5 | 10 => return Err(SyncFailure::InvalidResponse),
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err(SyncFailure::InvalidResponse);
    }
    let mut root = stack.pop().ok_or(SyncFailure::InvalidResponse)?;
    if root.children.len() != 1 {
        return Err(SyncFailure::InvalidResponse);
    }
    root.children.pop().ok_or(SyncFailure::InvalidResponse)
}

fn property<'a>(response: &'a XmlNode, name: &str) -> Option<&'a XmlNode> {
    response
        .children
        .iter()
        .filter(|p| p.name == "propstat")
        .find_map(|p| {
            if p.child("status").is_some_and(|s| {
                !s.text
                    .split_whitespace()
                    .nth(1)
                    .is_some_and(|code| code.starts_with('2'))
            }) {
                return None;
            }
            p.child("prop")?.child(name)
        })
}

fn responses(root: &XmlNode) -> Result<impl Iterator<Item = &XmlNode>, SyncFailure> {
    if root.name != "multistatus" || !root.is_dav() {
        return Err(SyncFailure::InvalidResponse);
    }
    Ok(root
        .children
        .iter()
        .filter(|r| r.name == "response" && r.is_dav()))
}

fn origin(url: &str) -> Option<&str> {
    let (scheme, rest) = url.split_once("://")?;
    if !matches!(scheme, "http" | "https")
        || url
            .bytes()
            .any(|c| c.is_ascii_whitespace() || c.is_ascii_control() || c == b'\\')
    {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    if host.is_empty() || host.contains('@') {
        return None;
    }
    url.get(..scheme.len() + 3 + host.len())
}

pub fn resolve_href(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty() || href.starts_with("//") || href.contains('#') {
        return None;
    }
    let origin_base = origin(base)?;
    if href.contains("://") {
        let target = origin(href)?;
        if origin_base.starts_with("https://") && target.starts_with("http://") {
            return None;
        }
        return Some(href.to_owned());
    }
    let url = if href.starts_with('/') {
        format!("{origin_base}{href}")
    } else {
        format!("{}/{href}", base.split('?').next()?.trim_end_matches('/'))
    };
    origin(&url)?;
    Some(url)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalDavCollection {
    pub source: CalendarSource,
    pub url: String,
    pub color: String,
}

pub fn parse_collections(body: &[u8], base: &str) -> Result<Vec<CalDavCollection>, SyncFailure> {
    let root = parse_xml(body)?;
    let mut collections = Vec::new();
    for response in responses(&root)? {
        if !property(response, "resourcetype")
            .and_then(|n| n.child("calendar"))
            .is_some_and(XmlNode::is_caldav)
        {
            continue;
        }
        if property(response, "supported-calendar-component-set").is_some_and(|p| {
            !p.children
                .iter()
                .any(|n| n.name == "comp" && n.attribute_name == "VEVENT")
        }) {
            continue;
        }
        let Some(url) = response
            .child("href")
            .and_then(|n| resolve_href(base, &n.text))
        else {
            continue;
        };
        let tail = url
            .split('?')
            .next()
            .unwrap_or(&url)
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default();
        let id: String = String::from_utf8_lossy(&decode_component(tail))
            .chars()
            .filter(|ch| !ch.is_ascii_whitespace() && !ch.is_control())
            .collect();
        if id.is_empty()
            || collections
                .iter()
                .any(|c: &CalDavCollection| c.source.id == id)
        {
            continue;
        }
        let name = property(response, "displayname")
            .map(|n| n.text.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| id.clone());
        let color = property(response, "calendar-color")
            .map(|n| normalize_color(&n.text))
            .unwrap_or_default();
        collections.push(CalDavCollection {
            source: CalendarSource {
                id,
                name,
                default_selected: true,
            },
            url,
            color,
        });
    }
    Ok(collections)
}

#[derive(Clone)]
pub struct CalDavCredentials {
    pub endpoint: String,
    pub username: String,
    pub password: Option<Arc<SecureBuffer>>,
    pub allow_redirect_auth: bool,
    pub tls: Option<HttpTlsClientCert>,
}

impl CalDavCredentials {
    pub fn request(
        &self,
        method: &str,
        url: &str,
        depth: u8,
        body: String,
    ) -> Result<HttpRequest, SyncFailure> {
        if !allows_authenticated_url(&self.endpoint) {
            return Err(SyncFailure::Configuration);
        }
        let from = origin(&self.endpoint).ok_or(SyncFailure::Configuration)?;
        if !allows_authenticated_url(url) {
            return Err(SyncFailure::AccessDenied);
        }
        let to = origin(url).ok_or(SyncFailure::InvalidResponse)?;
        if from.starts_with("https://") && !to.starts_with("https://") {
            return Err(SyncFailure::AccessDenied);
        }
        if !from.eq_ignore_ascii_case(to) && !self.allow_redirect_auth {
            return Err(SyncFailure::AccessDenied);
        }
        let mut request = HttpRequest {
            method: method.into(),
            url: url.into(),
            headers: vec![
                format!("Depth: {depth}"),
                "Content-Type: application/xml; charset=utf-8".into(),
            ],
            body: body.into_bytes(),
            basic_username: self.username.clone(),
            tls_client_cert: self.tls.clone(),
            ..Default::default()
        };
        if let Some(password) = &self.password {
            let password =
                std::str::from_utf8(password.bytes()).map_err(|_| SyncFailure::Credentials)?;
            request.basic_password.push_str(password);
        }
        Ok(request)
    }
}

#[derive(Clone, Copy)]
enum Stage {
    Principal,
    Home,
    Collections,
}

pub struct Discovery {
    credentials: CalDavCredentials,
    stage: Stage,
    url: String,
    redirects: u8,
}

pub enum DiscoveryStep {
    Request(HttpRequest),
    Complete(Vec<CalDavCollection>),
}

impl Discovery {
    pub fn new(credentials: CalDavCredentials) -> Self {
        Self {
            url: credentials.endpoint.clone(),
            credentials,
            stage: Stage::Principal,
            redirects: 0,
        }
    }
    pub fn request(&self) -> Result<HttpRequest, SyncFailure> {
        let (depth,props) = match self.stage {
            Stage::Principal => (0,"<D:current-user-principal/>"),
            Stage::Home => (0,"<C:calendar-home-set/>"),
            Stage::Collections => (1,"<D:resourcetype/><D:displayname/><CS:calendar-color/><I:calendar-color/><C:supported-calendar-component-set/>"),
        };
        let body = format!("<?xml version=\"1.0\" encoding=\"utf-8\"?><D:propfind xmlns:D=\"DAV:\" xmlns:C=\"urn:ietf:params:xml:ns:caldav\" xmlns:CS=\"http://calendarserver.org/ns/\" xmlns:I=\"http://apple.com/ns/ical/\"><D:prop>{props}</D:prop></D:propfind>");
        self.credentials.request("PROPFIND", &self.url, depth, body)
    }

    pub fn advance(&mut self, response: &HttpResponse) -> Result<DiscoveryStep, SyncFailure> {
        if response.transport_ok
            && matches!(response.status, 301 | 302 | 307 | 308)
            && self.redirects < 5
        {
            let location = response
                .headers
                .get("location")
                .and_then(|s| std::str::from_utf8(s).ok())
                .ok_or(SyncFailure::InvalidResponse)?;
            self.url = resolve_href(&self.url, location).ok_or(SyncFailure::InvalidResponse)?;
            self.redirects += 1;
            return self.request().map(DiscoveryStep::Request);
        }
        SyncFailure::check(response, &[200, 207])?;
        let base = if response.effective_url.is_empty() {
            &self.url
        } else {
            &response.effective_url
        };
        if matches!(self.stage, Stage::Collections) {
            let collections = parse_collections(&response.body, base)?;
            if collections.is_empty() {
                return Err(SyncFailure::NoCalendars);
            }
            return Ok(DiscoveryStep::Complete(collections));
        }
        let root = parse_xml(&response.body)?;
        let name = if matches!(self.stage, Stage::Principal) {
            "current-user-principal"
        } else {
            "calendar-home-set"
        };
        let href = responses(&root)?
            .find_map(|r| property(r, name)?.nested("href"))
            .ok_or(SyncFailure::NotFound)?;
        self.url = resolve_href(base, &href.text).ok_or(SyncFailure::NotFound)?;
        self.stage = if matches!(self.stage, Stage::Principal) {
            Stage::Home
        } else {
            Stage::Collections
        };
        self.redirects = 0;
        self.request().map(DiscoveryStep::Request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caldav_checks_endpoint_and_request_transport() -> Result<(), SyncFailure> {
        let mut credentials = CalDavCredentials {
            endpoint: "http://127.0.0.1:8080/dav/".into(),
            username: "alice".into(),
            password: None,
            allow_redirect_auth: true,
            tls: None,
        };
        for url in [
            "http://127.0.0.1:8080/dav/",
            "http://localhost/dav/",
            "http://[::1]:8080/dav/",
            "https://example.com/dav/",
        ] {
            credentials.endpoint = url.into();
            let request = credentials.request("PROPFIND", url, 0, String::new())?;
            assert_eq!(request.basic_username, "alice");
        }
        assert!(matches!(
            credentials.request("PROPFIND", "http://127.0.0.1:8080/dav/", 0, String::new()),
            Err(SyncFailure::AccessDenied)
        ));
        for url in [
            "http://example.com/dav/",
            "http://localhost.evil.com/dav/",
            "http://127.0.0.1.evil.com/dav/",
            "http://user@127.0.0.1/dav/",
        ] {
            credentials.endpoint = "http://127.0.0.1:8080/dav/".into();
            assert!(matches!(
                credentials.request("PROPFIND", url, 0, String::new()),
                Err(SyncFailure::AccessDenied)
            ));
            credentials.endpoint = url.into();
            assert!(matches!(
                credentials.request("PROPFIND", url, 0, String::new()),
                Err(SyncFailure::Configuration)
            ));
        }
        Ok(())
    }

    #[test]
    fn discovery_rejects_a_downgrade_after_upgrading_from_loopback() {
        let mut discovery = Discovery::new(CalDavCredentials {
            endpoint: "http://127.0.0.1:8080/dav/".into(),
            username: "alice".into(),
            password: None,
            allow_redirect_auth: true,
            tls: None,
        });
        let redirect = |location: &str| HttpResponse {
            transport_ok: true,
            status: 302,
            headers: [("location".into(), location.as_bytes().to_vec())].into(),
            ..Default::default()
        };
        assert!(matches!(
            discovery.advance(&redirect("https://example.com/dav/")),
            Ok(DiscoveryStep::Request(_))
        ));
        assert!(matches!(
            discovery.advance(&redirect("http://127.0.0.1:8080/dav/")),
            Err(SyncFailure::InvalidResponse)
        ));
    }
}
