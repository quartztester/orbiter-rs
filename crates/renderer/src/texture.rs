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
        .map_err(|e| {
            RendererError::Image(format!("{}: {e}", path.display()))
        })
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
    /// Deduplicated uploaded textures.
    pub textures: Vec<GpuTexture>,
    /// Per mesh group (same order as `Mesh::groups`): index into
    /// `textures`, or `None` = use the default white texture.
    pub group_texture: Vec<Option<usize>>,
}

/// Texture file name in `mesh.textures` for this group, or `None` when the
/// group and its material name no texture. See module docs for precedence.
pub fn texture_name_for<'a>(mesh: &'a msh::Mesh, group: &msh::MeshGroup) -> Option<&'a str> {
    let idx = group
        .texture
        .or_else(|| mesh.materials.get(group.material?).and_then(|m| m.texture_idx))?;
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
        let mut names: Vec<String> = Vec::new();
        let mut textures: Vec<GpuTexture> = Vec::new();
        let mut group_texture = Vec::with_capacity(mesh.groups.len());
        for g in &mesh.groups {
            let Some(name) = texture_name_for(mesh, g) else {
                group_texture.push(None);
                continue;
            };
            if let Some(i) = names.iter().position(|n| n == name) {
                group_texture.push(Some(i));
                continue;
            }
            match resolve(name) {
                Some(img) => {
                    textures.push(self.upload_image(&img));
                    names.push(name.to_string());
                    group_texture.push(Some(textures.len() - 1));
                }
                None => group_texture.push(None),
            }
        }
        TextureSet {
            textures,
            group_texture,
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
