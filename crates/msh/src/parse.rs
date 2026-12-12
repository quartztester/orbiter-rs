// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! ASCII + binary MSH readers. See crate docs for the format contract.

use crate::{Attachment, LineGroup, Material, Mesh, MeshGroup, MshError, Vertex};
use obcore::Vec3;
use std::path::Path;

/// Parse a mesh file from disk; `Mesh::name` gets the file name (upstream
/// `MeshManager::LoadMesh` convention).
pub fn parse_file(path: impl AsRef<Path>) -> Result<Mesh, MshError> {
    let path = path.as_ref();
    let data = std::fs::read(path).map_err(|e| MshError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    })?;
    let mut mesh = parse_bytes(&data)?;
    if let Some(stem) = path.file_name() {
        mesh.name = stem.to_string_lossy().into_owned();
    }
    Ok(mesh)
}

/// Auto-detect flavour and parse. ASCII iff the first line is exactly
/// `MSHX1`; binary iff the data starts with the `MSHB` magic.
pub fn parse_bytes(data: &[u8]) -> Result<Mesh, MshError> {
    if data.starts_with(b"MSHB") {
        return parse_binary(data);
    }
    let end = data.iter().position(|&c| c == b'\n').unwrap_or(data.len());
    let first = trim_cr(&data[..end]);
    if first == b"MSHX1" {
        parse_ascii(data)
    } else {
        let got = String::from_utf8_lossy(first).into_owned();
        Err(MshError::MalformedHeader(got))
    }
}

fn trim_cr(mut s: &[u8]) -> &[u8] {
    while s.last() == Some(&b'\r') || s.last() == Some(&b' ') {
        s = &s[..s.len() - 1];
    }
    s
}

// ---------------------------------------------------------------------------
// ASCII (mirrors Mesh.cpp operator>>)
// ---------------------------------------------------------------------------

struct Lines<'a> {
    v: Vec<&'a str>,
    i: usize,
}

impl<'a> Lines<'a> {
    fn new(text: &'a str) -> Self {
        Lines {
            v: text.lines().collect(),
            i: 0,
        }
    }
    fn next(&mut self, ctx: &str) -> Result<(&str, usize), MshError> {
        if self.i >= self.v.len() {
            return Err(MshError::UnexpectedEof {
                context: ctx.to_string(),
            });
        }
        self.i += 1;
        Ok((self.v[self.i - 1], self.i))
    }
    fn next_opt(&mut self) -> Option<(&str, usize)> {
        if self.i >= self.v.len() {
            return None;
        }
        self.i += 1;
        Some((self.v[self.i - 1], self.i))
    }
}

/// Keyword of a line (first whitespace-delimited token).
fn word(line: &str) -> &str {
    line.split_whitespace().next().unwrap_or("")
}

fn kw(line: &str, k: &str) -> bool {
    word(line).eq_ignore_ascii_case(k)
}

/// Tokens that parse as f32, in order, stopping at the first non-number
/// (sscanf semantics; also skips trailing `// comment`).
fn floats(line: &str) -> Vec<f32> {
    line.split_whitespace()
        .map_while(|t| t.parse::<f32>().ok())
        .collect()
}

fn ints(line: &str) -> Vec<i64> {
    line.split_whitespace()
        .skip(1)
        .map_while(|t| t.parse::<i64>().ok())
        .collect()
}

fn vertex_from(f: &[f32], bnormal: bool) -> Vertex {
    let mut v = Vertex::default();
    if f.len() >= 3 {
        v.pos = Vec3::new(f[0] as f64, f[1] as f64, f[2] as f64);
    }
    // Upstream sscanf layout: 8 = pos+norm+uv, 6-7 = pos+norm (+tu), <6 =
    // pos+uv with normals to be recomputed.
    if bnormal {
        if f.len() >= 6 {
            v.norm = Vec3::new(f[3] as f64, f[4] as f64, f[5] as f64);
        }
        if f.len() >= 8 {
            v.uv = (f[6], f[7]);
        } else if f.len() == 7 {
            v.uv = (f[6], 0.0);
        } else if f.len() == 5 {
            v.uv = (f[3], f[4]);
            v.norm = Vec3::ZERO;
        }
    } else if f.len() >= 5 {
        v.uv = (f[3], f[4]);
    }
    v
}

fn parse_ascii(data: &[u8]) -> Result<Mesh, MshError> {
    let text = String::from_utf8_lossy(data);
    let mut a = Lines::new(&text);
    a.next("header")?; // MSHX1, already validated
    let mut staticmesh = false;
    let ngrp;
    loop {
        let (line, ln) = a.next("GROUPS")?;
        if word(line)
            .get(..6)
            .is_some_and(|p| p.eq_ignore_ascii_case("GROUPS"))
        {
            ngrp = ints(line)
                .first()
                .copied()
                .ok_or_else(|| MshError::BadValue {
                    line: ln,
                    message: "GROUPS needs a count".into(),
                })? as usize;
            break;
        } else if kw(line, "STATICMESH") {
            staticmesh = true;
        }
    }

    let mut mesh = Mesh::default();
    for _ in 0..ngrp {
        mesh.groups.push(parse_group(&mut a, staticmesh)?);
    }

    // Tail sections; upstream reads MATERIALS then TEXTURES positionally,
    // ATTACH/LINE_* are accepted anywhere here (crate extension).
    let mut line_mat: Option<usize> = None;
    while let Some((line, ln)) = a.next_opt() {
        let w = word(line);
        if w.eq_ignore_ascii_case("MATERIALS") {
            let n = ints(line).first().copied().unwrap_or(0).max(0) as usize;
            let mut names = Vec::with_capacity(n);
            for _ in 0..n {
                let (l, _) = a.next("MATERIALS names")?;
                names.push(word(l).to_string());
            }
            for i in 0..n {
                let (hdr, _) = a.next("MATERIAL block")?;
                let mut m = Material::default();
                m.name = if kw(hdr, "MATERIAL") {
                    hdr.split_whitespace()
                        .nth(1)
                        .unwrap_or(&names[i])
                        .to_string()
                } else {
                    word(hdr).to_string()
                };
                let d = floats(a.next("material diffuse")?.0);
                let am = floats(a.next("material ambient")?.0);
                let sp = floats(a.next("material specular")?.0);
                let em = floats(a.next("material emissive")?.0);
                let take = |src: &Vec<f32>, dst: &mut [f32; 4]| {
                    for (d, s) in dst.iter_mut().zip(src) {
                        *d = *s;
                    }
                };
                take(&d, &mut m.diffuse);
                take(&am, &mut m.ambient);
                take(&sp, &mut m.specular);
                take(&em, &mut m.emissive);
                m.power = sp.get(4).copied().unwrap_or(0.0); // upstream: <5 fields -> 0
                m.transparent = m.diffuse[3] < 1.0;
                mesh.materials.push(m);
            }
        } else if w.eq_ignore_ascii_case("TEXTURES") {
            let n = ints(line).first().copied().unwrap_or(0).max(0) as usize;
            for _ in 0..n {
                let (l, _) = a.next("TEXTURES")?;
                let name = word(l);
                mesh.textures.push(if name == "0" {
                    None
                } else {
                    Some(name.to_string())
                });
            }
        } else if w.eq_ignore_ascii_case("ATTACH") {
            let t: Vec<&str> = line.split_whitespace().collect();
            if t.len() < 5 {
                return Err(MshError::BadValue {
                    line: ln,
                    message: "ATTACH needs name x y z [visgrp]".into(),
                });
            }
            let num = |s: &str| {
                s.parse::<f64>().map_err(|_| MshError::BadValue {
                    line: ln,
                    message: format!("bad number {s:?}"),
                })
            };
            mesh.attachments.push(Attachment {
                name: t[1].to_string(),
                offset: Vec3::new(num(t[2])?, num(t[3])?, num(t[4])?),
                visibility_group: match t.get(5) {
                    Some(s) => num(s)? as u32,
                    None => 1,
                },
            });
        } else if w.eq_ignore_ascii_case("LINE_MATERIAL") {
            line_mat = ints(line)
                .first()
                .copied()
                .filter(|n| *n >= 1)
                .map(|n| (n - 1) as usize);
        } else if w.eq_ignore_ascii_case("LINE_GEOM") {
            let nv = *ints(line).first().ok_or_else(|| MshError::BadValue {
                line: ln,
                message: "LINE_GEOM needs a vertex count".into(),
            })?;
            let mut vertices = Vec::new();
            for _ in 0..nv.max(0) {
                let (l, _) = a.next("LINE_GEOM")?;
                vertices.push(vertex_from(&floats(l), true));
            }
            mesh.line_groups.push(LineGroup {
                material: line_mat,
                vertices,
            });
        }
        // anything else: ignored, like upstream's unknown-keyword fallthrough
    }
    Ok(mesh)
}

fn parse_group(a: &mut Lines, staticmesh: bool) -> Result<MeshGroup, MshError> {
    // `visible` stays true: MSHX1 carries no group visibility keyword (see
    // MeshGroup::visible), so every parsed group is default-visible.
    let mut g = MeshGroup {
        flags: if staticmesh { 0x04 } else { 0 },
        ..Default::default()
    };
    let mut bnormal = true;
    let mut flip = false;
    loop {
        let (line, ln) = a.next("group")?;
        let w = word(line);
        if w.eq_ignore_ascii_case("MATERIAL") {
            // upstream: value-1; 0 or absent = SPEC_INHERIT
            g.material = ints(line)
                .first()
                .copied()
                .filter(|n| *n >= 1)
                .map(|n| (n - 1) as usize);
        } else if w.eq_ignore_ascii_case("TEXTURE") {
            g.texture = ints(line)
                .first()
                .copied()
                .filter(|n| *n >= 1)
                .map(|n| (n - 1) as usize);
        } else if w.eq_ignore_ascii_case("ZBIAS") {
            g.zbias = ints(line).first().copied().map(|n| n as u16).unwrap_or(0);
        } else if w.eq_ignore_ascii_case("TEXWRAP") {
            let uv = word_after_kw(line);
            if uv.contains('U') {
                g.flags |= 0x01;
            }
            if uv.contains('V') {
                g.flags |= 0x02;
            }
        } else if w.eq_ignore_ascii_case("NONORMAL") {
            bnormal = false; // normals stay zero (see crate docs)
        } else if w.eq_ignore_ascii_case("FLAG") {
            // upstream UsrFlag, hex (Mesh.cpp:864-865): free-form user bits,
            // NOT visibility (see MeshGroup::user_flags).
            g.user_flags = u32::from_str_radix(word_after_kw(line), 16).unwrap_or(0);
        } else if w.eq_ignore_ascii_case("FLIP") {
            flip = true;
        } else if w.eq_ignore_ascii_case("STATIC") {
            g.flags |= 0x04;
        } else if w.eq_ignore_ascii_case("DYNAMIC") {
            g.flags ^= 0x04; // upstream XORs too
        } else if w.eq_ignore_ascii_case("GEOM") {
            let n = ints(line);
            if n.len() < 2 {
                return Err(MshError::BadValue {
                    line: ln,
                    message: "GEOM needs nvtx ntri".into(),
                });
            }
            let (nvtx, ntri) = (n[0].max(0) as usize, n[1].max(0) as usize);
            for _ in 0..nvtx {
                let (l, _) = a.next("GEOM vertices")?;
                g.vertices.push(vertex_from(&floats(l), bnormal));
            }
            for _ in 0..ntri {
                let (l, _) = a.next("GEOM indices")?;
                let t: Vec<u16> = floats(l).iter().map(|&f| f as u16).take(3).collect();
                if t.len() < 3 {
                    return Err(MshError::BadValue {
                        line: a.i,
                        message: "index line needs 3 values".into(),
                    });
                }
                g.indices.push(if flip {
                    [t[0], t[2], t[1]]
                } else {
                    [t[0], t[1], t[2]]
                });
            }
            return Ok(g);
        }
        // LABEL and unknown keywords: ignored (upstream behaviour)
    }
}

fn word_after_kw(line: &str) -> &str {
    line.split_whitespace().nth(1).unwrap_or("")
}

// ---------------------------------------------------------------------------
// Binary (crate-defined record framing, see crate docs)
// ---------------------------------------------------------------------------

const BIN_VERSION: u32 = 1;

struct R<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> R<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], MshError> {
        if self.i + n > self.b.len() {
            return Err(MshError::UnexpectedEof {
                context: format!("binary record at byte {}", self.i),
            });
        }
        let s = &self.b[self.i..self.i + n];
        self.i += n;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16, MshError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, MshError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> Result<f32, MshError> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> Result<f64, MshError> {
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn name(&mut self) -> Result<String, MshError> {
        let n = self.u16()? as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn idx(&mut self) -> Result<Option<usize>, MshError> {
        Ok(match self.u32()? {
            0 => None,
            n => Some((n - 1) as usize),
        })
    }
    fn vertex(&mut self) -> Result<Vertex, MshError> {
        let x = self.f32()?;
        let y = self.f32()?;
        let z = self.f32()?;
        let nx = self.f32()?;
        let ny = self.f32()?;
        let nz = self.f32()?;
        let tu = self.f32()?;
        let tv = self.f32()?;
        Ok(Vertex {
            pos: Vec3::new(x as f64, y as f64, z as f64),
            norm: Vec3::new(nx as f64, ny as f64, nz as f64),
            uv: (tu, tv),
        })
    }
}

fn parse_binary(data: &[u8]) -> Result<Mesh, MshError> {
    let mut r = R { b: data, i: 0 };
    r.take(4)?; // magic, validated by caller
    if r.u32()? != BIN_VERSION {
        return Err(MshError::MalformedHeader("bad binary version".into()));
    }
    let mut mesh = Mesh::default();
    loop {
        if r.b.len() - r.i < 8 {
            break; // clean EOF; missing ENDE tolerated
        }
        let typ = r.u32()?;
        let len = r.u32()? as usize;
        let payload = r.take(len)?;
        let mut p = R { b: payload, i: 0 };
        match typ {
            t if t == u32::from_le_bytes(*b"MTRL") => {
                let n = p.u32()?;
                for _ in 0..n {
                    let mut m = Material::default();
                    m.name = p.name()?;
                    let rgba = |m: &mut R| -> Result<[f32; 4], MshError> {
                        Ok([m.f32()?, m.f32()?, m.f32()?, m.f32()?])
                    };
                    m.diffuse = rgba(&mut p)?;
                    m.ambient = rgba(&mut p)?;
                    m.specular = rgba(&mut p)?;
                    m.emissive = rgba(&mut p)?;
                    m.power = p.f32()?;
                    m.texture_idx = p.idx()?;
                    m.flags = p.u32()?;
                    m.transparent = m.diffuse[3] < 1.0;
                    mesh.materials.push(m);
                }
            }
            t if t == u32::from_le_bytes(*b"GEOM") => {
                let n = p.u32()?;
                for _ in 0..n {
                    let mut g = MeshGroup::default();
                    g.material = p.idx()?;
                    g.texture = p.idx()?;
                    g.zbias = p.u16()?;
                    g.flags = p.u32()?;
                    g.user_flags = p.u32()?;
                    let (nvtx, ntri) = (p.u32()? as usize, p.u32()? as usize);
                    g.vertices = (0..nvtx).map(|_| p.vertex()).collect::<Result<_, _>>()?;
                    g.indices = (0..ntri)
                        .map(|_| Ok([p.u16()?, p.u16()?, p.u16()?]))
                        .collect::<Result<_, _>>()?;
                    mesh.groups.push(g);
                }
            }
            t if t == u32::from_le_bytes(*b"LN  ") => {
                let n = p.u32()?;
                for _ in 0..n {
                    let material = p.idx()?;
                    let nvtx = p.u32()? as usize;
                    let vertices = (0..nvtx).map(|_| p.vertex()).collect::<Result<_, _>>()?;
                    mesh.line_groups.push(LineGroup { material, vertices });
                }
            }
            t if t == u32::from_le_bytes(*b"ATT ") => {
                let n = p.u32()?;
                for _ in 0..n {
                    let name = p.name()?;
                    let offset = Vec3::new(p.f64()?, p.f64()?, p.f64()?);
                    let visibility_group = p.u32()?;
                    mesh.attachments.push(Attachment {
                        name,
                        offset,
                        visibility_group,
                    });
                }
            }
            t if t == u32::from_le_bytes(*b"TXRL") => {
                let n = p.u32()?;
                for _ in 0..n {
                    let s = p.name()?;
                    mesh.textures
                        .push(if s.is_empty() { None } else { Some(s) });
                }
            }
            t if t == u32::from_le_bytes(*b"ENDE") => break,
            _ => {} // unknown record: skipped (forward compat)
        }
    }
    Ok(mesh)
}
