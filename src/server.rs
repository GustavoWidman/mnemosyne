//! The HTTP face of [`Service`]; [`crate::api`] describes the routes. Every bank route reads
//! or writes, and [`Gate`] decides who may.

mod doors;
mod listener;
mod live;
mod site;

use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{
    ConnectInfo, DefaultBodyLimit, FromRef, FromRequestParts, Path, Query, Request, State,
};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{AppendHeaders, IntoResponse, Response};
use axum::routing::{any, any_service, get, post, put};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::SizeAbove;

pub use listener::Certificate;
use listener::Listener;

use crate::api::{self, BankName, Rows, WakeQuery};
use crate::auth::{self, Denied, Gate, Guest, Line, Op, Principal, SignIn, bearer};
use crate::core::{Origin, Part, Voice};
use crate::mcp::{self, Visit};
use crate::service::{Caller, Failure, Service};

const IMPORT_BYTES: usize = 512 << 20;

const HEADER_BYTES: usize = 256;

/// How long someone the server does not know yet may take over a request with a body. Without
/// an end, stalled ones would use up its file descriptors, and with them everyone's connections.
const HURRY: Duration = Duration::from_secs(5);

/// Below this an answer is one packet either way.
const PACKED_BYTES: u64 = 1024;

#[derive(Clone)]
struct App {
    service: Arc<Service>,
    gate: Arc<Gate>,
}

impl FromRef<App> for Arc<Service> {
    fn from_ref(app: &App) -> Self {
        Arc::clone(&app.service)
    }
}

/// Every route, and the dashboard built in `web` on the rest.
pub fn router(service: Arc<Service>, gate: Arc<Gate>, web: Option<&std::path::Path>) -> Router {
    let app = App { service, gate };
    let mcp = mcp::service(Arc::clone(&app.service));
    // TCP sends about 12 KB before it waits for the other side: packed, a whole wake fits in
    // that, and costs no more round trips than an `ok`
    let long = Router::new()
        .route("/v1/banks/{bank}/wake", get(wake))
        .route("/v1/banks/{bank}/news", get(news))
        .route("/v1/banks/{bank}/zoom", get(zoom))
        .route("/v1/banks/{bank}/recall", post(recall))
        .route("/v1/banks/{bank}/rows", get(rows))
        .layer(CompressionLayer::new().compress_when(SizeAbove::new(PACKED_BYTES)));
    let tools = any_service(mcp).layer(middleware::from_fn_with_state(app.clone(), visit));
    let api = Router::new()
        .merge(long)
        .merge(doors::routes())
        .route("/healthz", get(|| async { "ok" }))
        .route("/auth/login", post(login).layer(middleware::from_fn(hurry)))
        .route("/auth/logout", post(logout))
        .route("/v1/hello", get(hello))
        .route("/v1/banks", get(banks))
        .route("/v1/banks/{bank}", put(create))
        .route("/v1/banks/{bank}/notes", post(note))
        .route("/v1/banks/{bank}/nap", get(next_nap))
        .route("/v1/banks/{bank}/naps", post(nap))
        .route("/v1/banks/{bank}/forget", post(forget))
        .route("/v1/banks/{bank}/config", get(config).post(configure))
        .route("/v1/banks/{bank}/status", get(status))
        .route("/v1/banks/{bank}/live", get(live::live))
        .route(
            "/v1/banks/{bank}/import",
            post(import).layer(DefaultBodyLimit::max(IMPORT_BYTES)),
        )
        .route("/mcp/{bank}", tools.clone())
        .route("/mcp/{bank}/", tools)
        .route("/v1/{*path}", any(|| async { StatusCode::NOT_FOUND }));
    match web {
        Some(dir) => api.merge(site::site(dir)),
        None => api,
    }
    .with_state(app)
}

/// Serves `service` on every one of `listeners` until `shutdown` resolves, then lets requests
/// in flight finish. With a `certificate`, each listener speaks TLS to whoever starts with a
/// handshake and plain HTTP to everyone else.
pub async fn serve(
    listeners: Vec<TcpListener>,
    certificate: Option<Certificate>,
    service: Arc<Service>,
    gate: Arc<Gate>,
    web: Option<&std::path::Path>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let app = router(Arc::clone(&service), gate, web).into_make_service_with_connect_info::<Line>();
    let tls = certificate.map(Certificate::acceptor);
    let (stop, stopped) = tokio::sync::watch::channel(());
    let mut servers = JoinSet::new();
    for listener in listeners {
        let mut stopped = stopped.clone();
        let shutdown = async move {
            let _ = stopped.changed().await;
        };
        let listener = Listener::new(listener, tls.clone())?;
        servers.spawn(
            axum::serve(listener, app.clone())
                .with_graceful_shutdown(shutdown)
                .into_future(),
        );
    }
    tokio::spawn(async move {
        shutdown.await;
        service.close();
        let _ = stop.send(());
    });
    while let Some(served) = servers.join_next().await {
        served.map_err(std::io::Error::other)??;
    }
    Ok(())
}

async fn hurry(request: Request, next: Next) -> Response {
    tokio::time::timeout(HURRY, next.run(request))
        .await
        .unwrap_or_else(|_| StatusCode::REQUEST_TIMEOUT.into_response())
}

type Shared = State<Arc<Service>>;

/// A caller let in to read, and whether it may also write.
struct Reader(Caller, bool);
/// A caller let in to write, which the store records as the origin of what it writes.
struct Writer(Caller);

impl FromRequestParts<App> for Reader {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Response> {
        let guest = meet(parts, app).await;
        let principal = guest.may(Op::Read).map_err(denied)?;
        let writes = guest.may(Op::Write).is_ok();
        Ok(Self(caller(parts, &principal, writes), writes))
    }
}

impl FromRequestParts<App> for Writer {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Response> {
        let principal = meet(parts, app).await.may(Op::Write).map_err(denied)?;
        Ok(Self(caller(parts, &principal, true)))
    }
}

async fn meet(parts: &Parts, app: &App) -> Guest {
    app.gate.meet(line(parts), &parts.headers, None).await
}

fn caller(parts: &Parts, principal: &Principal, writes: bool) -> Caller {
    let program = says(&parts.headers, api::PROGRAM).unwrap_or("mnem");
    Caller {
        voice: Voice::Cli {
            program: program.to_owned(),
        },
        origin: origin(&parts.headers, principal, "", writes),
    }
}

fn line(parts: &Parts) -> Line {
    let info = parts.extensions.get::<ConnectInfo<Line>>();
    info.map_or_else(
        || SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)).into(),
        |info| info.0,
    )
}

/// Lets a request to `/mcp/{bank}` in if it may read, and attaches the [`Visit`] each tool call
/// checks: the gate's answer to a write is known before any tool asks for one.
async fn visit(
    State(app): State<App>,
    Path(bank): Path<String>,
    request: Request,
    next: Next,
) -> Response {
    let bank = match bank.parse::<BankName>() {
        Ok(bank) => bank,
        Err(error) => {
            return (StatusCode::BAD_REQUEST, error.to_string()).into_response();
        }
    };
    let (mut parts, body) = request.into_parts();
    // no page makes a browser send a token, so a request with one says nothing by its origin
    if bearer(&parts.headers).is_some() {
        parts.headers.remove(header::ORIGIN);
    }
    let headers = &parts.headers;
    let guest = app.gate.meet(line(&parts), headers, Some(&bank)).await;
    let principal = match guest.may(Op::Read) {
        Ok(principal) => principal,
        Err(refusal @ (Denied::Misnamed(_) | Denied::Plain(_))) => return denied(refusal),
        Err(refusal) => {
            return match app.gate.doors() {
                Some(doors) => doors::signpost(doors, &bank, headers, denied(refusal)),
                None => denied(refusal),
            };
        }
    };
    let write = guest.may(Op::Write);
    let write = write.map(|_| ()).map_err(|refusal| refusal.to_string());
    let caller = Caller {
        voice: Voice::Mcp,
        origin: origin(headers, &principal, "mcp", write.is_ok()),
    };
    parts.extensions.insert(Visit {
        bank,
        caller,
        write,
    });
    next.run(Request::from_parts(parts, body)).await
}

/// What a caller's header says of it, if it says anything of a reasonable length.
fn says<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let value = headers.get(name)?.to_str().ok()?.trim();
    (!value.is_empty() && value.len() <= HEADER_BYTES).then_some(value)
}

/// Who sent a request, with what its headers add to that if it may write. What a reader says of
/// itself is dropped: other agents would read it, and a session it names could be one of theirs.
fn origin(headers: &HeaderMap, principal: &Principal, agent: &str, writes: bool) -> Origin {
    let says = |name| match writes {
        true => says(headers, name).unwrap_or_default().to_owned(),
        false => String::new(),
    };
    let mut origin = Origin {
        node: principal.to_string(),
        agent: says(api::AGENT),
        project: says(api::PROJECT),
        session: says(api::SESSION),
    };
    if origin.agent.is_empty() {
        agent.clone_into(&mut origin.agent);
    }
    origin
}

fn denied(denied: Denied) -> Response {
    let status = StatusCode::from_u16(denied.status()).unwrap_or(StatusCode::FORBIDDEN);
    let mut response = (status, denied.to_string()).into_response();
    if denied == Denied::OffTailnet {
        let off = HeaderValue::from_static("1");
        response.headers_mut().insert(api::OFF_TAILNET, off);
    }
    if status == StatusCode::UNAUTHORIZED {
        let challenge = HeaderValue::from_static("Bearer");
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, challenge);
    }
    response
}

/// Who a browser is to the server and what it may do. It answers anyone, so a page knows
/// how to ask for a sign-in.
async fn hello(State(app): State<App>, parts: Parts) -> Response {
    let guest = meet(&parts, &app).await;
    let read = guest.may(Op::Read);
    let doors = app.gate.doors();
    let hello = api::Hello {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        reads: read.is_ok(),
        writes: guest.may(Op::Write).is_ok(),
        password: app.gate.takes_password(),
        doors: doors.map(|doors| api::DoorsAt {
            site: doors.addresses.site.clone(),
            tailnet: doors.addresses.tailnet.clone(),
        }),
        session: matches!(read, Ok(Principal::Session | Principal::Browser)),
        node: doors.is_some() && guest.node().is_ok(),
        refusal: read.err().map(|denied| denied.to_string()),
    };
    ([(header::CACHE_CONTROL, "no-store")], Json(hello)).into_response()
}

async fn login(
    State(app): State<App>,
    ConnectInfo(line): ConnectInfo<Line>,
    headers: HeaderMap,
    Json(login): Json<api::Login>,
) -> Response {
    let id = match app.gate.sign_in(login.password).await {
        Ok(id) => id,
        Err(SignIn::NoPassword) => {
            let text =
                "This memory server takes no password. Sign in with a token, or over its tailnet.";
            return (StatusCode::FORBIDDEN, text).into_response();
        }
        Err(SignIn::Wrong) => return (StatusCode::UNAUTHORIZED, "Wrong password.").into_response(),
        Err(SignIn::TooMany(wait)) => {
            let seconds = wait.as_secs().max(1);
            let text = format!("Too many wrong passwords. Try again in {seconds} seconds.");
            let retry = [(header::RETRY_AFTER, seconds.to_string())];
            return (StatusCode::TOO_MANY_REQUESTS, retry, text).into_response();
        }
        Err(SignIn::Broken(error)) => {
            eprintln!("mnemosyned: cannot sign in: {error}");
            let text = "The memory server failed while signing in. Its log says why.";
            return (StatusCode::INTERNAL_SERVER_ERROR, text).into_response();
        }
    };
    let cookie = cookie(line, &headers, &id, auth::LIFETIME.as_secs());
    ([(header::SET_COOKIE, cookie)], "Signed in.").into_response()
}

async fn logout(
    State(app): State<App>,
    ConnectInfo(line): ConnectInfo<Line>,
    headers: HeaderMap,
) -> Response {
    app.gate.sign_out(&headers).await;
    let gone = AppendHeaders([(header::SET_COOKIE, cookie(line, &headers, "", 0))]);
    let pass = app.gate.doors().map(|doors| doors::gone(doors));
    (gone, pass, "Signed out.").into_response()
}

/// The session cookie, `Secure` when the request came over https, to here or to a proxy in
/// front. Only the cookie's flags trust that header.
fn cookie(line: Line, headers: &HeaderMap, id: &str, seconds: u64) -> String {
    let proxied = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok());
    let https = line.tls || proxied.is_some_and(|proto| proto.trim().eq_ignore_ascii_case("https"));
    let secure = if https { "; Secure" } else { "" };
    format!(
        "{}={id}; Path=/; Max-Age={seconds}; HttpOnly; SameSite=Strict{secure}",
        auth::COOKIE
    )
}

/// Runs `op` on a thread that may block, and turns a failure into the response that says so.
async fn run<T: Send + 'static>(
    service: Arc<Service>,
    op: impl FnOnce(&Service) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Response> {
    let outcome = tokio::task::spawn_blocking(move || op(&service)).await;
    let failure = match outcome {
        Ok(Ok(value)) => return Ok(value),
        Ok(Err(failure)) => failure,
        Err(_) => {
            let text = "The memory server failed while answering. Its log says why.";
            return Err((StatusCode::INTERNAL_SERVER_ERROR, text).into_response());
        }
    };
    Err(match failure {
        Failure::Missing(text) => (StatusCode::NOT_FOUND, text),
        Failure::Refused(text) => (StatusCode::BAD_REQUEST, text),
        Failure::Store(error) => {
            eprintln!("mnemosyned: {error}");
            let text = format!("The memory server could not use its database: {error}");
            (StatusCode::INTERNAL_SERVER_ERROR, text)
        }
    }
    .into_response())
}

/// A bank's name from the path.
struct Bank(BankName);

impl FromRequestParts<App> for Bank {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Response> {
        let Path(bank) = Path::<String>::from_request_parts(parts, app)
            .await
            .map_err(IntoResponse::into_response)?;
        let refused = |error: api::BankNameError| {
            (StatusCode::BAD_REQUEST, error.to_string()).into_response()
        };
        bank.parse().map(Self).map_err(refused)
    }
}

type Answer = Result<Response, Response>;

fn text(reply: String) -> Response {
    reply.into_response()
}

async fn banks(State(s): Shared, Reader(..): Reader) -> Answer {
    let banks = run(s, |s| s.banks()).await?;
    Ok(Json(banks).into_response())
}

async fn create(State(s): Shared, Bank(bank): Bank, Writer(c): Writer) -> Answer {
    let (created, reply) = run(s, move |s| s.create(&bank, &c.voice)).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, reply).into_response())
}

async fn wake(
    State(s): Shared,
    Bank(bank): Bank,
    Query(query): Query<WakeQuery>,
    Reader(c, writes): Reader,
) -> Answer {
    let part = match (query.part, query.all, query.fit) {
        (part, false, None) => Part::Number(part.unwrap_or(1)),
        (None, true, None) => Part::All,
        (None, false, Some(bytes)) => Part::Fit(bytes),
        _ => {
            let text = "Ask for one part, for all of them or for a size, not for two of these.";
            return Err((StatusCode::BAD_REQUEST, text).into_response());
        }
    };
    run(s, move |s| s.wake(&bank, part, query.mark, &c, writes))
        .await
        .map(text)
}

async fn note(
    State(s): Shared,
    Bank(bank): Bank,
    Writer(c): Writer,
    Json(note): Json<api::Note>,
) -> Answer {
    run(s, move |s| s.note(&bank, &note, &c)).await.map(text)
}

async fn news(
    State(s): Shared,
    Bank(bank): Bank,
    Query(query): Query<api::NewsQuery>,
    Reader(c, _): Reader,
) -> Answer {
    run(s, move |s| s.news(&bank, query.since, &c))
        .await
        .map(text)
}

/// Hands out the next compression. That keeps it from others for a while, so it takes a header
/// no page can have a browser on the tailnet send.
async fn next_nap(
    State(s): Shared,
    Bank(bank): Bank,
    Writer(c): Writer,
    headers: HeaderMap,
) -> Answer {
    if !headers.contains_key(api::PROGRAM) {
        let text = format!(
            "Say what asks for a compression in a {} header.",
            api::PROGRAM
        );
        return Err((StatusCode::BAD_REQUEST, text).into_response());
    }
    run(s, move |s| s.next_nap(&bank, &c)).await.map(text)
}

async fn nap(
    State(s): Shared,
    Bank(bank): Bank,
    Writer(c): Writer,
    Json(nap): Json<api::Nap>,
) -> Answer {
    run(s, move |s| s.nap(&bank, &nap, &c)).await.map(text)
}

async fn zoom(
    State(s): Shared,
    Bank(bank): Bank,
    Query(query): Query<api::ZoomQuery>,
    Reader(c, _): Reader,
) -> Answer {
    run(s, move |s| s.zoom(&bank, &query.range, &c))
        .await
        .map(text)
}

async fn recall(
    State(s): Shared,
    Bank(bank): Bank,
    Reader(c, _): Reader,
    Json(search): Json<api::Search>,
) -> Answer {
    run(s, move |s| s.recall(&bank, &search, &c))
        .await
        .map(text)
}

async fn forget(
    State(s): Shared,
    Bank(bank): Bank,
    Writer(c): Writer,
    Json(forget): Json<api::Forget>,
) -> Answer {
    run(s, move |s| s.forget(&bank, &forget.block, &c))
        .await
        .map(text)
}

async fn config(State(s): Shared, Bank(bank): Bank, Reader(c, _): Reader) -> Answer {
    run(s, move |s| s.config(&bank, &[], &c)).await.map(text)
}

async fn configure(
    State(s): Shared,
    Bank(bank): Bank,
    Writer(c): Writer,
    Json(config): Json<api::Config>,
) -> Answer {
    run(s, move |s| s.config(&bank, &config.set, &c))
        .await
        .map(text)
}

async fn status(State(s): Shared, Bank(bank): Bank, Reader(c, _): Reader) -> Answer {
    run(s, move |s| s.status(&bank, &c)).await.map(text)
}

async fn rows(
    State(s): Shared,
    Bank(bank): Bank,
    Query(query): Query<api::After>,
    Reader(c, _): Reader,
) -> Answer {
    let rows = run(s, move |s| s.rows(&bank, query.after, &c.voice)).await?;
    Ok(([(header::CACHE_CONTROL, "no-store")], Json(rows)).into_response())
}

async fn import(
    State(s): Shared,
    Bank(bank): Bank,
    Writer(c): Writer,
    Json(rows): Json<Rows>,
) -> Answer {
    run(s, move |s| s.import(&bank, rows, &c)).await.map(text)
}
