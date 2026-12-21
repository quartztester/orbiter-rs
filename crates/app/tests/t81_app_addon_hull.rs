// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T81 (issue #24, final slice): a spawned addon vessel DRAWS its real hull
//! in the game scene. `app::attach_addon_hulls` is the exact call
//! `build_scene` makes after `spawn_addon_vessels`: the SSV Atlantis reads
//! its own `AddMesh` keys back through the shim and the hull (largest
//! resolvable `.msh` = `SSV\OV\OV`) lands in the native `VesselModels` slot,
//! so `renderer::scenario_items` — the draw-frame assembly `draw_frame`
//! calls verbatim — emits one DrawItem per hull part through the SAME
//! transform path native vessels use (no second transform path).
//!
//! Proof levels here: (a) hull key identity + part count tied to the parsed
//! hull file's bucketing, (b) the parts ride the app draw list (t66
//! planets-only delta rule), (c) a GPU smoke frame through the real
//! scenario_items items (T66 pattern; the silhouette pixel proof for this
//! exact mesh + bucketing lives in renderer/tests/t79_ssv_atlantis_meshes.rs).
//! Sub-meshes (VC, panels) need classic group transforms — deferred.
//!
//! Capability gates mirror t80/ssv_in_game.rs: unix + C++ compiler + SSV
//! tree, else honest SKIP. Temp dirs: temp_dir() + PID (no literal /tmp).

/// Process-global shim host slot + CWD: addon tests in this binary serialize.
fn t81_serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::OnceLock<std::sync::Mutex<()>> = std::sync::OnceLock::new();
    LOCK.get_or_init(|| std::sync::Mutex::new(()))
        .lock()
        .unwrap_or_else(|p| p.into_inner())
}

fn repo_root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// Same gate as t80/ssv_in_game.rs — build the staged SSV addon;
/// None = capability skip (printed).
#[cfg(unix)]
fn prepared_ssv_addon() -> Option<std::path::PathBuf> {
    let raw = std::env::var("SSV_SRC")
        .unwrap_or_else(|_| "/root/workspace/SSV/Orbitersdk/Space Shuttle Vessel/SSVlib".into());
    let p = std::path::PathBuf::from(raw);
    let modules = if p.file_name().is_some_and(|n| n == "SSVlib") {
        p.parent().map(|x| x.to_path_buf()).unwrap_or(p)
    } else {
        p
    };
    if !modules.is_dir() {
        eprintln!("SKIP: SSV tree not reachable ({modules:?})");
        return None;
    }
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "g++".into());
    if std::process::Command::new(&cxx)
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("SKIP: no C++ compiler ({cxx}) for the SSV addon build");
        return None;
    }
    let out = std::process::Command::new("bash")
        .arg(repo_root().join("scripts/build_ssv_addon.sh"))
        .env("CXX", &cxx)
        .output()
        .expect("run scripts/build_ssv_addon.sh");
    if out.status.code() == Some(2) {
        eprintln!(
            "SKIP: build_ssv_addon.sh capability gate: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        return None;
    }
    assert!(
        out.status.success(),
        "SSV addon build failed:\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let so = repo_root().join("Addon/ext/SSV_Atlantis.so");
    so.exists().then_some(so)
}

/// The game draw path on a real SSV Atlantis (same classic-CWD staging as
/// t80): spawn through `spawn_addon_vessels`, attach through
/// `attach_addon_hulls`, assert the hull DrawItems ride `scenario_items`.
#[cfg(unix)]
#[test]
fn t81_spawned_addon_vessel_draws_real_hull() {
    let _g = t81_serial();
    let Some(so) = prepared_ssv_addon() else {
        return;
    };
    let dir = std::env::temp_dir().join(format!("orbiter-t81-hull-{}", std::process::id()));
    std::fs::remove_dir_all(&dir).ok();
    std::fs::create_dir_all(&dir).unwrap();
    let addon_dir = dir.join("Addon");
    std::fs::create_dir_all(&addon_dir).unwrap();
    std::fs::copy(&so, addon_dir.join("SSV_Atlantis.so")).unwrap();

    // Classic CWD = Orbiter root (identical staging to t80).
    let ssv_root = repo_root().join("SSV");
    for (src, lit) in [
        ("Config/SSV_RunwayDB.csv", "Config\\SSV_RunwayDB.csv"),
        ("Missions/SSV/STS-61G.json", "Missions\\SSV\\STS-61G.json"),
    ] {
        let from = ssv_root.join(src);
        if !from.exists() {
            eprintln!("SKIP: SSV data file missing ({from:?}) — fixture stale");
            return;
        }
        std::fs::copy(&from, dir.join(lit)).expect("stage classic-relative data");
    }
    std::fs::create_dir_all(dir.join("Config/Vessels")).unwrap();
    std::fs::write(
        dir.join("Config/Vessels/Atlantis.cfg"),
        "EIUDataRecorder TRUE\nRHCRate 0.25\nBrakeRate 1.5\nAlarm1x TRUE\n",
    )
    .unwrap();
    std::env::set_current_dir(&dir).expect("chdir to classic-CWD scratch");

    let block = std::fs::read_to_string(
        repo_root().join("crates/orbitersdk_shim/tests/fixtures/ssv_sts61g_atlantis_vessel.scn"),
    )
    .expect("VESSEL block fixture");
    let scn_text = format!("BEGIN_HEADER\nDATE 52000.5\nEND_HEADER\nBEGIN_SHIPS\nAtlantis:Atlantis\n{block}END\nEND_SHIPS\n");
    let scn_path = dir.join("t81_atlantis.scn");
    std::fs::write(&scn_path, &scn_text).unwrap();
    let scenario = scn::parse_file(&scn_path).expect("t81 scenario parses");

    let addons = orbitersdk_shim::registry::AddonRegistry::scan(&addon_dir);
    let _ = addons.take_log();
    let eph = ephem::Ephemeris::new();
    let mjd = scenario
        .environment
        .date
        .unwrap_or_else(|| obcore::Mjd::new(51545.0));
    let sims = app::app::seed_sims(&scenario, &eph, &mjd);
    let live = app::app::spawn_addon_vessels(&scenario, &sims, mjd, &addons, &scn_text);
    assert_eq!(
        live.len(),
        1,
        "addon vessel must spawn through the game path"
    );

    let mut renderer = match renderer::Renderer::headless(640, 480) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            return;
        }
    };
    eprintln!("adapter: {}", renderer.adapter_name());

    // build_scene's VesselModels (its mesh roots = the vendored fixtures,
    // see `meshes_dir`): pre-attach, Atlantis resolves to the procedural
    // ShuttleA stand-in — the thing the real hull must REPLACE.
    let roots = vec![repo_root().join("tests/fixtures")];
    let mut models = renderer::VesselModels::new(&renderer, &roots, &scenario.vessels);
    let standin = models
        .model("Atlantis")
        .expect("procedural stand-in resolves pre-attach")
        .0
        .len();

    // ---- THE wiring: build_scene's attach call ----
    let attached = app::app::attach_addon_hulls(&renderer, &mut models, &scenario, &live, &addons);
    assert_eq!(attached.len(), 1, "no hull attached: {attached:?}");
    let (class, key) = &attached[0];
    assert_eq!(class, "Atlantis");
    assert!(
        key.eq_ignore_ascii_case("SSV\\OV\\OV"),
        "hull pick must be the OV hull key, got {key:?}"
    );

    // Parts tie to the hull FILE: same count as the T79 bucketing of the
    // parsed mesh (split_parts == host_meshes::bucket_mesh rule).
    let hull_mesh = renderer::host_meshes::resolve_mesh(key).expect("hull parses");
    let buckets = renderer::host_meshes::bucket_mesh(&hull_mesh).len();
    let (parts, radius) = models.model("Atlantis").expect("class resolved");
    eprintln!(
        "T81 attach: class={class} key={key:?} hull parts={} (buckets={buckets}, stand-in parts={standin}, radius={radius:.1} m)",
        parts.len()
    );
    assert!(
        !parts.is_empty() && parts.len() > 1,
        "hull must bucket into >1 part"
    );
    assert_eq!(parts.len(), buckets, "attached parts != hull-file buckets");
    assert_ne!(
        parts.len(),
        standin,
        "real hull must differ from the stand-in"
    );
    assert!(!models.unresolved.iter().any(|c| c == "Atlantis"));

    // ---- draw-list proof: hull parts ride the app's scenario_items ----
    let assets = std::env::var("ORBITER_ASSETS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| repo_root().join("assets"));
    let scene = renderer::SolarSystemScene::new(&renderer, &assets.join("textures/planetary"))
        .expect("planet textures load");
    let target = app::camera::CameraTarget::Vessel("Atlantis".into());
    let target_pos = app::camera::resolve_target_pos(&eph, &mjd, &scenario, &target)
        .expect("Atlantis target position");
    let camera = renderer::earth_view(&eph, &mjd, "Earth", &target_pos)
        .map(|ev| app::camera::OrbitCamera::from_view(target.clone(), &ev))
        .expect("earth view for Atlantis");
    let view = camera.render_view(target_pos);
    let items = renderer::scenario_items(
        &scene,
        &models,
        &eph,
        &mjd,
        &scenario,
        &view,
        480,
        Some(30.0),
    );
    let mut no_ships = scenario.clone();
    no_ships.vessels.clear();
    let empty_models = renderer::VesselModels::new(&renderer, &roots, &no_ships.vessels);
    let planets_only = renderer::scenario_items(
        &scene,
        &empty_models,
        &eph,
        &mjd,
        &no_ships,
        &view,
        480,
        Some(30.0),
    );
    let vessel_items = items.len() - planets_only.len();
    eprintln!(
        "T81 app-frame: hull parts={} vessel draw items={vessel_items}",
        parts.len()
    );
    assert_eq!(
        vessel_items,
        parts.len(),
        "hull parts must ride the app draw list (t66 delta rule)"
    );

    // ---- GPU smoke: the app-bucketed hull parts rasterize. ----
    // Parent fix over the child's version, which "passed" by counting
    // Earth's pixels with the ship outside the frame. Two findings pinned:
    // (1) IN-PLACE close-range pixel proof is vacuous at 1 AU: scenario
    //     items carry ABSOLUTE pos*scale translations while the f32 view
    //     matrix centers on eye*scale (|eye*scale| ~ 1e9 render units ->
    //     f32 ulp ~100 units swamps a 20 m hull). This is a PRE-EXISTING,
    //     native-wide precision wall of the render-unit scheme (planets
    //     dodge it via f64 eye-relative transforms; vessels only dodge it
    //     in wide views because the locator floor inflates them). Tracked
    //     separately; NOT introduced by addons.
    // (2) What this slice CAN prove: the app's attach layer produces
    //     hull DrawItems (same GpuMeshes, same bucketing, same transform
    //     struct as natives) that rasterize as a shuttle. Re-center and
    //     re-scale the exact app-generated items into a studio frame —
    //     nothing re-buckets, nothing re-parses.
    let wide = renderer::scenario_items(
        &scene,
        &models,
        &eph,
        &mjd,
        &scenario,
        &view,
        480,
        Some(30.0),
    );
    let wide_planets = renderer::scenario_items(
        &scene,
        &empty_models,
        &eph,
        &mjd,
        &no_ships,
        &view,
        480,
        Some(30.0),
    );
    assert_eq!(
        wide.len() - wide_planets.len(),
        parts.len(),
        "hull parts must ride the app draw list (t66 delta rule)"
    );
    let hull_src = &wide[wide_planets.len()..];
    assert!(!hull_src.is_empty());
    let c = hull_src[0].transform.translation;
    // Normalize from the items' ACTUAL scale (wide view scale = 1/dist):
    // part scales land at ~0.7, so the 20.6 m hull spans ~15 render units.
    let k = 0.7 / hull_src[0].transform.scale;
    let hull: Vec<renderer::DrawItem> = hull_src
        .iter()
        .map(|it| renderer::DrawItem {
            mesh: it.mesh,
            transform: renderer::ModelTransform {
                rotation: it.transform.rotation,
                translation: (it.transform.translation - c) * k,
                scale: it.transform.scale * k,
            },
            albedo: it.albedo,
            textures: it.textures,
            light_dir: it.light_dir,
            lit: it.lit,
            light_override: it.light_override,
            transparent: it.transparent,
            dome: it.dome,
        })
        .collect();
    let studio = renderer::RenderView {
        eye: obcore::Vec3 {
            x: 45.0,
            y: 35.0,
            z: 70.0,
        },
        target: obcore::Vec3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        up: obcore::Vec3 {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        },
        scale: 1.0,
        near: 0.5,
        far: 500.0,
        fov_y: 0.7,
        sky: false,
        min_dot_px: None,
    };
    renderer::apply_view(&mut renderer, &studio);
    let img = renderer.render_items(&hull, [0.0, 0.0, 0.0, 1.0]);
    let img_empty = renderer.render_items(&[], [0.0, 0.0, 0.0, 1.0]);
    let out = repo_root().join("shots/t81_atlantis_app_hull.png");
    if let Some(d) = out.parent() {
        std::fs::create_dir_all(d).ok();
    }
    renderer::save_png(&out, 640, 480, &img).expect("save frame png");
    let diff = img
        .chunks_exact(4)
        .zip(img_empty.chunks_exact(4))
        .filter(|(a, b)| a[0] != b[0] || a[1] != b[1] || a[2] != b[2])
        .count();
    let mut colors = std::collections::HashSet::new();
    for p in img.chunks_exact(4) {
        if p[0] > 8 || p[1] > 8 || p[2] > 8 {
            colors.insert((p[0] / 16, p[1] / 16, p[2] / 16));
        }
    }
    eprintln!(
        "T81 app-hull studio: silhouette delta={diff} px, distinct>>4 colors={} — wrote {}",
        colors.len(),
        out.display()
    );
    assert!(
        diff > 3000,
        "app-attached hull parts do not rasterize: delta {diff} px"
    );
    assert!(
        colors.len() > 5,
        "hull rasterizes flat — bucketing/albedo lost: {colors:?}"
    );

    drop(live); // shim destroy path clean
    drop(addons);
    std::fs::remove_dir_all(&dir).ok();
}

#[cfg(not(unix))]
#[test]
fn t81_spawned_addon_vessel_draws_real_hull() {
    eprintln!("SKIP: SSV addon app path is unix-only");
}
