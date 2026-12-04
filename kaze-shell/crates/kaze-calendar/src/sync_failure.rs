use kaze_net::http_client::HttpResponse;

#[derive(Clone, Copy, Debug, thiserror::Error, PartialEq, Eq)]
pub enum SyncFailure {
    #[error("cancelled")]
    Cancelled,
    #[error("invalid configuration")]
    Configuration,
    #[error("missing credentials")]
    Credentials,
    #[error("credentials locked")]
    CredentialsLocked,
    #[error("client certificate unavailable")]
    ClientCertificate,
    #[error("authentication failed")]
    Authentication,
    #[error("access denied")]
    AccessDenied,
    #[error("endpoint not found")]
    NotFound,
    #[error("no calendars")]
    NoCalendars,
    #[error("request timed out")]
    Timeout,
    #[error("network failure")]
    Network,
    #[error("server failure")]
    Server,
    #[error("invalid response")]
    InvalidResponse,
}

impl SyncFailure {
    pub fn from_response(response: &HttpResponse) -> Self {
        if !response.transport_ok {
            return if response.timed_out {
                Self::Timeout
            } else {
                Self::Network
            };
        }
        match response.status {
            401 => Self::Authentication,
            403 => Self::AccessDenied,
            404 | 405 | 410 => Self::NotFound,
            500..=599 => Self::Server,
            _ => Self::InvalidResponse,
        }
    }

    pub fn check(response: &HttpResponse, statuses: &[u16]) -> Result<(), Self> {
        if response.transport_ok && statuses.contains(&response.status) {
            Ok(())
        } else {
            Err(Self::from_response(response))
        }
    }

    pub fn message_key(self, google: bool) -> &'static str {
        if google && matches!(self, Self::Authentication | Self::Credentials) {
            return "calendar.sync.failure.google-authorization";
        }
        match self {
            Self::Cancelled => "",
            Self::Configuration => "calendar.sync.failure.configuration",
            Self::Credentials => "calendar.sync.failure.credentials",
            Self::CredentialsLocked => "calendar.sync.failure.credentials-locked",
            Self::ClientCertificate => "calendar.sync.failure.client-certificate",
            Self::Authentication => "calendar.sync.failure.authentication",
            Self::AccessDenied => "calendar.sync.failure.access-denied",
            Self::NotFound => "calendar.sync.failure.not-found",
            Self::NoCalendars => "calendar.sync.failure.no-calendars",
            Self::Timeout => "calendar.sync.failure.timeout",
            Self::Network => "calendar.sync.failure.network",
            Self::Server => "calendar.sync.failure.server",
            Self::InvalidResponse => "calendar.sync.failure.invalid-response",
        }
    }
}
