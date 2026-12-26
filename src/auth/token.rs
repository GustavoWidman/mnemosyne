//! Bearer tokens. The server keeps only each token's SHA-256, under the name it records as the
//! source of what the token writes.

use std::collections::HashMap;

use sha2::{Digest, Sha256};

/// The tokens file: one `name sha256hex` per line. Blank lines and lines starting with `#` are
/// skipped.
#[derive(Clone, Debug, Default)]
pub struct Tokens {
    names: HashMap<[u8; 32], String>,
}

impl Tokens {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut names = HashMap::new();
        for (at, line) in text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let wrong = || format!("line {}: expected `name sha256hex`, got {line:?}", at + 1);
            let (name, hash) = line.split_once(char::is_whitespace).ok_or_else(wrong)?;
            let hash = unhex(hash.trim()).ok_or_else(wrong)?;
            name_fits(name).map_err(|error| format!("line {}: {error}", at + 1))?;
            if let Some(other) = names.insert(hash, name.to_owned()) {
                return Err(format!(
                    "line {}: {name} has the same token as {other}",
                    at + 1
                ));
            }
        }
        Ok(Self { names })
    }

    /// The name of `token`, if the file holds it.
    pub fn name(&self, token: &str) -> Option<&str> {
        self.names.get(&digest(token)).map(String::as_str)
    }
}

/// A fresh token and the tokens file line that lets it in as `name`.
pub fn mint(name: &str) -> Result<(String, String), String> {
    name_fits(name)?;
    let token = secret()?;
    let line = format!("{name} {}", hex(&digest(&token)));
    Ok((token, line))
}

fn name_fits(name: &str) -> Result<(), String> {
    let fits = (1..=64).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_graphic());
    match fits {
        true => Ok(()),
        false => Err(format!(
            "a token name is 1 to 64 printable ASCII characters with no spaces, not {name:?}"
        )),
    }
}

/// 32 random bytes in hex.
pub(crate) fn secret() -> Result<String, String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|error| format!("no randomness: {error}"))?;
    Ok(hex(&bytes))
}

pub(super) fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0; 32];
    for (at, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}
