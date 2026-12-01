//! Every page of the dashboard as markup. maud escapes every value spliced in, so memory text,
//! sources and queries render as text, never as markup.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, SecondsFormat};
use maud::{DOCTYPE, Markup, html};

use super::Viewer;
use crate::api::BankName;
use crate::auth::Principal;
use crate::core::{Block, Line};
use crate::service::{Compression, Log, Overview, Shown};

const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Memory,
    Log,
    Compression,
}

impl Tab {
    const ALL: [Tab; 3] = [Tab::Memory, Tab::Log, Tab::Compression];

    fn name(self) -> &'static str {
        match self {
            Self::Memory => "Memory",
            Self::Log => "Log",
            Self::Compression => "Compression",
        }
    }

    fn href(self, bank: &str) -> String {
        match self {
            Self::Memory => format!("/dashboard/banks/{bank}"),
            Self::Log => format!("/dashboard/banks/{bank}/log"),
            Self::Compression => format!("/dashboard/banks/{bank}/compression"),
        }
    }
}

/// What the log page was asked for.
pub struct LogQuery<'a> {
    pub pattern: Option<&'a str>,
    pub source: Option<&'a str>,
    pub page: u64,
    pub per_page: u64,
    /// Why the pattern is not a regex, when it is not.
    pub error: Option<String>,
}

fn layout(title: &str, viewer: Option<&Viewer>, bank: Option<&str>, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="en" {
            head {
                meta charset="utf-8";
                meta name="viewport" content="width=device-width, initial-scale=1";
                meta name="color-scheme" content="light dark";
                title { (title) " · mnemosyne" }
                link rel="stylesheet" href={ "/dashboard/style.css?v=" (VERSION) };
                link rel="icon" href={ "/dashboard/icon.svg?v=" (VERSION) } type="image/svg+xml";
                script src={ "/dashboard/app.js?v=" (VERSION) } defer {}
            }
            body {
                header.top { div.strip {
                    nav.crumbs aria-label="Where you are" {
                        a.brand href="/dashboard" { "mnemosyne" }
                        @if let Some(bank) = bank {
                            span.sep aria-hidden="true" { "/" }
                            a href={ "/dashboard/banks/" (bank) } { (bank) }
                        }
                    }
                    @if let Some(viewer) = viewer {
                        (who(viewer))
                    }
                } }
                main { (body) }
            }
        }
    }
}

fn who(viewer: &Viewer) -> Markup {
    html! {
        div.who {
            @match &viewer.principal {
                Principal::Node(node) => {
                    span.badge { "tailnet" }
                    span.name { (node) }
                }
                Principal::Token(name) => {
                    span.badge { "token" }
                    span.name { (name) }
                }
                Principal::Session => {
                    span.name { "Signed in" }
                    button.link type="button" data-sign-out { "Sign out" }
                }
                Principal::Anyone => {
                    span.name.muted { "Reading as anyone" }
                    @if viewer.signs_in {
                        a href="/dashboard/sign-in" { "Sign in" }
                    }
                }
            }
        }
    }
}

pub fn sign_in(signs_in: bool) -> Markup {
    let body = html! {
        section.card.narrow {
            h1 { "Sign in" }
            @if signs_in {
                form #sign-in {
                    label for="password" { "Password" }
                    input #password type="password" name="password" autocomplete="current-password" required autofocus;
                    p.error role="alert" hidden {}
                    button.primary type="submit" { "Sign in" }
                }
            } @else {
                p {
                    "This memory server takes tokens, not a password, so a browser cannot sign \
                     in. Set a password with --password-hash-file, or open the dashboard over \
                     the tailnet."
                }
            }
        }
    };
    layout("Sign in", None, None, body)
}

pub fn problem(viewer: Option<&Viewer>, title: &str, text: &str) -> Markup {
    let body = html! {
        section.card.narrow {
            h1 { (title) }
            p { (text) }
            p { a href="/dashboard" { "All banks" } }
        }
    };
    layout(title, viewer, None, body)
}

pub fn banks(viewer: &Viewer, overviews: &[Overview]) -> Markup {
    let body = html! {
        h1 { "Banks" }
        @if overviews.is_empty() {
            p.empty { "No banks yet. An agent creates one with " code { "mnem init" } "." }
        } @else {
            div.banks role="table" aria-label="Banks" {
                div.bank.head role="row" {
                    span role="columnheader" { "Bank" }
                    span.num role="columnheader" { "Memories" }
                    span.num role="columnheader" { "Summaries" }
                    span.num role="columnheader" { "Waiting" }
                    span role="columnheader" { "Last write" }
                }
                @for bank in overviews {
                    a.bank role="row" href={ "/dashboard/banks/" (bank.name) } {
                        span.name role="cell" { (bank.name) }
                        span.num role="cell" data-label="memories" { (count(bank.memories)) }
                        span.num role="cell" data-label="summaries" { (count(bank.summaries)) }
                        span.num.waiting[bank.pending > 0] role="cell" data-label="waiting" {
                            (count(bank.pending))
                        }
                        span.last role="cell" {
                            @match &bank.last {
                                Some(last) => { (time(last.at, true)) " by " span.source { (last.source) } }
                                None => span.muted { "never" },
                            }
                        }
                    }
                }
            }
        }
    };
    layout("Banks", Some(viewer), None, body)
}

fn head(overview: &Overview, tab: Tab) -> Markup {
    let bank = overview.name.as_str();
    html! {
        div.bank-head {
            h1 { (bank) }
            dl.stats {
                div { dt { "Memories" } dd { (count(overview.memories)) } }
                div { dt { "Summaries" } dd { (count(overview.summaries)) } }
                div class=[(overview.pending > 0).then_some("waiting")] {
                    dt { "Waiting" }
                    dd { (count(overview.pending)) }
                }
                div {
                    dt { "Last write" }
                    dd.last {
                        @match &overview.last {
                            Some(last) => { (time(last.at, true)) span.source { (last.source) } }
                            None => span.muted { "never" },
                        }
                    }
                }
            }
            nav.tabs aria-label="Views of this bank" {
                @for each in Tab::ALL {
                    a href=(each.href(bank)) aria-current=[(each == tab).then_some("page")] {
                        (each.name())
                    }
                }
            }
        }
    }
}

pub fn tree(
    viewer: &Viewer,
    overview: &Overview,
    lines: &[Shown],
    forgot: Option<(Block, u64)>,
) -> Markup {
    let bank: BankName = overview.name.parse().expect("a bank's own name");
    let body = html! {
        (head(overview, Tab::Memory))
        @if let Some((block, gone)) = forgot {
            p.notice role="status" {
                "Forgot the summary of " code { "#" (block) }
                @if gone > 1 {
                    " and " (plural(gone - 1, "summary", "summaries")) " built on it or after it"
                }
                ". Agents write them again as they nap."
            }
        }
        @if lines.is_empty() {
            p.empty { "This bank is empty. Agents fill it with " code { "mnem note" } "." }
        } @else {
            p.hint { "What " code { "mnem wake" } " prints now, oldest first. Open a summary to see the two halves it compresses." }
            ol.lines.tree { (items(viewer, &bank, lines)) }
        }
    };
    layout(bank.as_str(), Some(viewer), Some(bank.as_str()), body)
}

/// The halves of a block, for the tree to open in place.
pub fn lines(viewer: &Viewer, bank: &BankName, lines: &[Shown]) -> Markup {
    items(viewer, bank, lines)
}

fn items(viewer: &Viewer, bank: &BankName, lines: &[Shown]) -> Markup {
    html! {
        @for shown in lines {
            (line(viewer, bank, shown))
        }
    }
}

fn line(viewer: &Viewer, bank: &BankName, shown: &Shown) -> Markup {
    let written = shown.written.as_ref();
    match &shown.line {
        Line::Memory(memory) => html! {
            li.line.memory {
                span.mark aria-hidden="true" {}
                div.body {
                    p.text { (memory.text) }
                    p.meta {
                        span.id { "#" (memory.id) }
                        span { (memory.date) }
                        @if let Some(written) = written {
                            span.source { (written.source) }
                            (time(written.at, false))
                        }
                    }
                }
            }
        },
        Line::Summary(block, text) => opener(viewer, bank, *block, Some(text.as_str()), written),
        Line::Bare(block) => opener(viewer, bank, *block, None, None),
    }
}

/// A block's line, which opens into its two halves.
fn opener(
    viewer: &Viewer,
    bank: &BankName,
    block: Block,
    text: Option<&str>,
    written: Option<&crate::store::Written>,
) -> Markup {
    html! {
        li.line.block.bare[text.is_none()] {
            details data-halves={ "/dashboard/banks/" (bank) "/halves?block=" (block) } {
                summary {
                    span.mark aria-hidden="true" {}
                    div.body {
                        p.text {
                            @match text {
                                Some(text) => (text),
                                None => span.muted { "No summary yet" },
                            }
                        }
                        p.meta {
                            span.id { "#" (block) }
                            span { (count(block.size())) " memories" }
                            @if let Some(written) = written {
                                span.source { (written.source) }
                                (time(written.at, false))
                            }
                        }
                    }
                }
                div.kids {
                    @if text.is_some() && viewer.writes() {
                        a.forget href={ "/dashboard/banks/" (bank) "/forget?block=" (block) } {
                            "Forget this summary"
                        }
                    }
                    ol.lines {
                        li.loading { "Opening…" }
                    }
                }
            }
        }
    }
}

pub fn log(viewer: &Viewer, overview: &Overview, log: &Log, query: &LogQuery) -> Markup {
    let bank: BankName = overview.name.parse().expect("a bank's own name");
    let pages = log.matches.div_ceil(query.per_page).max(1);
    let filtered = query.pattern.is_some() || query.source.is_some();
    let link = |page: u64| {
        let mut pairs = vec![];
        if let Some(pattern) = query.pattern {
            pairs.push(format!("pattern={}", encode(pattern)));
        }
        if let Some(source) = query.source {
            pairs.push(format!("source={}", encode(source)));
        }
        pairs.push(format!("page={page}"));
        format!("/dashboard/banks/{bank}/log?{}", pairs.join("&"))
    };
    let first = (query.page - 1) * query.per_page + 1;
    let last = (first + log.rows.len() as u64).saturating_sub(1);
    let body = html! {
        (head(overview, Tab::Log))
        form.filter method="get" action={ "/dashboard/banks/" (bank) "/log" } {
            label.grow {
                span { "Pattern" }
                input type="search" name="pattern" value=[query.pattern]
                    placeholder="a regex, like coeus|canary" autocomplete="off" spellcheck="false";
            }
            label {
                span { "Source" }
                select name="source" {
                    option value="" { "Every source" }
                    @for (source, n) in &log.sources {
                        option value=(source) selected[query.source == Some(source.as_str())] {
                            (source) " (" (count(*n)) ")"
                        }
                    }
                }
            }
            button.primary type="submit" { "Filter" }
            @if filtered {
                a.button href={ "/dashboard/banks/" (bank) "/log" } { "Clear" }
            }
        }
        @if let Some(error) = &query.error {
            @let (why, detail) = error.split_once('\n').unwrap_or((error, ""));
            div.error.problem role="alert" {
                p { (why) }
                @if !detail.is_empty() { pre { (detail) } }
            }
        } @else if log.rows.is_empty() {
            p.empty {
                @if log.matches > 0 { "No memories on this page." }
                @else if filtered { "No memory matches." }
                @else { "This bank is empty." }
            }
        } @else {
            p.hint {
                (count(first)) "–" (count(last)) " of " (plural(log.matches, "memory", "memories"))
                @if filtered { " that match" }
                ", newest first."
            }
            ol.lines.log {
                @for (memory, written) in &log.rows {
                    li.line.memory {
                        span.mark aria-hidden="true" {}
                        div.body {
                            p.text { (memory.text) }
                            p.meta {
                                span.id { "#" (memory.id) }
                                span { (memory.date) }
                                span.source { (written.source) }
                                (time(written.at, false))
                            }
                        }
                    }
                }
            }
            @if pages > 1 {
                nav.pager aria-label="Pages" {
                    @if query.page > 1 {
                        a.button href=(link(query.page - 1)) rel="prev" { "Newer" }
                    } @else {
                        span.button.disabled { "Newer" }
                    }
                    span.muted { "Page " (query.page) " of " (pages) }
                    @if query.page < pages {
                        a.button href=(link(query.page + 1)) rel="next" { "Older" }
                    } @else {
                        span.button.disabled { "Older" }
                    }
                }
            }
        }
    };
    layout(
        &format!("{bank} log"),
        Some(viewer),
        Some(bank.as_str()),
        body,
    )
}

pub fn compression(viewer: &Viewer, overview: &Overview, compression: &Compression) -> Markup {
    let bank = overview.name.as_str();
    let now = now_ms();
    let leased = |block: &Block| compression.leases.iter().any(|(b, _)| b == block);
    let body = html! {
        (head(overview, Tab::Compression))
        @if compression.pending == 0 {
            p.notice.good role="status" { "Every block has its summary. Compression is keeping up." }
        } @else {
            p.notice.behind role="status" {
                (plural(compression.pending, "block waits", "blocks wait")) " for a summary: "
                (count(compression.ready.len() as u64)) " ready now, "
                (count(compression.leases.len() as u64)) " out with an agent."
            }
        }
        div.columns {
            section.card {
                h2 { "Summaries by size" }
                @if compression.levels.is_empty() {
                    p.empty { "Fewer than two memories, so nothing to summarize yet." }
                } @else {
                    table.levels {
                        thead { tr { th { "Block size" } th.num { "Saved" } th.bar { span.sr { "Progress" } } } }
                        tbody {
                            @for level in &compression.levels {
                                tr {
                                    td { (count(level.size)) " memories" }
                                    td.num { (count(level.saved)) " of " (count(level.blocks)) }
                                    td.bar {
                                        (bar(level.saved, level.blocks))
                                    }
                                }
                            }
                        }
                    }
                }
            }
            section.card {
                h2 { "Out with an agent" }
                @if compression.leases.is_empty() {
                    p.empty { "No compression is out right now." }
                } @else {
                    ul.leases {
                        @for (block, left) in &compression.leases {
                            li {
                                code { "#" (block) }
                                span.muted { "lease ends " }
                                (time(now + left.as_millis() as i64, true))
                            }
                        }
                    }
                }
            }
        }
        @if compression.pending > 0 {
            section.card {
                h2 { "Waiting, smallest and oldest first" }
                ul.chips {
                    @for block in &compression.first_pending {
                        li.ready[compression.ready.contains(block)].leased[leased(block)] {
                            code { "#" (block) }
                            @if leased(block) { span.tag { "out" } }
                            @else if compression.ready.contains(block) { span.tag { "ready" } }
                        }
                    }
                }
                @let more = compression.pending.saturating_sub(compression.first_pending.len() as u64);
                @if more > 0 {
                    p.muted { "and " (count(more)) " more." }
                }
                p.hint {
                    "A block is ready once its memories exist and its halves have summaries. "
                    "Agents get ready blocks from " code { "mnem nap" } ", and from notes and wakes."
                }
            }
        }
    };
    layout(
        &format!("{bank} compression"),
        Some(viewer),
        Some(bank),
        body,
    )
}

pub fn confirm(viewer: &Viewer, overview: &Overview, forgets: &[Shown], shown: usize) -> Markup {
    let bank: BankName = overview.name.parse().expect("a bank's own name");
    let Some((first, rest)) = forgets.split_first() else {
        unreachable!("a forget drops at least the block's own summary")
    };
    let block = block_of(&first.line);
    let back = format!("/dashboard/banks/{bank}");
    let body = html! {
        (head(overview, Tab::Memory))
        section.card.danger {
            h2 { "Forget the summary of " code { "#" (block) } "?" }
            ol.lines { (line(viewer, &bank, first)) }
            p {
                @if rest.is_empty() {
                    "Only this summary goes. "
                } @else {
                    "This also drops the " (plural(rest.len() as u64, "summary", "summaries"))
                    " built on it or after it, listed below. "
                }
                "The memories stay, and agents write the summaries again as they nap."
            }
            @if viewer.writes() {
                form.actions method="post" action={ "/dashboard/banks/" (bank) "/forget" } {
                    input type="hidden" name="block" value=(block);
                    button.danger type="submit" {
                        "Forget " (plural(forgets.len() as u64, "summary", "summaries"))
                    }
                    a.button href=(back) { "Cancel" }
                }
            } @else {
                p.error {
                    "Reading as anyone can't forget. "
                    @if viewer.signs_in { a href="/dashboard/sign-in" { "Sign in" } " first." }
                }
            }
        }
        @if !rest.is_empty() {
            section.card {
                h2 { "Also dropped" }
                ul.chips {
                    @for other in rest.iter().take(shown) {
                        li { code { "#" (block_of(&other.line)) } }
                    }
                }
                @if rest.len() > shown {
                    p.muted { "and " (count((rest.len() - shown) as u64)) " more." }
                }
            }
        }
    };
    layout(
        &format!("Forget #{block}"),
        Some(viewer),
        Some(bank.as_str()),
        body,
    )
}

/// How much of `whole` is done, as a bar drawn without any style attribute.
fn bar(part: u64, whole: u64) -> Markup {
    let width = (part * 100).checked_div(whole).unwrap_or(0);
    html! {
        svg viewBox="0 0 100 4" preserveAspectRatio="none" role="img"
            aria-label={ (part) " of " (whole) } {
            rect.track width="100" height="4" rx="2" {}
            rect.fill width=(width) height="4" rx="2" {}
        }
    }
}

/// The block of a summary line; forget lists only summaries.
fn block_of(line: &Line) -> Block {
    match line {
        Line::Summary(block, _) | Line::Bare(block) => *block,
        Line::Memory(memory) => unreachable!("forget lists summaries, not #{}", memory.id),
    }
}

/// A server time: in UTC until the script puts it in the viewer's own time zone, as a date
/// or, with `ago`, as how long ago or from now.
fn time(at: i64, ago: bool) -> Markup {
    let utc = DateTime::from_timestamp_millis(at).unwrap_or_default();
    html! {
        time class=[ago.then_some("ago")] datetime=(utc.to_rfc3339_opts(SecondsFormat::Millis, true)) data-at=(at) {
            (utc.format("%Y-%m-%d %H:%M UTC"))
        }
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis() as i64
}

fn count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", count(n), if n == 1 { one } else { many })
}

/// `text` for a URL's query string.
fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
