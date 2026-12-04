#![deny(clippy::unwrap_used)]

mod curl;
pub mod http_client;
pub mod http_client_poll_source;
pub mod network_security;
pub mod uri;
pub mod url_open;

pub use http_client::{
    HttpClient, HttpRequest, HttpResponse, HttpStreamResult, HttpTlsClientCert, StreamId,
};
pub use http_client_poll_source::HttpClientPollSource;
pub use url_open::{open_file, open_in_browser, reveal_file};
