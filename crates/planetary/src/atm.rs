// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Passthrough parser for celestial-body `*.atm.cfg` files.
//!
//! Real syntax in this upstream snapshot (`orbiter-ref/Config/GC/*.atm.cfg`,
//! the atmosphere rendering configs shipped in place of the legacy
//! `Config/CSphere/*.atm.cfg`): flat `Key = value` lines, `;` comments, and
//! space-separated multi-token values (e.g. `zcolor = 1 1 0.6`). No
//! `BEGIN_`-style nesting exists in any shipped file, but `BEGIN_X … END_X`
//! nested blocks are accepted and preserved generically for forward
//! compatibility. Values stay strings (typed map); parse numbers on demand.
//! Order of entries is preserved.

use crate::error::BodyError;

/// A parsed value: a single number, or the raw multi-token string.
#[derive(Clone, Debug, PartialEq)]
pub enum AtmValue {
    Number(f64),
    Text(String),
    /// Nested block entries (ordered key/value pairs).
    Block(Vec<AtmEntry>),
}

impl AtmValue {
    fn from_tokens(toks: &[&str]) -> Self {
        if toks.len() == 1 {
            if let Ok(n) = toks[0].parse::<f64>() {
                return AtmValue::Number(n);
            }
        }
        AtmValue::Text(toks.join(" "))
    }

    /// Number view of this value (`None` for text/blocks).
    pub fn as_number(&self) -> Option<f64> {
        match self {
            AtmValue::Number(n) => Some(*n),
            _ => None,
        }
    }
}

/// One ordered `key = value` entry (or `BEGIN_` block) of an atm config.
#[derive(Clone, Debug, PartialEq)]
pub struct AtmEntry {
    pub key: String,
    pub value: AtmValue,
}

/// A parsed `*.atm.cfg` file: entries in file order.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ParsedAtm {
    pub entries: Vec<AtmEntry>,
}

impl ParsedAtm {
    /// First entry with this key.
    pub fn get(&self, key: &str) -> Option<&AtmValue> {
        self.entries.iter().find(|e| e.key == key).map(|e| &e.value)
    }

    /// Numeric value of `key`, if present and numeric.
    pub fn number(&self, key: &str) -> Option<f64> {
        self.get(key)?.as_number()
    }
}

/// Parse atm config content from a string.
pub fn parse_str(src: &str) -> Result<ParsedAtm, BodyError> {
    let mut lines = src.lines().enumerate().peekable();
    Ok(ParsedAtm {
        entries: parse_entries(&mut lines, None, 0)?,
    })
}

/// Parse entries until the matching END_ for block `close` (None = file root).
fn parse_entries(
    lines: &mut std::iter::Peekable<std::iter::Enumerate<std::str::Lines<'_>>>,
    close: Option<&str>,
    open_line: usize,
) -> Result<Vec<AtmEntry>, BodyError> {
    let mut out: Vec<AtmEntry> = Vec::new();
    while let Some((idx, raw)) = lines.next() {
        let line = idx + 1;
        let stmt = raw.split(';').next().unwrap_or("").trim();
        if stmt.is_empty() {
            continue;
        }
        let toks: Vec<&str> = stmt.split_whitespace().collect();
        let head = toks[0].to_ascii_uppercase();

        if head.starts_with("BEGIN_") {
            // block name is the BEGIN_<NAME> suffix (legacy Orbiter grammar)
            let bname = toks[0]["BEGIN_".len()..].to_string();
            if bname.is_empty() {
                return Err(BodyError::MissingValue { key: head, line });
            }
            let inner = parse_entries(lines, Some(&bname), line)?;
            out.push(AtmEntry {
                key: bname,
                value: AtmValue::Block(inner),
            });
        } else if head.starts_with("END_") {
            match close {
                Some(c) if head == format!("END_{c}").to_ascii_uppercase() => return Ok(out),
                Some(c) => {
                    return Err(BodyError::Unclosed {
                        block: c.to_string(),
                        line: open_line,
                    })
                }
                None => return Err(BodyError::StrayEnd { line }),
            }
        } else {
            let value = match toks.as_slice() {
                [k] => {
                    out.push(AtmEntry {
                        key: k.to_string(),
                        value: AtmValue::Text(String::new()),
                    });
                    continue;
                }
                [_, "=", rest @ ..] | [_, rest @ ..] => AtmValue::from_tokens(rest),
                [] => continue,
            };
            out.push(AtmEntry {
                key: toks[0].to_string(),
                value,
            });
        }
    }
    match close {
        Some(c) => Err(BodyError::Unclosed {
            block: c.to_string(),
            line: open_line,
        }),
        None => Ok(out),
    }
}

/// Parse atm config from a file path.
pub fn parse_file(path: impl AsRef<std::path::Path>) -> Result<ParsedAtm, BodyError> {
    let path = path.as_ref();
    let src = std::fs::read_to_string(path).map_err(|e| BodyError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    parse_str(&src)
}
