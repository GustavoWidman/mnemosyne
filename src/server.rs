//! The HTTP face of [`Service`]; [`crate::api`] describes the routes.

use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::StatusCode;
use axum::http::request::Parts;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use tokio::net::TcpListener;

use crate::api::{self, BankName, Dump, WakeQuery};
use crate::core::Voice;
use crate::service::{Caller, Failure, Service};

/// The largest import body. An OptMem log of a million memories is about 300 MB of records,
/// and far less as JSON without the padding.
const IMPORT_BYTES: usize = 512 << 20;

/// The longest program name or source a client may send.
const HEADER_BYTES: usize = 256;

pub fn router(service: Arc<Service>) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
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
        .with_state(service)
}

/// Serves `service` on `listener` until `shutdown` resolves, then lets requests in flight
/// finish.
pub async fn serve(
    listener: TcpListener,
    service: Arc<Service>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(listener, router(service))
        .with_graceful_shutdown(shutdown)
        .await
}

type Shared = State<Arc<Service>>;

/// The caller, from the request headers. A missing or oversized header falls back to `mnem`
/// and `unknown`.
struct Asker(Caller);

impl<S: Send + Sync> FromRequestParts<S> for Asker {
    type Rejection = Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Infallible> {
        let header = |name: &str| {
            parts
                .headers
                .get(name)
                .and_then(|value| value.to_str().ok())
                .map(str::trim)
                .filter(|value| !value.is_empty() && value.len() <= HEADER_BYTES)
                .map(str::to_owned)
        };
        Ok(Self(Caller {
            voice: Voice::Cli {
                program: header(api::PROGRAM).unwrap_or_else(|| "mnem".to_owned()),
            },
            source: header(api::SOURCE).unwrap_or_else(|| "unknown".to_owned()),
        }))
    }
}

/// Runs `op` on a blocking thread, since every operation waits on SQLite.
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

async fn create(State(s): Shared, Path(bank): Path<String>, Asker(c): Asker) -> Answer {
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
    Asker(c): Asker,
) -> Answer {
    let part = query.part.unwrap_or(1);
    blocking(s, bank, move |s, b| s.wake(b, part, query.t, &c.voice))
        .await
        .map(text)
}

async fn note(
    State(s): Shared,
    Path(bank): Path<String>,
    Asker(c): Asker,
    Json(note): Json<api::Note>,
) -> Answer {
    blocking(s, bank, move |s, b| s.note(b, &note, &c))
        .await
        .map(text)
}

async fn next_nap(State(s): Shared, Path(bank): Path<String>, Asker(c): Asker) -> Answer {
    blocking(s, bank, move |s, b| s.next_nap(b, &c.voice))
        .await
        .map(text)
}

async fn nap(
    State(s): Shared,
    Path(bank): Path<String>,
    Asker(c): Asker,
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
    Asker(c): Asker,
) -> Answer {
    blocking(s, bank, move |s, b| s.zoom(b, &query.block, &c.voice))
        .await
        .map(text)
}

async fn recall(
    State(s): Shared,
    Path(bank): Path<String>,
    Query(query): Query<api::RecallQuery>,
    Asker(c): Asker,
) -> Answer {
    blocking(s, bank, move |s, b| s.recall(b, &query.pattern, &c.voice))
        .await
        .map(text)
}

async fn forget(
    State(s): Shared,
    Path(bank): Path<String>,
    Asker(c): Asker,
    Json(forget): Json<api::Forget>,
) -> Answer {
    blocking(s, bank, move |s, b| s.forget(b, &forget.block, &c.voice))
        .await
        .map(text)
}

async fn config(State(s): Shared, Path(bank): Path<String>, Asker(c): Asker) -> Answer {
    blocking(s, bank, move |s, b| s.config(b, &[], &c.voice))
        .await
        .map(text)
}

async fn configure(
    State(s): Shared,
    Path(bank): Path<String>,
    Asker(c): Asker,
    Json(config): Json<api::Config>,
) -> Answer {
    blocking(s, bank, move |s, b| s.config(b, &config.set, &c.voice))
        .await
        .map(text)
}

async fn import(
    State(s): Shared,
    Path(bank): Path<String>,
    Asker(c): Asker,
    Json(dump): Json<Dump>,
) -> Answer {
    blocking(s, bank, move |s, b| s.import(b, &dump, &c))
        .await
        .map(text)
}

async fn export(State(s): Shared, Path(bank): Path<String>, Asker(c): Asker) -> Answer {
    blocking(s, bank, move |s, b| s.export(b, &c.voice))
        .await
        .map(|dump| Json(dump).into_response())
}
