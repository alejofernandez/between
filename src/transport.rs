//! Standalone loopback transport. Authority remains in the session dispatcher.
#[cfg(unix)]
use crate::repository::personal::UserEnvironment;
use crate::session::{
    ComparisonId, Credential, EndReason, Policy, RpcRequest, Scope, SessionManager, TimeLimits,
};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Body, Bytes};
use hyper::header::{
    AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HOST, HeaderName, HeaderValue, ORIGIN,
};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, Version};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde::{Deserialize, Serialize};
use std::convert::Infallible;
use std::ffi::OsString;
use std::future::Future;
use std::io::{self, Write};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio::time::{interval, timeout};

const MAX_BYTES: usize = 16 * 1024;
const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_HEADERS: usize = 32;
const MAX_CONNECTIONS: usize = 32;
const CONNECTION_TIMEOUT: Duration = Duration::from_secs(5);
/// Capturing a comparison again can take 30 seconds. Only an admitted refresh
/// gets this limit, which is also the one of the host page.
const REFRESH_TIMEOUT: Duration = Duration::from_secs(35);
const HOST_HTML: &str = include_str!("web/host.html");
const VIEWER_HTML: &str = include_str!("web/viewer.html");
const HOST_SCRIPT: &str = include_str!("web/host.js");
const VIEWER_SCRIPT: &str = include_str!("web/viewer.js");
const STYLESHEET: &str = include_str!("web/style.css");
const REDEEM: &str = "/api/session/redeem";
const RPC: &str = "/api/rpc";
/// Not an operation of the RPC route, so nothing that the viewer asks for can
/// reach it (ADR 0042).
const REVIEW: &str = "/api/review";
#[cfg(target_os = "macos")]
const LAUNCH_FAILED: &str = "browser launch failed";
const CSP_BASE: &str = "default-src 'none'; base-uri 'none'; form-action 'none'; object-src 'none'; require-trusted-types-for 'script'; trusted-types 'none'";

#[cfg(feature = "tunnel")]
mod file_limit;
#[cfg(feature = "tunnel")]
mod name;
#[cfg(unix)]
mod repository;
#[cfg(unix)]
mod review;
#[cfg(feature = "tunnel")]
mod shared;
#[cfg(feature = "tunnel")]
mod tunnel;

/// Shown when `--public` is used in a build without the feature.
pub const NO_TUNNEL: &str =
    "--public is not in this build; to get it, install with `--features tunnel`";

/// Stands in for the tunnel in a build without it. The command line refuses
/// `--public` first.
#[cfg(not(feature = "tunnel"))]
mod tunnel {
    use super::{NO_TUNNEL, TimeLimits};
    #[cfg(unix)]
    use super::{RepositoryOptions, UserEnvironment};

    pub(super) async fn share_demo(
        _: TimeLimits,
        _: bool,
        _: bool,
    ) -> Result<&'static str, &'static str> {
        Err(NO_TUNNEL)
    }

    #[cfg(unix)]
    pub(super) async fn share_repository(
        _: RepositoryOptions,
        _: UserEnvironment,
        _: TimeLimits,
        _: bool,
        _: bool,
    ) -> Result<&'static str, String> {
        Err(NO_TUNNEL.into())
    }
}

type Reply = Response<Full<Bytes>>;

enum Backend {
    Demo(Arc<SessionManager>),
    #[cfg(unix)]
    Repository(Arc<crate::session::RepositorySessionManager>),
}

impl Backend {
    fn redeem(&self, ticket: &str) -> Result<Credential, crate::session::Error> {
        match self {
            Self::Demo(manager) => manager.redeem(ticket),
            #[cfg(unix)]
            Self::Repository(manager) => manager.redeem(ticket),
        }
    }

    fn poll(&self) -> Result<Option<EndReason>, crate::session::Error> {
        match self {
            Self::Demo(manager) => manager.poll(),
            #[cfg(unix)]
            Self::Repository(manager) => manager.poll(),
        }
    }

    /// Whether the page may ask for the route of the review. No authorization.
    fn is_review(&self) -> bool {
        match self {
            Self::Demo(_) => false,
            #[cfg(unix)]
            Self::Repository(manager) => manager.is_review(),
        }
    }

    #[cfg(feature = "tunnel")]
    fn redeemed(&self) -> Result<bool, crate::session::Error> {
        match self {
            Self::Demo(manager) => manager.redeemed(),
            #[cfg(unix)]
            Self::Repository(manager) => manager.redeemed(),
        }
    }

    /// Take the only worker for a request with this token, or refuse it.
    fn reserve(&self, token: &str, worker: &AtomicBool) -> Result<(), crate::session::Error> {
        match self {
            Self::Demo(manager) => manager.reserve(token, worker),
            #[cfg(unix)]
            Self::Repository(manager) => manager.reserve(token, worker),
        }
    }

    fn revoke(&self) -> Result<EndReason, crate::session::Error> {
        match self {
            Self::Demo(manager) => manager.revoke(),
            #[cfg(unix)]
            Self::Repository(manager) => manager.revoke(),
        }
    }
}

// Keep the reservation until the worker and any response bytes have both
// been dropped. A connection timeout must not free a still-running worker.
struct Permit(Arc<AtomicBool>);

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

struct ProtectedReply {
    bytes: Vec<u8>,
    _permit: Permit,
}

impl AsRef<[u8]> for ProtectedReply {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

enum Work {
    Demo(crate::session::DemoWork),
    #[cfg(unix)]
    Repository(
        Arc<crate::session::RepositorySessionManager>,
        String,
        RpcRequest,
    ),
}

struct AdmittedWork {
    work: Work,
    permit: Permit,
}

impl AdmittedWork {
    fn run(self) -> Result<ProtectedReply, crate::session::Error> {
        let bytes = match self.work {
            Work::Demo(work) => work.run(),
            #[cfg(unix)]
            Work::Repository(manager, token, call) => manager.dispatch_rpc(&token, &call),
        }?;
        Ok(ProtectedReply {
            bytes,
            _permit: self.permit,
        })
    }
}

struct Server {
    sessions: Backend,
    busy: Arc<AtomicBool>,
    authority: String,
    origin: String,
    /// Whether visitors come through the tunnel of `--public`. Only then can a
    /// page continue the session after a reload.
    #[cfg(feature = "tunnel")]
    shared: bool,
    /// Whether this session was started with `--confirm`.
    #[cfg(feature = "tunnel")]
    confirm: bool,
}

/// What one invocation is allowed to open. Names and paths are raw bytes.
pub struct RepositoryOptions {
    pub base: OsString,
    pub target: OsString,
    pub repo: PathBuf,
    pub mode: Option<Mode>,
    pub git_dir: Option<PathBuf>,
    pub common_dir: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    MergeBase,
    Direct,
}

/// How an invocation without an error ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// A session for reading, with the reason.
    Reading(&'static str),
    /// The report of a review was written to standard output.
    Feedback,
    /// A review that ended without feedback, with the reason.
    NoFeedback(&'static str),
}

/// Run the standalone synthetic demo with the selected lifetime and launch
/// options. With `public`, it is shared through a tunnel without a local listener,
/// and with `confirm` the visitor must also type a code.
pub fn run_demo(
    limits: TimeLimits,
    open: bool,
    public: bool,
    confirm: bool,
) -> Result<&'static str, &'static str> {
    block_on(async {
        if public {
            tunnel::share_demo(limits, open, confirm).await
        } else {
            run_async(limits, open, &mut io::stdout().lock(), open_browser).await
        }
    })
}

/// Capture the selected comparison, then serve it until the session ends.
#[cfg(unix)]
pub fn run_repository(
    options: RepositoryOptions,
    limits: TimeLimits,
    open: bool,
    public: bool,
    confirm: bool,
    review: bool,
) -> Result<Ended, String> {
    let environment = UserEnvironment::of_this_process();
    block_on(async {
        if public {
            if review {
                return Err("--review is not available together with --public".into());
            }
            return tunnel::share_repository(options, environment, limits, open, confirm)
                .await
                .map(Ended::Reading);
        }
        let output = (&mut io::stdout().lock(), &mut io::stderr());
        let interrupt = interrupt_signal()?;
        if review {
            let capture =
                move |cancelled: &_| repository::capture(&options, &environment, cancelled);
            return review::run(capture, interrupt, limits, open, output, open_browser).await;
        }
        repository::run(
            move |cancelled| repository::capture(&options, &environment, cancelled),
            interrupt,
            limits,
            open,
            output,
            open_browser,
        )
        .await
        .map(Ended::Reading)
    })
}

#[cfg(not(unix))]
pub fn run_repository(
    _: RepositoryOptions,
    _: TimeLimits,
    _: bool,
    _: bool,
    _: bool,
    _: bool,
) -> Result<Ended, String> {
    Err("opening a repository is unsupported on this platform".into())
}

fn block_on<T, E: From<&'static str>>(task: impl Future<Output = Result<T, E>>) -> Result<T, E> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "runtime initialization failed")?;
    let result = runtime.block_on(task);
    // A cancelled worker that waits for the filesystem must not delay the exit.
    runtime.shutdown_timeout(Duration::from_secs(1));
    result
}

async fn run_async<F, Fut>(
    limits: TimeLimits,
    open: bool,
    stdout: &mut impl Write,
    opener: F,
) -> Result<&'static str, &'static str>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<(), &'static str>>,
{
    let create = || create_demo(limits);
    launch(create, interrupt_signal()?, open, stdout, opener).await
}

fn create_demo(limits: TimeLimits) -> Result<(Backend, Credential), crate::session::Error> {
    let policy = Policy::new(ComparisonId::DemoA, &[Scope::SessionRead, Scope::DiffRead]);
    SessionManager::create(policy, limits)
        .map(|(manager, ticket)| (Backend::Demo(Arc::new(manager)), ticket))
}

/// Bind the listener, create the session and its ticket, deliver the URL, and serve.
async fn launch<F, Fut>(
    create: impl FnOnce() -> Result<(Backend, Credential), crate::session::Error>,
    interrupt: impl Future<Output = Result<(), &'static str>>,
    open: bool,
    stdout: &mut impl Write,
    opener: F,
) -> Result<&'static str, &'static str>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<(), &'static str>>,
{
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|_| "loopback listener initialization failed")?;
    let authority = listener
        .local_addr()
        .map_err(|_| "loopback address unavailable")?
        .to_string();
    let origin = format!("http://{authority}");
    let (sessions, launch_url) = {
        let (sessions, ticket) = create().map_err(|_| "session initialization failed")?;
        let launch_url = format!("{origin}/#ticket={}", ticket.to_hex());
        (sessions, launch_url)
    };
    let server = Arc::new(Server {
        sessions,
        busy: Arc::new(AtomicBool::new(false)),
        authority,
        origin,
        #[cfg(feature = "tunnel")]
        shared: false,
        #[cfg(feature = "tunnel")]
        confirm: false,
    });
    tokio::pin!(interrupt);
    let launch = tokio::select! {
        biased;
        signal = &mut interrupt => {
            let _ = server.sessions.revoke();
            return signal.map(|_| "interrupted");
        }
        result = deliver_launch(launch_url, open, stdout, opener) => result,
    };
    if let Err(message) = launch {
        let _ = server.sessions.revoke();
        return Err(message);
    }

    serve_loop(listener, server, interrupt).await
}

async fn serve_loop(
    listener: TcpListener,
    server: Arc<Server>,
    interrupt: impl Future<Output = Result<(), &'static str>>,
) -> Result<&'static str, &'static str> {
    tokio::pin!(interrupt);
    let mut connections = JoinSet::new();
    // Whether the connection that sent the feedback is done with its reply.
    let mut answered = false;
    let mut timer = interval(Duration::from_millis(50));
    let result = loop {
        tokio::select! {
            biased;
            signal = &mut interrupt => {
                break signal.map(|_| "interrupted");
            }
            _ = timer.tick() => {
                match server.sessions.poll() {
                    Ok(Some(reason)) => break Ok(termination_message(reason)),
                    Ok(None) => {},
                    Err(_) => break Err("session unavailable"),
                }
            }
            Some(ended) = connections.join_next() => answered |= ended.unwrap_or(false),
            accepted = listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                match accepted {
                    Ok((socket, _)) => { connections.spawn(serve(socket, Arc::clone(&server))); }
                    Err(_) => break Err("loopback listener failed"),
                }
            }
        }
    };
    // What the session says counts: an interruption can come after the feedback.
    let sent = server.sessions.revoke() == Ok(EndReason::FeedbackSent);
    drop(listener);
    if sent && !answered {
        // Every connection ends by itself within this time.
        let reply = async {
            while let Some(ended) = connections.join_next().await {
                if ended.unwrap_or(false) {
                    break;
                }
            }
        };
        let _ = timeout(CONNECTION_TIMEOUT, reply).await;
    }
    connections.shutdown().await;
    if sent {
        return Ok(termination_message(EndReason::FeedbackSent));
    }
    result
}

#[cfg(unix)]
fn interrupt_signal() -> Result<impl Future<Output = Result<(), &'static str>>, &'static str> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt =
        signal(SignalKind::interrupt()).map_err(|_| "signal initialization failed")?;
    let mut terminate =
        signal(SignalKind::terminate()).map_err(|_| "signal initialization failed")?;
    Ok(async move {
        tokio::select! { _ = interrupt.recv() => {}, _ = terminate.recv() => {} }
        Ok(())
    })
}

#[cfg(not(unix))]
fn interrupt_signal() -> Result<impl Future<Output = Result<(), &'static str>>, &'static str> {
    Ok(async {
        tokio::signal::ctrl_c()
            .await
            .map_err(|_| "signal handling failed")
    })
}

fn termination_message(reason: EndReason) -> &'static str {
    match reason {
        EndReason::TicketExpired => "ticket expired",
        EndReason::AbsoluteLifetime => "absolute lifetime expired",
        EndReason::IdleTimeout => "idle timeout",
        EndReason::Revoked => "session revoked",
        EndReason::CredentialFailure => "credential generation failed",
        EndReason::InvalidDeadline => "invalid session deadline",
        EndReason::FeedbackSent => "feedback received",
        EndReason::RefusedFeedback => "too many wrong requests to send feedback",
        #[cfg(feature = "tunnel")]
        EndReason::WrongCodes => "too many wrong codes",
    }
}

async fn deliver_launch<F, Fut>(
    url: String,
    open: bool,
    stdout: &mut impl Write,
    opener: F,
) -> Result<(), &'static str>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<(), &'static str>>,
{
    if open {
        opener(url).await
    } else {
        writeln!(stdout, "{url}")
            .and_then(|_| stdout.flush())
            .map_err(|_| "launch output failed")
    }
}

/// The address goes through standard input, because another account of this
/// computer can see the arguments of a program.
#[cfg(target_os = "macos")]
async fn open_browser(url: String) -> Result<(), &'static str> {
    let (command, script) = opener(&url).ok_or(LAUNCH_FAILED)?;
    run_opener(command, script).await
}

/// The system program with its fixed argument, which makes it read a script, and
/// that script. Nothing that could end the text in the script is accepted.
#[cfg(target_os = "macos")]
fn opener(url: &str) -> Option<(tokio::process::Command, String)> {
    let (origin, ticket) = url.split_once("/#ticket=")?;
    let local = |port: &str| {
        (1..=5).contains(&port.len()) && port.bytes().all(|byte| byte.is_ascii_digit())
    };
    let public = |host: &str| {
        !host.is_empty()
            && host.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".-".contains(&byte)
            })
    };
    let built_here = origin.strip_prefix("http://127.0.0.1:").is_some_and(local)
        || origin.strip_prefix("https://").is_some_and(public);
    let digits = ticket
        .bytes()
        .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !built_here || ticket.len() != 64 || !digits {
        return None;
    }
    let mut command = tokio::process::Command::new("/usr/bin/osascript");
    command.arg("-");
    Some((command, format!("open location \"{url}\"\n")))
}

#[cfg(target_os = "macos")]
async fn run_opener(
    mut command: tokio::process::Command,
    script: String,
) -> Result<(), &'static str> {
    use std::{io::Write, process::Stdio};
    let run = async {
        // The script is far smaller than what a pipe holds, so this cannot wait.
        let (input, mut writer) = io::pipe()?;
        writer.write_all(script.as_bytes())?;
        // The end of the input is the end of the script.
        drop(writer);
        command
            .stdin(input)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status()
            .await
    };
    match timeout(CONNECTION_TIMEOUT, run).await {
        Ok(Ok(status)) if status.success() => Ok(()),
        _ => Err(LAUNCH_FAILED),
    }
}

#[cfg(not(target_os = "macos"))]
async fn open_browser(_: String) -> Result<(), &'static str> {
    Err("browser launch is unsupported on this platform")
}

/// Returns whether this connection carried the feedback that the session took.
async fn serve(socket: TcpStream, server: Arc<Server>) -> bool {
    let refreshing = Arc::new(AtomicBool::new(false));
    let admitted = Arc::clone(&refreshing);
    let sent = Arc::new(AtomicBool::new(false));
    let carried = Arc::clone(&sent);
    let service = service_fn(move |request: Request<hyper::body::Incoming>| {
        let (server, admitted) = (Arc::clone(&server), Arc::clone(&admitted));
        let carried = Arc::clone(&carried);
        async move {
            let review = request.uri().path() == REVIEW;
            let reply = server.handle(request, &admitted).await;
            if review && reply.status() == StatusCode::OK {
                carried.store(true, Ordering::Relaxed);
            }
            Ok::<_, Infallible>(reply)
        }
    });
    let connection = http1::Builder::new()
        .keep_alive(false)
        .max_headers(MAX_HEADERS)
        .max_header_size(MAX_BYTES)
        .max_buf_size(MAX_BYTES)
        .timer(TokioTimer::new())
        .header_read_timeout(CONNECTION_TIMEOUT)
        .serve_connection(TokioIo::new(socket), service);
    // Drop the connection when either parsing, body collection, or sending stalls.
    tokio::pin!(connection);
    let ended = timeout(CONNECTION_TIMEOUT, &mut connection).await.is_ok();
    if !ended && refreshing.load(Ordering::Relaxed) {
        let _ = timeout(REFRESH_TIMEOUT - CONNECTION_TIMEOUT, connection).await;
    }
    sent.load(Ordering::Relaxed)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RedeemRequest {
    ticket: String,
}

#[derive(Serialize)]
struct RedeemReply {
    token: String,
}

/// What a request whose request line and headers were accepted asks for.
enum Route {
    /// A static file. The request may have no body.
    Asset,
    /// An operation. An RPC has the token that it presents.
    Post { bearer: Option<String> },
}

impl Server {
    /// Sets `refreshing` once a refresh is authorized and has the worker.
    async fn handle<B>(&self, request: Request<B>, refreshing: &AtomicBool) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        match self.check(&request) {
            Err(status) => error(status),
            Ok(Route::Asset) if !request.body().is_end_stream() => error(StatusCode::BAD_REQUEST),
            Ok(Route::Asset) => self.static_asset(request.uri().path()),
            Ok(Route::Post { bearer }) => self.post(request, bearer, refreshing).await,
        }
    }

    /// Every check that needs nothing of the body.
    fn check<B: Body>(&self, request: &Request<B>) -> Result<Route, StatusCode> {
        if request.version() != Version::HTTP_11
            || request.uri().scheme().is_some()
            || request.uri().authority().is_some()
            || request.uri().query().is_some()
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        if single_header(request.headers(), HOST) != Some(self.authority.as_str()) {
            return Err(StatusCode::FORBIDDEN);
        }
        // The review has its own limit, which only its scope opens.
        let review = request.uri().path() == REVIEW;
        if !review && request.body().size_hint().lower() > MAX_BYTES as u64 {
            return Err(StatusCode::PAYLOAD_TOO_LARGE);
        }
        #[cfg(feature = "tunnel")]
        if self.shared && shared::is_route(request.uri().path()) {
            return match *request.method() {
                Method::POST => self.check_post(request),
                _ => Err(StatusCode::METHOD_NOT_ALLOWED),
            };
        }
        match (request.method(), request.uri().path()) {
            (&Method::GET, "/" | "/viewer" | "/host.js" | "/viewer.js" | "/style.css") => {
                Ok(Route::Asset)
            }
            (&Method::POST, REDEEM | RPC | REVIEW) => self.check_post(request),
            (
                _,
                "/" | "/viewer" | "/host.js" | "/viewer.js" | "/style.css" | REDEEM | RPC | REVIEW,
            ) => Err(StatusCode::METHOD_NOT_ALLOWED),
            _ => Err(StatusCode::NOT_FOUND),
        }
    }

    fn check_post<B>(&self, request: &Request<B>) -> Result<Route, StatusCode> {
        let headers = request.headers();
        if single_header(headers, ORIGIN) != Some(self.origin.as_str()) {
            return Err(StatusCode::FORBIDDEN);
        }
        if !single_header(headers, CONTENT_TYPE)
            .is_some_and(|value| value.eq_ignore_ascii_case("application/json"))
        {
            return Err(StatusCode::BAD_REQUEST);
        }
        if ![RPC, REVIEW].contains(&request.uri().path()) {
            return Ok(Route::Post { bearer: None });
        }
        let token = single_header(headers, AUTHORIZATION)
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(StatusCode::FORBIDDEN)?;
        Ok(Route::Post {
            bearer: Some(token.to_owned()),
        })
    }

    fn static_asset(&self, path: &str) -> Reply {
        let origin = &self.origin;
        #[cfg(feature = "tunnel")]
        let more = if self.shared {
            shared::connect_sources(origin)
        } else {
            String::new()
        };
        #[cfg(not(feature = "tunnel"))]
        let more = "";
        let review = if self.sessions.is_review() {
            format!(" {origin}{REVIEW}")
        } else {
            String::new()
        };
        let (body, content_type, csp) = match path {
            "/" => (
                HOST_HTML,
                "text/html; charset=utf-8",
                Some(format!(
                    "{CSP_BASE}; script-src {origin}/host.js; style-src {origin}/style.css; connect-src {origin}{REDEEM} {origin}{RPC}{more}{review}; frame-src {origin}/viewer; frame-ancestors 'none'"
                )),
            ),
            "/viewer" => (
                VIEWER_HTML,
                "text/html; charset=utf-8",
                Some(format!(
                    "{CSP_BASE}; script-src {origin}/viewer.js; style-src {origin}/style.css; frame-ancestors {origin}; sandbox allow-scripts"
                )),
            ),
            "/host.js" => (HOST_SCRIPT, "text/javascript; charset=utf-8", None),
            "/viewer.js" => (VIEWER_SCRIPT, "text/javascript; charset=utf-8", None),
            "/style.css" => (STYLESHEET, "text/css; charset=utf-8", None),
            _ => return error(StatusCode::NOT_FOUND),
        };
        let mut reply = response(
            StatusCode::OK,
            content_type,
            Bytes::from_static(body.as_bytes()),
        );
        if let Some(csp) = csp {
            // The origin is the bound loopback socket or a validated tunnel hostname.
            let Ok(value) = HeaderValue::from_str(&csp) else {
                return error(StatusCode::INTERNAL_SERVER_ERROR);
            };
            reply.headers_mut().insert("content-security-policy", value);
        }
        reply
    }

    /// Read the body of a request that passed `check`, and do what it asks.
    async fn post<B>(
        &self,
        request: Request<B>,
        bearer: Option<String>,
        refreshing: &AtomicBool,
    ) -> Reply
    where
        B: Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let path = request.uri().path().to_owned();
        if path == REVIEW {
            return self.review(request, bearer).await;
        }
        let body = match Limited::new(request.into_body(), MAX_BYTES).collect().await {
            Ok(body) => body.to_bytes(),
            Err(error_value) if error_value.is::<http_body_util::LengthLimitError>() => {
                return error(StatusCode::PAYLOAD_TOO_LARGE);
            }
            Err(_) => return error(StatusCode::BAD_REQUEST),
        };
        // Serde's derived struct decoder also supports positional arrays. The
        // transport contract permits only JSON objects.
        if body.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
            return error(StatusCode::BAD_REQUEST);
        }
        #[cfg(feature = "tunnel")]
        if self.shared && path != RPC {
            return self.shared_session(&path, &body);
        }
        if path == REDEEM {
            let Ok(RedeemRequest { ticket }) = serde_json::from_slice(&body) else {
                return error(StatusCode::BAD_REQUEST);
            };
            return match self.sessions.redeem(&ticket) {
                Ok(token) => json_reply(&RedeemReply {
                    token: token.to_hex(),
                }),
                Err(_) => error(StatusCode::FORBIDDEN),
            };
        }
        let Ok(call) = serde_json::from_slice::<RpcRequest>(&body) else {
            return error(StatusCode::BAD_REQUEST);
        };
        let valid = match &self.sessions {
            Backend::Demo(_) => call.valid(),
            #[cfg(unix)]
            Backend::Repository(_) => call.repository_request().is_some(),
        };
        if !valid {
            return error(StatusCode::BAD_REQUEST);
        }
        let Some(token) = bearer else {
            return error(StatusCode::FORBIDDEN);
        };
        let refresh = matches!(call, RpcRequest::Refresh { .. });
        let Ok(work) = self.prepare_rpc(&token, call) else {
            return error(StatusCode::FORBIDDEN);
        };
        refreshing.store(refresh, Ordering::Relaxed);
        let result = tokio::task::spawn_blocking(move || work.run()).await;
        match result {
            Ok(Ok(reply)) => self.deliver_rpc(&token, reply),
            _ => error(StatusCode::FORBIDDEN),
        }
    }

    #[cfg(not(unix))]
    async fn review<B>(&self, _: Request<B>, _: Option<String>) -> Reply {
        error(StatusCode::FORBIDDEN)
    }

    fn prepare_rpc(
        &self,
        token: &str,
        call: RpcRequest,
    ) -> Result<AdmittedWork, crate::session::Error> {
        let work = match &self.sessions {
            Backend::Demo(manager) => Work::Demo(manager.prepare_demo_rpc(token.to_owned(), call)?),
            #[cfg(unix)]
            Backend::Repository(manager) => {
                manager.authorize_rpc(token, &call)?;
                Work::Repository(Arc::clone(manager), token.to_owned(), call)
            }
        };
        self.sessions.reserve(token, &self.busy)?;
        Ok(AdmittedWork {
            work,
            permit: Permit(Arc::clone(&self.busy)),
        })
    }

    fn deliver_rpc(&self, token: &str, reply: ProtectedReply) -> Reply {
        let active = match &self.sessions {
            Backend::Demo(manager) => manager.confirm_demo_delivery(token),
            #[cfg(unix)]
            Backend::Repository(manager) => manager.confirm_rpc_delivery(token),
        };
        if active.is_err() {
            return error(StatusCode::FORBIDDEN);
        }
        // Hyper may retain the body after this check. Already in-flight bytes
        // cannot be recalled, but they continue to own the sole reservation.
        response(StatusCode::OK, "application/json", Bytes::from_owner(reply))
    }
}

fn single_header(headers: &hyper::HeaderMap, name: HeaderName) -> Option<&str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?.to_str().ok()?;
    values.next().is_none().then_some(first)
}

fn response(status: StatusCode, content_type: &'static str, body: Bytes) -> Reply {
    let mut reply = Response::new(Full::new(body));
    *reply.status_mut() = status;
    let headers = reply.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("x-dns-prefetch-control", HeaderValue::from_static("off"));
    reply
}

fn json_reply(value: &impl Serialize) -> Reply {
    match serde_json::to_vec(value) {
        Ok(body) if body.len() <= MAX_RESPONSE_BYTES => {
            response(StatusCode::OK, "application/json", Bytes::from(body))
        }
        _ => error(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

fn error(status: StatusCode) -> Reply {
    response(
        status,
        "application/json",
        Bytes::from_static(b"{\"error\":\"request rejected\"}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNTHETIC_URL: &str = "http://127.0.0.1:1234/#ticket=synthetic";

    #[tokio::test]
    async fn launch_delivers_url_once_to_requested_destination() {
        let mut output = Vec::new();
        let mut invoked = false;
        deliver_launch(SYNTHETIC_URL.to_owned(), false, &mut output, |_| async {
            panic!("default launch must not invoke opener")
        })
        .await
        .unwrap();
        assert_eq!(output, format!("{SYNTHETIC_URL}\n").into_bytes());
        output.clear();
        deliver_launch(SYNTHETIC_URL.to_owned(), true, &mut output, |url| {
            invoked = true;
            assert!(url == SYNTHETIC_URL);
            async { Ok(()) }
        })
        .await
        .unwrap();
        assert!(invoked);
        assert!(output.is_empty());
    }

    // SR-05: another account of the computer can see the arguments of a program.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_address_is_no_argument_of_the_opener() {
        let ticket = "0123456789abcdef".repeat(4);
        for origin in [
            "http://127.0.0.1:1234",
            "https://synthetic-demo.trycloudflare.com",
        ] {
            let url = format!("{origin}/#ticket={ticket}");
            let (command, script) = opener(&url).unwrap();
            let command = command.as_std();
            let seen = format!("{command:?}");
            assert!(
                !seen.contains(&ticket) && !seen.contains(origin),
                "in the arguments"
            );
            assert_eq!(command.get_program(), "/usr/bin/osascript");
            assert_eq!(command.get_args().collect::<Vec<_>>(), ["-"]);
            assert_eq!(command.get_envs().count(), 0);
            assert_eq!(script, format!("open location \"{url}\"\n"));
        }
    }

    // Only what Between built itself reaches the script.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_opener_refuses_every_other_address() {
        let ticket = "0123456789abcdef".repeat(4);
        let good = "http://127.0.0.1:1234";
        for origin in [
            "",
            "http://",
            "https://",
            "http://127.0.0.1",
            "http://127.0.0.1:",
            "http://127.0.0.1:123456",
            "http://127.0.0.1:1a",
            "http://localhost:1234",
            "http://synthetic-demo.trycloudflare.com",
            "https://127.0.0.1:1234",
            "https://a\"b",
            "https://a\\b",
            "https://a b",
            "https://a\nb",
            "https://a/b",
            "https://a@b",
            "https://A",
            "file:///",
            " http://127.0.0.1:1234",
        ] {
            assert!(
                opener(&format!("{origin}/#ticket={ticket}")).is_none(),
                "{origin:?}"
            );
        }
        for rest in [
            "".to_owned(),
            format!("#ticket={ticket}"),
            format!("/?a#ticket={ticket}"),
            "/#ticket=".to_owned(),
            format!("/#ticket={}", &ticket[1..]),
            format!("/#ticket={ticket}0"),
            format!("/#ticket={ticket}\""),
            format!("/#ticket={}\"", &ticket[1..]),
            format!("/#ticket={}\n", &ticket[1..]),
            format!("/#ticket={}", ticket.to_uppercase()),
            format!("/#ticket={ticket}/#ticket={ticket}"),
        ] {
            assert!(opener(&format!("{good}{rest}")).is_none(), "{rest:?}");
        }
    }

    // With stand-ins for the system program. No test opens a browser.
    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn the_script_goes_to_standard_input_and_failures_are_reported() {
        let program = |script: &str| {
            let mut command = tokio::process::Command::new("/bin/sh");
            command.args(["-c", script]);
            command
        };
        let script = || "synthetic script\n".to_owned();
        let compare = r#"[ "$(cat; echo .)" = "$(printf 'synthetic script\n.')" ]"#;
        assert_eq!(run_opener(program(compare), script()).await, Ok(()));
        let failed = Err("browser launch failed");
        assert_eq!(run_opener(program("cat; exit 1"), script()).await, failed);
        assert_eq!(run_opener(program("exit 1"), script()).await, failed);
        let missing = tokio::process::Command::new("/nonexistent/opener");
        assert_eq!(run_opener(missing, script()).await, failed);
        tokio::time::pause();
        assert_eq!(run_opener(program("exec sleep 60"), script()).await, failed);
    }

    #[tokio::test]
    async fn opener_failure_releases_listener_without_fallback_output() {
        let mut output = Vec::new();
        let mut address = None;
        let result = run_async(TimeLimits::default(), true, &mut output, |url| {
            let authority = url
                .strip_prefix("http://")
                .unwrap()
                .split_once("/#ticket=")
                .unwrap()
                .0;
            address = Some(authority.parse::<std::net::SocketAddr>().unwrap());
            async { Err("browser launch failed") }
        })
        .await;
        assert_eq!(result, Err("browser launch failed"));
        assert!(output.is_empty());
        // A child process that another test starts at this moment holds a copy of
        // the listener until it runs its own program.
        let listens = || {
            let limit = Duration::from_secs(1);
            std::net::TcpStream::connect_timeout(&address.unwrap(), limit).is_ok()
        };
        let released = (0..100).any(|_| {
            let released = !listens();
            if !released {
                std::thread::sleep(Duration::from_millis(20));
            }
            released
        });
        assert!(released);
    }
}

#[cfg(all(test, unix))]
mod repository_tests;
