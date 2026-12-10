// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Parent spot-check vs live JPL Horizons (Earth<->Saturn, 2016-04-14 04:00 UT).
use ephem::Ephemeris;
use obcore::Mjd;

fn main() {
    let e = Ephemeris::new();
    let mjd = Mjd::from_calendar_time(2016, 4, 14, 4.0 / 24.0);
    let earth = e.heliocentric("Earth", &mjd).expect("earth");
    let sat = e.heliocentric("Saturn", &mjd).expect("saturn");
    let au = 1.495_978_707e11;
    println!(
        "|Earth-Saturn| = {:.4} AU (Horizons delta 9.36761 @04:00, live-checked 2026-12-10)",
        (sat - earth).norm() / au
    );
}
