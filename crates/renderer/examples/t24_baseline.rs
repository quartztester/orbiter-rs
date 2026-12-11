// SPDX-License-Identifier: AGPL-3.0-or-later
// T24 fixture: renders the upstream ISS scenario through `earth_view` at
// 1280x720 (identical setup to tests/scenario.rs stage b, including vessels)
// and dumps the raw RGBA bytes so the opaque-path byte hash can be recorded
// BEFORE and AFTER the T24 transparency-pipeline change. Delete once the
// recorded hashes in tests/rings_clouds.rs are verified on both adapters?
// Keep: the rings_clouds test re-derives the same render in-process.
use obcore::Mjd;
use renderer::{
    apply_view, earth_view, scenario_items, vessel_ecliptic_pos, RenderView, Renderer,
    SolarSystemScene, VesselModels,
};

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or("/tmp/t24_fixture.rgba".into());
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let roots = vec![std::env::var("ORBITER_REF")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| root.clone())];
    const W: u32 = 1280;
    const H: u32 = 720;
    let sc = scn::parse_file(root.join("upstream_iss.scn")).expect("fixture parses");
    let mjd = sc.environment.date.unwrap();
    let mut r = Renderer::headless(W, H).expect("adapter");
    eprintln!("adapter: {}", r.adapter_name());
    let eph = ephem::Ephemeris::new();
    let mut scene = SolarSystemScene::new(&r, &root.join("../../assets/textures/planetary"))
        .expect("textures load");
    if std::env::args().nth(2).as_deref() == Some("noeffects") {
        scene.show_rings = false;
        scene.show_clouds = false;
    }
    let models = VesselModels::new(&r, &roots, &sc.vessels);
    let states = physics::bridge::initial_states(&sc, &eph.system, &mjd);
    let (_, iss) = states.iter().find(|(n, _)| n == "ISS").expect("ISS state");
    let focus = physics::bridge::focus_body(&sc);
    let base = physics::bridge::primary_body(
        sc.vessels.iter().find(|v| v.name == "ISS").unwrap(),
        focus.as_deref(),
    );
    let pos = vessel_ecliptic_pos(&eph, &mjd, &base, &iss.pos).unwrap();
    let view: RenderView = earth_view(&eph, &mjd, &base, &pos).unwrap();
    let items = scenario_items(&scene, &models, &eph, &mjd, &sc, &view, H, Some(30.0));
    apply_view(&mut r, &view);
    let img = r.render_items(&items, [0.0, 0.0, 0.0, 1.0]);
    std::fs::write(&out, &img).expect("write");
    println!("ADAPTER {}", r.adapter_name());
    println!("BYTES {}", img.len());
    let _ = Mjd::new(0.0);
}
