use crate::{event_link::resolve_event_link, google_client::bearer, sync_failure::SyncFailure};
use kaze_net::http_client::{HttpClient, HttpRequest, HttpResponse};
use kaze_security::SecureBuffer;
use serde::Deserialize;

const BROKER: &str = "https://api.kaze-shell.dev/v1/calendar/oauth/google";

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
    let mut tokens: TokenResponse =
        serde_json::from_slice(&response.body).map_err(|_| SyncFailure::InvalidResponse)?;
    let access_token = SecureBuffer::from_bytes(tokens.access_token.as_bytes());
    let refresh_token = SecureBuffer::from_bytes(tokens.refresh_token.as_bytes());
    tokens.access_token.clear();
    tokens.refresh_token.clear();
    if access_token.is_empty() || need_refresh && refresh_token.is_empty() {
        return Err(SyncFailure::InvalidResponse);
    }
    Ok(OAuthTokens {
        access_token,
        refresh_token,
        expires_at: tokens.expires_at,
    })
}

fn post(path: &str, body: Vec<u8>) -> HttpRequest {
    HttpRequest {
        method: "POST".into(),
        url: format!("{BROKER}/{path}"),
        headers: vec!["Content-Type: application/json".into()],
        body,
        ..Default::default()
    }
}

pub fn start(
    http: &mut HttpClient,
    cb: impl FnOnce(Result<OAuthStart, SyncFailure>) + Send + 'static,
) {
    http.request(
        post("start", br#"{"client":"kaze-shell"}"#.to_vec()),
        move |resp| cb(parse_start(&resp)),
    );
}

pub fn parse_start(resp: &HttpResponse) -> Result<OAuthStart, SyncFailure> {
    SyncFailure::check(resp, &[200])?;
    let data: OAuthStart =
        serde_json::from_slice(&resp.body).map_err(|_| SyncFailure::InvalidResponse)?;
    if data.session_id.is_empty()
        || bearer(&data.poll_token).is_err()
        || !data.auth_url.starts_with("https://")
        || resolve_event_link("", "", &data.auth_url) != data.auth_url
    {
        return Err(SyncFailure::InvalidResponse);
    }
    Ok(data)
}

pub fn poll(
    http: &mut HttpClient,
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
    http.request(
        HttpRequest {
            headers: vec![header],
            ..HttpRequest::get(format!("{BROKER}/result"))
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

pub fn refresh_request(token: &SecureBuffer) -> Result<HttpRequest, SyncFailure> {
    let token = std::str::from_utf8(token.bytes())
        .ok()
        .filter(|s| !s.is_empty())
        .ok_or(SyncFailure::Credentials)?;
    let body = serde_json::to_vec(&serde_json::json!({"refresh_token":token}))
        .map_err(|_| SyncFailure::Credentials)?;
    Ok(post("refresh", body))
}

pub fn parse_refresh(resp: &HttpResponse) -> Result<OAuthTokens, SyncFailure> {
    if resp.transport_ok && resp.status == 400 {
        return Err(SyncFailure::Authentication);
    }
    decode_tokens(resp, false)
}

pub fn refresh(
    http: &mut HttpClient,
    token: &SecureBuffer,
    cb: impl FnOnce(Result<OAuthTokens, SyncFailure>) + Send + 'static,
) {
    match refresh_request(token) {
        Ok(request) => http.request(request, move |response| cb(parse_refresh(&response))),
        Err(err) => cb(Err(err)),
    }
}
