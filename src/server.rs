//! The HTTP face of [`Service`]; [`crate::api`] describes the routes. Every bank route reads
//! or writes, and [`Gate`] decides who may. The dashboard under `/dashboard` is a face of the
//! same service, for people, behind the same gate.

mod web;

use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{
    ConnectInfo, DefaultBodyLimit, FromRef, FromRequestParts, Path, Query, Request, State,
};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any_service, get, post, put};
use tokio::net::TcpListener;
use tokio::task::JoinSet;

use crate::api::{self, BankName, Dump, WakeQuery};
use crate::auth::{self, Denied, Gate, Op, Principal, SignIn};
use crate::core::{Part, Voice};
use crate::mcp::{self, Visit};
use crate::service::{Caller, Failure, Service};

const IMPORT_BYTES: usize = 512 << 20;

const HEADER_BYTES: usize = 256;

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

pub fn router(service: Arc<Service>, gate: Arc<Gate>) -> Router {
    let app = App { service, gate };
    let mcp = mcp::service(Arc::clone(&app.service));
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .route("/v1/banks/{bank}", put(create))
        .route("/v1/banks/{bank}/wake", get(wake))
        .route("/v1/banks/{bank}/notes", post(note))
        .route("/v1/banks/{bank}/nap", get(next_nap))
        .route("/v1/banks/{bank}/naps", post(nap))
        .route("/v1/banks/{bank}/zoom", get(zoom))
        .route("/v1/banks/{bank}/recall", get(recall))
        .route("/v1/banks/{bank}/forget", post(forget))
        .route("/v1/banks/{bank}/config", get(config).post(configure))
        .route(
            "/v1/banks/{bank}/import",
            post(import).layer(DefaultBodyLimit::max(IMPORT_BYTES)),
        )
        .route("/v1/banks/{bank}/export", get(export))
        .route(
            "/mcp/{bank}",
            any_service(mcp).layer(middleware::from_fn_with_state(app.clone(), visit)),
        )
        .merge(web::routes())
        .with_state(app)
}

/// Serves `service` on every one of `listeners` until `shutdown` resolves, then lets requests
/// in flight finish.
pub async fn serve(
    listeners: Vec<TcpListener>,
    service: Arc<Service>,
    gate: Arc<Gate>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    let app = router(service, gate).into_make_service_with_connect_info::<SocketAddr>();
    let (stop, stopped) = tokio::sync::watch::channel(());
    let mut servers = JoinSet::new();
    for listener in listeners {
        let mut stopped = stopped.clone();
        let shutdown = async move {
            let _ = stopped.changed().await;
        };
        servers.spawn(
            axum::serve(listener, app.clone())
                .with_graceful_shutdown(shutdown)
                .into_future(),
        );
    }
    tokio::spawn(async move {
        shutdown.await;
        let _ = stop.send(());
    });
    while let Some(served) = servers.join_next().await {
        served.map_err(std::io::Error::other)??;
    }
    Ok(())
}

type Shared = State<Arc<Service>>;

/// A caller let in to read, and whether it may also write.
struct Reader(Caller, bool);
/// A caller let in to write, which the store records as the source of what it writes.
struct Writer(Caller);

impl FromRequestParts<App> for Reader {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Response> {
        let (caller, principal) = admit(parts, app, Op::Read).await?;
        Ok(Self(caller, principal != Principal::Anyone))
    }
}

impl FromRequestParts<App> for Writer {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Response> {
        let (caller, _) = admit(parts, app, Op::Write).await?;
        Ok(Self(caller))
    }
}

fn peer(parts: &Parts) -> SocketAddr {
    parts
        .extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)), |info| info.0)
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
    let (from, headers) = (peer(&parts), &parts.headers);
    let (principal, write) = match app.gate.admit(from, headers, Op::Write).await {
        Ok(principal) => (principal, Ok(())),
        Err(refusal) => match app.gate.admit(from, headers, Op::Read).await {
            Ok(principal) => (principal, Err(refusal.to_string())),
            Err(refusal) => return denied(refusal),
        },
    };
    parts.extensions.insert(Visit {
        bank,
        principal,
        write,
    });
    next.run(Request::from_parts(parts, body)).await
}

async fn admit(parts: &Parts, app: &App, op: Op) -> Result<(Caller, Principal), Response> {
    let principal = check(parts, app, op).await.map_err(denied)?;
    let program = parts
        .headers
        .get(api::PROGRAM)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= HEADER_BYTES)
        .unwrap_or("mnem");
    let caller = Caller {
        voice: Voice::Cli {
            program: program.to_owned(),
        },
        source: principal.to_string(),
    };
    Ok((caller, principal))
}

/// Who the request is, if the gate lets it do `op`.
async fn check(parts: &Parts, app: &App, op: Op) -> Result<Principal, Denied> {
    app.gate.admit(peer(parts), &parts.headers, op).await
}

fn denied(denied: Denied) -> Response {
    let status = StatusCode::from_u16(denied.status()).unwrap_or(StatusCode::FORBIDDEN);
    let mut response = (status, denied.to_string()).into_response();
    if status == StatusCode::UNAUTHORIZED {
        let challenge = HeaderValue::from_static("Bearer");
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, challenge);
    }
    response
}

async fn login(
    State(app): State<App>,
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
    let cookie = cookie(&headers, &id, auth::LIFETIME.as_secs());
    ([(header::SET_COOKIE, cookie)], "Signed in.").into_response()
}

async fn logout(State(app): State<App>, headers: HeaderMap) -> Response {
    app.gate.sign_out(&headers);
    (
        [(header::SET_COOKIE, cookie(&headers, "", 0))],
        "Signed out.",
    )
        .into_response()
}

/// The session cookie, `Secure` when the request reached the proxy in front over https. Only
/// the cookie's flags trust that header: who the caller is never comes from it.
fn cookie(headers: &HeaderMap, id: &str, seconds: u64) -> String {
    let https = headers
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|proto| proto.trim().eq_ignore_ascii_case("https"));
    let secure = if https { "; Secure" } else { "" };
    format!(
        "{}={id}; Path=/; Max-Age={seconds}; HttpOnly; SameSite=Strict{secure}",
        auth::COOKIE
    )
}

async fn blocking<T: Send + 'static>(
    service: Arc<Service>,
    bank: String,
    op: impl FnOnce(&Service, &BankName) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Response> {
    let bank: BankName = bank
        .parse()
        .map_err(|error: api::BankNameError| (StatusCode::BAD_REQUEST, error.to_string()))
        .map_err(IntoResponse::into_response)?;
    let outcome = tokio::task::spawn_blocking(move || op(&service, &bank)).await;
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

type Answer = Result<Response, Response>;

fn text(reply: String) -> Response {
    reply.into_response()
}

async fn create(State(s): Shared, Path(bank): Path<String>, Writer(c): Writer) -> Answer {
    let (created, reply) = blocking(s, bank, move |s, b| s.create(b, &c.voice)).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, reply).into_response())
}

async fn wake(
    State(s): Shared,
    Path(bank): Path<String>,
    Query(query): Query<WakeQuery>,
    Reader(c, writes): Reader,
) -> Answer {
    let part = match (query.all, query.part) {
        (false, part) => Part::Number(part.unwrap_or(1)),
        (true, None) => Part::All,
        (true, Some(_)) => {
            let text = "Ask for one part or for all of them, not both.";
            return Err((StatusCode::BAD_REQUEST, text).into_response());
        }
    };
    blocking(s, bank, move |s, b| {
        s.wake(b, part, query.mark, &c.voice, writes)
    })
    .await
    .map(text)
}

async fn note(
    State(s): Shared,
    Path(bank): Path<String>,
    Writer(c): Writer,
    Json(note): Json<api::Note>,
) -> Answer {
    blocking(s, bank, move |s, b| s.note(b, &note, &c))
        .await
        .map(text)
}

async fn next_nap(State(s): Shared, Path(bank): Path<String>, Writer(c): Writer) -> Answer {
    blocking(s, bank, move |s, b| s.next_nap(b, &c.voice))
        .await
        .map(text)
}

async fn nap(
    State(s): Shared,
    Path(bank): Path<String>,
    Writer(c): Writer,
    Json(nap): Json<api::Nap>,
) -> Answer {
    blocking(s, bank, move |s, b| s.nap(b, &nap, &c))
        .await
        .map(text)
}

async fn zoom(
    State(s): Shared,
    Path(bank): Path<String>,
    Query(query): Query<api::ZoomQuery>,
    Reader(c, _): Reader,
) -> Answer {
    blocking(s, bank, move |s, b| s.zoom(b, &query.block, &c.voice))
        .await
        .map(text)
}

async fn recall(
    State(s): Shared,
    Path(bank): Path<String>,
    Query(query): Query<api::RecallQuery>,
    Reader(c, _): Reader,
) -> Answer {
    blocking(s, bank, move |s, b| s.recall(b, &query.pattern, &c.voice))
        .await
        .map(text)
}

async fn forget(
    State(s): Shared,
    Path(bank): Path<String>,
    Writer(c): Writer,
    Json(forget): Json<api::Forget>,
) -> Answer {
    blocking(s, bank, move |s, b| s.forget(b, &forget.block, &c.voice))
        .await
        .map(text)
}

async fn config(State(s): Shared, Path(bank): Path<String>, Reader(c, _): Reader) -> Answer {
    blocking(s, bank, move |s, b| s.config(b, &[], &c.voice))
        .await
        .map(text)
}

async fn configure(
    State(s): Shared,
    Path(bank): Path<String>,
    Writer(c): Writer,
    Json(config): Json<api::Config>,
) -> Answer {
    blocking(s, bank, move |s, b| s.config(b, &config.set, &c.voice))
        .await
        .map(text)
}

async fn import(
    State(s): Shared,
    Path(bank): Path<String>,
    Writer(c): Writer,
    Json(dump): Json<Dump>,
) -> Answer {
    blocking(s, bank, move |s, b| s.import(b, &dump, &c))
        .await
        .map(text)
}

async fn export(State(s): Shared, Path(bank): Path<String>, Writer(c): Writer) -> Answer {
    blocking(s, bank, move |s, b| s.export(b, &c.voice))
        .await
        .map(|dump| Json(dump).into_response())
}
