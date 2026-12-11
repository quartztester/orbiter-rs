// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T39 smoke gate: every vendored Orbiter 2024 scenario must parse through
//! the scn crate with ZERO hard errors (BASE lines, PLAYBACK references and
//! FLIGHTDATA/unknown blocks are tolerated by design — parser.rs parks
//! unknown keys in `Vessel::unknown`, never errors). 139 files is the
//! curated pack size; drift here means the vendor script changed without a
//! re-check. Files whose vessel classes we cannot resolve are FINE (the
//! launchpad still lists them) — we only report the count.

use std::path::{Path, PathBuf};

fn pack_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scenarios/2024")
        .canonicalize()
        .expect("vendored pack present (scripts/vendor_2024_scenarios.py)")
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            collect(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("scn")) {
            out.push(p);
        }
    }
}

/// Classes our vessel resolution knows (same set the vendor script selects
/// on; anything else lists fine but flies as a placeholder). T40 added the
/// vendored-registry classes (fixtures cfg scan: Mir/Wheel/Carina/HST/
/// Leonardo_mplm/LDEF; procedural registry: ShuttleA_pl/Atlantis_Tank/
/// Atlantis_SRB/SolarSail) — the vendor script's selection rule is unchanged.
const KNOWN: &[&str] = &[
    "ProjectAlpha_ISS",
    "LDEF",
    "DeltaGlider",
    "DeltaGliderIV",
    "DG",
    "DG-S",
    "Deltaglider",
    "ShuttleA",
    "ShuttleB",
    "ShuttlePB",
    "Atlantis",
    "Mir",
    "Wheel",
    "Carina",
    "HST",
    "Leonardo_mplm",
    "ShuttleA_pl",
    "Atlantis_Tank",
    "Atlantis_SRB",
    "SolarSail",
];

#[test]
fn pack_2024_all_parse() {
    let mut files = Vec::new();
    collect(&pack_dir(), &mut files);
    assert_eq!(files.len(), 139, "vendored pack file count");

    let mut unresolved_files = 0usize;
    let mut total_vessels = 0usize;
    for f in &files {
        let rel = f.strip_prefix(pack_dir().parent().unwrap()).unwrap();
        let sc = match scn::parse_file(f) {
            Ok(s) => s,
            Err(e) => panic!("HARD PARSE ERROR in {rel:?}: {e:?}"),
        };
        total_vessels += sc.vessels.len();
        let unknown: Vec<&str> = sc
            .vessels
            .iter()
            .filter_map(|v| v.class_name.as_deref())
            .filter(|c| !KNOWN.contains(c))
            .collect();
        if !unknown.is_empty() {
            unresolved_files += 1;
        }
        println!(
            "{:>3} vessels {:>2} unknown-class {:>1}  {rel:?}",
            "ok",
            sc.vessels.len(),
            unknown.len(),
        );
    }
    println!(
        "pack 2024: {}/{} files parse clean, {total_vessels} vessels total, \
         {unresolved_files} files reference classes outside our registry (fine)",
        files.len(),
        files.len()
    );
}
