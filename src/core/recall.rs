use std::collections::VecDeque;
use std::fmt;
use std::str::FromStr;

use regex::{Regex, RegexBuilder};

use super::refusal::plural;
use super::{Command, Knobs, Memory, Voice};

/// A search over memories: a case-insensitive regex matched against each memory's line,
/// `#<id> <date> <text>`.
#[derive(Clone, Debug)]
pub struct Pattern(Regex);

impl Pattern {
    pub fn matches(&self, memory: &Memory) -> bool {
        self.0.is_match(&memory.to_string())
    }
}

impl FromStr for Pattern {
    type Err = PatternError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        RegexBuilder::new(s)
            .case_insensitive(true)
            .build()
            .map(Self)
            .map_err(|error| PatternError(error.to_string()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatternError(String);

impl fmt::Display for PatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "That pattern is not a valid regex. Fix it and search again.\n{}",
            self.0
        )
    }
}

impl std::error::Error for PatternError {}

/// The reply to a search, built while the store streams every memory past it, oldest first.
///
/// It keeps only the newest matches that fit in one part, so a broad pattern over a long log
/// holds one part's worth of lines, never the log.
#[derive(Clone, Debug)]
pub struct Recall {
    pattern: Pattern,
    part_bytes: usize,
    kept: VecDeque<String>,
    bytes: usize,
    hits: u64,
}

impl Recall {
    pub fn new(pattern: Pattern, knobs: &Knobs) -> Self {
        Self {
            pattern,
            part_bytes: knobs.part_bytes,
            kept: VecDeque::new(),
            bytes: 0,
            hits: 0,
        }
    }

    /// Considers the next memory of the log.
    pub fn offer(&mut self, memory: &Memory) {
        if !self.pattern.matches(memory) {
            return;
        }
        let line = memory.to_string();
        self.hits += 1;
        self.bytes += line.len() + 1;
        self.kept.push_back(line);
        while self.bytes > self.part_bytes && self.kept.len() > 1 {
            let oldest = self.kept.pop_front().expect("more than one line");
            self.bytes -= oldest.len() + 1;
        }
    }

    pub fn render(&self, voice: &Voice) -> String {
        if self.hits == 0 {
            return "No memory matches.".to_owned();
        }
        let mut out: String = self.kept.iter().map(|line| format!("{line}\n")).collect();
        let matches = plural(self.hits, "match", "matches");
        if self.kept.len() as u64 == self.hits {
            out.push_str(&format!("{matches}."));
        } else {
            out.push_str(&format!(
                "The newest {} of {matches}. Narrow the pattern: {}",
                self.kept.len(),
                voice.say(Command::Recall)
            ));
        }
        out
    }
}
