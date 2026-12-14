use super::{polkit_poll_source::Conversation, polkit_session_support::AgentSubject};
use crate::{call, get, proxy, Properties};
use kaze_security::SecureBuffer;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot, watch};
use zbus::{
    connection::Builder, fdo::DBusProxy, message::Header, names::OwnedUniqueName, Connection,
};

const NAME: &str = "org.freedesktop.PolicyKit1";
const AUTHORITY_PATH: &str = "/org/freedesktop/PolicyKit1/Authority";
const AUTHORITY: &str = "org.freedesktop.PolicyKit1.Authority";
const PATH: &str = "/org/kaze_shell/PolkitAuthenticationAgent";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.PolicyKit1.Error")]
pub enum Error {
    Failed(String),
    Cancelled(String),
    NotAuthorized(String),
    #[zbus(error)]
    Bus(zbus::Error),
}

pub enum ConversationEvent {
    Prompt { text: String, echo: bool },
    Message { text: String, error: bool },
    Completed { authorized: bool },
}

pub enum UserResponse {
    Authenticate {
        uid: u32,
        events: mpsc::Sender<ConversationEvent>,
        answers: mpsc::Receiver<SecureBuffer>,
    },
    Cancel,
}

pub struct AuthenticationRequest {
    pub action: String,
    pub message: String,
    pub icon: String,
    pub users: Vec<u32>,
    pub response: mpsc::Sender<UserResponse>,
    pub closed: oneshot::Receiver<bool>,
}

fn accept_answer(
    awaiting_response: &mut bool,
    answer: &SecureBuffer,
    events: &mpsc::Sender<ConversationEvent>,
) -> bool {
    if answer.bytes().contains(&0) {
        let _ = events.try_send(ConversationEvent::Message {
            text: "Authentication answer cannot contain a NUL byte".into(),
            error: true,
        });
        return false;
    }
    std::mem::take(awaiting_response)
}

type Pending = Arc<Mutex<Option<(String, watch::Sender<bool>)>>>;

struct PendingGuard(Pending);

impl Drop for PendingGuard {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

struct Interface {
    owner: OwnedUniqueName,
    requests: mpsc::Sender<AuthenticationRequest>,
    pending: Pending,
}

impl Interface {
    fn validate(&self, header: &Header<'_>) -> Result<(), Error> {
        if header
            .sender()
            .is_some_and(|sender| sender.as_str() == self.owner.as_str())
        {
            Ok(())
        } else {
            Err(Error::NotAuthorized(
                "Not the registered polkit authority".into(),
            ))
        }
    }

    async fn authenticate(
        &self,
        request: AuthenticationRequest,
        mut response: mpsc::Receiver<UserResponse>,
        cookie: String,
    ) -> Result<(), Error> {
        let users = request.users.clone();
        self.requests
            .try_send(request)
            .map_err(|_| Error::Failed("Authentication UI unavailable".into()))?;
        loop {
            let Some(user_response) = response.recv().await else {
                return Err(Error::Cancelled("No authentication response".into()));
            };
            let UserResponse::Authenticate {
                uid,
                events,
                mut answers,
            } = user_response
            else {
                return Err(Error::Cancelled("User canceled authentication".into()));
            };
            if !users.contains(&uid) {
                let _ = events.try_send(ConversationEvent::Message {
                    text: "Identity was not offered by polkit".into(),
                    error: true,
                });
                let _ = events.try_send(ConversationEvent::Completed { authorized: false });
                continue;
            }
            let Some(mut conversation) = Conversation::start(uid, cookie.clone()) else {
                let _ = events.try_send(ConversationEvent::Message {
                    text: "Polkit authentication library unavailable".into(),
                    error: true,
                });
                let _ = events.try_send(ConversationEvent::Completed { authorized: false });
                return Err(Error::Failed(
                    "Polkit authentication library unavailable".into(),
                ));
            };
            let mut awaiting_response = false;
            let attempt = loop {
                tokio::select! {
                    result = &mut conversation.completed => break result == Ok(true),
                    Some(event) = conversation.events.recv() => {
                        awaiting_response |= matches!(event, ConversationEvent::Prompt { .. });
                        if events.try_send(event).is_err() {
                            return Err(Error::Cancelled("Authentication UI unavailable".into()));
                        }
                    },
                    answer = answers.recv() => {
                        let Some(answer) = answer else { break false };
                        if !accept_answer(&mut awaiting_response, &answer, &events) || !conversation.respond(answer) {
                            break false;
                        }
                    }
                }
            };
            let _ = events.try_send(ConversationEvent::Completed {
                authorized: attempt,
            });
            if attempt {
                return Ok(());
            }
        }
    }
}

#[zbus::interface(name = "org.freedesktop.PolicyKit1.AuthenticationAgent")]
impl Interface {
    #[allow(clippy::too_many_arguments)]
    async fn begin_authentication(
        &self,
        action_id: String,
        message: String,
        icon_name: String,
        _details: std::collections::HashMap<String, String>,
        cookie: String,
        identities: Vec<(String, Properties)>,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Error> {
        self.validate(&header)?;
        let mut users: Vec<_> = identities
            .iter()
            .filter(|(kind, _)| kind == "unix-user")
            .filter_map(|(_, props)| get::<u32>(props, "uid"))
            .collect();
        users.sort_unstable();
        users.dedup();
        let euid = unsafe { libc::geteuid() };
        if let Some(pos) = users.iter().position(|&u| u == euid) {
            let current = users.remove(pos);
            users.insert(0, current);
        }
        if users.is_empty() {
            return Err(Error::Failed("No supported polkit identities".into()));
        }
        let mut cancelled = {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if pending.is_some() {
                return Err(Error::Failed(
                    "Authentication is already in progress".into(),
                ));
            }
            let (cancel, cancelled) = watch::channel(false);
            *pending = Some((cookie.clone(), cancel));
            cancelled
        };
        let _pending_guard = PendingGuard(self.pending.clone());
        let (response, answered) = mpsc::channel(4);
        let (closed_tx, closed) = oneshot::channel();
        let request = AuthenticationRequest {
            action: action_id,
            message,
            icon: icon_name,
            users,
            response,
            closed,
        };
        let result = tokio::select! {
            biased;
            _ = cancelled.changed() => Err(Error::Cancelled("Authentication canceled".into())),
            result = tokio::time::timeout(Duration::from_secs(240), self.authenticate(request, answered, cookie)) => result.map_err(|_| Error::Cancelled("Authentication timed out".into())).and_then(|result| result),
        };
        let _ = closed_tx.send(result.is_ok());
        result
    }

    async fn cancel_authentication(
        &self,
        cookie: &str,
        #[zbus(header)] header: Header<'_>,
    ) -> Result<(), Error> {
        self.validate(&header)?;
        if let Some((current, cancel)) = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            if current == cookie {
                cancel.send_replace(true);
            }
        }
        Ok(())
    }
}

fn wire_subject(subject: &AgentSubject) -> zbus::Result<(&str, Properties)> {
    Ok(match subject {
        AgentSubject::Session(id) => (
            "unix-session",
            Properties::from([(
                "session-id".into(),
                zbus::zvariant::OwnedValue::try_from(zbus::zvariant::Value::from(id.as_str()))?,
            )]),
        ),
        AgentSubject::User(uid) => (
            "unix-user",
            Properties::from([("uid".into(), (*uid).into())]),
        ),
    })
}

pub struct PolkitAgent {
    connection: Connection,
    owner: OwnedUniqueName,
    subject: AgentSubject,
    pending: Pending,
}

impl PolkitAgent {
    pub async fn start(
        builder: Builder<'_>,
        subject: AgentSubject,
        locale: &str,
    ) -> zbus::Result<(Self, mpsc::Receiver<AuthenticationRequest>)> {
        Self::start_on(builder.build().await?, subject, locale).await
    }

    pub async fn start_on(
        connection: Connection,
        subject: AgentSubject,
        locale: &str,
    ) -> zbus::Result<(Self, mpsc::Receiver<AuthenticationRequest>)> {
        let owner: OwnedUniqueName = DBusProxy::new(&connection)
            .await?
            .get_name_owner(NAME.try_into()?)
            .await?;
        let (requests, receiver) = mpsc::channel(4);
        let pending = Pending::default();
        let _ = connection
            .object_server()
            .remove::<Interface, _>(PATH)
            .await;
        connection
            .object_server()
            .at(
                PATH,
                Interface {
                    owner: owner.clone(),
                    requests,
                    pending: pending.clone(),
                },
            )
            .await?;
        let authority = match proxy(&connection, owner.as_str(), AUTHORITY_PATH, AUTHORITY).await {
            Ok(authority) => authority,
            Err(error) => {
                let _ = connection
                    .object_server()
                    .remove::<Interface, _>(PATH)
                    .await;
                return Err(error);
            }
        };
        if let Err(error) = call::<_, ()>(
            &authority,
            "RegisterAuthenticationAgent",
            &(wire_subject(&subject)?, locale, PATH),
        )
        .await
        {
            let _ = connection
                .object_server()
                .remove::<Interface, _>(PATH)
                .await;
            return Err(error);
        }
        Ok((
            Self {
                connection,
                owner,
                subject,
                pending,
            },
            receiver,
        ))
    }

    pub async fn stop(self) -> zbus::Result<()> {
        if let Some((_, cancel)) = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            cancel.send_replace(true);
        }
        let result = match proxy(
            &self.connection,
            self.owner.as_str(),
            AUTHORITY_PATH,
            AUTHORITY,
        )
        .await
        {
            Ok(authority) => {
                call(
                    &authority,
                    "UnregisterAuthenticationAgent",
                    &(wire_subject(&self.subject)?, PATH),
                )
                .await
            }
            Err(error) => Err(error),
        };
        let _ = self
            .connection
            .object_server()
            .remove::<Interface, _>(PATH)
            .await;
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nul_answer_is_rejected_before_consuming_prompt() {
        let (events, mut receiver) = mpsc::channel(1);
        let mut awaiting_response = true;
        let invalid = SecureBuffer::from_bytes(b"bad\0answer");
        assert!(!accept_answer(&mut awaiting_response, &invalid, &events));
        assert!(awaiting_response);
        assert!(matches!(
            receiver.try_recv(),
            Ok(ConversationEvent::Message { error: true, .. })
        ));

        let valid = SecureBuffer::from_bytes(b"valid");
        assert!(accept_answer(&mut awaiting_response, &valid, &events));
        assert!(!awaiting_response);
    }
}
