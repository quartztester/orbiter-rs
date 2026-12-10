// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! msh — parser for Orbiter `.msh` mesh files.
//!
//! Two flavours are accepted, auto-detected by [`parse_bytes`]:
//! - ASCII `MSHX1`: mirrors the upstream loader
//!   (`orbiter-ref/Src/Orbiter/Mesh.cpp`, `operator>>(istream&, Mesh&)`):
//!   `GROUPS n`, per-group `MATERIAL/TEXTURE/ZBIAS/TEXWRAP/NONORMAL/FLAG/
//!   FLIP/LABEL/STATIC/DYNAMIC` directives, `GEOM nvtx ntri` vertex+index
//!   blocks, then `MATERIALS n` and `TEXTURES n` sections.
//!   `ATTACH`, `LINE_MATERIAL` and `LINE_GEOM` lines are crate-level
//!   extensions (no fixture exists upstream); `LINE_GEOM <nv>` is followed by
//!   `<nv>` vertex lines and belongs to the material of the preceding
//!   `LINE_MATERIAL <n>` (1-based, 0 = inherit).
//! - Binary: the upstream reference loader has no binary code path, so the
//!   layout here is crate-defined and record-framed like later Orbiter MeshX:
//!   magic `b"MSHB"` + `u32` version (=1), then records of
//!   `u32 rectype | u32 payload_len | payload`, all little-endian.
//!   Types: `MTRL` (materials), `GEOM` (triangle groups), `LN  ` (line
//!   groups), `ATT ` (attachments), `TXRL` (texture names), `ENDE` (end).
//!   A record whose length is `u32::MAX` means "payload unframed; parser
//!   consumes it exactly" — every writer in-crate uses exact lengths.
//!
//! Vertex normals that upstream recomputes (`NONORMAL` groups, vertex lines
//! with < 6 floats) are left zeroed here; shortcut: the renderer doesn't
//! need shading normals yet — add a CalcNormals pass when it does.

mod parse;

pub use parse::{parse_bytes, parse_file};

use obcore::Vec3;
use std::fmt;

/// One vertex: position, normal, texture coordinate.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub pos: Vec3,
    pub norm: Vec3,
    pub uv: (f32, f32),
}

/// Material/texture indices: `None` = SPEC_INHERIT (upstream -1).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshGroup {
    pub material: Option<usize>,
    pub texture: Option<usize>,
    pub zbias: u16,
    /// Internal flags: bit0 U-wrap, bit1 V-wrap, bit2 static (upstream `Flags`).
    pub flags: u32,
    /// Free-form group flags from `FLAG <hex>` (upstream `UsrFlag`).
    pub user_flags: u32,
    pub vertices: Vec<Vertex>,
    /// Triangle vertex indices.
    pub indices: Vec<[u16; 3]>,
}

/// Triangle-strip line primitive group.
#[derive(Clone, Debug, PartialEq)]
pub struct LineGroup {
    pub material: Option<usize>,
    pub vertices: Vec<Vertex>,
}

/// Legacy `D3DMATERIAL7` plus crate extensions.
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub diffuse: [f32; 4],
    pub ambient: [f32; 4],
    pub specular: [f32; 4],
    pub emissive: [f32; 4],
    pub power: f32,
    pub texture_idx: Option<usize>,
    /// Reserved per-material bits (0 in ASCII files).
    pub flags: u32,
    /// Derived: `diffuse[3] < 1.0` (upstream treats alpha-blended that way).
    pub transparent: bool,
}

impl Default for Material {
    fn default() -> Self {
        // Upstream default: white diffuse/ambient, opaque.
        Material {
            name: String::new(),
            diffuse: [1.0, 1.0, 1.0, 1.0],
            ambient: [1.0, 1.0, 1.0, 1.0],
            specular: [0.0, 0.0, 0.0, 0.0],
            emissive: [0.0, 0.0, 0.0, 1.0],
            power: 0.0,
            texture_idx: None,
            flags: 0,
            transparent: false,
        }
    }
}

/// Named attach point carried in the mesh (`ATTACH` line / `ATT ` record).
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub name: String,
    pub offset: Vec3,
    /// Bitmask of visibility groups (0 = always hidden, 1 = default).
    pub visibility_group: u32,
}

/// A parsed mesh. `name` is empty unless set by [`parse_file`] (upstream
/// assigns it from the file name at load time).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub name: String,
    pub groups: Vec<MeshGroup>,
    pub line_groups: Vec<LineGroup>,
    pub materials: Vec<Material>,
    /// File-level texture table; `None` = placeholder "0" (no texture).
    pub textures: Vec<Option<String>>,
    pub attachments: Vec<Attachment>,
}

/// Structural parse errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MshError {
    Io { path: String, message: String },
    MalformedHeader(String),
    UnexpectedEof { context: String },
    BadValue { line: usize, message: String },
}

impl fmt::Display for MshError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MshError::Io { path, message } => write!(f, "cannot read {path}: {message}"),
            MshError::MalformedHeader(got) => write!(f, "not an MSH file (header {got:?})"),
            MshError::UnexpectedEof { context } => write!(f, "unexpected end of file in {context}"),
            MshError::BadValue { line, message } => write!(f, "line {line}: {message}"),
        }
    }
}

impl std::error::Error for MshError {}
