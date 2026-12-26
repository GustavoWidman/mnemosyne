use std::fmt::Write;

use regex::{Regex, RegexBuilder};

use super::refusal::plural;
use super::{Command, Knobs, Newest, Voice};

/// How many memories a search answers with when none holds everything it asked for.
const PARTIAL_LINES: usize = 20;

/// What a search looks for: terms that must all match a memory's line, `#<id> <date> <text>`, in
/// any order. Each is a case-insensitive regex, or plain text where it is not a valid one.
#[derive(Clone, Debug)]
pub struct Query {
    terms: Vec<Term>,
}

#[derive(Clone, Debug)]
struct Term {
    text: String,
    regex: Regex,
    /// The text is no regex, so it is searched for as it is written.
    literal: bool,
}

impl Query {
    pub fn new<S: AsRef<str>>(terms: &[S]) -> Self {
        let terms = terms.iter().map(|term| term.as_ref().trim());
        Self {
            terms: terms.filter(|term| !term.is_empty()).map(term).collect(),
        }
    }

    /// The same search with every word a term of its own, if any term has several.
    pub fn words(&self) -> Option<Self> {
        let words: Vec<&str> = self
            .terms
            .iter()
            .flat_map(|term| term.text.split_whitespace())
            .collect();
        (words.len() > self.terms.len()).then(|| Self::new(&words))
    }

    /// How many of the terms match `line`.
    fn hits(&self, line: &str) -> usize {
        let hits = self.terms.iter().filter(|term| term.regex.is_match(line));
        hits.count()
    }

    fn quoted(&self) -> String {
        let terms: Vec<String> = self
            .terms
            .iter()
            .map(|term| format!("\"{}\"", term.text))
            .collect();
        terms.join(", ")
    }
}

fn term(text: &str) -> Term {
    let build = |pattern: &str| RegexBuilder::new(pattern).case_insensitive(true).build();
    let (regex, literal) = match build(text) {
        Ok(regex) => (regex, false),
        Err(_) => (
            build(&regex::escape(text)).expect("escaped text is a regex"),
            true,
        ),
    };
    Term {
        text: text.to_owned(),
        regex,
        literal,
    }
}

/// The reply to a search, built while the store streams every memory past it, oldest first.
///
/// It keeps the memories that match the most terms, the newest of them that fit one part.
#[derive(Clone, Debug)]
pub struct Recall {
    query: Query,
    /// The query is another one's words, tried because nothing matched it as written.
    reworded: Option<Query>,
    best: usize,
    kept: Newest,
}

impl Recall {
    pub fn new(query: Query, limit: Option<usize>, knobs: &Knobs) -> Self {
        Self {
            query,
            reworded: None,
            best: 0,
            kept: Newest::new(limit.unwrap_or(usize::MAX).max(1), knobs.part_bytes),
        }
    }

    pub fn offer(&mut self, line: &str) {
        let hits = self.query.hits(line);
        if hits < self.best || (hits == 0 && !self.query.terms.is_empty()) {
            return;
        }
        if hits > self.best {
            self.best = hits;
            self.kept.clear();
        }
        self.kept.push(line.to_owned());
    }

    /// The search to run instead when nothing matched every term: the same one word by word.
    pub fn reword(&self) -> Option<Self> {
        if self.complete() {
            return None;
        }
        let words = self.query.words()?;
        let mut kept = self.kept.clone();
        kept.clear();
        Some(Self {
            query: words,
            reworded: Some(self.query.clone()),
            best: 0,
            kept,
        })
    }

    /// Whether what is kept matches every term.
    fn complete(&self) -> bool {
        self.best == self.query.terms.len()
    }

    pub fn render(&self, voice: &Voice) -> String {
        let mut out = String::new();
        let asked = self.reworded.as_ref().unwrap_or(&self.query);
        for term in asked.terms.iter().filter(|term| term.literal) {
            let text = &term.text;
            writeln!(
                out,
                "\"{text}\" is not a valid regex, so it was searched for as plain text."
            )
            .unwrap();
        }
        let terms = self.query.terms.len();
        if self.kept.is_empty() || (!self.complete() && self.best * 2 < terms) {
            out.push_str("No memory matches.");
            return out;
        }
        let mut skip = 0;
        if !self.complete() {
            skip = self.kept.len().saturating_sub(PARTIAL_LINES);
            writeln!(
                out,
                "No memory matches all of {}. These match {} of the {terms}:",
                self.query.quoted(),
                self.best
            )
            .unwrap();
        } else if self.reworded.is_some() {
            writeln!(
                out,
                "No memory matches {} as written. These match every word:",
                asked.quoted()
            )
            .unwrap();
        }
        for line in self.kept.lines().skip(skip) {
            writeln!(out, "{line}").unwrap();
        }
        let (shown, all) = (self.kept.len() - skip, self.kept.offered());
        let matches = plural(all, "match", "matches");
        if shown as u64 == all {
            write!(out, "{matches}.").unwrap();
        } else {
            write!(
                out,
                "The newest {shown} of {matches}. Narrow it with another word: {}",
                voice.say(Command::Recall)
            )
            .unwrap();
        }
        out
    }
}
