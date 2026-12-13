pub use crate::google_client::GoogleEndpoints;
use crate::{event_link::resolve_event_link, google_client::bearer, sync_failure::SyncFailure};
use kaze_net::http_client::{HttpClient, HttpRequest, HttpResponse};
use kaze_security::SecureBuffer;
use serde::Deserialize;
use zeroize::Zeroizing;

#[derive(serde::Serialize)]
struct RefreshPayload<'a> {
    refresh_token: &'a str,
}

#[derive(Deserialize)]
pub struct OAuthStart {
    pub session_id: String,
    pub poll_token: String,
    pub auth_url: String,
    #[serde(default)]
    pub expires_in: u32,
}

pub struct OAuthTokens {
    pub access_token: SecureBuffer,
    pub refresh_token: SecureBuffer,
    pub expires_at: i64,
}

pub enum PollStatus {
    Pending,
    Expired,
    Complete(OAuthTokens),
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: String,
    #[serde(default)]
    expires_at: i64,
}

fn decode_tokens(response: &HttpResponse, need_refresh: bool) -> Result<OAuthTokens, SyncFailure> {
    SyncFailure::check(response, &[200])?;
    let tokens: TokenResponse =
        serde_json::from_slice(&response.body).map_err(|_| SyncFailure::InvalidResponse)?;
    let expires_at = tokens.expires_at;
    let access_token = SecureBuffer::from_string(tokens.access_token);
    let refresh_token = SecureBuffer::from_string(tokens.refresh_token);
    if access_token.is_empty() || need_refresh && refresh_token.is_empty() {
        return Err(SyncFailure::InvalidResponse);
    }
    Ok(OAuthTokens {
        access_token,
        refresh_token,
        expires_at,
    })
}

fn post(base: &str, path: &str, body: Vec<u8>) -> Zeroizing<HttpRequest> {
    let base = base.trim_end_matches('/');
    Zeroizing::new(HttpRequest {
        method: "POST".into(),
        url: format!("{base}/{path}"),
        headers: vec!["Content-Type: application/json".into()],
        body,
        ..Default::default()
    })
}

pub fn start_with_endpoints(
    http: &mut HttpClient,
    endpoints: &GoogleEndpoints,
    cb: impl FnOnce(Result<OAuthStart, SyncFailure>) + Send + 'static,
) {
    let expected = endpoints.clone();
    http.request(
        post(
            &endpoints.oauth_broker,
            "start",
            br#"{"client":"kaze-shell"}"#.to_vec(),
        ),
        move |resp| cb(parse_start_with_endpoints(&resp, &expected)),
    );
}

pub fn start(
    http: &mut HttpClient,
    cb: impl FnOnce(Result<OAuthStart, SyncFailure>) + Send + 'static,
) {
    start_with_endpoints(http, &GoogleEndpoints::default(), cb);
}

pub fn parse_start_with_endpoints(
    resp: &HttpResponse,
    endpoints: &GoogleEndpoints,
) -> Result<OAuthStart, SyncFailure> {
    SyncFailure::check(resp, &[200])?;
    let data: OAuthStart =
        serde_json::from_slice(&resp.body).map_err(|_| SyncFailure::InvalidResponse)?;
    let valid_scheme = if endpoints.oauth_broker.starts_with("http://") {
        data.auth_url.starts_with("https://") || data.auth_url.starts_with("http://")
    } else {
        data.auth_url.starts_with("https://")
    };
    if data.session_id.is_empty()
        || bearer(&data.poll_token).is_err()
        || !valid_scheme
        || resolve_event_link("", "", &data.auth_url) != data.auth_url
    {
        return Err(SyncFailure::InvalidResponse);
    }
    Ok(data)
}

pub fn parse_start(resp: &HttpResponse) -> Result<OAuthStart, SyncFailure> {
    parse_start_with_endpoints(resp, &GoogleEndpoints::default())
}

pub fn poll_with_endpoints(
    http: &mut HttpClient,
    endpoints: &GoogleEndpoints,
    token: &str,
    cb: impl FnOnce(Result<PollStatus, SyncFailure>) + Send + 'static,
) {
    let header = match bearer(token) {
        Ok(h) => h,
        Err(e) => {
            cb(Err(e));
            return;
        }
    };
    let base = endpoints.oauth_broker.trim_end_matches('/');
    http.request(
        HttpRequest {
            headers: vec![header],
            ..HttpRequest::get(format!("{base}/result"))
        },
        move |resp| {
            cb(if resp.transport_ok && resp.status == 202 {
                Ok(PollStatus::Pending)
            } else if resp.transport_ok && resp.status == 410 {
                Ok(PollStatus::Expired)
            } else {
                decode_tokens(&resp, true).map(PollStatus::Complete)
            });
        },
    );
}

pub fn poll(
    http: &mut HttpClient,
    token: &str,
    cb: impl FnOnce(Result<PollStatus, SyncFailure>) + Send + 'static,
) {
    poll_with_endpoints(http, &GoogleEndpoints::default(), token, cb);
}

pub fn refresh_request_with_endpoints(
    endpoints: &GoogleEndpoints,
    token: &SecureBuffer,
) -> Result<Zeroizing<HttpRequest>, SyncFailure> {
    let token = std::str::from_utf8(token.bytes())
        .ok()
        .filter(|s| !s.is_empty())
        .ok_or(SyncFailure::Credentials)?;
    let mut body = Zeroizing::new(Vec::with_capacity(
        token.len().saturating_mul(6).saturating_add(32),
    ));
    serde_json::to_writer(
        &mut *body,
        &RefreshPayload {
            refresh_token: token,
        },
    )
    .map_err(|_| SyncFailure::Credentials)?;
    Ok(post(
        &endpoints.oauth_broker,
        "refresh",
        std::mem::take(&mut *body),
    ))
}

pub fn refresh_request(token: &SecureBuffer) -> Result<Zeroizing<HttpRequest>, SyncFailure> {
    refresh_request_with_endpoints(&GoogleEndpoints::default(), token)
}

pub fn parse_refresh(resp: &HttpResponse) -> Result<OAuthTokens, SyncFailure> {
    if resp.transport_ok && resp.status == 400 {
        return Err(SyncFailure::Authentication);
    }
    decode_tokens(resp, false)
}

pub fn refresh_with_endpoints(
    http: &mut HttpClient,
    endpoints: &GoogleEndpoints,
    token: &SecureBuffer,
    cb: impl FnOnce(Result<OAuthTokens, SyncFailure>) + Send + 'static,
) {
    match refresh_request_with_endpoints(endpoints, token) {
        Ok(request) => http.request(request, move |response| cb(parse_refresh(&response))),
        Err(err) => cb(Err(err)),
    }
}

pub fn refresh(
    http: &mut HttpClient,
    token: &SecureBuffer,
    cb: impl FnOnce(Result<OAuthTokens, SyncFailure>) + Send + 'static,
) {
    refresh_with_endpoints(http, &GoogleEndpoints::default(), token, cb);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refresh_payload_escapes_token_without_changing_json_format() -> Result<(), SyncFailure> {
        let token = SecureBuffer::from_bytes(b"quote\"slash\\line\n\t\x01");
        let request = refresh_request_with_endpoints(&GoogleEndpoints::default(), &token)?;
        assert_eq!(
            request.body.as_slice(),
            br#"{"refresh_token":"quote\"slash\\line\n\t\u0001"}"#
        );
        Ok(())
    }
}
