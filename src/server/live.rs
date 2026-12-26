//! A bank as it changes: an event stream of the [`Rows`] written after the reader's mark. Each
//! event's id is the mark it reaches, so a browser that reconnects goes on from there. A stopping
//! server ends its streams.
//!
//! [`Rows`]: crate::api::Rows

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use futures_util::stream;

use super::{Bank, Reader, Shared, run};
use crate::api;

/// How often a quiet stream says it is alive, well under what proxies and phones give up after.
const HEARTBEAT: Duration = Duration::from_secs(20);

pub async fn live(
    State(service): Shared,
    Bank(bank): Bank,
    Query(query): Query<api::After>,
    headers: HeaderMap,
    Reader(caller, _): Reader,
) -> Result<Response, Response> {
    let resumed = headers
        .get("last-event-id")
        .and_then(|id| id.to_str().ok()?.parse().ok());
    let after = resumed.unwrap_or(query.after);
    let changes = service.changes();
    // a bank that is not there is refused before the stream starts
    let (name, voice) = (bank.clone(), caller.voice.clone());
    run(Arc::clone(&service), move |s| {
        s.rows(&name, u64::MAX, &voice)
    })
    .await?;

    let start = (after, true, changes);
    let events = stream::unfold(start, move |(after, mut first, mut changes)| {
        let (service, bank, voice) = (Arc::clone(&service), bank.clone(), caller.voice.clone());
        async move {
            loop {
                if !std::mem::take(&mut first) {
                    changes.changed().await.ok()?;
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
                    (rows.mark, false, changes),
                ));
            }
        }
    });
    let keep_alive = KeepAlive::new().interval(HEARTBEAT);
    Ok(Sse::new(events).keep_alive(keep_alive).into_response())
}
