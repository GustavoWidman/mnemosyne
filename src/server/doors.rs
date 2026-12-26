//! The routes of the [doors](crate::auth::doors). Anyone reaches the ones a browser or an app
//! starts at and comes back to. The ones that let somebody in, and say who is in, answer a
//! tailnet node alone: they take their orders as JSON, which no other site's page may send.

use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, RawQuery, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{AppendHeaders, IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Form, Json, Router};
use serde::Deserialize;
use serde_json::json;

use super::{App, Shared, denied, peer, run};
use crate::api::{self, BankName};
use crate::auth::doors::{self, Ask, Doors, Promise};
use crate::auth::passes::{ACCESS, BROWSER, Holder, Keys, Passes};
use crate::auth::{bearer, cookie};
use crate::clock;

const READ: &str = "read";
const READ_AND_WRITE: &str = "read write";

/// How long a browser may take from the site to the tailnet and back, in seconds.
const ENTER_SECONDS: i64 = 5 * 60;

const FORM_BYTES: usize = 16 << 10;

pub fn routes() -> Router<App> {
    let lost = || async { StatusCode::NOT_FOUND };
    Router::new()
        .route("/auth/enter", get(enter))
        .route("/auth/pass", get(pass))
        .route("/auth/return", get(come_back))
        .route("/auth/connect", get(asked).post(answer))
        .route("/auth/passes", get(passes))
        .route("/auth/passes/{id}", delete(end))
        .route("/oauth/authorize", get(authorize))
        .route(
            "/oauth/token",
            post(token).layer(DefaultBodyLimit::max(FORM_BYTES)),
        )
        .route("/.well-known/oauth-authorization-server", get(issuer))
        .route(
            "/.well-known/oauth-protected-resource/mcp/{bank}",
            get(resource),
        )
        // a client takes whatever is here for metadata, the dashboard's page included
        .route("/.well-known/{*path}", any(lost))
        .route("/auth/{*path}", any(lost))
        .route("/oauth/{*path}", any(lost))
}

/// The doors, on a server that has them. Without, their routes are not there.
struct Open(Arc<Doors>);

impl FromRequestParts<App> for Open {
    type Rejection = StatusCode;

    async fn from_request_parts(_: &mut Parts, app: &App) -> Result<Self, StatusCode> {
        let doors = app.gate.doors().ok_or(StatusCode::NOT_FOUND)?;
        Ok(Self(Arc::clone(doors)))
    }
}

/// The tailnet node a request comes from. Nobody else gets past it.
struct Node(String);

impl FromRequestParts<App> for Node {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Response> {
        let guest = app.gate.meet(peer(parts), &parts.headers, None).await;
        guest
            .node()
            .map(|node| Self(node.to_owned()))
            .map_err(denied)
    }
}

/// Sends a browser from the site to the tailnet for a pass, with the secret its code will be
/// good with left behind in a cookie.
async fn enter(Open(doors): Open) -> Response {
    let secret = match doors::secret() {
        Ok(secret) => secret,
        Err(error) => return broken(&error),
    };
    let to = format!(
        "{}/auth/pass?challenge={}",
        doors.addresses.tailnet,
        doors::challenge(&secret)
    );
    let kept = bake(&doors, doors::ENTER, &secret, ENTER_SECONDS, "Lax");
    (kept, go(&to)).into_response()
}

#[derive(Deserialize)]
struct Challenge {
    challenge: String,
}

/// Lets the browser of a tailnet node in, and sends it back to the site with the code for it.
async fn pass(Open(doors): Open, Node(node): Node, Query(asked): Query<Challenge>) -> Response {
    if !doors::hashed(&asked.challenge) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    match doors.promise(Promise::Browser { node }, asked.challenge) {
        Ok(code) => go(&format!("{}/auth/return?code={code}", doors.addresses.site)),
        Err(error) => broken(&error),
    }
}

#[derive(Deserialize)]
struct Code {
    #[serde(default)]
    code: String,
}

/// Gives a browser back from the tailnet its pass. One that took too long is back where it
/// started, and can sign in again from there.
async fn come_back(Open(doors): Open, headers: HeaderMap, Query(back): Query<Code>) -> Response {
    let home = go(&format!("{}/", doors.addresses.site));
    let secret = cookie(&headers, &doors.addresses.cookie(doors::ENTER));
    let promise = secret.and_then(|secret| doors.redeem(&back.code, secret));
    let Some(Promise::Browser { node }) = promise else {
        eprintln!("mnemosyned: a browser came back from the tailnet too late or with no cookie");
        return home;
    };
    let by = node.clone();
    match store(&doors, move |passes| passes.browser(&by, clock::now())).await {
        Ok(key) => {
            eprintln!("mnemosyned: {node} signed a browser in");
            let pass = bake(&doors, doors::PASS, &key, BROWSER / 1000, "Strict");
            let spent = bake(&doors, doors::ENTER, "", 0, "Lax");
            (pass, spent, home).into_response()
        }
        Err(response) => response,
    }
}

/// Where an app sends someone to connect it. The site's page takes over from here.
async fn authorize(
    Open(doors): Open,
    Query(ask): Query<Ask>,
    RawQuery(query): RawQuery,
) -> Response {
    match doors.read(&ask) {
        Ok(_) => go(&format!(
            "{}/-/connect?{}",
            doors.addresses.site,
            query.unwrap_or_default()
        )),
        Err(error) => (StatusCode::BAD_REQUEST, error).into_response(),
    }
}

/// What the page asks someone about an app, and whether they are the one to answer.
async fn asked(
    State(app): State<App>,
    Open(doors): Open,
    Query(ask): Query<Ask>,
    parts: Parts,
) -> Result<Response, Response> {
    let asked = doors
        .read(&ask)
        .map_err(|error| (StatusCode::BAD_REQUEST, error).into_response())?;
    let guest = app.gate.meet(peer(&parts), &parts.headers, None).await;
    let node = guest.node().ok().map(str::to_owned);
    if node.is_some() {
        there(Arc::clone(&app.service), &asked.bank).await?;
    }
    let asked = api::Asked {
        app: asked.app.name.to_owned(),
        host: asked.app.host().to_owned(),
        bank: asked.bank.to_string(),
        node,
        tailnet: doors.addresses.tailnet.clone(),
    };
    Ok(fresh(Json(asked)))
}

/// Takes a node's answer to an app, and says where its browser goes with it.
async fn answer(
    State(service): Shared,
    Open(doors): Open,
    Node(node): Node,
    Json(answer): Json<api::Answer>,
) -> Result<Response, Response> {
    let asked = doors
        .read(&answer.ask)
        .map_err(|error| (StatusCode::BAD_REQUEST, error).into_response())?;
    let to = match answer.allow {
        None => {
            eprintln!("mnemosyned: {node} turned {} away", asked.app.name);
            doors.refuse(&asked)
        }
        Some(may) => {
            there(service, &asked.bank).await?;
            let writes = may == api::May::Write;
            let does = if writes { "read and write" } else { "read" };
            eprintln!(
                "mnemosyned: {node} let {} in to {does} {}",
                asked.app.name, asked.bank
            );
            doors
                .allow(asked, writes, node)
                .map_err(|error| broken(&error))?
        }
    };
    Ok(fresh(Json(api::Go { to })))
}

/// Refuses a bank that is not there, which an app would otherwise be let in to for nothing.
async fn there(service: Arc<crate::service::Service>, bank: &BankName) -> Result<(), Response> {
    let banks = run(service, |s| s.banks()).await?;
    match banks.iter().any(|row| row.name == bank.as_str()) {
        true => Ok(()),
        false => {
            let text = format!("There is no memory called {bank} here.");
            Err((StatusCode::NOT_FOUND, text).into_response())
        }
    }
}

async fn passes(Open(doors): Open, Node(_): Node) -> Result<Response, Response> {
    let list = store(&doors, |passes| passes.list(clock::now())).await?;
    let rows: Vec<api::PassRow> = list
        .into_iter()
        .map(|pass| {
            let (app, bank, writes) = match pass.holder {
                Holder::Browser => (None, None, false),
                Holder::App { name, bank, writes } => (Some(name), Some(bank.to_string()), writes),
            };
            api::PassRow {
                id: pass.id,
                app,
                bank,
                writes,
                node: pass.node,
                made: pass.made,
                seen: pass.seen,
                ends: pass.ends,
            }
        })
        .collect();
    Ok(fresh(Json(rows)))
}

async fn end(
    Open(doors): Open,
    Node(node): Node,
    Path(id): Path<i64>,
) -> Result<StatusCode, Response> {
    match store(&doors, move |passes| passes.end(id)).await? {
        true => {
            eprintln!("mnemosyned: {node} ended pass {id}");
            Ok(StatusCode::NO_CONTENT)
        }
        false => Ok(StatusCode::NOT_FOUND),
    }
}

/// OAuth authorization server metadata, RFC 8414.
async fn issuer(Open(doors): Open) -> Response {
    let apps = &doors.addresses.apps;
    Json(json!({
        "issuer": apps,
        "authorization_endpoint": format!("{apps}/oauth/authorize"),
        "token_endpoint": format!("{apps}/oauth/token"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": [READ, "write"],
        "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    }))
    .into_response()
}

/// OAuth protected resource metadata, RFC 9728.
async fn resource(Open(doors): Open, Path(bank): Path<String>) -> Result<Response, StatusCode> {
    let bank: BankName = bank.parse().map_err(|_| StatusCode::NOT_FOUND)?;
    let metadata = json!({
        "resource": doors.addresses.resource(&bank),
        "resource_name": "mnemosyne",
        "authorization_servers": [doors.addresses.apps],
        "scopes_supported": [READ, "write"],
        "bearer_methods_supported": ["header"],
    });
    Ok(Json(metadata).into_response())
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Trade {
    grant_type: String,
    client_id: String,
    code: String,
    code_verifier: String,
    redirect_uri: Option<String>,
    resource: Option<String>,
    refresh_token: String,
}

/// Trades an app's code or its refresh token for the next pair of tokens.
async fn token(Open(doors): Open, Form(trade): Form<Trade>) -> Response {
    let Some(app) = doors.app(&trade.client_id) else {
        return refused("invalid_client", "This server does not know the client.");
    };
    let traded = match trade.grant_type.as_str() {
        "authorization_code" => {
            let promise = doors.redeem(&trade.code, &trade.code_verifier);
            let Some(Promise::App {
                app: own,
                bank,
                writes,
                node,
            }) = promise
            else {
                return refused("invalid_grant", "The code is spent, too old or not yours.");
            };
            let other = |given: &Option<String>, own: &str| {
                given.as_ref().is_some_and(|given| given != own)
            };
            if own != app || other(&trade.redirect_uri, app.back) {
                return refused("invalid_grant", "The code was given to someone else.");
            }
            if other(&trade.resource, &doors.addresses.resource(&bank)) {
                return refused("invalid_target", "The code is for another memory.");
            }
            store(&doors, move |passes| {
                let keys = passes.app(app.name, &bank, writes, &node, clock::now())?;
                Ok(Some((writes, keys)))
            })
            .await
        }
        "refresh_token" => {
            store(&doors, move |passes| {
                let traded = passes.trade(&trade.refresh_token, app.name, clock::now())?;
                Ok(traded.map(|(pass, keys)| {
                    let writes = matches!(pass.holder, Holder::App { writes: true, .. });
                    (writes, keys)
                }))
            })
            .await
        }
        _ => {
            let text = "Trade an authorization_code or a refresh_token.";
            return refused("unsupported_grant_type", text);
        }
    };
    match traded {
        Ok(Some((writes, Keys { access, refresh }))) => fresh(Json(json!({
            "access_token": access,
            "token_type": "Bearer",
            "expires_in": ACCESS / 1000,
            "refresh_token": refresh,
            "scope": if writes { READ_AND_WRITE } else { READ },
        }))),
        Ok(None) => refused(
            "invalid_grant",
            "The refresh token is spent, too old or ended.",
        ),
        Err(response) => response,
    }
}

/// An OAuth error, RFC 6749 section 5.2.
fn refused(error: &str, description: &str) -> Response {
    let body = Json(json!({ "error": error, "error_description": description }));
    (StatusCode::BAD_REQUEST, fresh(body)).into_response()
}

/// Turns a refusal at `/mcp/{bank}` into the one that shows an app the way to a pass: where it
/// reads whom to ask, and whether what it brought is no longer good.
pub fn signpost(
    doors: &Doors,
    bank: &BankName,
    headers: &HeaderMap,
    mut refusal: Response,
) -> Response {
    let mut challenge = format!(
        "Bearer resource_metadata=\"{}\", scope=\"{READ_AND_WRITE}\"",
        doors.addresses.metadata(bank)
    );
    if bearer(headers).is_some() {
        challenge.push_str(", error=\"invalid_token\"");
    }
    *refusal.status_mut() = StatusCode::UNAUTHORIZED;
    if let Ok(challenge) = HeaderValue::from_str(&challenge) {
        refusal
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, challenge);
    }
    refusal
}

/// Runs `op` on the passes, on a thread that may block.
async fn store<T: Send + 'static>(
    doors: &Arc<Doors>,
    op: impl FnOnce(&Passes) -> rusqlite::Result<T> + Send + 'static,
) -> Result<T, Response> {
    let doors = Arc::clone(doors);
    match tokio::task::spawn_blocking(move || op(&doors.passes)).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(broken(&error.to_string())),
        Err(error) => Err(broken(&error.to_string())),
    }
}

fn broken(error: &str) -> Response {
    eprintln!("mnemosyned: cannot let anyone in: {error}");
    let text = "The memory server failed while letting you in. Its log says why.";
    (StatusCode::INTERNAL_SERVER_ERROR, text).into_response()
}

fn go(to: &str) -> Response {
    let to = [(header::LOCATION, to.to_owned())];
    (StatusCode::SEE_OTHER, to, fresh(())).into_response()
}

fn fresh(answer: impl IntoResponse) -> Response {
    ([(header::CACHE_CONTROL, "no-store")], answer).into_response()
}

/// What makes a browser forget its pass.
pub fn gone(doors: &Doors) -> AppendHeaders<[(HeaderName, String); 1]> {
    bake(doors, doors::PASS, "", 0, "Strict")
}

/// A cookie of the site's, for its server alone to read.
fn bake(
    doors: &Doors,
    name: &str,
    value: &str,
    seconds: i64,
    same_site: &str,
) -> AppendHeaders<[(HeaderName, String); 1]> {
    let name = doors.addresses.cookie(name);
    let secure = match name.starts_with("__Host-") {
        true => "; Secure",
        false => "",
    };
    let cookie = format!(
        "{name}={value}; Path=/; Max-Age={seconds}; HttpOnly; SameSite={same_site}{secure}"
    );
    AppendHeaders([(header::SET_COOKIE, cookie)])
}
