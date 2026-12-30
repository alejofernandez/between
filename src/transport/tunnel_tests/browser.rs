//! The page of a shared session for `tests/browser/shared.mjs`, without a tunnel.
//!
//! It serves the real `Gate`, `Server` and `session` on a port of 127.0.0.1. The
//! suite makes the browser believe that this port is the public address. Nothing
//! here opens a connection, and nothing here is in the program that is built.
use super::*;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use std::sync::atomic::Ordering;
use tokio::net::TcpListener;

async fn serve(gate: Arc<Gate>, listener: TcpListener) {
    loop {
        let (socket, _) = listener.accept().await.unwrap();
        let gate = Arc::clone(&gate);
        let service = service_fn(move |request: Request<hyper::body::Incoming>| {
            let gate = Arc::clone(&gate);
            async move {
                let (parts, body) = request.into_parts();
                let body = body.collect().await?.to_bytes().to_vec();
                let mut reply = answer(
                    &gate,
                    libcfd::Request::new(
                        parts.method,
                        parts.uri,
                        parts.headers,
                        libcfd::Body::from_bytes(body),
                    ),
                )
                .await;
                let body = Bytes::from(reply.body.collect().await.unwrap());
                let mut sent = hyper::Response::new(http_body_util::Full::new(body));
                *sent.status_mut() = reply.status;
                *sent.headers_mut() = reply.headers;
                Ok::<_, hyper::Error>(sent)
            }
        });
        tokio::spawn(
            hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(socket), service),
        );
    }
}

/// Standard output has the port and then the link, and standard error what the
/// terminal of `--public` says. Lines of standard input change the state: `busy`
/// and `free` stand for a request that runs, `full` and `room` for as many proven
/// requests as there are places, and `end` ends the session. The end
/// of standard input ends the test. After the end of the session the page is still
/// served, which a real tunnel does only for a moment.
#[tokio::test]
#[ignore = "a server for tests/browser/shared.mjs"]
async fn serves_a_shared_page_to_a_browser() {
    serve_to_a_browser(false).await;
}

/// The same with `--confirm`.
#[tokio::test]
#[ignore = "a server for tests/browser/shared.mjs"]
async fn serves_a_page_that_asks_for_a_code() {
    serve_to_a_browser(true).await;
}

/// The same with `--review`, for a synthetic repository. The link is on standard
/// error, and the report on standard output when the session took the feedback.
#[cfg(unix)]
#[tokio::test]
#[ignore = "a server for tests/browser/shared.mjs"]
async fn serves_a_review_to_a_browser() {
    let repo = reviewing::review_repository();
    let kept = crate::transport::review::Kept::new();
    let notice = Notice {
        review: true,
        ..demo_notice()
    };
    let create = || reviewing::create(&repo, true, &kept);
    let ended = async |reason: &'static str| {
        let ended = crate::transport::review::finish(&kept, Ok(reason), &mut io::stdout());
        writeln!(io::stderr(), "Between: {:?}", ended.unwrap()).unwrap();
    };
    serve_until(false, notice, create, ended).await;
}

type Created = Result<(Backend, Credential), crate::session::Error>;

fn demo() -> Created {
    create_demo(TimeLimits::default())
}

async fn serve_to_a_browser(confirm: bool) {
    // As the program says it at its end.
    let ended = async |reason: &'static str| {
        writeln!(io::stderr(), "Between: {reason}").unwrap();
    };
    serve_until(confirm, demo_notice(), demo, ended).await;
}

async fn serve_until(
    confirm: bool,
    notice: Notice,
    create: impl FnOnce() -> Created,
    ended: impl AsyncFnOnce(&'static str),
) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    // The first line can follow text of the test runner.
    let port = listener.local_addr().unwrap().port();
    writeln!(io::stdout(), "\nport {port}").unwrap();
    let gate = Arc::new(Gate::new());
    let serving = tokio::spawn(serve(Arc::clone(&gate), listener));
    let commands = Arc::clone(&gate);
    let (finish, finished) = oneshot::channel();
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for line in io::stdin().lines() {
            let server = commands.server.get().unwrap();
            match line.unwrap().as_str() {
                "busy" => server.busy.store(true, Ordering::Release),
                "free" => server.busy.store(false, Ordering::Release),
                "full" => {
                    for places in [&commands.visitor, &commands.entry] {
                        while let Ok(place) = Arc::clone(places).try_acquire_owned() {
                            held.push(place);
                        }
                    }
                }
                "room" => held.clear(),
                "end" => drop(server.sessions.revoke()),
                other => panic!("unknown command {other}"),
            }
            writeln!(io::stdout(), "done").unwrap();
        }
        let _ = finish.send(());
    });
    let mut link: Box<dyn Write> = match notice.review {
        true => Box::new(io::stderr()),
        false => Box::new(io::stdout()),
    };
    let mut notices = io::stderr();
    let delivery = Delivery {
        notice,
        open: false,
        confirm,
        link: &mut link,
        notices: &mut notices,
    };
    let session = session(
        &gate,
        HOST_NAME,
        async { Ok(()) },
        async { true },
        create,
        delivery,
        |_| async { panic!("no browser without --open") },
    );
    let ended = async {
        ended(session.await.unwrap()).await;
        std::future::pending::<()>().await;
    };
    tokio::select! {
        () = ended => {}
        _ = finished => {}
    }
    serving.abort();
}
