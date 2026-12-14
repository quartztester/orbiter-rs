// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! M5 camera controller tests (headless, deterministic): randomized event
//! stream invariants, damping decay, scroll clamps, and projection parity
//! against the renderer's `earth_view` on the verbatim upstream ISS fixture.

use app::camera::{InputEvent, Key, OrbitCamera, PITCH_LIMIT};
use obcore::Vec3;
use renderer::RenderView;

/// Fixture path helper (same layout as the renderer tests).
fn fixture(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// Deterministic xorshift64* — no rand crate, reproducible streams.
struct Rng(u64);
impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    /// Uniform in [-1, 1].
    fn unit(&mut self) -> f64 {
        (self.next_u64() as f64 / u64::MAX as f64) * 2.0 - 1.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next_u64() % n
    }
}

fn assert_pose_finite(cam: &OrbitCamera, target_pos: Vec3) {
    assert!(
        cam.yaw.is_finite() && cam.pitch.is_finite(),
        "angles finite"
    );
    assert!(cam.distance.is_finite(), "distance finite");
    let v = cam.render_view(target_pos);
    for c in [
        v.eye.x, v.eye.y, v.eye.z, v.target.x, v.target.y, v.target.z,
    ] {
        assert!(c.is_finite(), "view position finite");
    }
    assert!(
        v.up.x.is_finite() && v.up.y.is_finite() && v.up.z.is_finite(),
        "up finite"
    );
    assert!(v.fov_y.is_finite() && v.near.is_finite() && v.far.is_finite());
}

#[test]
fn randomized_event_stream_keeps_pose_valid() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for seed in 1..=8u64 {
        let mut cam = OrbitCamera::new(app::camera::CameraTarget::Body("Earth".into()));
        rng.0 = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let target_pos = Vec3::new(1.47e11, 2.1e10, -3.3e9);
        for step in 0..1000 {
            let ev = match rng.below(4) {
                0 => InputEvent::MouseDelta {
                    dx: rng.unit() * 200.0,
                    dy: rng.unit() * 200.0,
                },
                1 => InputEvent::Scroll(rng.unit() * 4.0),
                2 => InputEvent::Scroll(rng.unit() * 1e6), // clamp hammer
                _ => InputEvent::KeyPress(match rng.below(6) {
                    0 => Key::YawLeft,
                    1 => Key::YawRight,
                    2 => Key::PitchUp,
                    3 => Key::PitchDown,
                    _ => Key::ZoomIn,
                }),
            };
            cam.apply(&ev);
            cam.update(1.0 / 60.0);
            assert!(
                cam.pitch.abs() <= PITCH_LIMIT + 1e-12,
                "seed {seed} step {step}: pitch {} exceeded clamp",
                cam.pitch
            );
            assert!(
                cam.distance >= cam.min_distance && cam.distance <= cam.max_distance,
                "seed {seed} step {step}: distance {} out of clamp",
                cam.distance
            );
            // every 10th step also validates the full emitted frame
            if step % 10 == 0 {
                assert_pose_finite(&cam, target_pos);
            }
        }
    }
}

#[test]
fn damping_decays_monotonically_after_input_stops() {
    let mut cam = OrbitCamera::new(app::camera::CameraTarget::Body("Earth".into()));
    cam.apply(&InputEvent::MouseDelta {
        dx: 120.0,
        dy: -80.0,
    });
    cam.update(1.0 / 60.0); // integrate the input frame
    let mut prev = (cam.vel_yaw, cam.vel_pitch);
    for _ in 0..600 {
        cam.update(1.0 / 60.0);
        assert!(
            cam.vel_yaw.abs() <= prev.0.abs() + f64::EPSILON
                && cam.vel_pitch.abs() <= prev.1.abs() + f64::EPSILON,
            "velocity grew while idle: {:?} -> {:?}",
            prev,
            (cam.vel_yaw, cam.vel_pitch)
        );
        prev = (cam.vel_yaw, cam.vel_pitch);
    }
    assert!(
        cam.vel_yaw.abs() < 1e-10 && cam.vel_pitch.abs() < 1e-10,
        "velocity decays to ~0"
    );
}

#[test]
fn scroll_clamps_distance() {
    let mut cam = OrbitCamera::new(app::camera::CameraTarget::Body("Earth".into()));
    for _ in 0..400 {
        cam.apply(&InputEvent::Scroll(3.0));
    }
    assert_eq!(cam.distance, cam.min_distance, "scroll-in clamps at min");
    for _ in 0..400 {
        cam.apply(&InputEvent::Scroll(-3.0));
    }
    assert_eq!(cam.distance, cam.max_distance, "scroll-out clamps at max");
    // moderate scroll inward still moves from the clamp
    cam.apply(&InputEvent::Scroll(0.5));
    assert!(cam.distance < cam.max_distance);
}

/// Projection math identical to crates/renderer/tests/scenario.rs `project`
/// (the frame-agreement oracle required by the task).
fn project(p: Vec3, view: &RenderView, w: u32, h: u32) -> (f64, f64) {
    let f = (view.target - view.eye).normalized();
    let s = f.cross(view.up).normalized();
    let u = s.cross(f);
    let d = p - view.eye;
    let l = f.dot(d);
    let tan_half = (f64::from(view.fov_y) * 0.5).tan();
    let aspect = w as f64 / h as f64;
    let xn = (s.dot(d) / l) / tan_half / aspect;
    let yn = (u.dot(d) / l) / tan_half;
    ((xn + 1.0) * 0.5 * w as f64, (1.0 - yn) * 0.5 * h as f64)
}

#[test]
fn camera_view_matches_earth_view_on_iss_fixture() {
    // Same fixture + camera path as crates/renderer/tests/scenario.rs stage (b).
    let sc = scn::parse_file(fixture("upstream_iss.scn")).expect("fixture parses");
    let mjd = sc.environment.date.unwrap();
    let eph = ephem::Ephemeris::new();
    let states = physics::bridge::initial_states(&sc, &eph.system, &mjd);
    let (_, iss) = states.iter().find(|(n, _)| n == "ISS").expect("ISS state");
    let focus = physics::bridge::focus_body(&sc);
    let base = physics::bridge::primary_body(
        sc.vessels.iter().find(|v| v.name == "ISS").unwrap(),
        focus.as_deref(),
    );
    assert_eq!(base, "Earth");
    let pos = renderer::vessel_ecliptic_pos(&eph, &mjd, base, &iss.pos).unwrap();
    let view = renderer::earth_view(&eph, &mjd, base, &pos).expect("earth view");

    // Orbit camera re-parameterising that exact Earth-from-800km view.
    let cam = OrbitCamera::from_view(app::camera::CameraTarget::Vessel("ISS".into()), &view);
    let cam_view = cam.render_view(view.target);

    // Position parity: the eye/target offsets agree within 1e-6 (relative to
    // the ~7e6 m stand-off; absolute metres would exceed f64 ulp at 1 AU
    // magnitudes and the 1e-6 spec is a frame-agreement statement, so it is
    // checked relative and on the scaled render units the renderer uses).
    let d_ref = view.eye - view.target;
    let d_cam = cam_view.eye - cam_view.target;
    let rel = (d_cam - d_ref).norm() / d_ref.norm();
    assert!(rel < 1e-6, "eye offset mismatch {rel:e} (>= 1e-6)");
    let ru_ref = d_ref * view.scale;
    let ru_cam = d_cam * cam_view.scale;
    let rel_ru = (ru_cam - ru_ref).norm() / ru_ref.norm();
    assert!(rel_ru < 1e-6, "render-unit eye mismatch {rel_ru:e}");
    // The eye sits at Earth radius + 800 km from the PLANET CENTRE (module
    // contract of earth_view; |eye-target| is the eye->vessel range instead).
    let stand_off = (view.eye - eph.heliocentric("Earth", &mjd).unwrap()).norm();
    let earth_r = eph.body("Earth").unwrap().radius;
    assert!(
        (stand_off - (earth_r + 800_000.0)).abs() < 1.0,
        "earth_view stand-off off: {} vs {}",
        stand_off,
        earth_r + 800_000.0
    );
    assert!((cam.distance - d_ref.norm()).abs() / d_ref.norm() < 1e-12);
    assert!((f64::from(cam_view.fov_y) - f64::from(view.fov_y)).abs() < 1e-6);

    // Frame agreement: identical projections through the copied renderer
    // oracle — vessel position and the planet centre, at 1280x720.
    for (name, p) in [
        ("ISS", pos),
        ("Earth centre", eph.heliocentric("Earth", &mjd).unwrap()),
    ] {
        let (xr, yr) = project(p, &view, 1280, 720);
        let (xc, yc) = project(p, &cam_view, 1280, 720);
        assert!(
            (xr - xc).abs() < 1e-6 && (yr - yc).abs() < 1e-6,
            "{name}: pixel mismatch ({xr},{yr}) vs ({xc},{yc})"
        );
    }
}

/// Issue #18 premise check: internal view modes (cockpit/chase) do not
/// exist yet, so nothing resets orbit state through view cycling. What DOES
/// exist — the F focus cycle — must swap only the target. Full-field
/// snapshot pins that `retarget` preserves the whole track/orbit state
/// (mode, angles, distance, zoom, velocities, clamps, planes) across every
/// step of a wrap-around focus cycle, before view modes ever land.
#[test]
fn retarget_preserves_orbit_state_across_focus_cycle() {
    let vessels: Vec<String> = ["Ares", "ISS", "Vostok"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let mut cam = OrbitCamera::new(app::camera::CameraTarget::Body("Earth".into()));
    // Push every field off its default so a rebuild-on-cycle cannot pass.
    cam.apply(&InputEvent::MouseDelta { dx: 12.0, dy: -7.0 });
    cam.apply(&InputEvent::KeyPress(Key::ZoomIn));
    cam.apply(&InputEvent::Scroll(3.0));
    cam.update(1.0 / 60.0);
    cam.up = Vec3::new(0.1, 0.2, 0.97).normalized();
    cam.min_distance = 321.0;
    cam.max_distance = 4.5e10;
    cam.near = 0.05;
    cam.far = 900.0;
    cam.sky = false;
    cam.min_dot_px = Some(1.5);

    #[derive(PartialEq, Debug)]
    struct Snap {
        distance: f64,
        min_distance: f64,
        max_distance: f64,
        yaw: f64,
        pitch: f64,
        vel_yaw: f64,
        vel_pitch: f64,
        zoom: f64,
        up: (f64, f64, f64),
        near: f32,
        far: f32,
        sky: bool,
        min_dot_px: Option<f64>,
    }
    let snap = |c: &OrbitCamera| Snap {
        distance: c.distance,
        min_distance: c.min_distance,
        max_distance: c.max_distance,
        yaw: c.yaw,
        pitch: c.pitch,
        vel_yaw: c.vel_yaw,
        vel_pitch: c.vel_pitch,
        zoom: c.zoom,
        up: (c.up.x, c.up.y, c.up.z),
        near: c.near,
        far: c.far,
        sky: c.sky,
        min_dot_px: c.min_dot_px,
    };
    let before = snap(&cam);

    let mut idx: Option<usize> = None;
    for step in 0..4 {
        let i = app::controls::next_focus(&vessels, idx).expect("vessels");
        idx = Some(i);
        cam.retarget(app::camera::CameraTarget::Vessel(vessels[i].clone()));
        assert_eq!(
            cam.target.name(),
            vessels[step % 3],
            "target follows F cycle step {step}"
        );
        assert_eq!(
            snap(&cam),
            before,
            "orbit state reset on focus cycle step {step}"
        );
    }
}

// --- pilot-mode chase view (camera::chase_view / settle) ------------------

#[test]
fn chase_view_sits_behind_the_nose_and_rolls_with_the_vessel() {
    use app::camera::{chase_view, CHASE_UP};
    use obcore::{Mat3, Quat, Vec3};
    let pos = Vec3::new(1.0e7, 2.0e7, 3.0e7);
    let rot = Mat3::IDENTITY;
    let v = chase_view(pos, &rot, 150.0);
    let fwd = rot * Vec3::Z; // Orbiter nose axis
    let up = rot * Vec3::Y;
    let to_eye = v.eye - pos;
    assert!(to_eye.dot(fwd) < 0.0, "eye must sit behind the nose axis");
    assert!(to_eye.dot(up) > 0.0, "eye must sit above the nose axis");
    let expect = pos - fwd * 150.0 + up * 150.0 * CHASE_UP;
    assert!(((expect - v.eye).norm()) < 1e-9);
    assert_eq!(v.target, pos);
    assert!((v.scale - 1.0 / 150.0).abs() < 1e-12);
    // rotated 90 deg about X: nose points to -Y -> eye offset must be dominated
    // by the anti-nose direction (plus the intentional CHASE_UP lift, so compare
    // direction dominance rather than exact opposition).
    let rot90 = Mat3::rotation_x(std::f64::consts::FRAC_PI_2);
    let v2 = chase_view(pos, &rot90, 150.0);
    let nose = rot90 * Vec3::Z;
    let off = (v2.eye - pos).normalized();
    assert!(
        off.dot(-nose.normalized()) > 0.9,
        "eye offset must be dominated by -nose: off={off:?}"
    );
    let _ = Quat::IDENTITY;
}

#[test]
fn settle_k_is_exponential_and_clamped() {
    use app::camera::{lerp_pos, settle_k, CHASE_TAU};
    use obcore::Vec3;
    assert!((settle_k(CHASE_TAU, CHASE_TAU) - (1.0 - (-1.0f64).exp())).abs() < 1e-12);
    assert_eq!(settle_k(0.0, CHASE_TAU), 1.0); // dt<=0 snaps
    assert_eq!(settle_k(-1.0, CHASE_TAU), 1.0);
    let a = Vec3::ZERO;
    let b = Vec3::new(10.0, 0.0, 0.0);
    let m = lerp_pos(a, b, 0.25);
    assert!((m.x - 2.5).abs() < 1e-12);
    assert_eq!(lerp_pos(a, b, 1.0), b);
}
