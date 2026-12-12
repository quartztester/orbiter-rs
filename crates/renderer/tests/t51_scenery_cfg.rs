// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T51 (issue #11): data-driven per-object scenery `.cfg`.
//!
//! Pins the designed-in object grammar's shipped config to the compiled-in
//! `KSC_MANIFEST` field-by-field (data-driving cannot drift verified
//! placements), tests both merge arms (override-by-mesh / append-if-new),
//! and proves a synthetic second config places a new object at its declared
//! position (CPU-side; unknown meshes upload no GPU parts by design —
//! `scenery.rs` v0 limits).

use renderer::{load_scenery_cfg, merge_scenery, parse_scenery_cfg, SceneryEntry, KSC_MANIFEST};

fn shipped_cfg() -> String {
    let p =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ksc_base.cfg");
    std::fs::read_to_string(&p).expect("shipped ksc_base.cfg is committed")
}

/// THE parity gate: parsed-from-shipped-cfg KSC set == KSC_MANIFEST
/// field-by-field (mesh, coords/alt/heading/scale within 1e-9).
#[test]
fn shipped_cfg_parity_with_ksc_manifest() {
    let cfg = parse_scenery_cfg(&shipped_cfg());
    assert_eq!(
        cfg.len(),
        KSC_MANIFEST.len(),
        "shipped cfg object count drifted from the manifest"
    );
    for m in KSC_MANIFEST {
        let e = cfg
            .iter()
            .find(|c| c.mesh.eq_ignore_ascii_case(m.mesh))
            .unwrap_or_else(|| panic!("shipped cfg has no object for mesh {}", m.mesh));
        assert_eq!(e.mesh, m.mesh, "mesh spelling drifted");
        for (field, a, b) in [
            ("lat", e.lat, m.lat),
            ("lon", e.lon, m.lon),
            ("alt_m", e.alt_m, m.alt_m),
            ("heading_deg", e.heading_deg, m.heading_deg),
            ("scale", e.scale, m.scale),
        ] {
            assert!(
                (a - b).abs() <= 1e-9,
                "{}.{field}: cfg {a} != manifest {b}",
                m.mesh
            );
        }
    }
    // Merge is a no-op on the shipped file: same length AND same order
    // (override keeps the built-in slot), so ksc_scenery placements — and
    // every pre-T24 golden built on them — are untouched.
    let merged = merge_scenery(KSC_MANIFEST, &cfg);
    assert_eq!(merged.len(), KSC_MANIFEST.len());
    for (a, b) in merged.iter().zip(KSC_MANIFEST) {
        assert_eq!(a.mesh, b.mesh, "merge reordered/replaced the built-in set");
    }
}

/// Placement-level parity: merged entries land on the exact same
/// surface-frame points as the const manifest at a fixed epoch.
#[test]
fn merged_placements_match_manifest_points() {
    let eph = ephem::Ephemeris::new();
    let mjd = obcore::Mjd::new(60000.0);
    let merged = merge_scenery(KSC_MANIFEST, &parse_scenery_cfg(&shipped_cfg()));
    for (m, e) in KSC_MANIFEST.iter().zip(&merged) {
        let pm = physics::bridge::landed_surface_state(&eph, "Earth", m.lat, m.lon, m.alt_m, &mjd)
            .unwrap();
        let pe = physics::bridge::landed_surface_state(&eph, "Earth", e.lat, e.lon, e.alt_m, &mjd)
            .unwrap();
        assert!(
            (pm.pos - pe.pos).norm() < 1e-9,
            "{}: merged placement drifted",
            m.mesh
        );
    }
}

fn cfg_text(blocks: &str) -> Vec<SceneryEntry> {
    parse_scenery_cfg(blocks)
}

/// Merge arm 1: a cfg entry whose MESH matches a built-in OVERRIDES it in
/// place (same index, same length).
#[test]
fn merge_override_arm_replaces_in_place() {
    let cfg = cfg_text(
        "BEGIN_OBJECT moved_deck
           VESSEL = BaseDeck
           MESH = KSC_4
           LAT = 28.7
           LON = -80.7
           ALT = -20.0
           HEADING = 45.0
           SCALE = 2.0
         END_OBJECT\n",
    );
    assert_eq!(cfg.len(), 1);
    let merged = merge_scenery(KSC_MANIFEST, &cfg);
    assert_eq!(merged.len(), KSC_MANIFEST.len(), "override must not grow");
    let idx = KSC_MANIFEST.iter().position(|e| e.mesh == "KSC_4").unwrap();
    assert_eq!((merged[idx].lat, merged[idx].lon), (28.7, -80.7));
    assert_eq!(
        (
            merged[idx].alt_m,
            merged[idx].heading_deg,
            merged[idx].scale
        ),
        (-20.0, 45.0, 2.0)
    );
    // Mesh key matched case-insensitively; note carries the cfg provenance.
    let cfg_ci = cfg_text(
        "BEGIN_OBJECT x\n  vessel = c\n  mesh = ksc_4\n  LAT = 1\n  LON = 2\nEND_OBJECT\n",
    );
    assert_eq!(
        merge_scenery(KSC_MANIFEST, &cfg_ci).len(),
        KSC_MANIFEST.len()
    );
    assert!(merged[idx].note.starts_with("cfg object"));
}

/// Merge arm 2: a cfg entry with a new mesh key APPENDS (and the renderer
/// warns-once-no-draw path for meshes the embedded table lacks stays
/// CPU-side placed).
#[test]
fn merge_append_arm_adds_new_object() {
    let cfg = cfg_text(
        "BEGIN_OBJECT new_dome
           VESSEL = KscBaseDome
           MESH = NewDome            ; not embedded: placed, not drawn (v0)
           LAT = 28.61
           LON = -80.61
           HEADING = 10.0
           SCALE = 3.0
         END_OBJECT\n",
    );
    assert_eq!(cfg.len(), 1);
    assert_eq!(cfg[0].scale, 3.0);
    assert_eq!(cfg[0].alt_m, 0.0, "ALT default");
    let merged = merge_scenery(KSC_MANIFEST, &cfg);
    assert_eq!(merged.len(), KSC_MANIFEST.len() + 1);
    let last = merged.last().unwrap();
    assert_eq!(last.mesh, "NewDome");
    assert!((last.lat - 28.61).abs() < 1e-12 && (last.heading_deg - 10.0).abs() < 1e-12);
    // Append is idempotent per mesh: a second cfg file for NewDome overrides.
    let again = merge_scenery(&merged, &cfg);
    assert_eq!(again.len(), merged.len());
}

/// Grammar robustness (shared tokenizer, `scenario::cfg_items`): comments,
/// unknown keys, END_PARSE cutoff, and skip-with-warning on bad blocks.
#[test]
fn grammar_edge_cases() {
    let text = "\
; leading comment
-- dash comment
StrayTopKey = ignored        ; top-level = vessel grammar, not objects
BEGIN_OBJECT ok
  VESSEL = C1
  mesh = Cyl                 ; key case-insensitive
  LAT = 28.5
  LON = -80.5
  FutureKey = whatever       ; unknown keys ignored
END_OBJECT
BEGIN_OBJECT no_mesh
  VESSEL = C2
  LAT = 1
  LON = 2
END_OBJECT
BEGIN_OBJECT closed_by_end_parse
  VESSEL = C3
  MESH = Cyl
  LAT = 9
  LON = 9
END_PARSE
BEGIN_OBJECT after_parse
  VESSEL = C4
  MESH = Cyl
  LAT = 8
  LON = 8
END_OBJECT
";
    let e = cfg_text(text);
    // Shared vessel-grammar rules: END_* (incl. END_PARSE) CLOSES a block
    // from inside it without stopping the parse; only a top-level END_PARSE
    // stops (pinned by end_parse_stops_at_top_level below).
    assert_eq!(e.len(), 3, "all three complete blocks parse");
    assert_eq!(e[0].mesh, "Cyl");
    assert_eq!(e[0].note, "cfg object ok (VESSEL C1)");
    assert!((e[1].lat - 9.0).abs() < 1e-12);
}

/// A top-level `END_PARSE` (outside any block) stops before later objects.
#[test]
fn end_parse_stops_at_top_level() {
    let e = cfg_text(
        "BEGIN_OBJECT a\n  VESSEL = A\n  MESH = Cyl\n  LAT = 1\n  LON = 1\nEND_OBJECT
END_PARSE
BEGIN_OBJECT b\n  VESSEL = B\n  MESH = Cyl\n  LAT = 2\n  LON = 2\nEND_OBJECT\n",
    );
    assert_eq!(e.len(), 1);
}

/// Synthetic second config on disk (temp_dir + PID per repo rule): the file
/// is discovered by the root scan, merges over the fallback, and the new
/// object appears at its declared position. CPU-side assertions only — a
/// new (non-vendored) mesh draws nothing by the documented v0 limit.
#[test]
fn synthetic_cfg_file_places_new_object() {
    let dir = std::env::temp_dir().join(format!("t51_scenery_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("harvest_dome.cfg");
    std::fs::write(
        &file,
        "BEGIN_OBJECT harvest_dome
   VESSEL = HarvestDome
   MESH = HarvestDome
   LAT = 28.60833
   LON = -80.60444
   ALT = 5.0
   HEADING = 242.5
END_OBJECT\n",
    )
    .unwrap();

    let cfg = load_scenery_cfg(&[dir.clone()]);
    assert_eq!(
        cfg.len(),
        1,
        "root scan must discover the shipped-less file"
    );
    let merged = merge_scenery(KSC_MANIFEST, &cfg);
    assert_eq!(merged.len(), KSC_MANIFEST.len() + 1);
    let new = merged.iter().find(|e| e.mesh == "HarvestDome").unwrap();
    assert!((new.lat - 28.60833).abs() < 1e-12);
    assert!((new.lon + 80.60444).abs() < 1e-12);
    assert_eq!((new.alt_m, new.heading_deg, new.scale), (5.0, 242.5, 1.0));

    // Declared position is honoured by the very placement path the renderer
    // uses (landed_surface_state — same as ksc_scenery, one implementation).
    let eph = ephem::Ephemeris::new();
    let mjd = obcore::Mjd::new(60000.0);
    let got =
        physics::bridge::landed_surface_state(&eph, "Earth", new.lat, new.lon, new.alt_m, &mjd)
            .unwrap();
    let want = physics::bridge::landed_surface_state(&eph, "Earth", 28.60833, -80.60444, 5.0, &mjd)
        .unwrap();
    assert!((got.pos - want.pos).norm() < 1e-9);

    // The fallback contract: an empty/nonexistent root merges to the
    // manifest unchanged (cfg scan failure can never blank the base).
    let empty = load_scenery_cfg(&[dir.join("does_not_exist")]);
    assert!(empty.is_empty());
    assert_eq!(
        merge_scenery(KSC_MANIFEST, &empty).len(),
        KSC_MANIFEST.len()
    );
    let _ = std::fs::remove_dir_all(&dir);
}
