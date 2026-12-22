// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T16 scenario frame: a renderable frame assembled from a parsed
//! [`scn::Scenario`]. Planets come from the T13 machinery (`ephem` positions
//! at the scenario MJD + the shipped planetary maps); vessels come from
//! [`physics::bridge::initial_states`] in their own BASE-body frame (same
//! `primary_body` rule the CLI simulate path uses), posed with their ATTITUDE
//! Euler angles (or legacy `AROT`, or identity).
//!
//! T24: vessel meshes resolve by scanning the real upstream class-config
//! grammar (see [`ClassAssets`]) under caller-provided asset roots instead of
//! the old hardcoded CLASSNAME map. Each class's mesh is split into
//! per-(texture, material-diffuse) parts ([`VesselPart`]) drawn through the
//! T8 [`TextureSet`] binding; groups whose embedded texture does not resolve
//! keep a flat tint — the part's own material diffuse (the fallback sphere
//! still uses [`class_tint`]). No upstream scn VESSEL block carries a MESH
//! override (verified against crates/scn + several real .scn files): the mesh
//! name comes only from the class .cfg.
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
use crate::camera::look_at;
use crate::texture::{load_rgba, texture_name_for, RgbaImage, TextureSet};
use crate::{DrawItem, GpuMesh, ModelTransform, Renderer};
use obcore::{BodyState, Mat3, Mjd, Vec3};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Default fallback radius [m] for classes with no resolvable mesh (a visible
/// sphere so a mis-mapped vessel still shows up in the frame).
pub const FALLBACK_RADIUS_M: f64 = 30.0;

/// Cap on the locator min-px scale factor: `metre_scale <=
/// LOCATOR_SCALE_CAP * mesh_radius`. The unit fallback sphere (radius 1.0)
/// is therefore drawn at <= 20 m even at 1e15 m distance, so a locator blob
/// for an unresolved class can never swallow the real geometry near it.
/// Resolved meshes keep their min-px locator presence within the cap.
pub const LOCATOR_SCALE_CAP: f64 = 20.0;

/// Flat untextured tint for the fallback sphere (task: ISS light grey, Mir
/// white/red, Shuttle white). Unknown classes get neutral grey.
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

/// Locator floor: scale factor raising a vessel of `radius_m` metres at
/// `dist_m` so its projected diameter reaches `min_px` screen pixels,
/// clamped to >= 1.0 (true scale floor) and capped at [`LOCATOR_SCALE_CAP`]
/// x radius so the locator blob can never swallow real geometry (see the
/// constant's doc for the fallback-sphere bound).
pub fn locator_scale(dist_m: f64, radius_m: f64, height_px: u32, fov_y: f64, min_px: f64) -> f64 {
    let r = radius_m.max(1e-3);
    let r_min = dist_m * min_px * (fov_y * 0.5).tan() * 2.0 / f64::from(height_px.max(1));
    (r_min / r).max(1.0).min(LOCATOR_SCALE_CAP * r)
}

// ---------------------------------------------------------------------------
// Asset-root scan (T24)
// ---------------------------------------------------------------------------

/// One scanned asset tree: vessel class configs + mesh files + texture files.
///
/// Supported `.cfg` grammar (the ini subset the real upstream vessel class
/// configs actually use — verified against Config/Vessels/*.cfg,
/// Src/Vessel/*/Config/*.cfg): `;` comments, `ClassName = X`,
/// `Meshname = path[\name]` (case-insensitive key; backslash subdirs relative
/// to `Meshes/`, extension optional; a class file without `ClassName` takes
/// the file stem, the upstream convention), `BEGIN_*/END_*` blocks (skipped),
/// and `END_PARSE` (stops parsing before the script section of e.g.
/// ScriptPB.cfg). Every other key (Mass, Size, Inertia, ImageBmp, Module,
/// XPDR, ...) is irrelevant to mesh resolution and ignored.
///
/// NOT supported (skipped, logged once per scan): the `Config/GC/*.cfg`
/// shader-override grammar (`CONFIG_VERSION`/`MESH`/`MATERIAL n`/`SPECULAR`)
/// — those override materials per class in the real renderer, not resolve
/// meshes — and meshes loaded from vessel *code* instead of configs (e.g.
/// `nasa_mmu`, `Atlantis`): those classes register with no mesh and land in
/// the procedural-registry ([`procedural_mesh_for_class`]) or
/// unresolved/fallback path. Since T25 the code-loaded `DeltaGlider`,
/// `DeltaGliders`, `DG-S` and `ShuttleA` resolve via that registry (their
/// upstream mesh files are vendored into the renderer crate).
/// Multi-part vessels (several AddMesh calls with code-side TRANSFORM
/// offsets) are likewise code-driven and absent from every scanned .cfg we
/// read, so flat sibling parts with TRANSFORM offsets are not modelled.
#[derive(Debug, Default)]
pub struct ClassAssets {
    /// (CLASSNAME, Meshname value) per scanned class file; classes merge
    /// across files (first non-empty Meshname wins).
    pub classes: Vec<(String, Option<String>)>,
    /// (CLASSNAME, engine spec) for class files carrying an `ENGINE` section
    /// (see [`parse_engine_cfg`]); first file per class wins.
    pub engines: Vec<(String, EngineSpec)>,
    /// (lowercase key, path) per `.msh` file: key is the file stem and also
    /// the path suffix under the last `Meshes/` directory (if any).
    meshes: Vec<(String, PathBuf)>,
    /// lowercase file name -> path, for every .dds/.jpg/.jpeg/.png under the
    /// roots (the upstream texture dirs live in Textures/, Src/Vessel/*
    /// /Textures and a few oddball dirs — indexing by base name finds them
    /// all).
    tex_files: BTreeMap<String, PathBuf>,
    /// same but keyed by file stem (no extension), for ext lookups.
    tex_stems: BTreeMap<String, PathBuf>,
    roots: Vec<PathBuf>,
}

pub(crate) fn walk_files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort(); // deterministic first-match wins
    for p in entries {
        let Ok(md) = std::fs::symlink_metadata(&p) else {
            continue;
        };
        if md.is_dir() {
            if p.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            walk_files(&p, out);
        } else if md.is_file() {
            out.push(p);
        }
    }
}

fn ext_lower(p: &Path) -> String {
    p.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Upstream vessel engine section: `ENGINE { MAXTHRUST, SPECIFIC_IMPULSE }`
/// plus `PROPELLANT { GASGENERATOR { MASS } + TANK { MASS } }` (both drained
/// as main-engine propellant) and a single-valued top-level `MASS =` (empty
/// mass) where a class carries one. Only returned when the file declares a
/// `MAXTHRUST` — upstream `Config/GC/DeltaGlider.cfg` (and every cfg under
/// `SSV/Config`) carries no ENGINE section at all, so the app keeps a curated
/// class table as the fallback for those DLL classes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EngineSpec {
    /// Full-throttle main-engine thrust [N].
    pub thrust_n: f64,
    /// Specific impulse [s] (upstream default 300 when the key is absent).
    pub isp_s: f64,
    /// Propellant load: GASGENERATOR MASS + TANK MASS [kg].
    pub fuel_kg: f64,
    /// Empty (dry) mass from a single-valued top-level `MASS =`, if present.
    pub empty_kg: Option<f64>,
}

/// Scan a class-cfg text for the engine sections; brace blocks are matched
/// case-insensitively along their path (ENGINE/PROPELLANT/GASGENERATOR/TANK).
/// shortcut: brace form only — GC `BEGIN_*` vessel configs never carry an
/// ENGINE section upstream; add BEGIN_ENGINE handling if one ever does.
pub fn parse_engine_cfg(text: &str) -> Option<EngineSpec> {
    let mut stack: Vec<String> = Vec::new();
    let mut last = String::new();
    let mut thrust = None;
    let mut isp = None;
    let mut fuel = 0.0;
    let mut empty = None;
    // Brace tokens become their own lines so single-line nested blocks
    // (`GASGENERATOR { MASS = 100 }`) walk the same path as stacked ones.
    let spaced = text.replace('{', "\n{\n").replace('}', "\n}\n");
    for raw in spaced.lines() {
        let mut line = raw.trim();
        if let Some(i) = line.find(';').or_else(|| line.find("--")) {
            line = line[..i].trim_end();
        }
        if line.is_empty() {
            continue;
        }
        if line == "{" {
            stack.push(std::mem::take(&mut last));
            continue;
        }
        if line == "}" {
            stack.pop();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            if let Some(first) = line.split_whitespace().next() {
                last = first.to_ascii_lowercase();
            }
            continue;
        };
        let path = format!(
            "{}/{}",
            stack.join("/").to_ascii_lowercase(),
            k.trim().to_ascii_lowercase()
        );
        let vals: Vec<&str> = v.trim().split_whitespace().collect();
        let num = vals.first().and_then(|t| t.parse::<f64>().ok());
        match (path.as_str(), num) {
            ("engine/maxthrust", Some(n)) => thrust = Some(n),
            ("engine/specific_impulse", Some(n)) => isp = Some(n),
            ("propellant/gasgenerator/mass", Some(n)) => fuel += n,
            ("propellant/tank/mass", Some(n)) => fuel += n,
            // a single-valued top-level MASS = empty mass; the upstream
            // multi-value form is a CoM offset, not a mass. An empty
            // `MASS =` carries nothing and is skipped.
            ("/mass", Some(n)) if vals.len() == 1 && n > 0.0 && stack.is_empty() => empty = Some(n),
            _ => {}
        }
    }
    Some(EngineSpec {
        thrust_n: thrust?,
        isp_s: isp.unwrap_or(300.0),
        fuel_kg: fuel,
        empty_kg: empty,
    })
}

impl ClassAssets {
    /// Recursively scan `roots` (upstream tree roots: cfg/mesh/texture files
    /// are found wherever they live beneath them).
    pub fn scan(roots: &[PathBuf]) -> Self {
        let mut a = ClassAssets {
            roots: roots.to_vec(),
            ..Default::default()
        };
        let mut files = Vec::new();
        for r in roots {
            walk_files(r, &mut files);
        }
        let mut no_key_files: Vec<String> = Vec::new();
        for f in files {
            match ext_lower(&f).as_str() {
                "cfg" => {
                    let Ok(text) = std::fs::read_to_string(&f) else {
                        continue;
                    };
                    if text
                        .lines()
                        .any(|l| l.trim().to_ascii_uppercase().starts_with("BEGIN_OBJECT"))
                    {
                        // T51 (issue #11): a scenery object config, not a
                        // vessel class file — owned by scenery::load_scenery_cfg.
                        continue;
                    }
                    let stem = f
                        .file_stem()
                        .map(|s| s.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let Some((class, mesh, had_key)) = parse_class_cfg(&text, &stem) else {
                        continue;
                    };
                    if !had_key {
                        no_key_files.push(stem);
                    }
                    if let Some(sp) = parse_engine_cfg(&text) {
                        if !a
                            .engines
                            .iter()
                            .any(|(c, _)| c.eq_ignore_ascii_case(&class))
                        {
                            a.engines.push((class.clone(), sp));
                        }
                    }
                    if let Some((_, m)) = a
                        .classes
                        .iter_mut()
                        .find(|(c, _)| c.eq_ignore_ascii_case(&class))
                    {
                        if m.is_none() {
                            *m = mesh;
                        }
                    } else {
                        a.classes.push((class, mesh));
                    }
                }
                "msh" => {
                    let lp = f.to_string_lossy().replace('\\', "/").to_lowercase();
                    if let Some(stem) = lp.rsplit('/').next().map(|s| s.trim_end_matches(".msh")) {
                        a.meshes.push((stem.to_string(), f.clone()));
                    }
                    // path suffix under the last "meshes" dir, if any
                    let segs: Vec<&str> = lp.split('/').collect();
                    if let Some(i) = segs.iter().rposition(|s| *s == "meshes") {
                        if i + 1 < segs.len() {
                            a.meshes.push((
                                segs[i + 1..].join("/").trim_end_matches(".msh").to_string(),
                                f,
                            ));
                        }
                    }
                }
                "dds" | "jpg" | "jpeg" | "png" => {
                    let Some(name) = f.file_name().map(|n| n.to_string_lossy().to_lowercase())
                    else {
                        continue;
                    };
                    a.tex_files.entry(name.clone()).or_insert_with(|| f.clone());
                    if let Some(dot) = name.rfind('.') {
                        a.tex_stems.entry(name[..dot].to_string()).or_insert(f);
                    }
                }
                _ => {}
            }
        }
        if !no_key_files.is_empty() {
            // log once per scan: files whose grammar carries no
            // ClassName/Meshname (Config/GC shader overrides, MFD/GUI configs,
            // .atm files, ...) — nothing mesh-related to take from them.
            let head = no_key_files[..no_key_files.len().min(8)].join(", ");
            let more = no_key_files.len().saturating_sub(8);
            crate::warn(format!(
                "cfg scan: {} class(es); {} cfg file(s) with unsupported grammar (no ClassName/Meshname) ignored: {head}{}",
                a.classes.len(),
                no_key_files.len(),
                if more > 0 { format!(" (+{more} more)") } else { String::new() }
            ));
        }
        a
    }

    /// Engine section parsed from this class's cfg, when it carries one
    /// (ENGINE/MAXTHRUST); DLL classes without an ENGINE section resolve to
    /// `None` and the caller falls back to its curated class table.
    pub fn engine_spec(&self, class: &str) -> Option<EngineSpec> {
        self.engines
            .iter()
            .find(|(c, _)| c.eq_ignore_ascii_case(class))
            .map(|(_, s)| *s)
    }

    /// Meshname value registered for a class, or `None` when the class has no
    /// config at all or its config carries no `Meshname` (code-loaded mesh).
    pub fn class_mesh_name(&self, class: &str) -> Option<&str> {
        self.classes
            .iter()
            .find(|(c, _)| c.eq_ignore_ascii_case(class))?
            .1
            .as_deref()
    }

    /// Mesh for a *module-driven* class whose `.cfg` carries `Module`/`Type`
    /// but no `Meshname` (SSV_Centaur et al.): upstream loads the mesh from
    /// code, where the file stem is the class name minus the `SSV_` prefix
    /// with underscores inserted (`SSV_CentaurGPrime` ->
    /// `Meshes/SSV/Centaur/CentaurG_Prime.msh`). Match: case- and
    /// underscore-insensitive equality against the mesh file stem, tried
    /// only after cfg Meshname and the procedural registry both miss, so a
    /// class that resolves anywhere else is untouched. shortcut: known limit,
    /// upgrade = instantiate the class through the addon host
    /// (`orbitersdk_shim` + `renderer::host_meshes` LoadMesh interception) so
    /// the DLL's own `oapiLoadMeshGlobal` names drive resolution.
    pub fn mesh_for_class_by_stem(&self, class: &str) -> Option<&Path> {
        let norm = |s: &str| s.to_ascii_lowercase().replace('_', "");
        let bare = if class.len() > 4 && class[..4].eq_ignore_ascii_case("SSV_") {
            &class[4..]
        } else {
            class
        };
        let q = norm(bare);
        if q.is_empty() {
            return None;
        }
        let mut best: Option<(usize, &Path)> = None;
        for (k, p) in &self.meshes {
            let stem = k.rsplit('/').next().unwrap_or("");
            if !stem.is_empty() && norm(stem) == q {
                let depth = p.components().count();
                if best.is_none_or(|(d, _)| depth < d) {
                    best = Some((depth, p.as_path()));
                }
            }
        }
        match best {
            Some((_, p)) => {
                crate::warn(format!(
                    "class {class}: mesh via stem fallback {}",
                    p.display()
                ));
                Some(p)
            }
            None => None,
        }
    }

    /// Locate a `.msh` file for a `Meshname` value: exact match on the
    /// Meshes-relative or stem key first, then any meshes-dir suffix match;
    /// the shallowest candidate wins (top-level `Meshes/` beats the
    /// `Src/Vessel/*/Meshes` sources, mirroring an installed tree).
    pub fn mesh_file(&self, meshname: &str) -> Option<&Path> {
        let q = meshname.trim().replace('\\', "/").to_lowercase();
        let q = q.trim_end_matches(".msh");
        let stem = q.rsplit('/').next().unwrap_or("");
        let mut best: Option<(usize, &Path)> = None;
        for (k, p) in &self.meshes {
            let hit = k == q || k == stem || (q.contains('/') && k.ends_with(&format!("/{q}")));
            if hit {
                let depth = p.components().count();
                if best.is_none_or(|(d, _)| depth < d) {
                    best = Some((depth, p.as_path()));
                }
            }
        }
        best.map(|(_, p)| p)
    }

    /// Resolve one texture-table name (`ISS\\iss_dc.dds`, `mmu.dds`, ...) to
    /// decoded RGBA: exact `<root>/Textures/<name>` join first, then the
    /// tree-wide base-name index, then the stem index with an extension swap
    /// (.dds <-> .jpg/.png). `None` when nothing decodes.
    pub fn resolve_texture(&self, name: &str) -> Option<RgbaImage> {
        let rel = name.trim().replace('\\', "/");
        for r in &self.roots {
            let p = r.join("Textures").join(&rel);
            if let Ok(img) = load_rgba(&p) {
                return Some(img);
            }
        }
        let base = rel
            .rsplit('/')
            .next()
            .unwrap_or(rel.as_str())
            .to_lowercase();
        if let Some(p) = self.tex_files.get(&base) {
            if let Ok(img) = load_rgba(p) {
                return Some(img);
            }
        }
        // extension lookup: same stem, any supported extension
        let stem = match base.rfind('.') {
            Some(i) => &base[..i],
            None => base.as_str(),
        };
        for e in ["dds", "jpg", "jpeg", "png"] {
            let cand = format!("{stem}.{e}");
            if cand == base {
                continue;
            }
            if let Some(p) = self.tex_files.get(&cand) {
                if let Ok(img) = load_rgba(p) {
                    return Some(img);
                }
            }
        }
        self.tex_stems.get(stem).and_then(|p| load_rgba(p).ok())
    }

    /// T49 (issue #9): resolve the night sidecar of a day texture name —
    /// `<stem>_n.<ext>` through the exact same [`Self::resolve_texture`]
    /// path (exact Textures join, tree-wide base-name index, stem
    /// extension-swap), so a sidecar is found wherever the day map is.
    /// `None` when absent: the group then draws with the 1x1 black night
    /// fallback and stays bit-identical to pre-T49 pixels. The `_n` token
    /// follows Orbiter core's generic-texture night sidecar (`sprintf
    /// (fname, "%s_n.dds", name)`, orbiter-ref Src/Orbiter/Base.cpp:250).
    pub fn resolve_night_for(&self, name: &str) -> Option<RgbaImage> {
        self.resolve_texture(&crate::texture::night_sidecar_name(name))
    }
}

/// Scan one class-config file for (`ClassName`, `Meshname`); returns
/// `(class, meshname, had_key)` — `class` defaults to `file_stem` (upstream
/// convention), `had_key` says the file actually carried one of the two
/// supported keys.
fn parse_class_cfg(text: &str, file_stem: &str) -> Option<(String, Option<String>, bool)> {
    // Grammar lives in `cfg_items` (T51: shared with the scenery loader).
    let mut class: Option<String> = None;
    let mut mesh: Option<String> = None;
    for item in cfg_items(text) {
        match item {
            CfgItem::KeyValue { key, value } => match key.as_str() {
                "classname" => class = Some(value.to_string()),
                "meshname" => mesh = Some(value.to_string()),
                _ => {}
            },
            CfgItem::EndParse => break,
            _ => {}
        }
    }
    let had_key = class.is_some() || mesh.is_some();
    let class = class.unwrap_or_else(|| file_stem.to_string());
    if class.is_empty() {
        return None;
    }
    Some((class, mesh, had_key))
}

// ---------------------------------------------------------------------------
// Procedural registry (T25)
// ---------------------------------------------------------------------------

/// One classified line of the shared `.cfg` ini grammar (T51: single
/// tokenizer reused by the vessel-class scan and the scenery object loader —
/// extend it, never fork it). `;`/`--`/`[[` comments, trailing-comment
/// strip, `key = value`, `BEGIN_*`/`END_*` blocks, `END_PARSE`.
pub enum CfgItem<'a> {
    /// `key = value` at top level.
    KeyValue { key: String, value: &'a str },
    /// `BEGIN_<name> ...` opener with its interior `key = value` pairs.
    /// Closing follows the original non-nesting `in_block` semantics
    /// exactly: the first `END_*` line ends the block, nested `BEGIN_*`
    /// lines are swallowed inside it.
    BlockBegin {
        /// first whitespace token, as written (e.g. `BEGIN_OBJECT`)
        token: &'a str,
        /// remainder of the opener line (e.g. the block name)
        rest: &'a str,
        /// interior `key = value` pairs (key lowercased)
        items: Vec<(String, &'a str)>,
    },
    /// `END_PARSE` at top level: the rest of the file is script, not ini.
    EndParse,
}

/// Classify a `.cfg` with the grammar rules T24 verified against real
/// upstream class configs. Vessel-class loading reads only `KeyValue` /
/// `EndParse` (identical semantics to the pre-T51 `parse_class_cfg`);
/// block-reading consumers (scenery) use `BlockBegin`.
pub fn cfg_items(text: &str) -> Vec<CfgItem<'_>> {
    let mut out = Vec::new();
    let mut block: Option<(&str, &str, Vec<(String, &str)>)> = None;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with(';')
            || line.starts_with("--")
            || line.starts_with("[[")
        {
            continue;
        }
        let body = line.split(';').next().unwrap_or("").trim();
        let Some(first) = body.split_whitespace().next() else {
            continue;
        };
        let up = first.to_ascii_uppercase();
        if up.starts_with("BEGIN_") {
            // The original set `in_block = true` even when already inside a
            // block (no-op for the bool), swallowing the nested opener —
            // same here: the line is consumed, the open block continues.
            if block.is_none() {
                block = Some((first, body[first.len()..].trim(), Vec::new()));
            }
            continue;
        }
        if let Some((_, _, items)) = block.as_mut() {
            if up.starts_with("END_") {
                let (token, rest, items) = block.take().unwrap();
                out.push(CfgItem::BlockBegin { token, rest, items });
            } else if let Some((k, v)) = body.split_once('=') {
                items.push((k.trim().to_ascii_lowercase(), v.trim()));
            }
            continue;
        }
        if up == "END_PARSE" {
            out.push(CfgItem::EndParse);
            break; // script section follows; not ini
        }
        if let Some((k, v)) = body.split_once('=') {
            out.push(CfgItem::KeyValue {
                key: k.trim().to_ascii_lowercase(),
                value: v.trim(),
            });
        }
    }
    out
}

/// Classes whose upstream code loads the mesh via
/// `AddMesh(oapiLoadMeshGlobal(...))` with no `Meshname` in the class `.cfg`
/// (so the [`ClassAssets`] scan can never resolve them) and whose upstream
/// mesh files are vendored byte-identically into this crate
/// ([`crate::procedural`]). Checked after the config scan fails, before the
/// unresolved/fallback-sphere path. Upgrade path: when a class gains a real
/// `Meshname` in its `.cfg` (or the GC mesh grammar lands), delete its row —
/// the generic T24 scan then resolves it and this registry stays for
/// genuinely code-driven geometry only.
fn procedural_mesh_for_class(class: &str) -> Option<msh::Mesh> {
    crate::procedural::mesh_for_class(class)
}

/// T93: merge the DLL registry's meshes for `class`
/// ([`crate::dll_classes`]) into one model — each `AddMesh` offset is
/// applied to its mesh's vertex positions, then groups/materials/textures
/// are concatenated with index remapping (valid because `msh` group
/// indices are local to the group's own vertex list). Meshes whose file is
/// absent under the scanned roots are skipped; `None` only when nothing
/// resolved. Line groups are dropped (vessels draw triangles only).
pub fn dll_merged_mesh(assets: &ClassAssets, class: &str) -> Option<msh::Mesh> {
    let entries = crate::dll_classes::dll_meshes_for_class(class)?;
    let mut out = msh::Mesh {
        name: class.to_string(),
        ..Default::default()
    };
    for e in entries {
        let Some(part) = assets
            .mesh_file(e.name)
            .and_then(|p| msh::parse_file(p).ok())
        else {
            continue;
        };
        let (moff, toff) = (out.materials.len(), out.textures.len());
        for mut g in part.groups {
            g.material = g.material.map(|i| i + moff);
            g.texture = g.texture.map(|i| i + toff);
            if e.offset != [0.0; 3] {
                let off = obcore::Vec3::new(e.offset[0], e.offset[1], e.offset[2]);
                for v in g.vertices.iter_mut() {
                    v.pos = v.pos + off;
                }
            }
            out.groups.push(g);
        }
        for mut m in part.materials {
            m.texture_idx = m.texture_idx.map(|i| i + toff);
            out.materials.push(m);
        }
        out.textures.extend(part.textures);
    }
    (!out.groups.is_empty()).then_some(out)
}

// ---------------------------------------------------------------------------
// Uploaded vessel models
// ---------------------------------------------------------------------------

/// One drawable part of a vessel mesh: all groups sharing one texture and
/// one material diffuse colour (`DrawItem` carries a single albedo, so a
/// multi-material mesh becomes one part per (texture, diffuse) pair).
pub struct VesselPart {
    pub mesh: GpuMesh,
    /// Material diffuse; multiplied with the sampled texture rgb.
    pub albedo: [f32; 4],
    /// T8 per-group texture set (None = default white texture x albedo).
    pub textures: Option<TextureSet>,
}

/// The GPU meshes + texture sets for one scenario's vessel classes, uploaded
/// once. Classes with no config, a config without `Meshname` (code-loaded
/// meshes like Atlantis), or an unparseable/absent mesh file land in
/// [`Self::unresolved`] (printed once to stderr as a warning list) and draw a
/// fallback sphere tinted with [`class_tint`].
pub struct VesselModels {
    models: Vec<(String, msh::Mesh, Vec<VesselPart>, f64)>, // (class, parsed mesh, parts, radius m)
    fallback: GpuMesh,
    pub unresolved: Vec<String>,
    /// Kept so [`Self::set_group_visible`] can re-bucket and re-upload parts
    /// (texture resolution needs the scanned roots).
    assets: ClassAssets,
    /// R2-B1: memoized part sets keyed by (lowercase class, hidden-group
    /// indices). Without this, EVERY animation visibility flip re-uploaded
    /// the whole class (mesh clone + textures + buffers); the 1 s sim-time
    /// beacon blink then costs a full re-upload per warp-scaled flip, and a
    /// warp-2 landed run ran ~5x slower per frame than warp 1.
    parts_cache: HashMap<(String, Vec<usize>), Vec<VesselPart>>,
}

impl VesselModels {
    /// Scan the class configs under `asset_roots` (upstream tree roots, e.g.
    /// `<ORBITER_REF>` or the vendored fixtures dir) and parse + upload one
    /// textured model per distinct CLASSNAME in `vessels`.
    pub fn new(renderer: &Renderer, asset_roots: &[PathBuf], vessels: &[scn::Vessel]) -> Self {
        let assets = ClassAssets::scan(asset_roots);
        let mut models: Vec<(String, msh::Mesh, Vec<VesselPart>, f64)> = Vec::new();
        let mut unresolved: Vec<String> = Vec::new();
        for v in vessels {
            // Upstream defaults a bare-name BEGIN_SHIPS entry's classname to
            // the vessel name (Vessel.cpp:89); mirror that so `Mir` resolves
            // (or warns) as `Mir`, not as `<none>`.
            let class = v.class_name.clone().unwrap_or_else(|| v.name.clone());
            let known = models
                .iter()
                .any(|(c, _, _, _)| c.eq_ignore_ascii_case(&class))
                || unresolved.iter().any(|c| c.eq_ignore_ascii_case(&class));
            if known {
                continue;
            }
            // T24 config scan first; T93 curated DLL registry for the SSV
            // classes whose meshes only the vessel DLL names; then the
            // stem fallback; T25 procedural registry last for code-loaded
            // classes with vendored upstream mesh bytes.
            let parsed = assets
                .class_mesh_name(&class)
                .and_then(|mn| assets.mesh_file(mn))
                .and_then(|p| msh::parse_file(p).ok())
                .or_else(|| dll_merged_mesh(&assets, &class))
                // module-driven SSV classes (cfg without Meshname, mesh
                // loaded by code): stem-normalised fallback, last chance
                // before the procedural registry.
                .or_else(|| {
                    assets
                        .mesh_for_class_by_stem(&class)
                        .and_then(|p| msh::parse_file(p).ok())
                })
                .or_else(|| procedural_mesh_for_class(&class))
                .map(|mesh| {
                    let radius = mesh_radius(&mesh);
                    let parts = Self::split_parts(renderer, &assets, &mesh);
                    (class.clone(), mesh, parts, radius)
                })
                // curated DLL classes that load no mesh at all (SSV_LCC):
                // resolve to an empty model — real Orbiter draws nothing
                // for them, so no fallback sphere and no warning.
                .or_else(|| {
                    crate::dll_classes::is_meshless_dll_class(&class)
                        .then(|| (class.clone(), msh::Mesh::default(), Vec::new(), 1.0))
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
            let roots = asset_roots
                .iter()
                .map(|r| r.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            crate::warn(format!(
                "warning: unresolved CLASSNAME(s) [{}]: no .cfg mesh and no procedural mesh under [{roots}] — drawing {FALLBACK_RADIUS_M} m spheres",
                unresolved.join(", ")
            ));
        }
        let fallback = renderer.upload_mesh(&crate::uv_sphere(16, 24));
        VesselModels {
            models,
            fallback,
            unresolved,
            assets,
            parts_cache: HashMap::new(),
        }
    }

    /// Groups excluded from bucketing by [`msh::Mesh::set_group_visible`] —
    /// the state identity [`Self::parts_cache`] is keyed on.
    fn hidden_groups(mesh: &msh::Mesh) -> Vec<usize> {
        mesh.groups
            .iter()
            .enumerate()
            .filter(|(_, g)| !g.visible)
            .map(|(i, _)| i)
            .collect()
    }

    /// One part per distinct (resolved-texture, material-diffuse) group
    /// bucket; empty groups are dropped. Unresolved texture names keep the
    /// part's flat material-diffuse tint (the mesh's own MATERIAL colours).
    /// T46 draw gate: groups with `visible == false` never enter a bucket,
    /// so hidden gear/bay groups are absent from the GPU parts and the
    /// per-frame draw list (`scenario_items` emits one item per part).
    fn split_parts(renderer: &Renderer, assets: &ClassAssets, mesh: &msh::Mesh) -> Vec<VesselPart> {
        let mut buckets: Vec<(Option<String>, [f32; 4], Vec<usize>)> = Vec::new();
        for (i, g) in mesh.groups.iter().enumerate() {
            if g.vertices.is_empty() || !g.visible {
                continue;
            }
            let tex = texture_name_for(mesh, g).map(str::to_string);
            let albedo = mesh
                .materials
                .get(g.material.unwrap_or(usize::MAX))
                .map(|m| m.diffuse)
                .unwrap_or([1.0, 1.0, 1.0, 1.0]);
            match buckets
                .iter_mut()
                .find(|(t, a, _)| *t == tex && a[..] == albedo[..])
            {
                Some(b) => b.2.push(i),
                None => buckets.push((tex, albedo, vec![i])),
            }
        }
        let mut missed: Vec<String> = Vec::new();
        let parts: Vec<VesselPart> = buckets
            .into_iter()
            .map(|(tex, albedo, idx)| {
                let mut sub = msh::Mesh {
                    name: mesh.name.clone(),
                    groups: idx.iter().map(|&i| mesh.groups[i].clone()).collect(),
                    materials: mesh.materials.clone(),
                    textures: mesh.textures.clone(),
                    ..Default::default()
                };
                sub.line_groups.clear(); // vessels draw triangle groups only
                let textures = tex.and_then(|name| {
                    let set = renderer.bind_textures_with_night(
                        &sub,
                        |n| assets.resolve_texture(n),
                        |n| assets.resolve_night_for(n),
                    );
                    if set.textures.is_empty() {
                        missed.push(name);
                        None
                    } else {
                        Some(set)
                    }
                });
                VesselPart {
                    mesh: renderer.upload_mesh(&sub),
                    albedo,
                    textures,
                }
            })
            .collect();
        // Never let "untextured" pass silently: name the misses (first 5)
        // once per mesh load, with the roots that were consulted.
        if !missed.is_empty() {
            let roots = assets
                .roots
                .iter()
                .map(|r| r.display().to_string())
                .collect::<Vec<_>>()
                .join(", ");
            let shown = missed
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>()
                .join(", ");
            crate::warn(format!(
                "warning: mesh '{}': {} unresolved texture name(s) [{shown}{}] under roots [{roots}]",
                mesh.name,
                missed.len(),
                if missed.len() > 5 { ", ..." } else { "" }
            ));
        }
        parts
    }

    /// (parts, radius m) for a class; `None` = unresolved (caller draws the
    /// [`Self::fallback`] sphere).
    pub fn model(&self, class: &str) -> Option<(&[VesselPart], f64)> {
        self.models
            .iter()
            .find(|(c, _, _, _)| c.eq_ignore_ascii_case(class))
            .map(|(_, _, p, r)| (&p[..], *r))
    }

    /// Metres from a vessel's origin to the lowest point of its visible mesh
    /// (0 when the origin is already the lowest point). Upstream meshes are
    /// authored origin-at-centre (DeltaGlider: y -2.57..2.37), and a landed
    /// state puts the ORIGIN at surface altitude, so drawing the origin there
    /// buries the belly under the pad deck — the windowed dg_launch startup
    /// void. `scenario_items_live` raises a landed hull by this clearance so
    /// its lowest point rests ON the surface (Orbiter's ground-contact
    /// convention); sim state and camera stay on the physical origin.
    pub fn ground_clearance(&self, class: &str) -> f64 {
        self.models
            .iter()
            .find(|(c, _, _, _)| c.eq_ignore_ascii_case(class))
            .map(|(_, m, _, _)| {
                let min_y = m
                    .groups
                    .iter()
                    .filter(|g| g.visible)
                    .flat_map(|g| g.vertices.iter())
                    .map(|v| v.pos.y)
                    .fold(0.0f64, f64::min);
                (-min_y).max(0.0)
            })
            .unwrap_or(0.0)
    }

    /// T46 / issue #6 seam (driven by future gear/bay animation, issue #13):
    /// set group `group` (index into the class mesh's parsed `groups`)
    /// visible/hidden and re-upload that class's parts. Hidden groups are
    /// excluded from every `VesselPart` and hence from the per-frame draw
    /// list (see [`Self::split_parts`]); `group_index` semantics match
    /// `msh::Mesh::groups` order. Returns false for unresolved classes or
    /// out-of-range group indices.
    pub fn set_group_visible(
        &mut self,
        renderer: &Renderer,
        class: &str,
        group: usize,
        visible: bool,
    ) -> bool {
        let Some(i) = self
            .models
            .iter()
            .position(|(c, _, _, _)| c.eq_ignore_ascii_case(class))
        else {
            return false;
        };
        if group >= self.models[i].1.groups.len() {
            return false;
        }
        self.set_groups_visible(renderer, class, &[(group, visible)])
    }

    /// R2-B1: batched T46 seam — apply ALL toggles, then re-bucket/upload
    /// exactly once (same parts memoization as [`Self::set_group_visible`],
    /// see there). The animation host flips every beacon of a class in the
    /// same frame; going through the single-group seam built a GPU state per
    /// intermediate flip, doubling the (already warp-scaled) re-upload cost.
    pub fn set_groups_visible(
        &mut self,
        renderer: &Renderer,
        class: &str,
        toggles: &[(usize, bool)],
    ) -> bool {
        let i = match self
            .models
            .iter()
            .position(|(c, _, _, _)| c.eq_ignore_ascii_case(class))
        {
            Some(i) => i,
            None => return false,
        };
        if toggles
            .iter()
            .any(|(g, _)| *g >= self.models[i].1.groups.len())
        {
            return false;
        }
        // Evicted-state key: the pre-flip hidden set that the live parts
        // still correspond to.
        let old_key = (
            self.models[i].0.to_lowercase(),
            Self::hidden_groups(&self.models[i].1),
        );
        for &(g, v) in toggles {
            self.models[i].1.set_group_visible(g, v);
        }
        let key = (
            self.models[i].0.to_lowercase(),
            Self::hidden_groups(&self.models[i].1),
        );
        if key == old_key {
            return true; // no-op toggles: live parts are already exact
        }
        let mut parts = match self.parts_cache.remove(&key) {
            Some(cached) => cached,
            None => Self::split_parts(renderer, &self.assets, &self.models[i].1),
        };
        std::mem::swap(&mut self.models[i].2, &mut parts);
        // Keep the evicted set under its own key so the next flip back is a
        // buffer swap, not a re-upload. shortcut: blink state machines are
        // tiny (<=2 states per class batched); a pathological toggle storm
        // just recycles the cache (correct, slower).
        if self.parts_cache.len() >= 8 {
            self.parts_cache.clear();
        }
        self.parts_cache.insert(old_key, parts);
        true
    }

    /// Distinct uploaded textures across all parts of a class (0 = every
    /// embedded texture ref was unresolved; test hook / diagnostics).
    pub fn texture_count(&self, class: &str) -> usize {
        self.model(class)
            .map(|(parts, _)| {
                parts
                    .iter()
                    .filter_map(|p| p.textures.as_ref())
                    .map(|ts| ts.textures.len())
                    .sum()
            })
            .unwrap_or(0)
    }

    /// Unit-radius UV sphere for unresolved classes (scaled at draw time).
    pub fn fallback(&self) -> &GpuMesh {
        &self.fallback
    }

    /// Engine section from the scanned class cfgs (see [`ClassAssets::engine_spec`]).
    pub fn engine_spec(&self, class: &str) -> Option<EngineSpec> {
        self.assets.engine_spec(class)
    }

    /// T81 (issue #24): replace (or add) a class's model with a host-side
    /// mesh — the addon's real hull, resolved from its own `AddMesh` keys
    /// through [`crate::host_meshes::resolve_mesh`]. Bucketing + upload run
    /// through the same [`Self::split_parts`] path as the config scan, so
    /// `scenario_items` draws it per frame through the NATIVE vessel
    /// transform path (no second transform path). Only the hull rides:
    /// addon-code-added sub-meshes need classic group transforms (deferred,
    /// issue #24 scope note).
    pub fn register_class_mesh(&mut self, renderer: &Renderer, class: &str, mesh: msh::Mesh) {
        self.unresolved.retain(|c| !c.eq_ignore_ascii_case(class));
        // Cached part sets belong to the replaced mesh — drop them.
        let lc = class.to_lowercase();
        self.parts_cache.retain(|(c, _), _| *c != lc);
        let radius = mesh_radius(&mesh);
        let parts = Self::split_parts(renderer, &self.assets, &mesh);
        match self
            .models
            .iter_mut()
            .find(|(c, _, _, _)| c.eq_ignore_ascii_case(class))
        {
            Some(e) => *e = (class.to_string(), mesh, parts, radius),
            None => self.models.push((class.to_string(), mesh, parts, radius)),
        }
    }
}

/// Vessel attitude rotation from the scenario: modern `ATTITUDE` Euler
/// angles, else legacy `AROT x y z` (degrees) from the unknown keys, else
/// identity. shortcut: Euler order Z(aim)·Y(pbr)·X(panel), AROT on (z,y,x);
/// exact upstream mesh-frame conventions upgrade when frame archaeology lands.
pub fn vessel_attitude(v: &scn::Vessel) -> Mat3 {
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
            // Upstream AROT triple is NOT the positive-angle Rz·Ry·Rx
            // product: the upstream AROT->rotation matrix is
            // Rx(-x)·Ry(-y)·Rz(-z) (== transpose(RzRyRx), obcore
            // Quat::from_euler_arot, verified vs Util.h EulerAngles). The
            // old positive-angle product was its transpose -> every scn
            // vessel with an `AROT x y z` line sat in the INVERSE attitude.
            // Route through obcore so scn and persist/state-files share one
            // AROT convention.
            return obcore::Quat::from_euler_arot(obcore::Vec3::new(
                w[0].to_radians(),
                w[1].to_radians(),
                w[2].to_radians(),
            ))
            .to_mat3();
        }
    }
    Mat3::IDENTITY
}

/// true when the vessel's parsed STATUS is `Landed <body>`.
pub fn is_landed(v: &scn::Vessel) -> bool {
    v.status
        .as_ref()
        .and_then(|s| s.text.as_ref())
        .map(|t| {
            t.split_whitespace()
                .next()
                .is_some_and(|w| w.eq_ignore_ascii_case("landed"))
        })
        .unwrap_or(false)
}

/// Body->fixed-frame attitude of a `STATUS Landed` vessel: the SAME surface
/// frame the sim seeds (`physics::persist` T56 — pad `HEADING` selects
/// [`physics::bridge::landed_surface_rot`], local vertical + compass
/// heading; without a heading the legacy AROT eulers stand in). Drawn
/// through plain [`vessel_attitude`] a landed hull lies (90° − lat) from
/// local vertical and its chase camera rides the wrong nose direction
/// underground (dg_launch black frame, KSC lat 28.6°).
pub fn landed_attitude(eph: &ephem::Ephemeris, mjd: &Mjd, v: &scn::Vessel, base: &str) -> Mat3 {
    let (lat, lon, _) = physics::bridge::landed_surface_params(v);
    physics::bridge::landed_heading_deg(v)
        .and_then(|hd| physics::bridge::landed_surface_rot(eph, base, lat, lon, hd, mjd))
        .unwrap_or_else(|| vessel_attitude(v))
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
/// simulatable vessel PART (see [`VesselPart`]). `vessel_min_px`: locator
/// pixel floor for the vessel projected diameter (same precedent as
/// [`RenderView::min_dot_px`]; None = true scale), capped per
/// [`locator_scale`]. Vessels are lit by the real sun (same per-draw
/// `light_dir` uniform as the planets — directional shading on the hull).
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
    scenario_items_live(
        scene,
        models,
        eph,
        mjd,
        scenario,
        view,
        height_px,
        vessel_min_px,
        &[],
    )
}

/// [`scenario_items`] with a LIVE-state override: each `(name, state)` in
/// `live` (the stepped `VesselSim` states) replaces that vessel's
/// bridge-seeded static state for position AND attitude, so a flying or
/// sliding hull draws where the physics says it is — the frozen-on-pad
/// bug (HUD vel climbing while the drawn vessel stayed at the pad). An
/// empty `live` is byte-identical to [`scenario_items`]. A live state
/// without a quat falls back to the static attitude (point-mass states).
pub fn scenario_items_live<'a>(
    scene: &'a SolarSystemScene,
    models: &'a VesselModels,
    eph: &ephem::Ephemeris,
    mjd: &Mjd,
    scenario: &scn::Scenario,
    view: &RenderView,
    height_px: u32,
    vessel_min_px: Option<f64>,
    live: &[(String, BodyState)],
) -> Vec<DrawItem<'a>> {
    let focus = physics::bridge::focus_body(scenario);
    let focus = focus.as_deref();
    let states = physics::bridge::initial_states_with(scenario, eph, mjd);
    // ORBITER_DEBUG_DRAW=1: one line per vessel per frame — state present,
    // mesh parts, model-matrix translation, bounding sphere in view space
    // (render units), frustum verdict. Debug infrastructure, not a hot path.
    let dbg = std::env::var("ORBITER_DEBUG_DRAW").is_ok();
    // ORBITER_DEBUG_DRAW=2 additionally forces vessels emissive (lit=false):
    // isolates shading/normal faults from geometry/depth faults.
    let dbg_lit_off = std::env::var("ORBITER_DEBUG_DRAW")
        .map(|v| v == "2")
        .unwrap_or(false);
    let mut items = scene.view_items(eph, mjd, view, height_px);
    if dbg {
        eprintln!(
            "[draw] frame items={} states={} vessels={} eye={:?} target={:?} scale={:.3e} near={} far={}",
            items.len(),
            states.len(),
            scenario.vessels.len(),
            view.eye,
            view.target,
            view.scale,
            view.near,
            view.far
        );
    }
    for (name, st0) in &states {
        let Some(v) = scenario.vessels.iter().find(|x| &x.name == name) else {
            continue;
        };
        // Live sim state wins over the bridge-seeded static state (both are
        // primary-centred, so the same `vessel_ecliptic_pos` applies).
        let live_st = live.iter().find(|(ln, _)| ln == name).map(|(_, s)| *s);
        let st = live_st.as_ref().unwrap_or(st0);
        let base = physics::bridge::primary_body(v, focus);
        let Some(pos) = vessel_ecliptic_pos(eph, mjd, base, &st.pos) else {
            eprintln!("warning: vessel {name}: base {base} has no ephemeris position — skipped");
            continue;
        };
        let class = v.class_name.as_deref().unwrap_or("");
        let obliq = eph.body(base).map(|b| b.obliquity).unwrap_or(0.0);
        let rot = Mat3::rotation_x(obliq)
            * match live_st.and_then(|ls| ls.quat) {
                // live sim attitude (body->primary-centred-inertial, same
                // frame `landed_attitude`/`vessel_attitude` produce)
                Some(q) => q.to_mat3(),
                None if is_landed(v) => landed_attitude(eph, mjd, v, base),
                None => vessel_attitude(v),
            };
        // Ground contact: a LANDED hull draws with its lowest mesh point ON
        // the surface, not its origin 2-3 m sunk below the pad deck/tarmac
        // (the dg_launch startup void: deck + tarmac occluded 64% of hull px
        // from the pad chase camera). Physics/camera keep the origin state.
        let pos = if is_landed(v) {
            pos + rot * Vec3::Y * models.ground_clearance(class)
        } else {
            pos
        };
        let ldir = (Vec3::ZERO - pos).normalized(); // REAL sun (heliocentric render frame)
        let light = [ldir.x as f32, ldir.y as f32, ldir.z as f32];
        let (parts, radius): (Vec<(&GpuMesh, [f32; 4], Option<&TextureSet>)>, f64) =
            match models.model(class) {
                Some((ps, radius)) => (
                    ps.iter()
                        .map(|p| (&p.mesh, p.albedo, p.textures.as_ref()))
                        .collect(),
                    radius,
                ),
                // fallback sphere is unit radius; scaled at draw time
                None => (vec![(models.fallback(), class_tint(class), None)], 1.0),
            };
        // Locator scale: raise the projected diameter to >= vessel_min_px,
        // capped at LOCATOR_SCALE_CAP x radius (blob can't swallow geometry).
        let metre_scale = match vessel_min_px {
            Some(px) => locator_scale(
                (pos - view.eye).norm(),
                radius,
                height_px,
                f64::from(view.fov_y),
                px,
            ),
            None => 1.0,
        };
        // While the locator floor is ACTIVE the true hull silhouette is below
        // the floor: draw the class-tinted fallback sphere (flat class colour,
        // untextured) at the floor size instead of an inflated mesh. An
        // inflated textured hull at chase-clamp distances rendered as a
        // terrain-coloured smear indistinguishable from the ground beneath it
        // (LIVEQA-2 "ship vanishes at max zoom-out"); a class-colour speck is
        // unambiguous and can never balloon (locator_scale caps it). The
        // fallback is unit-radius, so its scale uses radius 1.0 (the ≤20 m
        // fallback bound, ~4 px at CHASE_MAX). Only for MILD lifts (<=4x):
        // deep-space callers (min_px 30) rely on the legacy capped mesh
        // inflation for their multi-hundred-metre locator silhouettes.
        let (parts, metre_scale, dot_lift_m) = match (vessel_min_px, models.model(class).is_some())
        {
            (Some(px), true) if metre_scale > 1.0 && metre_scale <= 4.0 => {
                let s = locator_scale(
                    (pos - view.eye).norm(),
                    1.0,
                    height_px,
                    f64::from(view.fov_y),
                    px,
                );
                // Rest the sphere on the vessel: its centre sits one dot
                // radius above the hull origin, so the lower limb never
                // depth-ties into the ground plane the vessel stands on
                // (that tie ate half the dot at the chase clamp).
                (vec![(models.fallback(), class_tint(class), None)], s, s)
            }
            _ => (parts, metre_scale, 0.0),
        };
        if dbg {
            // eye/target are metres; render-space like every translation.
            let s = view.scale;
            let (vr, vt) = look_at(view.eye * s, view.target * s, view.up);
            let tr = pos * view.scale;
            let c = vr * tr + vt; // bounding-sphere centre, view-space render units
            let depth = -c.z;
            let rv = radius * metre_scale * view.scale;
            let f = 1.0 / (f64::from(view.fov_y) / 2.0).tan();
            let culled = depth - rv >= view.far as f64 || depth + rv <= view.near as f64 as f64;
            eprintln!(
                "[draw] {name} class={class:?} base={base} pos={:?} model={} parts={} radius={:.1}m metre_scale={:.3} tr={:?} view_c=({:.3},{:.3},{:.3}) depth={:.4} r_view={:.4} ndc_y={:.3} culled={} groups={:?}",
                pos,
                models.model(class).is_some(),
                parts.len(),
                radius,
                metre_scale,
                tr,
                c.x,
                c.y,
                c.z,
                depth,
                rv,
                c.y * f / depth.max(1e-9),
                culled,
                parts
                    .iter()
                    .map(|(m, _, _)| (m.vertex_count, m.group_ranges.len()))
                    .collect::<Vec<_>>(),
            );
        }
        for (mesh, albedo, textures) in parts {
            items.push(DrawItem {
                mesh,
                transform: ModelTransform::scaled(
                    rot,
                    (pos + rot * Vec3::Y * dot_lift_m) * view.scale,
                    metre_scale * view.scale,
                ),
                albedo,
                textures,
                light_dir: light,
                lit: !dbg_lit_off,
                light_override: true,
                transparent: false,
                dome: false,
            });
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dll_registry_covers_all_ssv_dll_classes() {
        for c in [
            "SSV_LC39",
            "SSV_CT",
            "SSV_CT_1980",
            "SSV_SLC6",
            "SSV_ET",
            "SSV_SRB_LH",
            "SSV_SRB_RH",
            "SSV_XenonLights",
            "SSV_IUS_2Stage_SRM1",
            "SSV_IUS_2Stage_SRM2",
        ] {
            assert!(
                !crate::dll_classes::dll_meshes_for_class(c).is_some_and(|e| e.is_empty()),
                "{c} has meshes"
            );
            assert!(
                crate::dll_classes::dll_meshes_for_class(c).is_some(),
                "{c} curated"
            );
        }
        assert!(crate::dll_classes::dll_meshes_for_class("ShuttleA").is_none());
        assert!(crate::dll_classes::is_meshless_dll_class("SSV_LCC"));
    }

    #[test]
    fn dll_merged_mesh_merges_and_offsets() {
        // needs the SSV mesh submodule; skip like host_meshes' sweep test.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../SSV/Meshes");
        if !root.is_dir() {
            eprintln!("SKIP: SSV/Meshes submodule not checked out");
            return;
        }
        let assets = ClassAssets::scan(&[root]);
        let merged = dll_merged_mesh(&assets, "SSV_LC39").expect("LC39 meshes resolve");
        assert!(!merged.groups.is_empty());
        // SRB merge exercises the offset replay: the stack spans from
        // below the origin to well above it (SRB.cpp:106-114,117).
        let srb = dll_merged_mesh(&assets, "SSV_SRB_LH").expect("SRB meshes resolve");
        assert!(srb.groups.len() >= 5);
        let ymin = srb
            .groups
            .iter()
            .flat_map(|g| g.vertices.iter())
            .map(|v| v.pos.y)
            .fold(f64::INFINITY, f64::min);
        let ymax = srb
            .groups
            .iter()
            .flat_map(|g| g.vertices.iter())
            .map(|v| v.pos.y)
            .fold(f64::NEG_INFINITY, f64::max);
        // offset replay (SRB.cpp:106-114 + CG_OFFSET): aft end reaches
        // ~-12 m below the origin, fwd-skirt nose ~+31 m above it.
        assert!(ymin < -5.0 && ymax > 25.0, "srb y-extent {ymin}..{ymax}");
        // texture/material indices stay in range after the remap.
        for g in &merged.groups {
            assert!(g.material.is_none_or(|i| i < merged.materials.len()));
            assert!(g.texture.is_none_or(|i| i < merged.textures.len()));
        }
    }

    #[test]
    fn landed_attitude_stands_vessel_on_local_vertical() {
        // dg_launch pose: KSC pad, heading 90. Plain vessel_attitude is the
        // body-fixed euler only (hull lies into the ground there); the
        // surface frame must put body +Y along local vertical instead.
        let text = "BEGIN_SHIPS\n\
             DG1:DG-S\n  STATUS Landed Earth\n  POS -80.604 28.608\n  ALT 0.0\n\
             HEADING 90.0\n  AROT 0.00 0.00 90.00\nEND\nEND_SHIPS\n";
        let sc = scn::parse_str(text).unwrap();
        let v = &sc.vessels[0];
        assert!(is_landed(v));
        let eph = ephem::Ephemeris::new();
        let mjd = Mjd::new(60000.0);
        let m = landed_attitude(&eph, &mjd, v, "Earth");
        let st = physics::bridge::landed_surface_state(&eph, "Earth", 28.608, -80.604, 0.0, &mjd)
            .unwrap();
        let up = st.pos.normalized();
        assert!(
            (m * Vec3::Y).dot(up) > 0.999_999,
            "body +Y = local vertical"
        );
        assert!((m * Vec3::Z).dot(up).abs() < 1e-6, "nose level on the pad");
        // the AROT-only path would NOT satisfy that at KSC's latitude
        assert!((vessel_attitude(v) * Vec3::Y).dot(up) < 0.9);
        assert!(!is_landed(&scn::Vessel::default()));
    }
}

#[cfg(test)]
mod engine_cfg_tests {
    use super::parse_engine_cfg;

    #[test]
    fn engine_sections_parse() {
        let text = "; class cfg\nClassName = X\nMASS = \nENGINE {\n  MAXTHRUST = 3.0e5\n  SPECIFIC_IMPULSE = 301 ; s\n}\nPROPELLANT\n{\n  GASGENERATOR { MASS = 100 }\n  TANK { MASS = 20000 VOLUME = 30 }\n}\nMESH { File = foo.msh }\n";
        let e = parse_engine_cfg(text).unwrap();
        assert_eq!(
            (e.thrust_n as i64, e.isp_s as i64, e.fuel_kg as i64),
            (300000, 301, 20100)
        );
        assert_eq!(e.empty_kg, None); // empty `MASS =` carries nothing
    }

    #[test]
    fn spaced_kv_and_top_level_mass() {
        let text = "MASS = 4461\nENGINE\n{\nMAXTHRUST = 300000\n}\n";
        let e = parse_engine_cfg(text).unwrap();
        assert_eq!(e.thrust_n, 300000.0);
        assert_eq!(e.isp_s, 300.0); // upstream default when the key is absent
        assert_eq!(e.empty_kg, Some(4461.0));
    }

    #[test]
    fn no_engine_section_is_none() {
        // the real upstream DeltaGlider.cfg shape: GC shader overrides only
        assert!(parse_engine_cfg(
            "CONFIG_VERSION 3\nMESH DG\\deltaglider_ns\nMATERIAL 24\nSPECULAR 2.4 2.4 2.4 40.0\n"
        )
        .is_none());
        // multi-value top-level MASS is a CoM offset, not an empty mass
        assert!(parse_engine_cfg("MASS = 23000 . 0 . 1 . 0\n").is_none());
    }
}
