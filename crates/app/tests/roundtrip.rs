// SPDX-License-Identifier: AGPL-3.0-or-later
//! T36: Back-to-menu drops the Scene and Enter rebuilds it through the
//! exact `build_scene` boot path. This is the headless proxy for that
//! round-trip: repeated build/drop on ONE device must neither panic
//! (wgpu validation) nor leak-assert.

use app::app::build_scene;

fn dg() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scenarios/dg_launch.scn")
}

#[test]
fn scene_build_drop_round_trip_no_panic() {
    let renderer = renderer::Renderer::headless(64, 64).expect("headless renderer");
    for i in 0..3 {
        let scene = build_scene(
            &renderer,
            &dg(),
            None,
            &orbitersdk_shim::registry::AddonRegistry::new(),
        )
        .unwrap_or_else(|e| panic!("build {i}: {e}"));
        drop(scene); // what UiAction::BackToMenu does with self.scene = None
    }
}
