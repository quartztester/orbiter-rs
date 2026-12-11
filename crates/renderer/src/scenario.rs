// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T16 scenario frame: a renderable frame assembled from a parsed
//! [`scn::Scenario`]. Planets come from the T13 machinery (`ephem` positions
//! at the scenario MJD + the shipped planetary maps); vessels come from
//! [`physics::bridge::initial_states`] in their own BASE-body frame (same
//! `primary_body` rule the CLI simulate path uses), posed with their ATTITUDE
//! Euler angles (or legacy `AROT`, or identity), resolved to a real upstream
//! mesh by CLASSNAME and shaded with a flat per-class tint (no vessel
//! textures are resolved yet).
//!
//! Coordinates: vessel states are primary-body-centred equatorial; they are
//! carried into the heliocentric ecliptic render frame by
//! `heliocentric(base) + Rx(obliquity)·pos` — the same transform
//! `physics::bridge::heliocentric_surface_state` uses. Since T17 the Moon
//! composes like a planet (ELP2000-82 in `ephem`); a vessel whose base has
//! no ephemeris at all is skipped with a warning rather than drawn at a
//! nonsense position.
//!
//! Lighting shortcut: vessels use a studio light from the camera side
//! (`light_override`) instead of the ephemeris sun, so the silhouette stays
//! readable at any phase — this is a locator render, not a photograph.

use crate::bodies::{RenderView, SolarSystemScene};
use crate::{DrawItem, GpuMesh, ModelTransform, Renderer};
use obcore::{Mat3, Mjd, Vec3};

/// Default fallback radius [m] for classes with no resolvable mesh (a visible
/// sphere so a mis-mapped vessel still shows up in the frame).
pub const FALLBACK_RADIUS_M: f64 = 30.0;

/// CLASSNAME -> mesh file under `<ORBITER_REF>/Meshes`.
/// shortcut: hardcoded hand-rolled map for the classes shipped in the real
/// upstream scenarios we test against; upgrade when `.mmf` module→mesh
/// parsing exists. `Hyperion.msh` exists upstream but is a 0-byte stub — it
/// maps here and lands in the unresolved/fallback path via its parse failure.
pub fn class_mesh_file(class: &str) -> Option<&'static str> {
    Some(
        if class.eq_ignore_ascii_case("ISS") || class.eq_ignore_ascii_case("ProjectAlpha_ISS") {
            "ISS.msh"
        } else if class.eq_ignore_ascii_case("Mir") {
            "Mir.msh"
        } else if class.eq_ignore_ascii_case("ShuttleA") || class.eq_ignore_ascii_case("ShuttlePB")
        {
            "ShuttlePB.msh"
        } else if class.eq_ignore_ascii_case("Hyperion") {
            "Hyperion.msh"
        } else {
            return None;
        },
    )
}

/// Flat untextured tint per class (task: ISS light grey, Mir white/red,
/// Shuttle white). Unknown/mapped-other classes get neutral grey.
pub fn class_tint(class: &str) -> [f32; 4] {
    if class.eq_ignore_ascii_case("ISS") || class.eq_ignore_ascii_case("ProjectAlpha_ISS") {
        [0.72, 0.73, 0.76, 1.0] // light grey (radiators/hull)
    } else if class.eq_ignore_ascii_case("Mir") {
        [0.93, 0.84, 0.80, 1.0] // white hull, warm-red docked-module cast
    } else if class.eq_ignore_ascii_case("ShuttleA") || class.eq_ignore_ascii_case("ShuttlePB") {
        [0.95, 0.95, 0.95, 1.0] // white orbiter
    } else {
        [0.75, 0.75, 0.77, 1.0]
    }
}

/// Mesh radius [m] = max vertex distance from the mesh origin (a sphere
/// bound, good enough for the locator scale and never zero for real meshes).
pub fn mesh_radius(mesh: &msh::Mesh) -> f64 {
    mesh.groups
        .iter()
        .flat_map(|g| g.vertices.iter())
        .map(|v| v.pos.norm())
        .fold(0.0f64, f64::max)
}

/// The GPU meshes + tints for one scenario's vessel classes, uploaded once.
/// Classes with no map or an unparseable file land in [`Self::unresolved`]
/// (printed once to stderr as a warning list) and draw a
/// [`FALLBACK_RADIUS_M`]-radius UV sphere instead.
pub struct VesselModels {
    models: Vec<(String, GpuMesh, [f32; 4], f64)>, // (class, mesh, tint, radius m)
    fallback: GpuMesh,
    pub unresolved: Vec<String>,
}

impl VesselModels {
    /// Parse + upload one mesh per distinct CLASSNAME in `vessels`.
    /// `meshes_dir` = `<ORBITER_REF>/Meshes`.
    pub fn new(renderer: &Renderer, meshes_dir: &std::path::Path, vessels: &[scn::Vessel]) -> Self {
        let mut models: Vec<(String, GpuMesh, [f32; 4], f64)> = Vec::new();
        let mut unresolved: Vec<String> = Vec::new();
        for v in vessels {
            let class = v.class_name.clone().unwrap_or_default();
            let known = models
                .iter()
                .any(|(c, _, _, _)| c.eq_ignore_ascii_case(&class))
                || unresolved.iter().any(|c| c.eq_ignore_ascii_case(&class));
            if known {
                continue;
            }
            let parsed = class_mesh_file(&class)
                .and_then(|f| msh::parse_file(meshes_dir.join(f)).ok())
                .map(|mesh| {
                    let radius = mesh_radius(&mesh);
                    (
                        class.clone(),
                        renderer.upload_mesh(&mesh),
                        class_tint(&class),
                        radius,
                    )
                });
            match parsed {
                Some(m) => models.push(m),
                None => unresolved.push(if class.is_empty() {
                    "<none>".into()
                } else {
                    class
                }),
            }
        }
        if !unresolved.is_empty() {
            eprintln!(
                "warning: unresolved CLASSNAME(s) [{}]: no .msh under {} — drawing {FALLBACK_RADIUS_M} m spheres",
                unresolved.join(", "),
                meshes_dir.display()
            );
        }
        let fallback = renderer.upload_mesh(&crate::uv_sphere(16, 24));
        VesselModels {
            models,
            fallback,
            unresolved,
        }
    }

    /// (mesh, tint, radius m) for a class; unresolved classes get the
    /// fallback sphere (unit radius, scaled at draw time).
    fn model(&self, class: &str) -> (&GpuMesh, [f32; 4], f64) {
        match self
            .models
            .iter()
            .find(|(c, _, _, _)| c.eq_ignore_ascii_case(class))
        {
            Some((_, mesh, tint, radius)) => (mesh, *tint, *radius),
            None => (&self.fallback, class_tint(class), 1.0),
        }
    }
}

/// Vessel attitude rotation from the scenario: modern `ATTITUDE` Euler
/// angles, else legacy `AROT x y z` (degrees) from the unknown keys, else
/// identity. shortcut: Euler order Z(aim)·Y(pbr)·X(panel), AROT on (z,y,x);
/// exact upstream mesh-frame conventions upgrade when frame archaeology lands.
fn vessel_attitude(v: &scn::Vessel) -> Mat3 {
    if let Some(a) = &v.attitude {
        let deg = |x: Option<f64>| x.unwrap_or(0.0).to_radians();
        return Mat3::rotation_z(deg(a.aim))
            * Mat3::rotation_y(deg(a.pbr))
            * Mat3::rotation_x(deg(a.panel));
    }
    if let Some(raw) = v
        .unknown
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("arot"))
        .map(|(_, val)| val.clone())
    {
        let w: Vec<f64> = raw
            .split_whitespace()
            .filter_map(|s| s.parse().ok())
            .collect();
        if w.len() >= 3 {
            return Mat3::rotation_z(w[2].to_radians())
                * Mat3::rotation_y(w[1].to_radians())
                * Mat3::rotation_x(w[0].to_radians());
        }
    }
    Mat3::IDENTITY
}

/// Vessel position (metres, primary-body frame from the bridge) carried into
/// the heliocentric ecliptic render frame: `heliocentric(body) +
/// Rx(obliquity)·pos`. `None` when the base has no ephemeris (moons).
pub fn vessel_ecliptic_pos(
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
    body: &str,
    pos: &Vec3,
) -> Option<Vec3> {
    let b = eph.body(body)?;
    let hp = eph.heliocentric(b.name, mjd)?;
    Some(hp + Mat3::rotation_x(b.obliquity) * *pos)
}

/// Earth camera: eye at 800 km altitude over the base body's limb (eye radius
/// = R + 800 km), azimuthally placed 20° from the vessel toward the sun side
/// (so the visible limb is sunlit and the daymap is bright), looking at the
/// vessel with the view yawed 8° so the vessel lands in the CENTER-LEFT of
/// the frame. The yaw sign is picked from the camera right vector, so the
/// framing is orientation-independent. near/far bracket [vessel−margin,
/// far limb] in render units (scale = 1/|eye−vessel|, T13 f32-ulp rule).
pub fn earth_view(
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
    body: &str,
    vessel_pos: &Vec3, // heliocentric ecliptic [m]
) -> Option<RenderView> {
    let bp = eph.heliocentric(body, mjd)?;
    let r = eph.body(body)?.radius;
    let d = (*vessel_pos - bp).normalized();
    let sdir = if bp.norm() > 0.0 {
        (-bp).normalized() // sun at the origin: direction Earth -> sun
    } else {
        Vec3::X
    };
    // Component of the sun direction perpendicular to the vessel bearing;
    // degenerate only if the vessel sits exactly sunward/anti-sunward.
    let sp_raw = sdir - d * d.dot(sdir);
    let sp = if sp_raw.norm() < 1e-6 {
        d.cross(Vec3::Z.cross(d).normalized()).normalized()
    } else {
        sp_raw.normalized()
    };
    let phi = 20f64.to_radians();
    let eye_dir = (d * phi.cos() + sp * phi.sin()).normalized();
    let eye = bp + eye_dir * (r + 800_000.0);
    let f0 = (*vessel_pos - eye).normalized();
    let len = (*vessel_pos - eye).norm();
    let radial = (eye - bp).normalized(); // ~camera up (points away from the limb)
                                          // Horizontal (screen-plane) axis to yaw the view about.
    let up0 = (radial - f0 * f0.dot(radial)).normalized();
    // Yaw the view 8° about up0; keep the sign that puts the vessel on the
    // camera's LEFT (dot(bearing, right) < 0, right = f × up).
    let yaw = 8f64.to_radians();
    let mut best = f0;
    for sign in [1.0f64, -1.0] {
        let f1 = Mat3::rotation_about_axis(up0, sign * yaw) * f0;
        if f0.dot(f1.cross(up0)) < 0.0 {
            best = f1;
            break;
        }
    }
    let u_raw = radial - best * best.dot(radial);
    let up = u_raw.normalized();
    let scale = 1.0 / len;
    // Depths in render units: vessel = 1.0; near limb >= (|eye|-R)/len ~ 0.33;
    // far limb <= (|eye|+R)/len ~ 5.5. Bracket with margin for the sky dome.
    Some(RenderView {
        eye,
        target: eye + best * len,
        up,
        scale,
        near: 0.05,
        far: 9.0,
        fov_y: 45f64.to_radians() as f32,
        sky: true,
        min_dot_px: None,
    })
}

/// Assemble one scenario frame: T13 planet items for `view` + one item per
/// simulatable vessel. `vessel_min_px`: locator pixel floor for the vessel
/// projected diameter (same precedent as [`RenderView::min_dot_px`]; None =
/// true scale). Vessels are studio-lit from the camera side (module docs).
pub fn scenario_items<'a>(
    scene: &'a SolarSystemScene,
    models: &'a VesselModels,
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
    scenario: &scn::Scenario,
    view: &RenderView,
    height_px: u32,
    vessel_min_px: Option<f64>,
) -> Vec<DrawItem<'a>> {
    let focus = physics::bridge::focus_body(scenario);
    let focus = focus.as_deref();
    let states = physics::bridge::initial_states(scenario, &eph.system, mjd);
    let mut items = scene.view_items(eph, mjd, view, height_px);
    let tan_half = (view.fov_y as f64 * 0.5).tan();
    for (name, st) in &states {
        let Some(v) = scenario.vessels.iter().find(|x| &x.name == name) else {
            continue;
        };
        let base = physics::bridge::primary_body(v, focus);
        let Some(pos) = vessel_ecliptic_pos(eph, mjd, base, &st.pos) else {
            eprintln!("warning: vessel {name}: base {base} has no ephemeris position — skipped");
            continue;
        };
        let class = v.class_name.as_deref().unwrap_or("");
        let (mesh, tint, radius) = models.model(class);
        // Locator scale: raise the projected diameter to >= vessel_min_px.
        let mut metre_scale = 1.0;
        if let Some(px) = vessel_min_px {
            let dist = (pos - view.eye).norm();
            let r_min = dist * px * tan_half * 2.0 / height_px as f64;
            metre_scale = (r_min / radius.max(1e-3)).max(1.0);
        }
        let obliq = eph.body(base).map(|b| b.obliquity).unwrap_or(0.0);
        let rot = Mat3::rotation_x(obliq) * vessel_attitude(v);
        let ldir = (view.eye - pos).normalized(); // studio light from camera side
        items.push(DrawItem {
            mesh,
            transform: ModelTransform::scaled(rot, pos * view.scale, metre_scale * view.scale),
            albedo: tint,
            textures: None,
            light_dir: [ldir.x as f32, ldir.y as f32, ldir.z as f32],
            lit: true,
            light_override: true,
        });
    }
    items
}
