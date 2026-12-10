// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Simulation clock: MJD advanced in seconds.
//!
//! Orbiter stores scenario time as MJD (double) and advances it by
//! `DeltaTime * TimeFlow` each frame (`Orbiter.cpp` `TimeStep`); this is the
//! same clock with a seconds-based API.

use obcore::Mjd;

/// Seconds per (SI) day.
pub const SECONDS_PER_DAY: f64 = 86400.0;

/// Simulation clock wrapping an [`obcore::Mjd`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SimTime {
    pub mjd: Mjd,
}

impl SimTime {
    pub const fn new(mjd: Mjd) -> Self {
        SimTime { mjd }
    }

    /// Advance by `secs` (may be negative for rewind).
    pub fn advance(&mut self, secs: f64) {
        self.mjd = self.mjd + secs / SECONDS_PER_DAY;
    }

    /// `advance` as an expression.
    pub const fn advanced(&self, secs: f64) -> SimTime {
        SimTime {
            mjd: Mjd(self.mjd.0 + secs / SECONDS_PER_DAY),
        }
    }

    /// Elapsed seconds from `earlier` to `self`.
    pub fn elapsed_since(self, earlier: SimTime) -> f64 {
        (self.mjd - earlier.mjd) * SECONDS_PER_DAY
    }

    /// Whole MJD day at or before now (wrap to midnight).
    pub fn floor_day(self) -> SimTime {
        SimTime {
            mjd: self.mjd.floor_day(),
        }
    }

    /// Seconds into the current UTC day, wrapped to `[0, 86400)`.
    pub fn seconds_of_day(self) -> f64 {
        (self.mjd.0 - self.mjd.0.floor()) * SECONDS_PER_DAY
    }
}
