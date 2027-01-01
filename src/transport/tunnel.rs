//! Sharing through a public Cloudflare tunnel (`--public`, US-060). There is no
//! local listener: requests come from libcfd and pass through the same checks as
//! loopback requests, in `Server::handle`.
use super::file_limit::FileLimit;
use super::name;
use super::{
    Backend, CONNECTION_TIMEOUT, Credential, MAX_BYTES, REVIEW, RPC, Reply, Route, Server,
    TimeLimits, create_demo, deliver_launch, error, interrupt_signal, open_browser,
    termination_message,
};
use crate::session::{Code, ComparisonId, EndReason};
use futures_io::AsyncRead;
use http_body_util::BodyExt;
use hyper::body::{Body, Bytes, Frame, SizeHint};
use hyper::header::{CONTENT_LENGTH, HOST, HeaderValue, RETRY_AFTER};
use hyper::{Method, Request, StatusCode, Uri, Version};
use libcfd::{
    EdgeConnector, EdgeOptions, Origin, QuickTunnelOptions, Transport, Tunnel, create_quick_tunnel,
};
use std::fmt::Write as _;
use std::future::Future;
use std::io::{self, Write};
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, atomic::AtomicBool};
use std::task::{Context, Poll, Waker};
use std::time::Duration;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore, oneshot};
use tokio::time::{Instant, interval, timeout, timeout_at};

/// Creating the tunnel and connecting to the edge together.
const SETUP_TIMEOUT: Duration = Duration::from_secs(30);
const GRACE_PERIOD: Duration = Duration::from_secs(2);
const SHUTDOWN_WAIT: Duration = Duration::from_secs(3);
/// How many requests with the current token can wait for their body, run, or wait
/// until their reply is sent. The page has one at a time. The others are left for
/// replies to a page that is gone.
const VISITOR_PLACES: u32 = 8;
/// The same for requests with the unused ticket or the registered key. They have
/// their own places, because a copied link or a public key is easier to get.
const ENTRY_PLACES: usize = 8;
/// The edge adds headers of its own to those of the browser.
const MAX_EDGE_HEADERS: usize = 64;
/// Library errors can carry text from the network, so none is shown.
const FAILED: &str = "public tunnel failed";
const WORK_NOTICE: &str =
    "This includes your working copy, also new files that were never committed.";
/// With `--review`.
const REVIEW_NOTICE: &str = "Whoever opens the link can also send text to this command, once.";
const CLOUDFLARE_NOTICE: &str =
    "Cloudflare carries the connection and can technically read and change it.";
/// Without `--confirm`.
const FIRST_NOTICE: &str =
    "Whoever opens the link first gets in. Use --confirm to ask for a code too.";
/// Followed by the code.
const CODE_NOTICE: &str = "The visitor must type this code: ";
const CODE_WAY_NOTICE: &str = "Send the code another way than the link, for example in a call. The fifth wrong code ends the session.";
const SAFETY_NOTICE: &str = "What to know before you share: https://github.com/alejofernandez/between/blob/main/docs/SAFETY.md";
const STOP_NOTICE: &str =
    "Press Ctrl+C to stop sharing. What was already seen cannot be taken back.";
/// A link that is opened before its name exists fails for more than a minute.
const SLOW_NAME: &str = "The address of this link may need a minute before it works.";
const OPENED: &str = "The link was opened in this browser and cannot be used again.";
const OPENED_CONFIRM: &str =
    "The link was opened in this browser. It is used up when the code is typed.";
const REDEEMED: &str = "The link was opened. Nobody else can use it.";
/// A visitor can reload as often as they like, so lines closer than this are one.
const CONTINUED_PAUSE: Duration = Duration::from_secs(10);

/// What the person who shares is told before the link.
pub(super) struct Notice {
    /// The title that the viewer shows. It holds untrusted names.
    pub(super) title: String,
    /// Whether a side of the comparison is the working copy.
    pub(super) work: bool,
    /// Whether Git may ignore files that the comparison shows.
    pub(super) more_ignored: bool,
    /// Whether the visitor can send feedback.
    pub(super) review: bool,
}

impl Notice {
    /// With `code`, the visitor must type it. This is its only way out of Between.
    fn write(&self, code: Option<&Code>, output: &mut impl Write) -> io::Result<()> {
        let title = visible(&self.title);
        let who = match code {
            None => "opens this link first",
            Some(_) => "opens this link and types the code first",
        };
        writeln!(output, "You are sharing {title} with whoever {who}.")?;
        if self.work {
            writeln!(output, "{WORK_NOTICE}")?;
        }
        #[cfg(unix)]
        if self.more_ignored {
            writeln!(output, "{}", super::repository::MORE_IGNORED)?;
        }
        if self.review {
            writeln!(output, "{REVIEW_NOTICE}")?;
        }
        writeln!(output, "{CLOUDFLARE_NOTICE}")?;
        writeln!(output, "{SAFETY_NOTICE}")?;
        writeln!(output, "{STOP_NOTICE}")?;
        match code {
            None => writeln!(output, "{FIRST_NOTICE}"),
            Some(code) => {
                writeln!(output, "{CODE_NOTICE}{}", code.digits())?;
                writeln!(output, "{CODE_WAY_NOTICE}")
            }
        }
    }
}

/// Untrusted text as a part of one line. It cannot change the terminal, reorder
/// the line or hide a character. What is not printable is written out, and so is
/// a combining mark.
fn visible(text: &str) -> String {
    let mut shown = String::new();
    for character in text.chars() {
        match character {
            '\'' | '"' => shown.push(character),
            // Printable to the standard library, but nothing is seen.
            '\u{115f}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}' => {
                let _ = write!(shown, "{}", character.escape_unicode());
            }
            _ => shown.extend(character.escape_debug()),
        }
    }
    shown
}

/// What a request from the edge can reach.
struct Gate {
    /// Empty until the tunnel is connected and the session exists.
    server: OnceLock<Arc<Server>>,
    visitor: Arc<Semaphore>,
    entry: Arc<Semaphore>,
    /// For the files of the page, which need no proof.
    files: Mutex<FileLimit>,
}

impl Gate {
    fn new() -> Self {
        Self {
            server: OnceLock::new(),
            visitor: Arc::new(Semaphore::new(VISITOR_PLACES as usize)),
            entry: Arc::new(Semaphore::new(ENTRY_PLACES)),
            files: Mutex::default(),
        }
    }

    /// Refuse every request from now on.
    fn close(&self) {
        self.visitor.close();
        self.entry.close();
    }

    fn is_closed(&self) -> bool {
        self.visitor.is_closed() || self.entry.is_closed()
    }
}

struct Delivery<'a, W, N> {
    notice: Notice,
    open: bool,
    confirm: bool,
    /// Where the link goes: standard output, or standard error in a review.
    link: &'a mut W,
    notices: &'a mut N,
}

pub(super) async fn share_demo(
    limits: TimeLimits,
    open: bool,
    confirm: bool,
) -> Result<&'static str, &'static str> {
    let notice = Notice {
        title: ComparisonId::DemoA.synthetic_text().to_owned(),
        work: false,
        more_ignored: false,
        review: false,
    };
    let interrupt = pin!(interrupt_signal()?);
    run(notice, || create_demo(limits), interrupt, open, confirm).await
}

/// Capture the comparison, and only then open a tunnel for it. With `review`,
/// standard output gets only the report, after the tunnel closed.
#[cfg(unix)]
pub(super) async fn share_repository(
    options: super::RepositoryOptions,
    environment: super::UserEnvironment,
    limits: TimeLimits,
    open: bool,
    confirm: bool,
    review: bool,
) -> Result<super::Ended, String> {
    let interrupt = pin!(interrupt_signal()?);
    let session = super::review::Kept::new();
    let kept = &session;
    let served = super::repository::capture_then(
        move |cancelled| super::repository::capture(&options, &environment, cancelled),
        interrupt,
        |captured, interrupt| {
            let notice = captured.notice(review);
            let create = move || match review {
                true => captured.review_session(limits, kept, reach(confirm)),
                false => captured.shared_session(limits),
            };
            run(notice, create, interrupt, open, confirm)
        },
    )
    .await;
    if review {
        super::review::finish(&session, served, &mut io::stdout().lock())
    } else {
        served.map(super::Ended::Reading)
    }
}

/// What the report of a review says about a public link.
fn reach(confirm: bool) -> crate::session::Reach {
    match confirm {
        true => crate::session::Reach::LinkAndCode,
        false => crate::session::Reach::Link,
    }
}

/// Open the tunnel, then create the session with `create` and serve it.
async fn run(
    notice: Notice,
    create: impl FnOnce() -> Result<(Backend, Credential), crate::session::Error>,
    mut interrupt: Pin<&mut impl Future<Output = Result<(), &'static str>>>,
    open: bool,
    confirm: bool,
) -> Result<&'static str, &'static str> {
    let deadline = Instant::now() + SETUP_TIMEOUT;
    let options = QuickTunnelOptions::default();
    let created = create_quick_tunnel(&options);
    let Some(tunnel) = setup(interrupt.as_mut(), deadline, created).await? else {
        return Ok("interrupted");
    };
    // The name goes into the policy of the page and to the terminal.
    if !valid_host(&tunnel.hostname) {
        return Err(FAILED);
    }
    let host = tunnel.hostname.clone();

    let gate = Arc::new(Gate::new());
    let connected = Arc::new(Notify::new());
    let notify = Arc::clone(&connected);
    let connector = EdgeConnector::new(EdgeOptions {
        transport: Transport::H2,
        grace_period: GRACE_PERIOD,
        on_connected: Some(Arc::new(move || notify.notify_one())),
        ..EdgeOptions::default()
    });
    let edge_gate = Arc::clone(&gate);
    let origin = Origin::http(
        move |request: libcfd::Request, respond: libcfd::HttpResponder| {
            let reply = answer(&edge_gate, request);
            tokio::spawn(async move { respond.send(reply.await) });
        },
    );
    let (stop, stopped) = oneshot::channel::<()>();
    let connection = connector.run(Tunnel::quick(tunnel), origin, async move {
        let _ = stopped.await;
    });

    let ready = async {
        timeout_at(deadline, connected.notified())
            .await
            .map_err(|_| FAILED)
    };
    let mut link: Box<dyn Write> = match notice.review {
        true => Box::new(io::stderr()),
        false => Box::new(io::stdout()),
    };
    let delivery = Delivery {
        notice,
        open,
        confirm,
        link: &mut link,
        notices: &mut io::stderr(),
    };
    // Asked only after the connection, because this future starts after `ready`.
    let name = name::exists(host.clone());
    let session = session(&gate, &host, ready, name, create, delivery, open_browser);
    lifecycle(&gate, connection, stop, interrupt, session).await
}

/// Wait for the creation of the tunnel, until `deadline`. `None` is an
/// interruption. No error of the library is shown.
async fn setup<T, E>(
    interrupt: Pin<&mut impl Future<Output = Result<(), &'static str>>>,
    deadline: Instant,
    created: impl Future<Output = Result<T, E>>,
) -> Result<Option<T>, &'static str> {
    tokio::select! {
        biased;
        signal = interrupt => signal.map(|()| None),
        created = timeout_at(deadline, created) => match created {
            Ok(Ok(tunnel)) => Ok(Some(tunnel)),
            _ => Err(FAILED),
        },
    }
}

/// End the session and the tunnel together, whichever stops first.
async fn lifecycle(
    gate: &Gate,
    tunnel: impl Future,
    stop: oneshot::Sender<()>,
    interrupt: impl Future<Output = Result<(), &'static str>>,
    session: impl Future<Output = Result<&'static str, &'static str>>,
) -> Result<&'static str, &'static str> {
    let mut tunnel = pin!(tunnel);
    let mut running = true;
    let result = tokio::select! {
        biased;
        signal = interrupt => signal.map(|_| "interrupted"),
        // It retries lost connections itself, so a return is final.
        _ = &mut tunnel => {
            running = false;
            Err(FAILED)
        }
        result = session => result,
    };
    // Access ends first. The edge can send requests until the tunnel closes.
    let ended = gate.server.get().map(|server| server.sessions.revoke());
    if running && ended == Some(Ok(EndReason::FeedbackSent)) {
        // The answer to the feedback leaves first, whatever ended the session. It
        // has its place until then, and nobody gets a new one.
        let left = timeout(
            CONNECTION_TIMEOUT,
            gate.visitor.acquire_many(VISITOR_PLACES),
        );
        tokio::select! {
            _ = &mut tunnel => running = false,
            _ = left => {}
        }
    }
    gate.close();
    let _ = stop.send(());
    if running {
        let _ = timeout(SHUTDOWN_WAIT, tunnel).await;
    }
    result
}

/// Wait for the tunnel and then for its `name`, create the session, say what is
/// shared, deliver the URL, and watch the session. `name` is false when it could
/// not be seen; the link is shown anyway, for example where UDP is blocked.
async fn session<W, N, F, Fut>(
    gate: &Gate,
    host: &str,
    ready: impl Future<Output = Result<(), &'static str>>,
    name: impl Future<Output = bool>,
    create: impl FnOnce() -> Result<(Backend, Credential), crate::session::Error>,
    delivery: Delivery<'_, W, N>,
    opener: F,
) -> Result<&'static str, &'static str>
where
    W: Write,
    N: Write,
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<(), &'static str>>,
{
    const OUTPUT: &str = "launch output failed";
    const FAILED_SESSION: &str = "session initialization failed";
    ready.await?;
    let found = name.await;
    // Created only now, so that the ticket lifetime starts when it can be used.
    let (sessions, ticket) = create().map_err(|_| FAILED_SESSION)?;
    // Before anybody can reach the session.
    let code = match delivery.confirm {
        true => Some(
            sessions
                .shared()
                .require_code()
                .map_err(|_| FAILED_SESSION)?,
        ),
        false => None,
    };
    let (server, url) = public_server(sessions, &ticket, host);
    let server = Arc::clone(gate.server.get_or_init(|| server));

    delivery
        .notice
        .write(code.as_ref(), delivery.notices)
        .map_err(|_| OUTPUT)?;
    if !found {
        writeln!(delivery.notices, "{SLOW_NAME}").map_err(|_| OUTPUT)?;
    }
    deliver_launch(url, delivery.open, delivery.link, opener).await?;
    if delivery.open {
        let opened = if delivery.confirm {
            OPENED_CONFIRM
        } else {
            OPENED
        };
        writeln!(delivery.notices, "{opened}").map_err(|_| OUTPUT)?;
    }

    let mut timer = interval(Duration::from_millis(50));
    let mut redeemed = false;
    let mut continued = Continued::default();
    loop {
        timer.tick().await;
        let ended = server.sessions.poll();
        if !redeemed && server.sessions.redeemed() == Ok(true) {
            redeemed = true;
            // The session continues if the terminal is gone.
            let _ = writeln!(delivery.notices, "{REDEEMED}");
        }
        // The last ones are told at once when the session ends.
        let now = (ended == Ok(None)).then(Instant::now);
        if let Some(line) = continued.line(server.sessions.shared().continued(), now) {
            let _ = writeln!(delivery.notices, "{line}");
        }
        match ended {
            Ok(Some(reason)) => return Ok(termination_message(reason)),
            Ok(None) => {}
            Err(_) => return Err("session unavailable"),
        }
    }
}

/// What the terminal was told about pages that continued the session.
#[derive(Default)]
struct Continued {
    told: u64,
    at: Option<Instant>,
}

impl Continued {
    /// A line for what is new in `total`. Without `now`, nothing waits.
    fn line(&mut self, total: u64, now: Option<Instant>) -> Option<String> {
        let recent = |at: Instant| now.is_some_and(|now| now - at < CONTINUED_PAUSE);
        if total == self.told || self.at.is_some_and(recent) {
            return None;
        }
        let new = total - self.told;
        (self.told, self.at) = (total, now);
        let times = if new == 1 {
            String::new()
        } else {
            format!(" {new} times")
        };
        Some(format!(
            "The visitor continued the session after a reload{times}."
        ))
    }
}

/// The only authority and origin of this session are the public ones.
fn public_server(sessions: Backend, ticket: &Credential, host: &str) -> (Arc<Server>, String) {
    let origin = format!("https://{host}");
    let url = format!("{origin}/#ticket={}", ticket.to_hex());
    let confirm = sessions.shared().requires_code();
    let server = Server {
        sessions,
        busy: Arc::new(AtomicBool::new(false)),
        authority: host.to_owned(),
        origin,
        shared: true,
        confirm,
    };
    (Arc::new(server), url)
}

/// One label of ASCII lowercase letters, digits and hyphens before the domain.
fn valid_host(host: &str) -> bool {
    host.strip_suffix(".trycloudflare.com")
        .is_some_and(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

/// A request that proved something, with its place.
struct Admitted {
    server: Arc<Server>,
    request: Request<TunnelBody>,
    bearer: Option<String>,
    place: OwnedSemaphorePermit,
}

/// Everything that needs no body is decided at the call, before the reply is
/// awaited. Only a request with a proof waits, and only for a limited time.
fn answer(
    gate: &Gate,
    request: libcfd::Request,
) -> impl Future<Output = libcfd::Response> + Send + use<> {
    let head = request.method == Method::HEAD;
    let admitted = admit(gate, request);
    async move {
        let Admitted {
            server,
            request,
            bearer,
            place,
        } = match admitted {
            Ok(admitted) => admitted,
            Err(reply) => return to_edge(reply, head, None).await,
        };
        // A shared session has no refresh, so no request gets a longer limit.
        let refreshing = AtomicBool::new(false);
        let handled = timeout(
            CONNECTION_TIMEOUT,
            server.post(request, bearer, &refreshing),
        );
        let reply = handled
            .await
            .unwrap_or_else(|_| error(StatusCode::REQUEST_TIMEOUT));
        to_edge(reply, head, Some(place)).await
    }
}

/// Give a place to a request that has a proof. All others have their reply now.
fn admit(gate: &Gate, request: libcfd::Request) -> Result<Admitted, Reply> {
    let server = gate.server.get().filter(|_| !gate.is_closed());
    let server = server.ok_or_else(|| error(StatusCode::SERVICE_UNAVAILABLE))?;
    let mut request = adapt(request).map_err(error)?;
    let bearer = match server.check(&request).map_err(error)? {
        Route::Asset if request.body_mut().has_begun() => {
            return Err(error(StatusCode::BAD_REQUEST));
        }
        Route::Asset => {
            let mut files = gate.files.lock().unwrap_or_else(PoisonError::into_inner);
            return Err(match files.take(Instant::now()) {
                Ok(()) => server.static_asset(request.uri().path()),
                Err(seconds) => {
                    let mut reply = error(StatusCode::TOO_MANY_REQUESTS);
                    reply.headers_mut().insert(RETRY_AFTER, seconds.into());
                    reply
                }
            });
        }
        Route::Post { bearer } => bearer,
    };
    let path = request.uri().path();
    if !server.proves(path, request.headers()) {
        return Err(error(StatusCode::FORBIDDEN));
    }
    let places = if [RPC, REVIEW].contains(&path) {
        &gate.visitor
    } else {
        &gate.entry
    };
    let place = Arc::clone(places)
        .try_acquire_owned()
        .map_err(|_| error(StatusCode::SERVICE_UNAVAILABLE))?;
    Ok(Admitted {
        server: Arc::clone(server),
        request,
        bearer,
        place,
    })
}

/// Give an edge request the form of a loopback HTTP/1.1 request. An HTTP/2
/// request has its authority in the URI, not in a `Host` header. No header
/// that the edge adds is read here or later.
fn adapt(request: libcfd::Request) -> Result<Request<TunnelBody>, StatusCode> {
    let libcfd::Request {
        method,
        uri,
        mut headers,
        body,
    } = request;
    let size: usize = headers
        .iter()
        .map(|(name, value)| name.as_str().len() + value.len())
        .sum();
    if headers.len() > MAX_EDGE_HEADERS || size > MAX_BYTES {
        return Err(StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE);
    }
    let mut hosts = headers.get_all(HOST).iter();
    let (host, more) = (hosts.next(), hosts.next());
    let authority = match (uri.authority(), host, more) {
        (Some(authority), Some(host), None) if authority.as_str().as_bytes() == host.as_bytes() => {
            host.clone()
        }
        (Some(authority), None, None) => {
            HeaderValue::from_str(authority.as_str()).map_err(|_| StatusCode::BAD_REQUEST)?
        }
        (None, Some(host), None) => host.clone(),
        _ => return Err(StatusCode::BAD_REQUEST),
    };
    headers.insert(HOST, authority);
    let target = uri.path_and_query().ok_or(StatusCode::BAD_REQUEST)?.clone();

    let announced = headers
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse().ok());
    let body = TunnelBody {
        announced: announced.unwrap_or(0),
        rest: Some(body),
    };
    let mut request = Request::new(body);
    *request.method_mut() = method;
    *request.uri_mut() = Uri::from(target);
    // `handle` accepts HTTP/1.1 only. The edge ends the browser's protocol.
    *request.version_mut() = Version::HTTP_11;
    *request.headers_mut() = headers;
    Ok(request)
}

async fn to_edge(
    reply: Reply,
    head: bool,
    place: Option<OwnedSemaphorePermit>,
) -> libcfd::Response {
    let (mut parts, body) = unsent(reply, place).await;
    parts
        .headers
        .insert(CONTENT_LENGTH, HeaderValue::from(body.bytes.len()));
    let body = if head {
        libcfd::Body::empty()
    } else {
        libcfd::Body::from_reader(body)
    };
    libcfd::Response::new(parts.status, parts.headers, body)
}

/// A successful reply of an operation is copied once, which releases the only
/// worker, and keeps its `place` until it was sent. All others are bytes of the
/// program, which are not copied and need no place.
async fn unsent(
    reply: Reply,
    place: Option<OwnedSemaphorePermit>,
) -> (hyper::http::response::Parts, Unsent) {
    let (parts, body) = reply.into_parts();
    let Ok(body) = body.collect().await;
    let mut bytes = body.to_bytes();
    let place = place.filter(|_| parts.status == StatusCode::OK);
    if place.is_some() {
        bytes = Bytes::copy_from_slice(&bytes);
    }
    (
        parts,
        Unsent {
            bytes,
            _place: place,
        },
    )
}

/// The part of a reply that the library has not taken yet.
struct Unsent {
    bytes: Bytes,
    _place: Option<OwnedSemaphorePermit>,
}

impl AsyncRead for Unsent {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let length = buffer.len().min(self.bytes.len());
        buffer[..length].copy_from_slice(&self.bytes.split_to(length));
        Poll::Ready(Ok(length))
    }
}

/// The body of an edge request, read only when `Server::post` asks for it.
struct TunnelBody {
    /// The `Content-Length`, or 0 without one. Only used to refuse early.
    announced: u64,
    rest: Option<libcfd::Body>,
}

impl TunnelBody {
    /// Whether a body was announced or a part of it is already here. This never
    /// waits. The edge can say later that there is no body, so without a sign of
    /// one there is none, and nothing of it would be read.
    fn has_begun(&mut self) -> bool {
        let mut context = Context::from_waker(Waker::noop());
        self.announced > 0
            || matches!(
                Pin::new(self).poll_frame(&mut context),
                Poll::Ready(Some(_))
            )
    }
}

impl Body for TunnelBody {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        let Some(rest) = self.rest.as_mut() else {
            return Poll::Ready(None);
        };
        let mut buffer = [0; 4096];
        match Pin::new(rest).poll_read(context, &mut buffer) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Ok(0)) => {
                self.rest = None;
                Poll::Ready(None)
            }
            Poll::Ready(Ok(length)) => Poll::Ready(Some(Ok(Frame::data(Bytes::copy_from_slice(
                &buffer[..length],
            ))))),
            Poll::Ready(Err(failure)) => Poll::Ready(Some(Err(failure))),
        }
    }

    fn is_end_stream(&self) -> bool {
        self.rest.is_none()
    }

    fn size_hint(&self) -> SizeHint {
        let known = self.rest.as_ref().and_then(libcfd::Body::size_hint);
        let mut hint = SizeHint::new();
        hint.set_lower(self.announced.max(known.unwrap_or(0)));
        hint
    }
}

#[cfg(test)]
#[path = "tunnel_tests.rs"]
mod tests;
