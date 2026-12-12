// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T61 (issue #15): the `TOUCHDOWN x y z stiffness damping` vessel record
//! (our grammar — see `scn::TDPoint`) parses into `Vessel::touchdown`,
//! tolerates malformed lines, and keeps the raw line in `unknown`.

use scn::TDPoint;

const SCN: &str = "\
BEGIN_DESC\nT61 gear\nEND_DESC\nBEGIN_ENVIRONMENT\n  System Sol\n  Date MJD 61000.0\nEND_ENVIRONMENT\nBEGIN_FOCUS\n  Ship Geared\nEND_FOCUS\nBEGIN_VESSEL Geared\n  STATUS Landed Earth\n  POS -80.604 28.608\n  ALT 0.0\n  TOUCHDOWN 3.0 3.0 -2.0 1e6 1e5\n  TOUCHDOWN -3.0 3.0 -2.0 1e6 1e5\n  TOUCHDOWN -3.0 -3.0 -2.0 1000000.0 100000.0\n  TOUCHDOWN 3.0 -3.0 -2.0 1e6 1e5\n  TOUCHDOWN bogus line\nEND_VESSEL\n";

#[test]
fn touchdown_records_parsed_and_malformed_tolerated() {
    let sc = scn::parse_str(SCN).expect("parses");
    let v = &sc.vessels[0];
    let expect = TDPoint {
        pos: [3.0, 3.0, -2.0],
        stiffness: 1e6,
        damping: 1e5,
    };
    assert_eq!(v.touchdown[0], expect);
    assert_eq!(
        v.touchdown.len(),
        4,
        "malformed line must not yield a point"
    );
    assert_eq!(
        v.touchdown[3],
        TDPoint {
            pos: [3.0, -3.0, -2.0],
            stiffness: 1e6,
            damping: 1e5,
        }
    );
    // raw lines stay verbatim in `unknown` (AROT/DOCKINFO precedent)
    assert!(v
        .unknown
        .iter()
        .any(|(k, r)| k == "TOUCHDOWN" && r.starts_with("3.0 3.0")));
    assert!(v
        .unknown
        .iter()
        .any(|(k, r)| k == "TOUCHDOWN" && r == "bogus line"));
}
