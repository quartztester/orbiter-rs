// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Structural parse errors, ScnError-style (see crates/scn/src/lib.rs).
//! Unknown content never produces one.

use std::fmt;

/// Structural parse errors for Body.cfg and *.atm.cfg files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BodyError {
    Io {
        path: String,
        message: String,
    },
    Unclosed {
        block: String,
        line: usize,
    },
    Duplicate {
        block: String,
        line: usize,
    },
    StrayEnd {
        line: usize,
    },
    MissingValue {
        key: String,
        line: usize,
    },
    BadNumber {
        key: String,
        line: usize,
        value: String,
    },
    NestedAtTopLevel {
        line: usize,
    },
}

impl fmt::Display for BodyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BodyError::Io { path, message } => write!(f, "cannot read {path}: {message}"),
            BodyError::Unclosed { block, line } => {
                write!(f, "unclosed {block} block (opened at line {line})")
            }
            BodyError::Duplicate { block, line } => {
                write!(f, "duplicate body {block} at line {line}")
            }
            BodyError::StrayEnd { line } => write!(f, "unexpected END at top level (line {line})"),
            BodyError::MissingValue { key, line } => {
                write!(f, "key {key} has no value (line {line})")
            }
            BodyError::BadNumber { key, line, value } => {
                write!(f, "key {key} expects a number, got {value:?} (line {line})")
            }
            BodyError::NestedAtTopLevel { line } => {
                write!(f, "nested block found outside BEGIN_BODY (line {line})")
            }
        }
    }
}

impl std::error::Error for BodyError {}
