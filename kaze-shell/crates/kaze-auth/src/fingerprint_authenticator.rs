use std::collections::HashMap;
use std::future::poll_fn;
use std::pin::Pin;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{sleep_until, Instant};
use zbus::export::futures_core::Stream;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};
use zbus::{Connection, Proxy};

const SERVICE: &str = "net.reactivated.Fprint";
const DEVICE: &str = "net.reactivated.Fprint.Device";
const MANAGER: &str = "net.reactivated.Fprint.Manager";
const MANAGER_PATH: &str = "/net/reactivated/Fprint/Manager";
const LOGIN: &str = "org.freedesktop.login1";
const LOGIN_PATH: &str = "/org/freedesktop/login1";
const LOGIN_MANAGER: &str = "org.freedesktop.login1.Manager";
const RETRY_DELAY: Duration = Duration::from_millis(250);
const MAX_RETRIES: u8 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ready,
    FingerPresent,
    NoMatch,
    RetryScan,
    SwipeTooShort,
    FingerNotCentered,
    RemoveAndRetry,
    Disconnected,
    UnknownError,
    TooManyAttempts,
    Cleared,
}

impl Status {
    pub fn localized(self) -> String {
        let key = match self {
            Self::Ready => "auth.fingerprint.ready",
            Self::FingerPresent => "auth.fingerprint.present",
            Self::NoMatch => "auth.fingerprint.no-match",
            Self::RetryScan => "auth.fingerprint.retry",
            Self::SwipeTooShort => "auth.fingerprint.swipe-too-short",
            Self::FingerNotCentered => "auth.fingerprint.not-centered",
            Self::RemoveAndRetry => "auth.fingerprint.remove-and-retry",
            Self::Disconnected => "auth.fingerprint.disconnected",
            Self::UnknownError => "auth.fingerprint.error",
            Self::TooManyAttempts => "auth.fingerprint.too-many-attempts",
            Self::Cleared => return String::new(),
        };
        kaze_core::i18n::tr(key)
    }

    pub fn is_error(self) -> bool {
        matches!(
            self,
            Self::NoMatch | Self::Disconnected | Self::UnknownError | Self::TooManyAttempts
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Authenticated,
    Stopped,
    Disconnected,
    TooManyAttempts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transition {
    Stay(Option<Status>),
    Finish(Outcome, Option<Status>),
    Rearm {
        stop: bool,
        delay: Duration,
        status: Option<Status>,
    },
}

fn transition(value: &str, done: bool, retries: u8) -> Transition {
    match value {
        "verify-match" => Transition::Finish(Outcome::Authenticated, None),
        "verify-disconnected" => {
            Transition::Finish(Outcome::Disconnected, Some(Status::Disconnected))
        }
        "verify-no-match" | "verify-unknown-error" if retries >= MAX_RETRIES => {
            Transition::Finish(Outcome::TooManyAttempts, Some(Status::TooManyAttempts))
        }
        "verify-no-match" | "verify-unknown-error" => Transition::Rearm {
            stop: true,
            delay: RETRY_DELAY,
            status: Some(if value == "verify-no-match" {
                Status::NoMatch
            } else {
                Status::UnknownError
            }),
        },
        "verify-retry-scan" => Transition::Stay(Some(Status::RetryScan)),
        "verify-swipe-too-short" => Transition::Stay(Some(Status::SwipeTooShort)),
        "verify-finger-not-centered" => Transition::Stay(Some(Status::FingerNotCentered)),
        "verify-remove-and-retry" => Transition::Stay(Some(Status::RemoveAndRetry)),
        _ if done => Transition::Rearm {
            stop: false,
            delay: Duration::ZERO,
            status: None,
        },
        _ => Transition::Stay(None),
    }
}

async fn next<T: Stream + Unpin>(stream: &mut T) -> Option<T::Item> {
    poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

fn lost_claim(err: &zbus::Error) -> bool {
    matches!(err, zbus::Error::MethodError(name, _, _) if name.as_str() == "net.reactivated.Fprint.Error.ClaimDevice")
}

struct Device<'a> {
    proxy: Proxy<'a>,
    verify: zbus::proxy::SignalStream<'a>,
    props: zbus::proxy::SignalStream<'a>,
}

impl<'a> Device<'a> {
    async fn acquire(conn: &Connection) -> zbus::Result<Self> {
        let manager = Proxy::new(conn, SERVICE, MANAGER_PATH, MANAGER).await?;
        let path: OwnedObjectPath = manager.call("GetDefaultDevice", &()).await?;
        let proxy = Proxy::new(conn, SERVICE, path.clone(), DEVICE).await?;
        let properties = Proxy::new(conn, SERVICE, path, "org.freedesktop.DBus.Properties").await?;
        let verify = proxy.receive_signal("VerifyStatus").await?;
        let props = properties
            .receive_signal_with_args("PropertiesChanged", &[(0, DEVICE)])
            .await?;
        proxy.call::<_, _, ()>("Claim", &("",)).await?;
        Ok(Self {
            proxy,
            verify,
            props,
        })
    }

    async fn stop(&self) {
        let _ = self.proxy.call::<_, _, ()>("VerifyStop", &()).await;
    }

    async fn release(&self) {
        let _ = self.proxy.call::<_, _, ()>("Release", &()).await;
    }
}

pub async fn authenticate(
    cancelled: watch::Receiver<bool>,
    initially_sleeping: bool,
    status: impl FnMut(Status),
) -> zbus::Result<Outcome> {
    let conn = zbus::connection::Builder::system()?
        .method_timeout(Duration::from_secs(3))
        .build()
        .await?;
    authenticate_on(conn, cancelled, initially_sleeping, status).await
}

pub async fn authenticate_on(
    conn: Connection,
    mut cancelled: watch::Receiver<bool>,
    initially_sleeping: bool,
    mut status: impl FnMut(Status),
) -> zbus::Result<Outcome> {
    let login = Proxy::new(&conn, LOGIN, LOGIN_PATH, LOGIN_MANAGER).await?;
    let mut sleep = login.receive_signal("PrepareForSleep").await?;
    let mut sleeping = initially_sleeping;
    let mut device: Option<Device<'_>> = None;
    let mut retries: u8 = 0;
    let mut retry = false;
    let mut reclaimed = false;
    let mut due = (!initially_sleeping).then(Instant::now);
    let mut verifying = false;
    let result = loop {
        if *cancelled.borrow() {
            break Ok(Outcome::Stopped);
        }
        let (mut verify, mut props) = device
            .as_mut()
            .map_or((None, None), |d| (Some(&mut d.verify), Some(&mut d.props)));
        tokio::select! {
            biased;
            update = cancelled.changed() => {
                if update.is_err() { break Ok(Outcome::Stopped); }
            }
            message = next(&mut sleep) => {
                let Some(message) = message else { break Err(zbus::Error::Failure("logind signal stream closed".into())); };
                if let Ok(value) = message.body().deserialize::<bool>() {
                    sleeping = value;
                    verifying = false;
                    due = (!value).then(Instant::now);
                    retry = false;
                    if !value {
                        reclaimed = false;
                    }
                }
            }
            _ = async { if let Some(due) = due { sleep_until(due).await; } }, if due.is_some() && !sleeping => {
                due = None;
                if device.is_none() {
                    let fresh = match Device::acquire(&conn).await {
                        Ok(fresh) => fresh,
                        Err(error) => break Err(error),
                    };
                    status(Status::Ready);
                    device = Some(fresh);
                }
                let Some(current) = &device else { continue; };
                match current.proxy.call::<_, _, ()>("VerifyStart", &("any",)).await {
                    Ok(()) => {
                        verifying = true;
                        reclaimed = false;
                        if retry { retries = retries.saturating_add(1); }
                        status(Status::Ready);
                    }
                    Err(error) if !reclaimed && lost_claim(&error) => {
                        reclaimed = true;
                        device = None;
                        retry = false;
                        due = Some(Instant::now() + RETRY_DELAY);
                    }
                    Err(error) => {
                        status(Status::Cleared);
                        break Err(error);
                    }
                }
            }
            message = async { if let Some(stream) = &mut verify { next(*stream).await } else { None } }, if verify.is_some() => {
                let Some(message) = message else { break Ok(Outcome::Disconnected); };
                if !verifying || sleeping { continue; }
                let body = message.body();
                let Ok((value, done)) = body.deserialize::<(&str, bool)>() else { continue; };
                let Some(current) = &device else { continue; };
                match transition(value, done, retries) {
                    Transition::Stay(message) => {
                        if let Some(message) = message { status(message); }
                    }
                    Transition::Finish(outcome, message) => {
                        current.stop().await;
                        verifying = false;
                        if let Some(message) = message { status(message); }
                        break Ok(outcome);
                    }
                    Transition::Rearm { stop, delay, status: message } => {
                        if stop { current.stop().await; }
                        verifying = false;
                        if let Some(message) = message { status(message); }
                        retry = true;
                        due = Some(Instant::now() + delay);
                    }
                }
            }
            message = async { if let Some(stream) = &mut props { next(*stream).await } else { None } }, if props.is_some() => {
                let Some(message) = message else { break Ok(Outcome::Disconnected); };
                if sleeping { continue; }
                if let Ok((DEVICE, changed, _)) = message.body().deserialize::<(&str, HashMap<&str, OwnedValue>, Vec<&str>)>() {
                    if changed.get("finger-present").and_then(|v| bool::try_from(v).ok()) == Some(true) {
                        status(Status::FingerPresent);
                    }
                }
            }
        }
    };
    if let Some(current) = device {
        if !sleeping {
            if verifying {
                current.stop().await;
            }
            current.release().await;
        }
    }
    let _ = conn.close().await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_terminal_and_in_place_results() {
        assert_eq!(
            transition("verify-match", true, 0),
            Transition::Finish(Outcome::Authenticated, None)
        );
        assert_eq!(
            transition("verify-swipe-too-short", true, 0),
            Transition::Stay(Some(Status::SwipeTooShort))
        );
        assert!(matches!(
            transition("verify-no-match", true, 2),
            Transition::Rearm {
                stop: true,
                delay: RETRY_DELAY,
                ..
            }
        ));
        assert_eq!(
            transition("verify-no-match", true, 3),
            Transition::Finish(Outcome::TooManyAttempts, Some(Status::TooManyAttempts))
        );
    }
}
