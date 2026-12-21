// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! M5 orbit-fly camera controller — pure state, zero wgpu/winit: input
//! arrives as plain [`InputEvent`]s, [`OrbitCamera::update`] integrates one
//! frame, and [`OrbitCamera::render_view`] emits the renderer's
//! [`RenderView`]. Fully unit-testable headless (see tests/camera.rs).
//!
//! Model: the eye orbits `target_pos` at `distance`, placed by yaw/pitch
//! around a stored `up` axis. Mouse/key input feeds angular velocity; every
//! frame `update(dt)` integrates it and decays it geometrically
//! (`damping^(dt*60)` per second, monotone). Pitch clamps at ±85°, distance
//! clamps at `[min_distance, max_distance]`, FOV clamps at 10°..120°.
//!
//! `from_view` recovers yaw/pitch/distance from any existing `RenderView`
//! (e.g. `renderer::earth_view`), and `render_view` rebuilds it exactly —
//! the projection-parity test pins that round-trip.

use obcore::{Mjd, Vec3};
use renderer::RenderView;

/// Hard pitch limit, radians (±85° — 5° short of the poles).
pub const PITCH_LIMIT: f64 = 85f64.to_radians();

/// What the camera orbits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CameraTarget {
    /// Ephemeris body by name ("Earth", "Sun", …).
    Body(String),
    /// Scenario vessel by name.
    Vessel(String),
}

impl CameraTarget {
    pub fn name(&self) -> &str {
        match self {
            CameraTarget::Body(n) | CameraTarget::Vessel(n) => n,
        }
    }
}

/// Keyboard actions (mapped from winit keys in `app.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    YawLeft,
    YawRight,
    PitchUp,
    PitchDown,
    ZoomIn,
    ZoomOut,
}

/// One input event, plain data (mouse-drag deltas, wheel steps, keys).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InputEvent {
    /// Mouse drag in pixels since the previous event.
    MouseDelta {
        dx: f64,
        dy: f64,
    },
    /// Scroll wheel step (positive = zoom in), line or pixel-normalised.
    Scroll(f64),
    KeyPress(Key),
    /// F6: key release — zeroes the held rotation level (Look mode).
    KeyRelease(Key),
}

/// Default vertical FOV (radians) — matches the renderer's `FOV_Y`.
pub const BASE_FOV: f64 = std::f64::consts::FRAC_PI_4;
/// Rad/s of angular velocity added per pixel of mouse drag.
pub const MOUSE_GAIN: f64 = 0.005;
/// Rad/s of angular velocity added per key press.
pub const KEY_GAIN: f64 = 0.5;
/// `distance *= exp(-amount * SCROLL_GAIN)` per scroll step / zoom key.
pub const SCROLL_GAIN: f64 = 0.25;
/// Velocity retained per 1/60 s after input stops (geometric, monotone).
pub const DAMPING: f64 = 0.9;
pub const MIN_FOV: f64 = 10f64.to_radians();
pub const MAX_FOV: f64 = 120f64.to_radians();

/// Orbit-fly camera state; see module docs.
#[derive(Clone, Debug)]
pub struct OrbitCamera {
    pub target: CameraTarget,
    /// Eye-to-target distance, metres.
    pub distance: f64,
    pub min_distance: f64,
    pub max_distance: f64,
    pub yaw: f64,
    pub pitch: f64,
    /// Angular velocity, rad/s (damped by `update`).
    pub vel_yaw: f64,
    pub vel_pitch: f64,
    /// F6: held rotation-key level (press = ±1 scaled by camera_speed,
    /// release = 0). Look-mode rotation is LEVEL-driven like Pilot's
    /// attitude latch: `vel_*`-only impulses made held-key speed depend
    /// on the per-OS key-repeat rate (different on every machine — the
    /// canonical "input feels unreliable").
    pub level_yaw: f64,
    pub level_pitch: f64,
    /// FOV scale: `fov_y = BASE_FOV / zoom`, clamped to MIN_FOV..MAX_FOV.
    pub zoom: f64,
    /// Orbit pole. Ecliptic scenes use `Vec3::Z`; `from_view` stores the
    /// view's own up so the round-trip is exact.
    pub up: Vec3,
    /// Near/far planes in RENDER UNITS (same convention as `RenderView`).
    pub near: f32,
    pub far: f32,
    pub sky: bool,
    pub min_dot_px: Option<f64>,
}

impl OrbitCamera {
    /// Sensible solar-system defaults: 100 km .. 100 AU, ecliptic up.
    pub fn new(target: CameraTarget) -> Self {
        OrbitCamera {
            target,
            distance: 1.0e7,
            min_distance: 1.0e2,
            max_distance: 1.0e11,
            yaw: 0.0,
            pitch: 0.3,
            vel_yaw: 0.0,
            vel_pitch: 0.0,
            level_yaw: 0.0,
            level_pitch: 0.0,
            zoom: 1.0,
            up: Vec3::Z,
            // 0.001 (was 0.02): near is in render units (1 unit = orbit
            // distance), so 0.02 punched a growing near-clip hole in the
            // target planet's front cap while dollying in (Earth clipped
            // within ~130 km altitude). Depth32Float keeps precision at
            // the near end, the ratio to far=500 is harmless.
            near: 0.001,
            far: 500.0,
            sky: true,
            min_dot_px: None,
        }
    }

    /// Deterministic orthonormal [e0, e1] basis of the plane ⟂ `up`.
    /// Same function on both sides of the from_view/render_view round trip.
    fn basis(up: Vec3) -> (Vec3, Vec3) {
        let a = if up.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
        let e0 = (a - up * up.dot(a)).normalized();
        let e1 = up.cross(e0).normalized();
        (e0, e1)
    }

    /// Unit eye-offset direction for the current yaw/pitch.
    fn direction(&self) -> Vec3 {
        let (e0, e1) = Self::basis(self.up);
        let (cp, sp) = (self.pitch.cos(), self.pitch.sin());
        e0 * (cp * self.yaw.cos()) + e1 * (cp * self.yaw.sin()) + self.up * sp
    }

    /// Recover the state of any existing view (exact round trip with
    /// [`render_view`](Self::render_view), modulo f64 rounding ~1e-16 rel).
    pub fn from_view(target: CameraTarget, view: &RenderView) -> Self {
        let d = view.eye - view.target;
        let distance = d.norm();
        let up = view.up.normalized();
        let (e0, e1) = Self::basis(up);
        let u = if distance > 0.0 {
            d * (1.0 / distance)
        } else {
            up
        };
        let pitch = u.dot(up).clamp(-1.0, 1.0).asin();
        let yaw = u.dot(e1).atan2(u.dot(e0));
        OrbitCamera {
            target,
            distance: distance.clamp(1e-9, 1e300),
            min_distance: 1e-9,
            max_distance: 1e300,
            yaw,
            pitch,
            vel_yaw: 0.0,
            vel_pitch: 0.0,
            level_yaw: 0.0,
            level_pitch: 0.0,
            // fov_y() clamps to MIN_FOV..MAX_FOV — zoom must clamp to the
            // SAME window (BASE_FOV/fov bounds) or the from_view/render_view
            // round trip silently snaps the FOV for any view seeded outside
            // it (old 7.2 allowed 6.25°, below MIN_FOV's 10°).
            zoom: (BASE_FOV / f64::from(view.fov_y)).clamp(BASE_FOV / MAX_FOV, BASE_FOV / MIN_FOV),
            up,
            near: view.near,
            far: view.far,
            sky: view.sky,
            min_dot_px: view.min_dot_px,
        }
    }

    /// Swap what the camera orbits (F focus cycle), preserving ALL orbit
    /// state: yaw/pitch/distance/zoom/up/velocities/clamps/planes untouched.
    ///
    /// Issue #18 hook: internal view modes (cockpit/chase, upstream 739)
    /// land later. Any view change or target swap MUST route through this
    /// method — rebuilding the `OrbitCamera` (only `startup_camera`/
    /// `build_scene` may, i.e. scenario load) would reset the track/orbit
    /// state the issue requires to persist. Pinned by
    /// `retarget_preserves_orbit_state_across_focus_cycle` in tests/camera.rs.
    pub fn retarget(&mut self, target: CameraTarget) {
        self.target = target;
    }

    /// Apply one input event (velocity impulse or immediate distance change).
    pub fn apply(&mut self, ev: &InputEvent) {
        match *ev {
            InputEvent::MouseDelta { dx, dy } => {
                self.vel_yaw -= dx * MOUSE_GAIN;
                self.vel_pitch -= dy * MOUSE_GAIN;
            }
            InputEvent::Scroll(amount) => {
                self.set_distance(self.distance * (-amount * SCROLL_GAIN).exp());
            }
            InputEvent::KeyPress(key) => match key {
                // F6: rotation keys LATCH a level (release zeroes it);
                // held-key speed is then OS-repeat independent.
                Key::YawLeft => self.level_yaw = 1.0,
                Key::YawRight => self.level_yaw = -1.0,
                Key::PitchUp => self.level_pitch = 1.0,
                Key::PitchDown => self.level_pitch = -1.0,
                Key::ZoomIn => self.set_distance(self.distance * (-SCROLL_GAIN).exp()),
                Key::ZoomOut => self.set_distance(self.distance * SCROLL_GAIN.exp()),
            },
            InputEvent::KeyRelease(key) => match key {
                Key::YawLeft | Key::YawRight => self.level_yaw = 0.0,
                Key::PitchUp | Key::PitchDown => self.level_pitch = 0.0,
                Key::ZoomIn | Key::ZoomOut => {}
            },
        }
    }

    fn set_distance(&mut self, d: f64) {
        if d.is_finite() {
            self.distance = d.clamp(self.min_distance, self.max_distance);
        }
    }

    /// Integrate one frame: yaw/pitch from velocity, pitch clamp, then
    /// geometric velocity decay (monotone while no input arrives).
    pub fn update(&mut self, dt: f64) {
        if !(dt.is_finite() && dt > 0.0) {
            return;
        }
        self.yaw += (self.vel_yaw + self.level_yaw * KEY_GAIN) * dt;
        self.pitch += (self.vel_pitch + self.level_pitch * KEY_GAIN) * dt;
        if self.pitch > PITCH_LIMIT {
            self.pitch = PITCH_LIMIT;
            self.vel_pitch = self.vel_pitch.min(0.0);
        } else if self.pitch < -PITCH_LIMIT {
            self.pitch = -PITCH_LIMIT;
            self.vel_pitch = self.vel_pitch.max(0.0);
        }
        if !self.yaw.is_finite() {
            self.yaw = 0.0;
            self.vel_yaw = 0.0;
        }
        self.vel_yaw *= DAMPING.powf(dt * 60.0);
        self.vel_pitch *= DAMPING.powf(dt * 60.0);
    }

    /// Vertical FOV, radians (clamped).
    pub fn fov_y(&self) -> f32 {
        (BASE_FOV / self.zoom).clamp(MIN_FOV, MAX_FOV) as f32
    }

    /// Current eye position for a target at `target_pos` (metres).
    pub fn eye(&self, target_pos: Vec3) -> Vec3 {
        target_pos + self.direction() * self.distance
    }

    /// The frame's camera as a renderer `RenderView` (scale = 1/distance,
    /// the T13 f32-ulp rule every scene view uses).
    pub fn render_view(&self, target_pos: Vec3) -> RenderView {
        RenderView {
            eye: self.eye(target_pos),
            target: target_pos,
            up: self.up,
            scale: 1.0 / self.distance,
            near: self.near,
            far: self.far,
            fov_y: self.fov_y(),
            sky: self.sky,
            min_dot_px: self.min_dot_px,
        }
    }
}

// ---------------------------------------------------------------------------
// Pilot-mode chase camera (pure; the app lerps between successive calls)
// ---------------------------------------------------------------------------

/// Default chase distance (m) behind the focus vessel at scenario load.
pub const CHASE_DIST0: f64 = 150.0;
pub const CHASE_MIN: f64 = 20.0;
pub const CHASE_MAX: f64 = 5000.0;
/// Exponential-settle time constant (s) for the chase eye/target follow.
pub const CHASE_TAU: f64 = 0.25;
/// Chase eye height above the nose axis, as a fraction of the distance.
pub const CHASE_UP: f64 = 0.25;
/// Chase near/far in RENDER UNITS (scale = 1/dist): near ~0.7 m and far
/// ~22 km at the 150 m default, keeping Earth's limb inside the frustum.
pub const CHASE_NEAR: f32 = 0.005;
pub const CHASE_FAR: f32 = 150.0;

/// Linear blend factor for an exponential settle over `tau` seconds.
pub fn settle_k(dt: f64, tau: f64) -> f64 {
    if !(dt.is_finite() && dt > 0.0) {
        return 1.0;
    }
    1.0 - (-dt / tau).exp()
}

/// Blend two positions (`k` in 0..=1).
pub fn lerp_pos(a: Vec3, b: Vec3, k: f64) -> Vec3 {
    a * (1.0 - k) + b * k
}

/// One chase-camera tick: the ANCHOR sticks exactly to the wanted target
/// (a lagged anchor cannot track a target moving at surface-rotation or
/// orbital speed — it parks kilometres off-axis and films empty sky),
/// while the eye OFFSET settles toward `want_eye - want_target` so
/// user-driven zoom/rotate stays smooth. `slot` is `(name, eye, target)`;
/// a name change snaps both. Returns the applied `(eye, target)`.
pub fn chase_settle(
    slot: &mut Option<(String, Vec3, Vec3)>,
    name: &str,
    want: &RenderView,
    k: f64,
) -> (Vec3, Vec3) {
    match slot {
        Some((n, e, t)) if *n == name => {
            let off_prev = *e - *t;
            *t = want.target;
            *e = want.target + lerp_pos(off_prev, want.eye - want.target, k);
            (*e, *t)
        }
        s => {
            *s = Some((name.to_string(), want.eye, want.target));
            (want.eye, want.target)
        }
    }
}

/// Desired chase view for a vessel at `pos` (metres, render frame) with
/// world attitude `rot` (the SAME `Mat3` `scenario_items` draws the mesh
/// with: Rx(obliq) * vessel_attitude). Orbiter nose axis is body +Z, up +Y,
/// so the eye sits `-dist` along the nose, raised `CHASE_UP * dist` along
/// the vessel up and looks back at the hull.
pub fn chase_view(pos: Vec3, rot: &obcore::Mat3, dist: f64) -> RenderView {
    let dist = dist.clamp(CHASE_MIN, CHASE_MAX);
    let fwd = *rot * Vec3::Z;
    let up = *rot * Vec3::Y;
    let eye = pos - fwd * dist + up * dist * CHASE_UP;
    RenderView {
        eye,
        target: pos,
        up,
        scale: 1.0 / dist,
        near: CHASE_NEAR,
        // Chase frustum in render units (world = units * dist): keep >= 600
        // units of depth for hull/close scenery AND >= 2000 km of world
        // depth so Earth's limb stays inside the frustum from LEO.
        far: (600.0f64.max(2.0e6 / dist)) as f32,
        fov_y: BASE_FOV as f32,
        sky: true,
        min_dot_px: None,
    }
}

/// T36: scale one input event's magnitude by the user's `camera_speed`
/// multiplier (mouse drag + wheel scale directly; key presses pass
/// through and are handled by [`scale_key_impulse`]).
pub fn scale_event(ev: &InputEvent, k: f64) -> InputEvent {
    if k == 1.0 || !k.is_finite() {
        return *ev;
    }
    match *ev {
        InputEvent::MouseDelta { dx, dy } => InputEvent::MouseDelta {
            dx: dx * k,
            dy: dy * k,
        },
        InputEvent::Scroll(a) => InputEvent::Scroll(a * k),
        InputEvent::KeyPress(_) | InputEvent::KeyRelease(_) => *ev,
    }
}

/// Key-press companion of [`scale_event`]: apply the event, then rescale
/// its effect — angular-velocity deltas additively, `distance` (zoom keys)
/// multiplicatively (`dist^k` around the pre-event value).
pub fn scale_key_impulse(camera: &mut OrbitCamera, ev: &InputEvent, k: f64) {
    if k == 1.0 || !k.is_finite() {
        camera.apply(ev);
        return;
    }
    let (by, bp, bdist) = (camera.vel_yaw, camera.vel_pitch, camera.distance);
    camera.apply(ev);
    camera.vel_yaw = by + (camera.vel_yaw - by) * k;
    camera.vel_pitch = bp + (camera.vel_pitch - bp) * k;
    // F6: rotation keys now latch a level instead of an impulse — scale
    // the hold RATE (level) by the same multiplier.
    camera.level_yaw *= k;
    camera.level_pitch *= k;
    if camera.distance != bdist && camera.distance > 0.0 && bdist > 0.0 {
        let ratio = (camera.distance / bdist).clamp(1e-9, 1e9).powf(k);
        camera.set_distance(bdist * ratio);
    }
}

// ---------------------------------------------------------------------------
// Deep-space spawn framing (pure, deterministic: eph + epoch + vessel pos)
// ---------------------------------------------------------------------------

/// Body disc fills this fraction of the vertical half-FOV in a deep-space
/// spawn view.
pub const DEEP_FRAME_FRAC: f64 = 0.35;
/// A body stops counting as "surface close" past this many mean radii: a
/// chase frustum (~2000 km world depth) could never show its surface, and
/// 5 radii keeps LEO (1.08 R_E) firmly "close" while a probe at 21 R_J
/// (Galileo's Ganymede flyby epoch) is deep.
pub const DEEP_NEAR_RADII: f64 = 5.0;
/// Floor on the eye-to-vessel distance of a deep-space view [m], so the
/// hull mesh is never inside the eye even around a close, huge body.
pub const DEEP_MIN_DIST: f64 = 200.0;

/// Laplace sphere of influence [m] from the instantaneous parent distance,
/// `a * (mu/mu_p)^0.4`; `f64::INFINITY` for the star (or if the parent is
/// not in the ephemeris).
pub fn sphere_of_influence(eph: &ephem::Ephemeris, mjd: &Mjd, name: &str) -> f64 {
    let Some(b) = eph.body(name) else {
        return f64::INFINITY;
    };
    let Some(p) = b.parent else {
        return f64::INFINITY;
    };
    match (
        eph.body(p),
        eph.heliocentric(b.name, mjd),
        eph.heliocentric(p, mjd),
    ) {
        (Some(pb), Some(bp), Some(pp)) if pb.mu > 0.0 => {
            (bp - pp).norm() * (b.mu / pb.mu).powf(0.4)
        }
        _ => f64::INFINITY,
    }
}

/// Deep-space spawn gate: `true` when NO ephemeris body's surface is within
/// `min(0.5 * SOI, DEEP_NEAR_RADII * radius)` of `pos` — a chase cam aimed
/// along the nose then films only void, so the opening view aims at the
/// dominant body instead. Ground/LEO vessels sit far inside Earth's radius
/// and keep the chase path untouched.
pub fn deep_space(eph: &ephem::Ephemeris, mjd: &Mjd, pos: Vec3) -> bool {
    eph.system.bodies.iter().all(|b| {
        match eph.heliocentric(b.name, mjd) {
            Some(bp) => {
                let near =
                    (0.5 * sphere_of_influence(eph, mjd, b.name)).min(DEEP_NEAR_RADII * b.radius);
                (pos - bp).norm() - b.radius > near
            }
            // Body with no ephemeris position is nowhere near the vessel.
            None => true,
        }
    })
}

/// F1 (renderer audit): orbit zoom is floored in metres (100 m) with no
/// relation to the target body's size, so the eye could go UNDER a planet's
/// spherical surface — with backfaces unculled that renders the lit interior
/// as a scrambled bowl. Push the eye radially just above whichever body
/// sphere contains it; a no-op whenever the eye is in free space.
pub fn raise_out_of_bodies(eph: &ephem::Ephemeris, mjd: &Mjd, eye: Vec3) -> Vec3 {
    let mut e = eye;
    for b in &eph.system.bodies {
        let Some(bp) = eph.heliocentric(b.name, mjd) else {
            continue;
        };
        let d = e - bp;
        let l = d.norm();
        // Altitude floor, not a radius fraction: R*1.0002 was +1274 m on
        // Earth and pinned the chase eye a km up, rendering grounded
        // vessels sub-pixel ("ship not rendering"). 10 m clears the sphere
        // without overriding CHASE_MIN.
        let skin = b.radius + 10.0;
        if l < skin {
            e = bp
                + if l > 1e-6 {
                    d * (skin / l)
                } else {
                    Vec3::Z * skin
                };
        }
    }
    e
}

/// F2 (windowed audit): the draw path raised the eye AFTER the view's
/// scale/near/far were computed from the pre-raise distance, leaving the
/// projection basis stale by the teleport ratio (misprojected scene).
/// Raise the eye and re-derive `scale = 1/|raised_eye - target|`. near/far
/// need NO rescale: they are already eye-target-relative render units (the
/// chase/orbit constants are designed around the target sitting at exactly
/// 1 RU), so this is exactly what the view would have computed had the eye
/// been raised BEFORE flight_view sized the basis — and rescaling them by
/// the teleport ratio instead would push near past the target (clipping it
/// behind the near plane) for any large push-out.
pub fn raise_view(eph: &ephem::Ephemeris, mjd: &Mjd, view: &mut RenderView) {
    let raised = raise_out_of_bodies(eph, mjd, view.eye);
    if raised == view.eye {
        return;
    }
    view.eye = raised;
    view.scale = 1.0 / (raised - view.target).norm().max(1e-9);
}

/// Vessel-centred deep-space view aimed at the body with the LARGEST
/// apparent disc from the vessel (planet > moon > sun falls out of angular
/// size; the Sun only wins when nothing else is near — the fallback). Eye
/// on the vessel->away-from-body line, `target` at the vessel like the HUD
/// chase cam's look-at, distance chosen so the disc fills
/// [`DEEP_FRAME_FRAC`] of the vertical half-FOV (floored at
/// [`DEEP_MIN_DIST`] so the hull stays outside the eye).
pub fn deep_space_view(eph: &ephem::Ephemeris, mjd: &Mjd, pos: Vec3) -> Option<RenderView> {
    let mut best: Option<(f64, Vec3, f64)> = None; // (angular size, centre, radius)
    for b in &eph.system.bodies {
        let Some(bp) = eph.heliocentric(b.name, mjd) else {
            continue; // no ephemeris position: cannot aim at it
        };
        let d = (pos - bp).norm();
        if d <= b.radius {
            continue; // inside/behind the body: chase/surface view owns this
        }
        let a = b.radius / d;
        if best.map_or(true, |(ba, _, _)| a > ba) {
            best = Some((a, bp, b.radius));
        }
    }
    let (_, bp, r) = best?;
    let d_center = (pos - bp).norm();
    // Framing: disc fills DEEP_FRAME_FRAC of the vertical half-FOV. When the
    // body is farther than that distance, pull the eye back to d/7 so the
    // body sits ~8 render units out — a 200 m eye would put it at 1e7 units
    // where f32 Depth32Float collapses (planet and starfield dome both
    // round to depth 1.0 and the dome's Less-test occludes the planet) —
    // and the FOV zoom below restores the disc fraction.
    let fov = (DEEP_FRAME_FRAC * 0.5 * BASE_FOV).tan();
    let dist = (r / fov - d_center).max(d_center / 7.0).max(DEEP_MIN_DIST);
    let dir = (pos - bp).normalized();
    let eye = pos + dir * dist;
    let f = bp - eye;
    // Roll: ecliptic Z projected into the view plane; degenerate only when
    // looking exactly along Z, then use X.
    let up0 = if f.normalized().dot(Vec3::Z).abs() > 0.999 {
        Vec3::X
    } else {
        Vec3::Z
    };
    let up = (up0 - f * (f.dot(up0) / f.dot(f))).normalized();
    // When the dist floor (DEEP_MIN_DIST) or the far-body pull-back keeps
    // the disc off the wanted fraction, zoom the FOV instead.
    let ang = (r / (d_center + dist)).atan();
    let fov_y = (2.0 * ang / DEEP_FRAME_FRAC).clamp(MIN_FOV, MAX_FOV) as f32;
    Some(RenderView {
        eye,
        target: pos,
        up,
        scale: 1.0 / dist,
        // Hull sits at depth ~1 render unit (near 0.5 never clips a <=30 m
        // hull at these distances); the body's far limb must stay inside
        // the frustum AND inside the starfield dome (drawn at 0.8 * far)
        // or the dome occludes the planet.
        near: 0.5,
        // Dome (0.8 * far) must sit BEHIND the body's far limb, else it
        // occludes the planet: 0.8 * 1.6 = 1.28 * (d + r) > d. The cap
        // bounds the near/far ratio (all branches keep the body at <=11
        // units, so it only guards the dist-floor corner).
        far: (1.6 * (d_center + r) / dist).max(2.0).min(32.0) as f32,
        fov_y,
        sky: true,
        min_dot_px: None,
    })
}

/// World position (metres, heliocentric ecliptic) of a camera target:
/// bodies via the ephemeris, vessels via the T16 bridge + `vessel_ecliptic_pos`
/// (same rule as `scenario_items`, so camera and draws always agree).
pub fn resolve_target_pos(
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
    scenario: &scn::Scenario,
    target: &CameraTarget,
) -> Option<Vec3> {
    match target {
        CameraTarget::Body(name) => eph.heliocentric(name, mjd),
        CameraTarget::Vessel(name) => {
            let v = scenario.vessels.iter().find(|x| &x.name == name)?;
            let focus = physics::bridge::focus_body(scenario);
            let base = physics::bridge::primary_body(v, focus.as_deref());
            let (_, st) = physics::bridge::initial_states(scenario, &eph.system, mjd)
                .into_iter()
                .find(|(n, _)| n == name)?;
            renderer::vessel_ecliptic_pos(eph, mjd, base, &st.pos)
        }
    }
}

/// T20 vessel follow-cam: like [`resolve_target_pos`], but when the camera
/// targets the currently-simulated vessel, its LIVE [`obcore::BodyState`]
/// from `VesselSim` wins over the bridge's scenario-seeded state (same
/// `vessel_ecliptic_pos` rule, so camera and scene draws stay consistent).
/// `live = Some((vessel_name, state))` for the focus vessel's sim; any
/// other target (or no sim) falls back to the bridge path — Earth default
/// included.
pub fn live_target_pos(
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
    scenario: &scn::Scenario,
    target: &CameraTarget,
    live: Option<(&str, &obcore::BodyState)>,
) -> Option<Vec3> {
    if let (CameraTarget::Vessel(name), Some((lname, st))) = (target, live) {
        if name == lname {
            let v = scenario.vessels.iter().find(|x| &x.name == name)?;
            let focus = physics::bridge::focus_body(scenario);
            let base = physics::bridge::primary_body(v, focus.as_deref());
            return renderer::vessel_ecliptic_pos(eph, mjd, base, &st.pos);
        }
    }
    resolve_target_pos(eph, mjd, scenario, target)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Deep-space gate + framing: LEO-ish points keep the chase path, a
    /// Jovian-crossing probe is deep, and its framed view is finite with
    /// the dominant body (Jupiter, not the Sun) dead ahead.
    #[test]
    fn deep_space_gate_and_framing() {
        let eph = ephem::Ephemeris::new();
        let mjd = obcore::Mjd::new(50260.5496752893);
        let earth = eph.heliocentric("Earth", &mjd).unwrap();
        assert!(!deep_space(&eph, &mjd, earth)); // on the surface
        assert!(!deep_space(&eph, &mjd, earth + Vec3::X * 2.0e7)); // high LEO (< 5 R_E)
        let jup = eph.heliocentric("Jupiter", &mjd).unwrap();
        let probe = jup + Vec3::X * 2.0e9;
        assert!(deep_space(&eph, &mjd, probe));
        let v = deep_space_view(&eph, &mjd, probe).unwrap();
        let d = (v.eye - v.target).norm();
        assert!(d >= DEEP_MIN_DIST && d.is_finite());
        assert!(v.eye.norm().is_finite() && v.up.norm().is_finite() && v.far.is_finite());
        let fwd = (v.target - v.eye).normalized();
        let jdir = (jup - v.eye).normalized();
        assert!(
            fwd.dot(jdir) > 0.99,
            "Jupiter not framed: {}",
            fwd.dot(jdir)
        );
    }

    /// F2 regression: raising the eye out of a body must leave the view's
    /// projection basis consistent with the FINAL eye — scale = 1/|eye-target|
    /// and the target at 1 render unit inside the (eye-relative) near/far.
    /// A view whose eye is in free space must be untouched, bit-for-bit.
    #[test]
    fn raise_view_refits_scale_near_far_to_final_eye() {
        let eph = ephem::Ephemeris::new();
        let mjd = obcore::Mjd::new(51545.0);
        let earth = eph.heliocentric("Earth", &mjd).unwrap();
        let r = eph.body("Earth").unwrap().radius;

        // Eye buried 100 m from the geocentre, target at the geocentre:
        // pre-raise basis built from d_old = 100 m (the flight_view rule).
        let d_old = 100.0;
        let eye_old = earth + Vec3::X * d_old;
        let mut v = rv(eye_old, earth);
        v.scale = 1.0 / d_old;
        let (near0, far0) = (v.near, v.far);
        raise_view(&eph, &mjd, &mut v);

        let d_new = (v.eye - v.target).norm();
        assert!(
            (d_new - (r + 10.0)).abs() < 1e-6,
            "eye not on the 10 m skin: {}",
            d_new - r
        );
        assert!(
            (v.scale - 1.0 / d_new).abs() <= v.scale * 1e-12,
            "scale stale"
        );
        // scale matches the FINAL eye distance, and the target projects at
        // exactly 1 render unit inside the untouched (eye-relative) near/far
        // — the same basis flight_view would have produced for the raised
        // eye. A proportional near/far rescale by this 6.5e4 teleport would
        // instead clip the target behind near (323 RU > 1 RU).
        let depth = d_new * v.scale;
        assert!(
            f64::from(v.near) < depth && depth < f64::from(v.far),
            "target depth {depth} outside refit frustum"
        );
        assert_eq!((v.near, v.far), (near0, far0));

        // Free-space eye: pure no-op, every field bit-identical.
        let free = rv(earth + Vec3::X * (r + 1.0e7), earth);
        let mut v2 = rv(free.eye, earth);
        v2.scale = free.scale;
        v2.near = free.near;
        v2.far = free.far;
        raise_view(&eph, &mjd, &mut v2);
        assert_eq!(v2.eye, free.eye);
        assert_eq!(v2.scale, free.scale);
        assert_eq!((v2.near, v2.far), (free.near, free.far));
    }

    fn rv(eye: Vec3, target: Vec3) -> RenderView {
        RenderView {
            eye,
            target,
            up: Vec3::Y,
            scale: 1.0 / (eye - target).norm().max(1.0),
            near: CHASE_NEAR,
            far: CHASE_FAR,
            fov_y: 0.7,
            sky: true,
            min_dot_px: Some(2.0),
        }
    }

    /// Invisible-vessel regression: a chase anchor that lerps toward a
    /// moving target reaches a steady-state LAG of v*dt*(1-k)/k — kilometres
    /// off-axis at orbital speed — so the focus vessel draws outside the
    /// frustum and no mesh pixel ever lands on screen. The anchor must stick
    /// to the target EXACTLY, at any target speed and any (low) settle k.
    #[test]
    fn chase_anchor_zero_lag_on_moving_vessel() {
        let mut slot: Option<(String, Vec3, Vec3)> = None;
        let k = settle_k(1.0 / 12.0, CHASE_TAU); // 12 fps, slow settle
        let v = Vec3::new(3000.0, 7000.0, 100.0); // orbital speed, m/frame
        let mut pos = Vec3::new(-8.7e8, 3.9e8, 1.6e4);
        for _ in 0..600 {
            pos = pos + v;
            let off = Vec3::new(0.0, 37.5, -150.0); // chase eye offset
            let want = rv(pos + off, pos);
            let (eye, target) = chase_settle(&mut slot, "DG1", &want, k);
            assert!(
                (target - pos).norm() < 1e-6,
                "anchor lagged the vessel by {} m",
                (target - pos).norm()
            );
            // Focus vessel dead-centre: the target is along the eye axis,
            // so its view-space centre is (0, 0, -1) — depth inside
            // (near, far), i.e. the drawitem is NOT frustum-culled and has
            // a strictly positive screen-space radius at unit distance.
            let fwd = (target - eye).normalized();
            let to_ship = (pos - eye).normalized();
            assert!(fwd.dot(to_ship) > 1.0 - 1e-9, "ship off the view axis");
            let depth = (pos - eye).norm() * (1.0 / (eye - target).norm().max(1.0));
            assert!(
                f64::from(CHASE_NEAR) < depth && depth < f64::from(CHASE_FAR),
                "depth {depth} outside near/far"
            );
        }
        // Eye offset still settles (zoom smoothing kept): after a big zoom
        // step the applied offset must be strictly between old and wanted.
        let want_far = rv(pos + Vec3::new(0.0, 75.0, -300.0), pos);
        let (e2, t2) = chase_settle(&mut slot, "DG1", &want_far, 0.25);
        let off2 = (e2 - t2).norm();
        assert!(154.0 < off2 && off2 < 309.0, "offset settle lost: {off2}");
        // Vessel switch snaps (no lerp across different ships).
        let other = rv(Vec3::new(10.0, 0.0, -10.0), Vec3::ZERO);
        let (e3, t3) = chase_settle(&mut slot, "OV-2", &other, 0.01);
        assert_eq!((e3, t3), (other.eye, other.target));
    }
}
