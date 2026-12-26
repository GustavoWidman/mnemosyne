//! A bank as it changes: an event stream of the [`Rows`] written after the reader's mark. Each
//! event's id is the mark it reaches, so a browser that reconnects goes on from there. A stopping
//! server ends its streams, and one that a session or a pass opened ends soon after it does.
//!
//! [`Rows`]: crate::api::Rows

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::request::Parts;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use tokio::time::{Instant, sleep_until};

use super::{App, Bank, caller, denied, meet, run};
use crate::api;
use crate::auth::{Op, Principal};

/// How often a quiet stream says it is alive, well under what proxies and phones give up after.
const HEARTBEAT: Duration = Duration::from_secs(20);

/// How often a reader let in by a session or a pass has it looked at again.
const RECHECK: Duration = Duration::from_secs(60);

pub async fn live(
    State(app): State<App>,
    Bank(bank): Bank,
    Query(query): Query<api::After>,
    parts: Parts,
) -> Result<Response, Response> {
    let principal = meet(&parts, &app).await.may(Op::Read).map_err(denied)?;
    let leaves = matches!(principal, Principal::Session | Principal::Browser);
    let voice = caller(&parts, &principal, false).voice;
    let service = Arc::clone(&app.service);
    let resumed = parts
        .headers
        .get("last-event-id")
        .and_then(|id| id.to_str().ok()?.parse().ok());
    let after = resumed.unwrap_or(query.after);
    let changes = service.changes();
    // a bank that is not there is refused before the stream starts
    let (name, says) = (bank.clone(), voice.clone());
    run(Arc::clone(&service), move |s| {
        s.rows(&name, u64::MAX, &says)
    })
    .await?;

    let door = Arc::new((app, parts));
    let start = (after, true, changes, Instant::now() + RECHECK);
    let events = stream::unfold(start, move |(after, mut first, mut changes, mut check)| {
        let (service, bank, voice) = (Arc::clone(&service), bank.clone(), voice.clone());
        let door = Arc::clone(&door);
        async move {
            loop {
                if !std::mem::take(&mut first) {
                    tokio::select! {
                        changed = changes.changed() => changed.ok()?,
                        () = sleep_until(check), if leaves => {
                            let (app, parts) = &*door;
                            meet(parts, app).await.may(Op::Read).ok()?;
                            check = Instant::now() + RECHECK;
                            continue;
                        }
                    }
                }
                if *changes.borrow_and_update() {
                    return None;
                }
                let (name, voice) = (bank.clone(), voice.clone());
                let rows = run(Arc::clone(&service), move |s| s.rows(&name, after, &voice));
                let rows = rows.await.ok()?;
                if rows.mark == after {
                    continue;
                }
                let event = Event::default().id(rows.mark.to_string()).json_data(&rows);
                return Some((
                    Ok::<_, Infallible>(event.ok()?),
                    (rows.mark, false, changes, check),
                ));
            }
        }
    });
    let keep_alive = KeepAlive::new().interval(HEARTBEAT);
    Ok(Sse::new(events).keep_alive(keep_alive).into_response())
}
