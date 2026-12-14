use crate::{
    caldav_client,
    caldav_discovery::{
        resolve_href, CalDavCollection, CalDavCredentials, Discovery, DiscoveryStep,
    },
    calendar_cache::EventsByAccount,
    calendar_discovery_state::selected_source_ids,
    calendar_types::unix_now,
    event_merge::merge_events,
    google_calendar_list::{parse_calendar_list, GoogleCalendar},
    google_client::{self, GoogleEndpoints},
    google_oauth::{self, OAuthTokens},
    ical_parser::{OutputByteBudget, ParseControl},
    sync_failure::SyncFailure,
    vdir_reader, CalendarEvent, CalendarSnapshot, CalendarSource, TimeWindow,
};
use kaze_core::core::poll_source::PollFd;
use kaze_net::http_client::{HttpClient, HttpRequest, HttpResponse};
use kaze_security::SecureBuffer;
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, RawFd},
        unix::net::UnixStream,
    },
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

const MAX_EVENTS: usize = 20_000;
const MAX_PAGES: usize = 128;
const MAX_SOURCES: usize = 1024;

type SyncResult = Result<(Vec<CalendarSource>, Vec<CalendarEvent>), SyncFailure>;

pub enum CalendarBackend {
    CalDav {
        credentials: CalDavCredentials,
        direct: Option<CalDavCollection>,
    },
    Google {
        refresh_token: SecureBuffer,
        access: Option<OAuthTokens>,
    },
    Vdir(PathBuf),
}

pub struct CalendarAccount {
    pub id: String,
    pub selected: Vec<String>,
    pub backend: CalendarBackend,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarChange {
    Updated(String),
    Failed(String, SyncFailure),
}

enum Reply {
    Http(HttpResponse),
    Vdir(SyncResult),
    Parsed(Result<Vec<CalendarEvent>, SyncFailure>),
}

struct Inbox {
    tx: SyncSender<(u64, Reply)>,
    rx: Receiver<(u64, Reply)>,
    reader: UnixStream,
    writer: Arc<UnixStream>,
}

impl Inbox {
    fn new() -> io::Result<Self> {
        let (reader, writer) = UnixStream::pair()?;
        reader.set_nonblocking(true)?;
        writer.set_nonblocking(true)?;
        let (tx, rx) = mpsc::sync_channel(8);
        Ok(Self {
            tx,
            rx,
            reader,
            writer: Arc::new(writer),
        })
    }

    fn callback(&self, generation: u64) -> impl FnOnce(Reply) + Send + 'static {
        let tx = self.tx.clone();
        let writer = Arc::clone(&self.writer);
        move |reply| {
            if tx.try_send((generation, reply)).is_ok() {
                let _ = (&*writer).write(&[1]);
            }
        }
    }
}

enum Job {
    Discover(Discovery),
    Dav {
        remaining: VecDeque<CalDavCollection>,
        current: CalDavCollection,
        url: String,
        redirects: u8,
        parsing: bool,
    },
    Refresh,
    GoogleList {
        calendars: Vec<GoogleCalendar>,
        pages: HashSet<String>,
    },
    GoogleEvents {
        pending: VecDeque<GoogleCalendar>,
        current: GoogleCalendar,
        pages: HashSet<String>,
    },
    Vdir,
}

struct Active {
    id: String,
    generation: u64,
    window: TimeWindow,
    job: Job,
    sources: Vec<CalendarSource>,
    events: Vec<CalendarEvent>,
    cancel: Arc<AtomicBool>,
    output_budget: OutputByteBudget,
    retried_auth: bool,
}

enum Step {
    Request(Zeroizing<HttpRequest>),
    Wait,
    Finish,
}

pub struct CalendarService {
    http: HttpClient,
    endpoints: GoogleEndpoints,
    inbox: Inbox,
    accounts: BTreeMap<String, CalendarAccount>,
    events: EventsByAccount,
    sources: BTreeMap<String, Vec<CalendarSource>>,
    snapshot: CalendarSnapshot,
    work: VecDeque<String>,
    active: Option<Active>,
    worker: Option<JoinHandle<()>>,
    request_pending: bool,
    generation: u64,
    changes: Vec<CalendarChange>,
    rotated_tokens: BTreeMap<String, SecureBuffer>,
    next_sync: Option<Instant>,
    interval: Option<Duration>,
    offline: bool,
    pub dedupe: bool,
    pub ignore_title_patterns: Vec<String>,
    pub past_days: u32,
    pub future_days: u32,
}

impl CalendarService {
    pub fn new(ca_bundle: impl Into<PathBuf>) -> io::Result<Self> {
        Self::with_endpoints(ca_bundle, GoogleEndpoints::default())
    }

    pub fn with_endpoints(
        ca_bundle: impl Into<PathBuf>,
        endpoints: GoogleEndpoints,
    ) -> io::Result<Self> {
        Ok(Self {
            http: HttpClient::new(ca_bundle),
            endpoints,
            inbox: Inbox::new()?,
            accounts: BTreeMap::new(),
            events: BTreeMap::new(),
            sources: BTreeMap::new(),
            snapshot: CalendarSnapshot::default(),
            work: VecDeque::new(),
            active: None,
            worker: None,
            request_pending: false,
            generation: 0,
            changes: Vec::new(),
            rotated_tokens: BTreeMap::new(),
            next_sync: None,
            interval: None,
            offline: false,
            dedupe: true,
            ignore_title_patterns: Vec::new(),
            past_days: 7,
            future_days: 30,
        })
    }

    pub fn set_endpoints(&mut self, endpoints: GoogleEndpoints) {
        self.endpoints = endpoints;
    }

    pub fn endpoints(&self) -> &GoogleEndpoints {
        &self.endpoints
    }

    pub fn snapshot(&self) -> &CalendarSnapshot {
        &self.snapshot
    }
    pub fn sources(&self) -> &BTreeMap<String, Vec<CalendarSource>> {
        &self.sources
    }
    pub fn take_changes(&mut self) -> Vec<CalendarChange> {
        std::mem::take(&mut self.changes)
    }
    pub fn take_rotated_tokens(&mut self) -> BTreeMap<String, SecureBuffer> {
        std::mem::take(&mut self.rotated_tokens)
    }
    pub fn http_mut(&mut self) -> &mut HttpClient {
        &mut self.http
    }

    pub fn set_accounts(&mut self, accounts: Vec<CalendarAccount>) {
        self.cancel_active();
        self.accounts = accounts
            .into_iter()
            .filter(|a| !a.id.is_empty())
            .map(|a| (a.id.clone(), a))
            .collect();
        self.events.retain(|id, _| self.accounts.contains_key(id));
        self.sources.retain(|id, _| self.accounts.contains_key(id));
        self.rotated_tokens
            .retain(|id, _| self.accounts.contains_key(id));
        self.rebuild();
        self.refresh();
    }

    pub fn update_credential(&mut self, id: &str, secret: SecureBuffer) {
        let Some(account) = self.accounts.get_mut(id) else {
            return;
        };
        match &mut account.backend {
            CalendarBackend::CalDav { credentials, .. } => {
                credentials.password = Some(Arc::new(secret))
            }
            CalendarBackend::Google {
                refresh_token,
                access,
            } => {
                *refresh_token = secret;
                *access = None;
            }
            CalendarBackend::Vdir(_) => return,
        }
        if self.active.as_ref().is_some_and(|a| a.id == id) {
            self.cancel_active();
        }
        if !self.offline && !self.work.iter().any(|pending| pending == id) {
            self.work.push_back(id.to_owned());
            self.next_sync = None;
        }
    }

    pub fn set_offline(&mut self, value: bool) {
        if self.offline != value {
            self.cancel_active();
            self.offline = value;
            self.http.set_offline_mode(value);
            self.refresh();
        }
    }

    pub fn set_interval(&mut self, interval: Option<Duration>) {
        self.interval = interval.map(|d| d.max(Duration::from_secs(60)));
        self.arm_interval();
    }

    pub fn refresh(&mut self) {
        self.work = self
            .accounts
            .iter()
            .filter(|(_, a)| !self.offline || matches!(a.backend, CalendarBackend::Vdir(_)))
            .map(|(id, _)| id.clone())
            .collect();
        if let Some(active) = &self.active {
            self.work.retain(|id| id != &active.id);
        }
        self.next_sync = None;
    }

    pub fn save_cache(&self, path: &Path, key: &kaze_security::SecureKey) -> io::Result<()> {
        crate::calendar_cache::save(path, key, &self.events)
    }
    pub fn load_cache(&mut self, path: &Path, key: &kaze_security::SecureKey) -> io::Result<bool> {
        let Some(mut events) = crate::calendar_cache::load(path, key)? else {
            return Ok(false);
        };
        events.retain(|id, _| self.accounts.contains_key(id));
        for (id, events) in events {
            self.events.entry(id).or_insert(events);
        }
        self.snapshot.valid = true;
        self.rebuild();
        Ok(true)
    }

    fn rebuild(&mut self) {
        self.snapshot.events = merge_events(&self.events, self.dedupe, &self.ignore_title_patterns);
    }

    fn arm_interval(&mut self) {
        if self
            .accounts
            .values()
            .any(|a| !self.offline || matches!(a.backend, CalendarBackend::Vdir(_)))
        {
            self.next_sync = self.interval.and_then(|d| Instant::now().checked_add(d));
        } else {
            self.next_sync = None;
        }
    }

    fn cancel_active(&mut self) {
        if let Some(active) = self.active.take() {
            active.cancel.store(true, Ordering::Relaxed);
        }
    }

    fn finish(&mut self, active: Active, result: Result<(), SyncFailure>) {
        if let Err(error) = result {
            self.changes.push(CalendarChange::Failed(active.id, error));
        } else {
            self.sources.insert(active.id.clone(), active.sources);
            self.events.insert(active.id.clone(), active.events);
            self.snapshot.valid = true;
            self.rebuild();
            self.changes.push(CalendarChange::Updated(active.id));
        }
        if self.work.is_empty() {
            self.arm_interval();
        }
    }

    fn submit(&mut self, active: Active, request: Zeroizing<HttpRequest>) {
        let done = self.inbox.callback(active.generation);
        self.http
            .request(request, move |response| done(Reply::Http(response)));
        self.request_pending = true;
        self.active = Some(active);
    }

    fn launch_vdir(
        &mut self,
        active: &Active,
        path: PathBuf,
        selected: Vec<String>,
    ) -> Result<(), SyncFailure> {
        let done = self.inbox.callback(active.generation);
        let window = active.window;
        let cancel = Arc::clone(&active.cancel);
        let output_budget = active.output_budget.clone();
        self.worker = Some(
            thread::Builder::new()
                .name("calendar-local".into())
                .spawn(move || {
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        let collections = vdir_reader::discover(&path, 4).map_err(|e| {
                            if e.kind() == io::ErrorKind::NotFound {
                                SyncFailure::NotFound
                            } else {
                                SyncFailure::AccessDenied
                            }
                        })?;
                        let sources: Vec<_> =
                            collections.iter().map(|c| c.source.clone()).collect();
                        let selected = selected_source_ids(&sources, &selected);
                        let mut events = Vec::new();
                        let mut remaining = MAX_EVENTS;
                        for collection in collections
                            .iter()
                            .filter(|c| selected.contains(&c.source.id))
                        {
                            events.extend(
                                vdir_reader::load_events_with_control(
                                    collection,
                                    window,
                                    &mut remaining,
                                    &mut ParseControl::new(Some(&cancel), output_budget.clone()),
                                )
                                .map_err(|_| SyncFailure::InvalidResponse)?,
                            );
                        }
                        Ok((sources, events))
                    }))
                    .unwrap_or(Err(SyncFailure::InvalidResponse));
                    done(Reply::Vdir(result));
                })
                .map_err(|_| SyncFailure::InvalidResponse)?,
        );
        Ok(())
    }

    fn start(&mut self, id: String) {
        let Some(account) = self.accounts.get(&id) else {
            return;
        };
        let now = unix_now();
        let window = TimeWindow {
            start: now.saturating_sub(i64::from(self.past_days) * 86400),
            end: now.saturating_add(i64::from(self.future_days) * 86400),
        };
        self.generation = self.generation.wrapping_add(1);
        let mut active = Active {
            id,
            generation: self.generation,
            window,
            job: Job::Vdir,
            sources: Vec::new(),
            events: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            output_budget: OutputByteBudget::default(),
            retried_auth: false,
        };
        let step = match &account.backend {
            CalendarBackend::Vdir(path) => self
                .launch_vdir(&active, path.clone(), account.selected.clone())
                .map(|()| Step::Wait),
            CalendarBackend::CalDav {
                credentials,
                direct: Some(c),
            } => start_dav(&mut active, credentials, vec![c.clone()], &account.selected),
            CalendarBackend::CalDav {
                credentials,
                direct: None,
            } => {
                let discovery = Discovery::new(credentials.clone());
                let request = discovery.request();
                active.job = Job::Discover(discovery);
                request.map(|request| Step::Request(request.into()))
            }
            CalendarBackend::Google {
                refresh_token,
                access,
            } => {
                if let Some(token) = access
                    .as_ref()
                    .filter(|t| t.expires_at > now.saturating_add(30))
                {
                    start_google_list(&self.endpoints, &mut active, &token.access_token)
                } else {
                    active.job = Job::Refresh;
                    google_oauth::refresh_request_with_endpoints(&self.endpoints, refresh_token)
                        .map(Step::Request)
                }
            }
        };
        self.apply(active, step);
    }

    fn apply(&mut self, active: Active, step: Result<Step, SyncFailure>) {
        match step {
            Ok(Step::Request(request)) => self.submit(active, request),
            Ok(Step::Wait) => self.active = Some(active),
            Ok(Step::Finish) => self.finish(active, Ok(())),
            Err(err) => self.finish(active, Err(err)),
        }
    }

    fn advance(&mut self, active: &mut Active, reply: Reply) -> Result<Step, SyncFailure> {
        let account = self
            .accounts
            .get_mut(&active.id)
            .ok_or(SyncFailure::Cancelled)?;
        let mut job = std::mem::replace(&mut active.job, Job::Vdir);
        match (&mut job, reply, &mut account.backend) {
            (Job::Vdir, Reply::Vdir(result), _) => {
                (active.sources, active.events) = result?;
                Ok(Step::Finish)
            }
            (
                Job::Discover(discovery),
                Reply::Http(response),
                CalendarBackend::CalDav { credentials, .. },
            ) => match discovery.advance(&response)? {
                DiscoveryStep::Request(request) => {
                    active.job = job;
                    Ok(Step::Request(request.into()))
                }
                DiscoveryStep::Complete(collections) => {
                    start_dav(active, credentials, collections, &account.selected)
                }
            },
            (
                Job::Dav {
                    current,
                    url,
                    redirects,
                    parsing,
                    ..
                },
                Reply::Http(response),
                CalendarBackend::CalDav { credentials, .. },
            ) if !*parsing => {
                if response.transport_ok
                    && matches!(response.status, 301 | 302 | 307 | 308)
                    && *redirects < 5
                {
                    let href = response
                        .headers
                        .get("location")
                        .and_then(|s| std::str::from_utf8(s).ok())
                        .ok_or(SyncFailure::InvalidResponse)?;
                    *url = resolve_href(url, href).ok_or(SyncFailure::InvalidResponse)?;
                    *redirects += 1;
                    let request =
                        caldav_client::report_request_at(credentials, url, active.window)?;
                    active.job = job;
                    return Ok(Step::Request(request.into()));
                }
                SyncFailure::check(&response, &[200, 207])?;
                let done = self.inbox.callback(active.generation);
                let cancel = Arc::clone(&active.cancel);
                let output_budget = active.output_budget.clone();
                let collection = current.clone();
                let window = active.window;
                self.worker = Some(
                    thread::Builder::new()
                        .name("calendar-caldav".into())
                        .spawn(move || {
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    let mut control =
                                        ParseControl::new(Some(&cancel), output_budget);
                                    caldav_client::parse_report(
                                        &response,
                                        &collection,
                                        window,
                                        &mut control,
                                    )
                                }))
                                .unwrap_or(Err(SyncFailure::InvalidResponse));
                            done(Reply::Parsed(result));
                        })
                        .map_err(|_| SyncFailure::InvalidResponse)?,
                );
                *parsing = true;
                active.job = job;
                Ok(Step::Wait)
            }
            (
                Job::Dav {
                    remaining,
                    parsing: true,
                    ..
                },
                Reply::Parsed(result),
                CalendarBackend::CalDav { credentials, .. },
            ) => {
                extend(active, result?)?;
                next_dav(active, credentials, std::mem::take(remaining))
            }
            (
                Job::Refresh,
                Reply::Http(response),
                CalendarBackend::Google {
                    refresh_token,
                    access,
                },
            ) => {
                let tokens = google_oauth::parse_refresh(&response)?;
                if !tokens.refresh_token.is_empty() {
                    *refresh_token = SecureBuffer::from_bytes(tokens.refresh_token.bytes());
                    self.rotated_tokens.insert(
                        active.id.clone(),
                        SecureBuffer::from_bytes(tokens.refresh_token.bytes()),
                    );
                }
                let step = start_google_list(&self.endpoints, active, &tokens.access_token);
                *access = Some(tokens);
                step
            }
            (
                Job::GoogleList { .. } | Job::GoogleEvents { .. },
                Reply::Http(response),
                CalendarBackend::Google {
                    refresh_token,
                    access,
                },
            ) if response.transport_ok && response.status == 401 && !active.retried_auth => {
                *access = None;
                active.sources.clear();
                active.events.clear();
                active.retried_auth = true;
                active.job = Job::Refresh;
                google_oauth::refresh_request_with_endpoints(&self.endpoints, refresh_token)
                    .map(Step::Request)
            }
            (
                Job::GoogleList { calendars, pages },
                Reply::Http(response),
                CalendarBackend::Google { access, .. },
            ) => {
                SyncFailure::check(&response, &[200])?;
                let token = token_text(
                    &access
                        .as_ref()
                        .ok_or(SyncFailure::Credentials)?
                        .access_token,
                )?;
                let (items, next) = parse_calendar_list(&response.body)?;
                calendars.extend(items);
                if calendars.len() > MAX_SOURCES {
                    return Err(SyncFailure::InvalidResponse);
                }
                if let Some(page) = next {
                    check_page(pages, &page)?;
                    let request = google_client::calendar_list_request_with_endpoints(
                        &self.endpoints,
                        token,
                        Some(&page),
                    )?;
                    active.job = job;
                    Ok(Step::Request(request.into()))
                } else {
                    active.sources = calendars.iter().map(|c| c.source.clone()).collect();
                    let ids = selected_source_ids(&active.sources, &account.selected);
                    let pending = std::mem::take(calendars)
                        .into_iter()
                        .filter(|c| ids.contains(&c.source.id))
                        .collect();
                    next_google(&self.endpoints, active, token, pending)
                }
            }
            (
                Job::GoogleEvents {
                    pending,
                    current,
                    pages,
                },
                Reply::Http(response),
                CalendarBackend::Google { access, .. },
            ) => {
                SyncFailure::check(&response, &[200])?;
                let token = token_text(
                    &access
                        .as_ref()
                        .ok_or(SyncFailure::Credentials)?
                        .access_token,
                )?;
                let (events, next) = google_client::parse_events(&response.body, current)?;
                extend(active, events)?;
                if let Some(page) = next {
                    check_page(pages, &page)?;
                    let request = google_client::events_request_with_endpoints(
                        &self.endpoints,
                        token,
                        &current.source.id,
                        active.window,
                        Some(&page),
                    )?;
                    active.job = job;
                    Ok(Step::Request(request.into()))
                } else {
                    next_google(&self.endpoints, active, token, std::mem::take(pending))
                }
            }
            _ => Err(SyncFailure::InvalidResponse),
        }
    }

    pub fn dispatch_work(&mut self) {
        let mut wake = [0u8; 256];
        while self.inbox.reader.read(&mut wake).is_ok_and(|n| n > 0) {}
        while let Ok((generation, reply)) = self.inbox.rx.try_recv() {
            if matches!(reply, Reply::Http(_)) {
                self.request_pending = false;
            }
            if matches!(reply, Reply::Parsed(_) | Reply::Vdir(_)) {
                if let Some(worker) = self.worker.take() {
                    let _ = worker.join();
                }
            }
            if self
                .active
                .as_ref()
                .is_none_or(|a| a.generation != generation)
            {
                continue;
            }
            if let Some(mut active) = self.active.take() {
                let step = self.advance(&mut active, reply);
                self.apply(active, step);
            }
        }
        if self.next_sync.is_some_and(|time| time <= Instant::now()) {
            self.refresh();
        }
        if self.active.is_none() && self.worker.is_none() && !self.request_pending {
            if let Some(id) = self.work.pop_front() {
                self.start(id);
            }
        }
    }

    pub(crate) fn wake_fd(&self) -> RawFd {
        self.inbox.reader.as_raw_fd()
    }
    pub(crate) fn add_http_fds(&mut self, fds: &mut Vec<PollFd>) {
        self.http.add_poll_fds(fds);
    }
    pub(crate) fn dispatch_http(&mut self, fds: &[PollFd], start: usize) {
        self.http.dispatch(fds, start);
    }
    pub(crate) fn timeout_ms(&self) -> i32 {
        if self.active.is_none()
            && self.worker.is_none()
            && !self.request_pending
            && !self.work.is_empty()
        {
            return 0;
        }
        let sync = self.next_sync.map(|time| {
            time.saturating_duration_since(Instant::now())
                .as_micros()
                .div_ceil(1000)
                .min(i32::MAX as u128) as i32
        });
        let http = self.http.timeout_ms();
        sync.map_or(http, |sync| if http < 0 { sync } else { http.min(sync) })
    }
}

impl Drop for CalendarService {
    fn drop(&mut self) {
        self.cancel_active();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn check_page(pages: &mut HashSet<String>, page: &str) -> Result<(), SyncFailure> {
    if pages.len() == MAX_PAGES || page.len() > 4096 || !pages.insert(page.into()) {
        Err(SyncFailure::InvalidResponse)
    } else {
        Ok(())
    }
}
fn extend(active: &mut Active, events: Vec<CalendarEvent>) -> Result<(), SyncFailure> {
    if active.events.len().saturating_add(events.len()) > MAX_EVENTS {
        return Err(SyncFailure::InvalidResponse);
    }
    active.events.extend(events);
    Ok(())
}
fn token_text(secret: &SecureBuffer) -> Result<&str, SyncFailure> {
    std::str::from_utf8(secret.bytes()).map_err(|_| SyncFailure::Credentials)
}
fn start_google_list(
    endpoints: &GoogleEndpoints,
    active: &mut Active,
    token: &SecureBuffer,
) -> Result<Step, SyncFailure> {
    active.job = Job::GoogleList {
        calendars: Vec::new(),
        pages: HashSet::new(),
    };
    google_client::calendar_list_request_with_endpoints(endpoints, token_text(token)?, None)
        .map(|request| Step::Request(request.into()))
}
fn next_google(
    endpoints: &GoogleEndpoints,
    active: &mut Active,
    token: &str,
    mut pending: VecDeque<GoogleCalendar>,
) -> Result<Step, SyncFailure> {
    let Some(current) = pending.pop_front() else {
        return Ok(Step::Finish);
    };
    let request = google_client::events_request_with_endpoints(
        endpoints,
        token,
        &current.source.id,
        active.window,
        None,
    )?;
    active.job = Job::GoogleEvents {
        pending,
        current,
        pages: HashSet::new(),
    };
    Ok(Step::Request(request.into()))
}
fn start_dav(
    active: &mut Active,
    credentials: &CalDavCredentials,
    collections: Vec<CalDavCollection>,
    selected: &[String],
) -> Result<Step, SyncFailure> {
    if collections.len() > MAX_SOURCES {
        return Err(SyncFailure::InvalidResponse);
    }
    active.sources = collections.iter().map(|c| c.source.clone()).collect();
    let selected = selected_source_ids(&active.sources, selected);
    next_dav(
        active,
        credentials,
        collections
            .into_iter()
            .filter(|c| selected.contains(&c.source.id))
            .collect(),
    )
}
fn next_dav(
    active: &mut Active,
    credentials: &CalDavCredentials,
    mut remaining: VecDeque<CalDavCollection>,
) -> Result<Step, SyncFailure> {
    let Some(current) = remaining.pop_front() else {
        return Ok(Step::Finish);
    };
    let request = caldav_client::report_request(credentials, &current, active.window)?;
    let url = current.url.clone();
    active.job = Job::Dav {
        remaining,
        current,
        url,
        redirects: 0,
        parsing: false,
    };
    Ok(Step::Request(request.into()))
}
