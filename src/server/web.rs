//! The dashboard: what every agent wrote, for the owner to read in a browser.
//!
//! Every page is a read at the gate, and forgetting a summary is the one write. Pages are HTML
//! rendered here, with the stylesheet and the script built into the binary and a
//! Content-Security-Policy that lets the page load nothing else. Memory text is written by
//! agents, so it is untrusted: maud escapes all of it.

mod page;

use std::sync::Arc;

use axum::Form;
use axum::Router;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use maud::Markup;
use serde::Deserialize;

use super::{App, check};
use crate::api::BankName;
use crate::auth::{Denied, Op, Principal};
use crate::core::{Block, Pattern, Voice};
use crate::service::{Failure, Service};

/// How many memories one page of the log shows.
const LOG_PAGE: usize = 50;
/// How many waiting blocks the compression page names.
const WAITING_SHOWN: usize = 64;
/// How many of the summaries a forget drops its confirmation lists.
const FORGETS_SHOWN: usize = 24;

const STYLE: &str = include_str!("web/style.css");
const SCRIPT: &str = include_str!("web/app.js");
const ICON: &str = include_str!("web/icon.svg");

const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; \
                      connect-src 'self'; form-action 'self'; base-uri 'none'; \
                      frame-ancestors 'none'";

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route("/", get(|| async { Redirect::to("/dashboard") }))
        .route("/dashboard", get(banks))
        .route("/dashboard/style.css", get(|| asset(STYLE, "text/css")))
        .route(
            "/dashboard/app.js",
            get(|| asset(SCRIPT, "text/javascript")),
        )
        .route("/dashboard/icon.svg", get(|| asset(ICON, "image/svg+xml")))
        .route("/dashboard/sign-in", get(sign_in))
        .route("/dashboard/banks/{bank}", get(tree))
        .route("/dashboard/banks/{bank}/halves", get(halves))
        .route("/dashboard/banks/{bank}/log", get(log))
        .route("/dashboard/banks/{bank}/compression", get(compression))
        .route("/dashboard/banks/{bank}/forget", get(confirm).post(forget))
}

/// Who is looking, as the gate let them in to read.
pub struct Viewer {
    pub principal: Principal,
    /// Whether the server takes a password, so a reader who may not write can sign in.
    pub signs_in: bool,
}

impl Viewer {
    pub fn writes(&self) -> bool {
        self.principal != Principal::Anyone
    }
}

impl FromRequestParts<App> for Viewer {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Response> {
        let signs_in = app.gate.takes_password();
        match check(parts, app, Op::Read).await {
            Ok(principal) => Ok(Self {
                principal,
                signs_in,
            }),
            Err(denied) => Err(refused(&denied, signs_in)),
        }
    }
}

/// A caller the gate lets write, from a page of this dashboard.
struct Editor;

impl FromRequestParts<App> for Editor {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Response> {
        if !same_origin(&parts.headers) {
            let markup = page::problem(
                None,
                "Not from this dashboard",
                "This write came from another site, so it was refused. Use the dashboard's own \
                 button.",
            );
            return Err(html(StatusCode::FORBIDDEN, markup));
        }
        let signs_in = app.gate.takes_password();
        match check(parts, app, Op::Write).await {
            Ok(_) => Ok(Self),
            Err(denied) => Err(refused(&denied, signs_in)),
        }
    }
}

/// Whether a write came from a page this server rendered. The session cookie is
/// `SameSite=Strict`, but a tailnet node is let in by its address alone, so a form on another
/// site could otherwise write as it.
fn same_origin(headers: &HeaderMap) -> bool {
    let text = |name| {
        headers
            .get(name)
            .and_then(|value: &HeaderValue| value.to_str().ok())
    };
    if let Some(site) = text("sec-fetch-site") {
        return site == "same-origin";
    }
    let Some((_, origin)) = text("origin").and_then(|origin| origin.split_once("://")) else {
        return false;
    };
    [text("x-forwarded-host"), text("host")]
        .into_iter()
        .flatten()
        .any(|host| host.eq_ignore_ascii_case(origin))
}

fn refused(denied: &Denied, signs_in: bool) -> Response {
    let status = StatusCode::from_u16(denied.status()).unwrap_or(StatusCode::FORBIDDEN);
    let markup = match denied {
        Denied::NoCredential | Denied::WrongToken => page::sign_in(signs_in),
        Denied::OffTailnet => page::problem(
            None,
            "Tailnet only",
            "This memory server answers only its tailnet. Open the dashboard over tailscale.",
        ),
        Denied::NotGranted(node) => page::problem(
            None,
            "Not granted",
            &format!("The tailnet policy does not grant {node} this memory server's capability."),
        ),
    };
    html(status, markup)
}

/// A page, with the headers that keep it from loading anything from elsewhere or being framed.
fn html(status: StatusCode, markup: Markup) -> Response {
    let mut response = (status, markup.into_string()).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    secure(headers);
    response
}

fn secure(headers: &mut HeaderMap) {
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(POLICY),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
}

async fn asset(body: &'static str, kind: &'static str) -> Response {
    let mut response = body.into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    secure(headers);
    response
}

/// The voice refusals from the service speak in. The dashboard shows few of them, and those
/// name the command an agent would run.
fn voice() -> Voice {
    Voice::Cli {
        program: "mnem".to_owned(),
    }
}

/// Runs `op` on the service off the async threads, turning a failure into a page.
async fn read<T: Send + 'static>(
    app: &App,
    viewer: &Viewer,
    op: impl FnOnce(&Service) -> Result<T, Failure> + Send + 'static,
) -> Result<T, Response> {
    let service = Arc::clone(&app.service);
    let failure = match tokio::task::spawn_blocking(move || op(&service)).await {
        Ok(Ok(value)) => return Ok(value),
        Ok(Err(failure)) => failure,
        Err(_) => {
            let text = "The memory server failed while answering. Its log says why.";
            let markup = page::problem(Some(viewer), "Something broke", text);
            return Err(html(StatusCode::INTERNAL_SERVER_ERROR, markup));
        }
    };
    Err(match failure {
        Failure::Missing(_) => html(
            StatusCode::NOT_FOUND,
            page::problem(
                Some(viewer),
                "No such bank",
                "No bank has that name. An agent creates one with mnem init.",
            ),
        ),
        Failure::Refused(text) => html(
            StatusCode::BAD_REQUEST,
            page::problem(Some(viewer), "Not here", &text),
        ),
        Failure::Store(error) => {
            eprintln!("mnemosyned: {error}");
            let text = format!("The memory server could not use its database: {error}");
            let markup = page::problem(Some(viewer), "Something broke", &text);
            html(StatusCode::INTERNAL_SERVER_ERROR, markup)
        }
    })
}

fn bank(name: &str, viewer: &Viewer) -> Result<BankName, Response> {
    name.parse().map_err(|error: crate::api::BankNameError| {
        let markup = page::problem(Some(viewer), "No such bank", &error.to_string());
        html(StatusCode::NOT_FOUND, markup)
    })
}

type Answer = Result<Response, Response>;

async fn banks(State(app): State<App>, viewer: Viewer) -> Answer {
    let overviews = read(&app, &viewer, |s| s.overviews()).await?;
    Ok(html(StatusCode::OK, page::banks(&viewer, &overviews)))
}

async fn sign_in(State(app): State<App>) -> Response {
    html(StatusCode::OK, page::sign_in(app.gate.takes_password()))
}

#[derive(Deserialize)]
struct Forgot {
    forgot: Option<String>,
    gone: Option<u64>,
}

async fn tree(
    State(app): State<App>,
    Path(name): Path<String>,
    Query(forgot): Query<Forgot>,
    viewer: Viewer,
) -> Answer {
    let bank = bank(&name, &viewer)?;
    let at = bank.clone();
    let (overview, lines) = read(&app, &viewer, move |s| {
        Ok((s.overview(&at, &voice())?, s.tree(&at, &voice())?))
    })
    .await?;
    let notice = forgot
        .forgot
        .and_then(|block| block.parse::<Block>().ok())
        .zip(forgot.gone);
    let markup = page::tree(&viewer, &overview, &lines, notice);
    Ok(html(StatusCode::OK, markup))
}

#[derive(Deserialize)]
struct Of {
    block: String,
}

async fn halves(
    State(app): State<App>,
    Path(name): Path<String>,
    Query(of): Query<Of>,
    viewer: Viewer,
) -> Answer {
    let bank = bank(&name, &viewer)?;
    let at = bank.clone();
    let lines = read(&app, &viewer, move |s| s.halves(&at, &of.block, &voice())).await?;
    Ok(html(StatusCode::OK, page::lines(&viewer, &bank, &lines)))
}

#[derive(Deserialize)]
struct Filter {
    pattern: Option<String>,
    source: Option<String>,
    page: Option<u64>,
}

async fn log(
    State(app): State<App>,
    Path(name): Path<String>,
    Query(filter): Query<Filter>,
    viewer: Viewer,
) -> Answer {
    let bank = bank(&name, &viewer)?;
    let typed = filter.pattern.filter(|p| !p.trim().is_empty());
    let source = filter.source.filter(|s| !s.is_empty());
    let pattern = typed.as_deref().map(str::parse::<Pattern>).transpose();
    let number = filter.page.unwrap_or(1).max(1);
    let (at, of) = (bank.clone(), source.clone());
    let compiled = pattern.as_ref().ok().cloned().flatten();
    let skip = (number - 1) * LOG_PAGE as u64;
    let (overview, log) = read(&app, &viewer, move |s| {
        let log = s.log(
            &at,
            compiled.as_ref(),
            of.as_deref(),
            (skip, LOG_PAGE),
            &voice(),
        )?;
        Ok((s.overview(&at, &voice())?, log))
    })
    .await?;
    let query = page::LogQuery {
        pattern: typed.as_deref(),
        source: source.as_deref(),
        page: number,
        per_page: LOG_PAGE as u64,
        error: pattern.as_ref().err().map(|error| error.to_string()),
    };
    let status = match query.error {
        Some(_) => StatusCode::BAD_REQUEST,
        None => StatusCode::OK,
    };
    Ok(html(status, page::log(&viewer, &overview, &log, &query)))
}

async fn compression(State(app): State<App>, Path(name): Path<String>, viewer: Viewer) -> Answer {
    let bank = bank(&name, &viewer)?;
    let (overview, compression) = read(&app, &viewer, move |s| {
        let compression = s.compression(&bank, WAITING_SHOWN, &voice())?;
        Ok((s.overview(&bank, &voice())?, compression))
    })
    .await?;
    let markup = page::compression(&viewer, &overview, &compression);
    Ok(html(StatusCode::OK, markup))
}

async fn confirm(
    State(app): State<App>,
    Path(name): Path<String>,
    Query(of): Query<Of>,
    viewer: Viewer,
) -> Answer {
    let bank = bank(&name, &viewer)?;
    let at = bank.clone();
    let (overview, forgets) = read(&app, &viewer, move |s| {
        Ok((
            s.overview(&at, &voice())?,
            s.forgets(&at, &of.block, &voice())?,
        ))
    })
    .await?;
    if forgets.is_empty() {
        let text = "That block has no summary, so there is nothing to forget.";
        let markup = page::problem(Some(&viewer), "Nothing to forget", text);
        return Err(html(StatusCode::NOT_FOUND, markup));
    }
    let markup = page::confirm(&viewer, &overview, &forgets, FORGETS_SHOWN);
    Ok(html(StatusCode::OK, markup))
}

async fn forget(
    State(app): State<App>,
    Path(name): Path<String>,
    _: Editor,
    viewer: Viewer,
    Form(of): Form<Of>,
) -> Answer {
    let bank = bank(&name, &viewer)?;
    let at = bank.clone();
    let (block, gone) = read(&app, &viewer, move |s| {
        s.forgotten(&at, &of.block, &voice())
    })
    .await?;
    if gone == 0 {
        let text = "That block has no summary, so there is nothing to forget.";
        let markup = page::problem(Some(&viewer), "Nothing to forget", text);
        return Err(html(StatusCode::NOT_FOUND, markup));
    }
    let to = format!("/dashboard/banks/{bank}?forgot={block}&gone={gone}");
    Ok(Redirect::to(&to).into_response())
}
