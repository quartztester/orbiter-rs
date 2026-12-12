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
    image::open(path)
        .map_err(|e| RendererError::Image(format!("{}: {e}", path.display())))
        .map(|img| img.to_rgba8())
}

/// A texture uploaded to the GPU, ready to bind.
pub struct GpuTexture {
    pub(crate) view: wgpu::TextureView,
    // Kept alive; the view borrows it.
    #[allow(dead_code)]
    pub(crate) texture: wgpu::Texture,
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

impl Renderer {
    /// Upload RGBA8 pixels (row-major, tightly packed) as a bindable
    /// `Rgba8Unorm` texture. No mips; the shared sampler is linear+clamp.
    pub fn upload_texture(&self, rgba: &[u8], width: u32, height: u32) -> GpuTexture {
        assert!(
            rgba.len() >= (width * height * 4) as usize,
            "upload_texture: need {width}x{height} RGBA ({} bytes, got {})",
            width * height * 4,
            rgba.len()
        );
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("albedo"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        // wgpu requires an explicit 256-aligned row stride for multi-row copies.
        let stride = (width as usize * 4).next_multiple_of(COPY_ALIGN);
        let mut staging = vec![0u8; stride * height as usize];
        for y in 0..height as usize {
            let src = &rgba[y * width as usize * 4..(y + 1) * width as usize * 4];
            staging[y * stride..y * stride + src.len()].copy_from_slice(src);
        }
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &staging,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride as u32),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        GpuTexture { texture, view }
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
    use super::night_sidecar_name;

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
