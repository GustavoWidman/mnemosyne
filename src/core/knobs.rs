use std::fmt;
use std::fmt::Write;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use super::{Entry, EntryError};

/// The sizes one memory works with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Knobs {
    /// How many lines the wake document aims for.
    pub wake_lines: usize,
    /// The longest a memory or a summary may be, in UTF-8 bytes.
    pub entry_bytes: usize,
    /// The most bytes one printed part holds, counting a newline per line.
    pub part_bytes: usize,
    /// The most lines one printed part holds.
    pub part_lines: usize,
}

impl Default for Knobs {
    fn default() -> Self {
        Self {
            wake_lines: 96,
            entry_bytes: 280,
            part_bytes: 20_000,
            part_lines: 500,
        }
    }
}

/// One of the [`Knobs`], by the name a setting gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    WakeLines,
    EntryBytes,
    PartBytes,
    PartLines,
}

/// The largest `entry_bytes`: an OptMem log record is 320 bytes, and the id, the date and the
/// separators of a memory take up to 40 of them.
pub const MAX_ENTRY_BYTES: usize = 280;

impl Knob {
    pub const ALL: [Knob; 4] = [
        Knob::WakeLines,
        Knob::EntryBytes,
        Knob::PartBytes,
        Knob::PartLines,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::WakeLines => "wake_lines",
            Self::EntryBytes => "entry_bytes",
            Self::PartBytes => "part_bytes",
            Self::PartLines => "part_lines",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::WakeLines => "lines the wake document aims for",
            Self::EntryBytes => "bytes one memory or summary may take",
            Self::PartBytes => "bytes one printed part may take",
            Self::PartLines => "lines one printed part may take",
        }
    }

    /// The largest value the knob takes.
    fn max(self) -> usize {
        match self {
            Self::EntryBytes => MAX_ENTRY_BYTES,
            _ => u32::MAX as usize,
        }
    }
}

impl FromStr for Knob {
    type Err = KnobError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let name = s.trim().to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|knob| knob.name() == name)
            .ok_or_else(|| KnobError::Unknown(s.trim().to_owned()))
    }
}

impl Knobs {
    /// Parses text written now, against this memory's byte limit.
    pub fn entry(&self, text: &str) -> Result<Entry, EntryError> {
        Entry::new(text, self.entry_bytes)
    }

    pub fn get(&self, knob: Knob) -> usize {
        match knob {
            Knob::WakeLines => self.wake_lines,
            Knob::EntryBytes => self.entry_bytes,
            Knob::PartBytes => self.part_bytes,
            Knob::PartLines => self.part_lines,
        }
    }

    /// Sets `knob` to `value` when it is a whole number from 1 to the knob's largest value.
    pub fn set(&mut self, knob: Knob, value: &str) -> Result<(), KnobError> {
        let parsed = value
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=knob.max()).contains(n))
            .ok_or_else(|| KnobError::Value {
                knob,
                value: value.trim().to_owned(),
            })?;
        *match knob {
            Knob::WakeLines => &mut self.wake_lines,
            Knob::EntryBytes => &mut self.entry_bytes,
            Knob::PartBytes => &mut self.part_bytes,
            Knob::PartLines => &mut self.part_lines,
        } = parsed;
        Ok(())
    }

    /// Applies one `NAME=VALUE` setting. An empty value puts the knob back to its default.
    pub fn apply(&mut self, setting: &str) -> Result<(), KnobError> {
        let (name, value) = setting
            .split_once('=')
            .ok_or_else(|| KnobError::Shape(setting.to_owned()))?;
        let knob: Knob = name.parse()?;
        let value = match value.trim() {
            "" => Knobs::default().get(knob).to_string(),
            value => value.to_owned(),
        };
        self.set(knob, &value)
    }

    /// Every knob with its value, one per line, noting the default where it differs.
    pub fn show(&self) -> String {
        let defaults = Knobs::default();
        let mut out = String::new();
        for knob in Knob::ALL {
            let value = self.get(knob);
            write!(out, "{:<12} {value:<6} {}", knob.name(), knob.about()).unwrap();
            if value != defaults.get(knob) {
                write!(out, " (default {})", defaults.get(knob)).unwrap();
            }
            out.push('\n');
        }
        out.pop();
        out
    }
}

/// Why a setting was turned down. Each message says what to write instead.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KnobError {
    Shape(String),
    Unknown(String),
    Value { knob: Knob, value: String },
}

impl fmt::Display for KnobError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = || {
            Knob::ALL
                .iter()
                .map(|knob| knob.name())
                .collect::<Vec<_>>()
                .join(", ")
        };
        match self {
            Self::Shape(setting) => {
                write!(f, "Write each setting as NAME=VALUE, not '{setting}'.")
            }
            Self::Unknown(name) => {
                write!(f, "There is no setting '{name}'. Name one of: {}.", names())
            }
            Self::Value { knob, value } => write!(
                f,
                "{} takes a whole number from 1 to {}, not '{value}'.",
                knob.name(),
                knob.max()
            ),
        }
    }
}

impl std::error::Error for KnobError {}
