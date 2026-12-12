// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T57 (issue #13) app-level gate: an animated group on a DOCKED vessel
//! keeps toggling across frame steps while the dock link stays rigid.
//!
//! This is the exact upstream #227 regression class pinned at our seam:
//! upstream froze `clbkAnimate` for attached/docked vessels. Here the same
//! composition the windowed `draw_frame` step section performs — step the
//! partner, re-derive the docked child, `anim.step(dt_sim)`,
//! `anim.apply(renderer, models)` — runs on a real `DockLink` pair, and the
//! observed visibility timeline must equal the pure clock's timeline
//! (`blink_on` at the frame times), i.e. dock state changed nothing.
//!
//! Fixture: synthetic two-group mesh (class `AnimTest`), group 0 on its own
//! material, so the T46 seam's part bucketing is the observable: group
//! visible -> 2 parts, hidden -> 1 part.

use obcore::{BodyState, Quat, Vec3};
use physics::{Primary, VesselConfig, VesselSim};
use renderer::animation::{blink_on, AnimDesc, AnimHost};
use renderer::{Renderer, VesselModels};
use scn::Vessel;

const MU_EARTH: f64 = 3.986004418e14; // same constant as physics docking tests

/// 0.2 s period, dt 0.05 s -> flips every 2 frames, observable fast.
const TEST_DESCS: &[AnimDesc] = &[AnimDesc {
    class: "AnimTest",
    group: 0,
    period_s: 0.2,
    phase: 0.0,
    note: "test blink",
}];

// Same two-group MSH as the T46 visibility test (one material per group).
const MSH: &str = "\
MSHX1
GROUPS 2
MATERIAL 1
GEOM 3 1
-1 0 0 0 0 1 0 0
1 0 0 0 0 1 0 0
0 1 0 0 0 1 0 0
0 1 2
MATERIAL 2
GEOM 3 1
0 -1 0 0 0 1 0 0
0 1 0 0 0 1 0 0
1 0 0 0 0 1 0 0
0 1 2
MATERIALS 2
m0
MATERIAL m0
1 0 0 1
1 0 0 1
0 0 0 0
1 0 0 1
m1
MATERIAL m1
0 1 0 1
0 1 0 1
0 0 0 0
1 0 0 1
";

fn headless_or_skip(w: u32, h: u32) -> Option<Renderer> {
    match Renderer::headless(w, h) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

fn leo(pos_x: f64) -> VesselSim {
    let primary = Primary::from_body(planetary::sol().lookup("Earth").unwrap());
    let st = BodyState::with_attitude(
        Vec3::new(pos_x, 0.0, 0.0),
        Vec3::new(0.0, (MU_EARTH / pos_x).sqrt(), 0.0),
        Quat::IDENTITY,
    );
    VesselSim::orbital(VesselConfig::default(), primary, st)
}

#[test]
fn docked_vessel_animation_keeps_toggling() {
    let mut renderer = match headless_or_skip(64, 64) {
        Some(r) => r,
        None => return,
    };
    let dir = std::env::temp_dir().join(format!("t57_anim_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("tmpdir");
    std::fs::write(
        dir.join("AnimTest.cfg"),
        "ClassName = AnimTest\nMeshname = t57_anim\n",
    )
    .unwrap();
    std::fs::write(dir.join("t57_anim.msh"), MSH).unwrap();

    let mut v = Vessel::default();
    v.name = "anim".into();
    v.class_name = Some("AnimTest".into());
    let mut models = VesselModels::new(&renderer, &[dir.clone()], &[v]);
    assert!(
        models.unresolved.iter().all(|c| c != "AnimTest"),
        "fixture class must resolve, got {:?}",
        models.unresolved
    );

    // Rigid docked pair (T30 dock_to capture path, same as wire_docks).
    let mut parent = leo(7_000_000.0);
    let mut child = leo(7_000_001.0);
    child.dock_to(&parent, "P", "0", "0");
    assert!(child.is_docked());

    let mut anim = AnimHost::with_descs(TEST_DESCS);
    let dt = 0.05;
    let d_off = child.dock.as_ref().unwrap().d_off;
    let mut vis_timeline = Vec::new();
    let mut pure_timeline = Vec::new();
    for k in 0..30 {
        parent.step(dt);
        child.apply_dock(&parent);
        anim.step(dt);
        anim.apply(&mut renderer, &mut models);
        assert!(child.is_docked(), "frame {k}: dock link lost mid-run");
        // Rigid: body-frame offset preserved (partner-derived state, T30).
        let rel = parent
            .att()
            .to_mat3()
            .tmul(child.state.pos - parent.state.pos);
        assert!(
            (rel - d_off).norm() < 1e-6,
            "frame {k}: docked child not rigidly derived"
        );
        let parts = models.model("AnimTest").expect("model").0.len();
        assert!((1..=2).contains(&parts), "frame {k}: parts {parts}");
        vis_timeline.push(parts == 2);
        pure_timeline.push(blink_on(&TEST_DESCS[0], anim.sim_time()));
    }
    std::fs::remove_dir_all(&dir).ok();

    // The dock-carrying loop toggled the group (>= 2 flips) AND matched the
    // dock-blind pure clock exactly — nothing about the dock altered it.
    let flips = vis_timeline.windows(2).filter(|w| w[0] != w[1]).count();
    assert!(
        flips >= 4,
        "animated group must toggle across steps while docked, flips={flips}"
    );
    assert_eq!(
        vis_timeline, pure_timeline,
        "docked visibility diverged from the pure animation clock"
    );
    assert!(vis_timeline.iter().any(|&v| v) && vis_timeline.iter().any(|&v| !v));
}
