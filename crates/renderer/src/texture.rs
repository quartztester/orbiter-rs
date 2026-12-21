// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Texture decode + GPU upload.
//!
//! What `msh` actually provides (verified against `crates/msh/src/parse.rs`):
//! - `Mesh.textures: Vec<Option<String>>` — the file-level `TEXTURES n`
//!   table (ASCII) / `TXRL` records (binary MSHB). Names keep the raw
//!   upstream spelling: file extension included (`Taxiway1.dds`) and
//!   backslash sub-directories relative to the game `Textures/` folder
//!   (`generic\concrete1.dds`, `KSC\KLC39B.dds`). `None` = placeholder `0`.
//! - `MeshGroup.texture: Option<usize>` — per-group `TEXTURE <n>` directive
//!   (1-based in file, stored 0-based here); the only texture link in ASCII
//!   meshes, because the ASCII `MATERIALS` block carries **no** texture index.
//! - `Material.texture_idx: Option<usize>` — texture index recorded by the
//!   crate-defined binary `MTRL` record only (always `None` from ASCII).
//! - Resolution order used here (matches upstream render): group override,
//!   else material index, else no texture.

use crate::{Renderer, RendererError, COPY_ALIGN};
use std::path::Path;

/// CPU-side RGBA8 image (re-exported so callers need no `image` dep).
pub type RgbaImage = image::RgbaImage;

/// Decode an image file (DDS incl. BC1-BC7 via the `image` dds decoder,
/// PNG, JPEG) into RGBA8.
pub fn load_rgba(path: impl AsRef<Path>) -> Result<RgbaImage, RendererError> {
    let path = path.as_ref();
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("dds"))
    {
        // SSV authoring tools emit raw 32-bit DDS whose pixel-format flags
        // wrongly claim DDPF_FOURCC with a NUL code (e.g.
        // SSV\\LC39\\FSS_metal_grating.dds). The image dds decoder is
        // DXT/BC only, so decode that exact layout before delegating.
        if let Ok(bytes) = std::fs::read(path) {
            if let Some(img) = dds_raw_bgra(&bytes) {
                return Ok(img);
            }
        }
    }
    image::open(path)
        .map_err(|e| RendererError::Image(format!("{}: {e}", path.display())))
        .map(|img| img.to_rgba8())
}

/// Decodes NUL-FourCC 32-bit BGRA-masked raw DDS (128-byte header, no
/// mips); `None` for anything else — DXT/BC/DX10 flow on to the image
/// decoder untouched. shortcut: only the exact SSV-tool mask layout;
/// upgrade to a general uncompressed path if 16/24-bit variants appear.
fn dds_raw_bgra(b: &[u8]) -> Option<RgbaImage> {
    let le32 = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    if b.len() < 128 || &b[0..4] != b"DDS " {
        return None;
    }
    if b[84..88] != [0; 4] // any real FourCC (DXT1/DX10/...) -> image crate
        || le32(88) != 32 // RGBBitCount
        || [le32(92), le32(96), le32(100), le32(104)]
            != [0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000]
    // X8R8G8B8 masks (byte order BGRA)
    {
        return None;
    }
    let (h, w) = (le32(12) as usize, le32(16) as usize);
    if w == 0 || h == 0 || b.len() < 128 + w * h * 4 {
        return None;
    }
    let rgba: Vec<u8> = b[128..128 + w * h * 4]
        .chunks_exact(4)
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    RgbaImage::from_raw(w as u32, h as u32, rgba)
}

/// Process-wide counter for bind-group cache keys: every `GpuTexture` gets a
/// fresh id, so a re-upload never reuses a bind group bound to old pixels.
static NEXT_TEXTURE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A texture uploaded to the GPU, ready to bind. Handle-like: cloning shares
/// the same GPU resource (cheap wgpu refcount handles).
#[derive(Clone)]
pub struct GpuTexture {
    pub(crate) view: wgpu::TextureView,
    // Kept alive; the view borrows it.
    #[allow(dead_code)]
    pub(crate) texture: wgpu::Texture,
    /// Bind-group cache key (see `NEXT_TEXTURE_ID`).
    pub(crate) id: u64,
}

impl GpuTexture {
    /// Wrap a freshly created texture: full-chain default view + unique id.
    pub(crate) fn new(texture: wgpu::Texture) -> GpuTexture {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let id = NEXT_TEXTURE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        GpuTexture { view, texture, id }
    }
}

/// GPU textures resolved from one mesh's texture table, per group.
pub struct TextureSet {
    /// Deduplicated uploaded textures. T49: night sidecar textures live in
    /// this same vec and are referenced by [`Self::group_night`].
    pub textures: Vec<GpuTexture>,
    /// Per mesh group (same order as `Mesh::groups`): index into
    /// `textures`, or `None` = use the default white texture.
    pub group_texture: Vec<Option<usize>>,
    /// T49 (issue #9): per mesh group, index into `textures` of the
    /// optional night sidecar, or `None` = no night map (the draw binds a
    /// 1x1 black fallback and the shader stays on the exact day path —
    /// bit-identical to pre-T49 pixels). Sidecar naming convention:
    /// `<stem>_n.<ext>`, see [`night_sidecar_name`].
    pub group_night: Vec<Option<usize>>,
}

/// T49 night-sidecar name for a day texture name: `_n` inserted before the
/// extension, directory prefix (backslash or slash) and extension spelling
/// preserved (`foo\\bar.jpg` -> `foo\\bar_n.jpg`, `foo.DDS` -> `foo_n.DDS`).
/// Chosen convention, one only: this mirrors the one real upstream `_n`
/// precedent — Orbiter core loads generic base textures as
/// `sprintf(fname, "%s_n.dds", name)` and treats a missing file as "no
/// night texture" (orbiter-ref `Src/Orbiter/Base.cpp:250`); vessel mesh
/// materials upstream carry no night link at all (ASCII `MATERIALS`/
/// `TEXTURE` grammar has none), so this is a designed-in convention on the
/// upstream token, not an upstream per-material feature.
pub fn night_sidecar_name(name: &str) -> String {
    let sep = name.rfind(['/', '\\']).map(|i| i + 1).unwrap_or(0);
    let (dir, file) = name.split_at(sep);
    match file.rfind('.') {
        // dot at 0 = no stem to tag (".hidden" -> ".hidden_n"), same as a
        // missing extension.
        Some(dot) if dot > 0 => format!("{dir}{}_n.{}", &file[..dot], &file[dot + 1..]),
        _ => format!("{dir}{file}_n"),
    }
}

/// Texture file name in `mesh.textures` for this group, or `None` when the
/// group and its material name no texture. See module docs for precedence.
pub fn texture_name_for<'a>(mesh: &'a msh::Mesh, group: &msh::MeshGroup) -> Option<&'a str> {
    let idx = group.texture.or_else(|| {
        mesh.materials
            .get(group.material?)
            .and_then(|m| m.texture_idx)
    })?;
    mesh.textures.get(idx)?.as_deref()
}

/// Mip chain level dims for a `w x h` base: integer halving clamped to 1
/// (NPOT-safe), terminating at 1x1.
fn mip_levels(w: u32, h: u32) -> Vec<(u32, u32)> {
    let mut levels = vec![(w, h)];
    while let Some(&(w, h)) = levels.last() {
        if w == 1 && h == 1 {
            break;
        }
        levels.push(((w / 2).max(1), (h / 2).max(1)));
    }
    levels
}

/// Box-downsample an RGBA8 image 2x (clamping at odd edges) for the mip chain.
fn box_down(src: &[u8], w: u32, h: u32, nw: u32, nh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for dy in 0..2 {
                let sy = (y * 2 + dy).min(h - 1);
                for dx in 0..2 {
                    let sx = (x * 2 + dx).min(w - 1);
                    let p = &src[((sy * w + sx) * 4) as usize..][..4];
                    for c in 0..4 {
                        acc[c] += p[c] as u32;
                    }
                    n += 1;
                }
            }
            let o = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                out[o + c] = (acc[c] / n) as u8;
            }
        }
    }
    out
}

/// Write the full mip chain of a `w x h` RGBA8 image into `texture` (created
/// with `mip_levels(w, h).len()` levels): level 0 verbatim, higher levels CPU
/// 2x box averages. Public path for F1 sky reuse: re-upload pixels into an
/// existing texture instead of creating a new one.
pub(crate) fn write_mip_chain(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    rgba: &[u8],
    width: u32,
    height: u32,
) {
    let levels = mip_levels(width, height);
    // wgpu requires an explicit 256-aligned row stride for multi-row copies.
    let mut cur: Vec<u8> = Vec::new();
    for (lvl, &(w, h)) in levels.iter().enumerate() {
        let src: &[u8] = if lvl == 0 { rgba } else { &cur };
        let stride = (w as usize * 4).next_multiple_of(COPY_ALIGN);
        let mut staging = vec![0u8; stride * h as usize];
        for y in 0..h as usize {
            let row = &src[y * w as usize * 4..(y + 1) * w as usize * 4];
            staging[y * stride..y * stride + row.len()].copy_from_slice(row);
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: lvl as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &staging,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride as u32),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        if lvl + 1 < levels.len() {
            let (nw, nh) = levels[lvl + 1];
            cur = box_down(src, w, h, nw, nh);
        }
    }
}

impl Renderer {
    /// Upload RGBA8 pixels (row-major, tightly packed) as a bindable
    /// `Rgba8Unorm` texture with a full CPU mip chain (kills minification
    /// shimmer; the shared sampler is trilinear — see AUDIT_MIPLOD §1).
    pub fn upload_texture(&self, rgba: &[u8], width: u32, height: u32) -> GpuTexture {
        assert!(
            rgba.len() >= (width * height * 4) as usize,
            "upload_texture: need {width}x{height} RGBA ({} bytes, got {})",
            width * height * 4,
            rgba.len()
        );
        let levels = mip_levels(width, height);
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("albedo"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        write_mip_chain(&self.queue, &texture, rgba, width, height);
        GpuTexture::new(texture)
    }

    /// Upload an [`RgbaImage`] (e.g. from [`load_rgba`]).
    pub fn upload_image(&self, img: &RgbaImage) -> GpuTexture {
        self.upload_texture(img.as_raw(), img.width(), img.height())
    }

    /// Resolve this mesh's per-group texture names through `resolve` (name ->
    /// RGBA image or `None`), upload each distinct name once. Groups without
    /// a resolved texture draw with the renderer's default white texture.
    pub fn bind_textures(
        &self,
        mesh: &msh::Mesh,
        resolve: impl Fn(&str) -> Option<RgbaImage>,
    ) -> TextureSet {
        self.bind_textures_with_night(mesh, resolve, |_| None)
    }

    /// [`bind_textures`](Self::bind_textures) plus T49 night sidecars: for
    /// every group whose DAY texture resolves, `resolve_night` is asked (it
    /// receives the DAY name and applies [`night_sidecar_name`] itself, e.g.
    /// [`crate::ClassAssets::resolve_night_for`]); a hit is uploaded once (deduped
    /// under the sidecar name, shared with the day vec) and recorded in
    /// `group_night`. Groups with no day texture never look up a sidecar.
    pub fn bind_textures_with_night(
        &self,
        mesh: &msh::Mesh,
        resolve: impl Fn(&str) -> Option<RgbaImage>,
        resolve_night: impl Fn(&str) -> Option<RgbaImage>,
    ) -> TextureSet {
        let mut names: Vec<String> = Vec::new();
        let mut textures: Vec<GpuTexture> = Vec::new();
        let mut resolve = resolve;
        let resolve_night = resolve_night;
        let mut group_texture = Vec::with_capacity(mesh.groups.len());
        let mut group_night = Vec::with_capacity(mesh.groups.len());
        // name -> index into `textures`, uploading on first miss; None when
        // the resolver finds nothing (name stays uncached: absent is cheap).
        let ensure = |names: &mut Vec<String>,
                      textures: &mut Vec<GpuTexture>,
                      resolve: &mut dyn FnMut(&str) -> Option<RgbaImage>,
                      name: &str|
         -> Option<usize> {
            if let Some(i) = names.iter().position(|n| n == name) {
                return Some(i);
            }
            let img = resolve(name)?;
            textures.push(self.upload_image(&img));
            names.push(name.to_string());
            Some(textures.len() - 1)
        };
        for g in &mesh.groups {
            let Some(name) = texture_name_for(mesh, g) else {
                group_texture.push(None);
                group_night.push(None);
                continue;
            };
            let day = ensure(&mut names, &mut textures, &mut resolve, name);
            // Night lookup is keyed by the sidecar name but queried with the
            // day name (the resolver owns the `_n` mapping).
            let side = night_sidecar_name(name);
            let night = day.and_then(|_| {
                if let Some(i) = names.iter().position(|n| *n == side) {
                    return Some(i);
                }
                let img = resolve_night(name)?;
                textures.push(self.upload_image(&img));
                names.push(side.clone());
                Some(textures.len() - 1)
            });
            group_texture.push(day);
            group_night.push(night);
        }
        TextureSet {
            textures,
            group_texture,
            group_night,
        }
    }

    /// [`bind_textures`](Self::bind_textures) with file lookup: names are
    /// resolved under `texture_dir` (the game `Textures/` folder), backslashes
    /// converted to path separators, decoded via [`load_rgba`]; unreadable
    /// names fall back to the default white texture.
    pub fn load_mesh_textured(
        &self,
        mesh: &msh::Mesh,
        texture_dir: impl AsRef<Path>,
    ) -> TextureSet {
        let dir = texture_dir.as_ref();
        self.bind_textures(mesh, |name| {
            load_rgba(dir.join(name.replace('\\', "/"))).ok()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{dds_raw_bgra, load_rgba, night_sidecar_name};

    #[test]
    fn dds_null_fourcc_raw32_loads() {
        // SSV-tool quirk: DDPF_FOURCC set, NUL code, 32-bit BGRA masks.
        // Synthetic 2x2; real sample: SSV\\LC39\\FSS_metal_grating.dds.
        let mut b = vec![0u8; 128 + 2 * 2 * 4];
        b[..4].copy_from_slice(b"DDS ");
        b[4..8].copy_from_slice(&124u32.to_le_bytes()); // header size
        b[8..12].copy_from_slice(&0x1007u32.to_le_bytes()); // caps|height|width|pf
        b[12..16].copy_from_slice(&2u32.to_le_bytes()); // height
        b[16..20].copy_from_slice(&2u32.to_le_bytes()); // width
        b[20..24].copy_from_slice(&8u32.to_le_bytes()); // pitch
        b[76..80].copy_from_slice(&32u32.to_le_bytes()); // pf size
        b[80..84].copy_from_slice(&0x41u32.to_le_bytes()); // FOURCC|RGB (bogus)
                                                           // fourcc 84..88 stays NUL; bitcount 32; BGRA masks
        b[88..92].copy_from_slice(&32u32.to_le_bytes());
        for (i, m) in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0xff00_0000]
            .into_iter()
            .enumerate()
        {
            b[92 + i * 4..96 + i * 4].copy_from_slice(&m.to_le_bytes());
        }
        for px in 0..4 {
            // pure red pixels: B=0 G=0 R=255 A=255
            b[128 + px * 4] = 0;
            b[129 + px * 4] = 0;
            b[130 + px * 4] = 255;
            b[131 + px * 4] = 255;
        }
        let p = std::env::temp_dir().join("hermes_nullfourcc_test.dds");
        std::fs::write(&p, &b).unwrap();
        let img = load_rgba(&p).expect("null-FourCC raw DDS must decode");
        assert!(dds_raw_bgra(&b).is_some());
        std::fs::remove_file(&p).unwrap();
        assert_eq!((img.width(), img.height()), (2, 2));
        assert_eq!(img.get_pixel(1, 1).0, [255, 0, 0, 255]);
    }

    #[test]
    fn night_sidecar_name_convention() {
        // One convention, documented: `_n` before the extension, dir prefix
        // (backslash or slash) and extension spelling preserved verbatim.
        assert_eq!(night_sidecar_name("foo.jpg"), "foo_n.jpg");
        assert_eq!(night_sidecar_name("foo.DDS"), "foo_n.DDS");
        assert_eq!(
            night_sidecar_name("generic\\concrete1.dds"),
            "generic\\concrete1_n.dds"
        );
        assert_eq!(night_sidecar_name("KSC/KLC39B.png"), "KSC/KLC39B_n.png");
        assert_eq!(night_sidecar_name("foo"), "foo_n");
        // Hidden-ish leading dot counts as extension-less (no stem to tag).
        assert_eq!(night_sidecar_name(".hidden"), ".hidden_n");
    }
}
