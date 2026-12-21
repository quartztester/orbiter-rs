// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! T20 (M5) windowed path — additive. [`Renderer::with_surface`] builds the
//! SAME device/queue/pipeline/upload machinery as [`Renderer::headless`]
//! (both go through [`crate::request_device`] + [`crate::make_core`]) and
//! only adds: a `wgpu::Surface` on the caller's window, a swapchain-format
//! pipeline (the one real descriptor difference: fragment target format), a
//! swapchain-sized depth buffer, and the acquire/encode/present frame
//! methods below. `headless()` passes `surface: None` and never executes any
//! code in this module, so every offscreen pixel test keeps its exact look.
//!
//! The renderer crate stays winit-free: the window enters only through
//! `wgpu`'s raw-window-handle traits ([`Renderer::with_surface`]'s bounds),
//! which `winit::window::Window` (behind an `Arc`) satisfies.
//!
//! Surface format: the first NON-sRGB swapchain format the adapter offers
//! (Bgra8Unorm is guaranteed everywhere). The scene shaders author gamma
//! values and the headless target is `Rgba8Unorm`; on a non-sRGB swapchain
//! those values land 1:1, exactly like the PNG path — an sRGB target would
//! make the window render darker than the tested offscreen frames.

use crate::{
    block_on, make_core, make_texture, native_backends, request_device, DrawItem, Renderer,
    RendererError,
};

/// Swapchain state, present only on renderers built by [`Renderer::with_surface`].
pub(crate) struct SurfaceState {
    /// Kept alive alongside the surface (the surface borrows its backend).
    #[allow(dead_code)]
    pub(crate) instance: wgpu::Instance,
    pub(crate) surface: wgpu::Surface<'static>,
    pub(crate) config: wgpu::SurfaceConfiguration,
    /// Fragment target format of `pipeline` (and the swapchain's).
    pub(crate) format: wgpu::TextureFormat,
    /// `make_core` pipeline built for `format` — same shader, same layouts.
    pub(crate) pipeline: wgpu::RenderPipeline,
    pub(crate) dome_pipeline: wgpu::RenderPipeline,
    pub(crate) depth_view: wgpu::TextureView,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

/// One in-flight swapchain frame: acquired texture, its view and the command
/// encoder both the scene and the HUD overlay passes record into.
pub struct SurfaceFrame {
    surface_texture: wgpu::SurfaceTexture,
    view: wgpu::TextureView,
    encoder: Option<wgpu::CommandEncoder>,
}

/// True only when `next` is a non-zero extent that differs from the
/// currently-configured one `cur`. Some WMs / hiDPI jitter fire duplicate
/// `Resized` events at the current size; reconfiguring the swapchain for
/// those frees its buffers-for-recreate every event and can starve present.
/// `Renderer::resize_surface` short-circuits on this (t91 pins the table).
pub fn needs_reconfigure(cur: (u32, u32), next: (u32, u32)) -> bool {
    next.0 != 0 && next.1 != 0 && next != cur
}

impl Renderer {
    /// Windowed renderer: instance+surface on `window`, adapter chosen
    /// compatible with it, then the identical device/pipeline setup as
    /// `headless`. `window` is taken by value so the surface can outlive the
    /// borrow — in practice an `Arc<winit::window::Window>`.
    /// Errors (never panics) on any driver/surface failure.
    pub fn with_surface<W>(window: W, width: u32, height: u32) -> Result<Renderer, RendererError>
    where
        W: core::fmt::Debug
            + Send
            + Sync
            + 'static
            + wgpu::rwh::HasWindowHandle
            + wgpu::rwh::HasDisplayHandle,
    {
        Self::with_surface_present(window, width, height, wgpu::PresentMode::AutoVsync)
    }

    /// T36: like [`Self::with_surface`] but requests a specific present mode
    /// (settings `present_mode`); falls back to `AutoVsync` when the driver
    /// does not offer it (never fails for that reason).
    pub fn with_surface_present<W>(
        window: W,
        width: u32,
        height: u32,
        present: wgpu::PresentMode,
    ) -> Result<Renderer, RendererError>
    where
        W: core::fmt::Debug
            + Send
            + Sync
            + 'static
            + wgpu::rwh::HasWindowHandle
            + wgpu::rwh::HasDisplayHandle,
    {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: native_backends(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance
            .create_surface(window)
            .map_err(|e| RendererError::Surface(e.to_string()))?;
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..wgpu::RequestAdapterOptions::default()
        }))
        .map_err(|e| RendererError::NoAdapter(e.to_string()))?;
        let info = adapter.get_info();
        let adapter_name = format!("{} [{:?}]", info.name, info.backend);
        let (device, queue) = request_device(&adapter)?;

        let caps = surface.get_capabilities(&adapter);
        // wgpu 31 dropped the is_srgb helper: filter the two sRGB variants
        // by name — everything else stores our gamma-authored values as-is.
        let not_srgb = |f: &wgpu::TextureFormat| {
            !matches!(
                f,
                wgpu::TextureFormat::Rgba8UnormSrgb | wgpu::TextureFormat::Bgra8UnormSrgb
            )
        };
        let format = caps
            .formats
            .iter()
            .copied()
            .find(not_srgb)
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| RendererError::Surface("adapter offers no swapchain format".into()))?;
        let alpha_mode = if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            wgpu::CompositeAlphaMode::Opaque
        } else {
            caps.alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Auto)
        };
        let mut config = match surface.get_default_config(&adapter, width.max(1), height.max(1)) {
            Some(c) => c,
            None => return Err(RendererError::Surface("no default surface config".into())),
        };
        // Prefer the non-sRGB pick decided above; egui/scene color authoring
        // is gamma and the headless PNG path is Rgba8Unorm (see module docs).
        config.format = format;
        // AutoVsync is the safe default and is not enumerated in
        // caps.present_modes, so only validate the explicit choices.
        config.present_mode =
            if present == wgpu::PresentMode::AutoVsync || caps.present_modes.contains(&present) {
                present
            } else {
                eprintln!(
                    "warning: present mode {present:?} unsupported by this driver; using AutoVsync"
                );
                wgpu::PresentMode::AutoVsync
            };
        config.alpha_mode = alpha_mode;
        surface.configure(&device, &config);

        let core = make_core(&device, &queue, format);
        let depth_texture = make_texture(
            &device,
            "surface-depth",
            config.width,
            config.height,
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());

        // Offscreen color/depth targets: same builder as headless (the
        // surface renderer simply never reads them back; keeping the struct
        // whole is smaller than making every field Option).
        let color_texture = make_texture(
            &device,
            "color",
            config.width,
            config.height,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC,
        );
        let offscreen_depth = make_texture(
            &device,
            "depth",
            config.width,
            config.height,
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let offscreen_depth_view =
            offscreen_depth.create_view(&wgpu::TextureViewDescriptor::default());

        Ok(Renderer {
            device,
            queue,
            width: config.width,
            height: config.height,
            adapter_name,
            pipeline: core.pipeline.clone(), // headless-format pipeline unused here
            offscreen_pipeline: core.offscreen_pipeline,
            transparent_pipeline: core.transparent_pipeline,
            transparent_offscreen_pipeline: core.transparent_offscreen_pipeline,
            // On a surface renderer the headless-format pipeline IS the
            // offscreen (capture) pipeline; swapchain draws use
            // SurfaceState.pipeline.
            dome_pipeline: core
                .dome_offscreen_pipeline
                .clone()
                .unwrap_or(core.dome_pipeline.clone()),
            dome_offscreen_pipeline: core.dome_offscreen_pipeline,
            mesh_bgl: core.mesh_bgl,
            sampler: core.sampler,
            default_texture: core.default_texture,
            night_fallback: core.night_fallback,
            frame_buffer: core.frame_buffer,
            frame_bind_group: core.frame_bind_group,
            color_texture,
            color_view,
            depth_view: offscreen_depth_view,
            eye: obcore::Vec3::ZERO,
            target: obcore::Vec3::ZERO,
            up: obcore::Vec3::Y,
            near: crate::NEAR,
            far: crate::FAR,
            fov_y: crate::FOV_Y,
            surface: Some(SurfaceState {
                instance,
                surface,
                config: config.clone(),
                format,
                pipeline: core.pipeline,
                dome_pipeline: core.dome_pipeline,
                depth_view,
                width: config.width,
                height: config.height,
            }),
            mesh_ring: std::cell::RefCell::new(None),
            sky_gpu: std::cell::RefCell::new(None),
        })
    }

    /// Swapchain surface format (`None` for headless renderers).
    pub fn surface_format(&self) -> Option<wgpu::TextureFormat> {
        self.surface.as_ref().map(|s| s.format)
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    /// Reconfigure the swapchain (window resize) and rebuild the surface
    /// depth buffer. No-ops on a headless renderer or a zero-size window.
    pub fn resize_surface(&mut self, width: u32, height: u32) {
        // Disjoint destructuring: the state borrow and `device` must not
        // overlap for the configure/make_texture calls below.
        let Renderer {
            device, surface, ..
        } = self;
        let Some(s) = surface.as_mut() else {
            return;
        };
        if !needs_reconfigure((s.width, s.height), (width, height)) {
            return;
        }
        // The surface must not be reconfigured while a surface texture is
        // alive; our SurfaceFrame is always dropped before the next resize
        // event lands.
        s.config.width = width;
        s.config.height = height;
        s.surface.configure(device, &s.config);
        s.depth_view = make_texture(
            device,
            "surface-depth",
            width,
            height,
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
        .create_view(&wgpu::TextureViewDescriptor::default());
        s.width = width;
        s.height = height;
        // Issue: `write_frame_uniform` builds the projection from the
        // Renderer-level extent (and bodies.rs tessellation / UI scaling
        // read `extent()`), but this function used to update only the
        // SurfaceState copy — after any window resize or Settings
        // resolution change the aspect ratio stayed stale and planets
        // stretched. Keep both copies in lockstep.
        self.width = width;
        self.height = height;
    }

    /// Acquire the next swapchain image. `Ok(None)` = skip this frame
    /// (timeout/occluded/outdated); `Err` = the surface is gone.
    pub fn begin_surface_frame(&mut self) -> Result<Option<SurfaceFrame>, RendererError> {
        let s = self
            .surface
            .as_ref()
            .ok_or_else(|| RendererError::Surface("begin_surface_frame on headless".into()))?;
        let st = match s.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(st)
            | wgpu::CurrentSurfaceTexture::Suboptimal(st) => st,
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Outdated => return Ok(None),
            wgpu::CurrentSurfaceTexture::Lost | wgpu::CurrentSurfaceTexture::Validation => {
                return Err(RendererError::Surface("swapchain lost".into()))
            }
        };
        let view = st
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        Ok(Some(SurfaceFrame {
            surface_texture: st,
            view,
            encoder: Some(encoder),
        }))
    }

    /// Record the scene pass (clear-load) for the current camera into the
    /// frame's encoder. The frame uniform is written internally from the
    /// camera last set via `set_camera_full` (lib.rs).
    pub fn draw_items_on_surface(
        &mut self,
        frame: &mut SurfaceFrame,
        items: &[DrawItem],
        clear_color: [f32; 4],
    ) {
        if self.surface.is_none() {
            return;
        }
        self.write_frame_uniform();
        let Some(s) = self.surface.as_ref() else {
            return;
        };
        let Some(encoder) = frame.encoder.as_mut() else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scene-surface"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &frame.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: clear_color[0] as f64,
                        g: clear_color[1] as f64,
                        b: clear_color[2] as f64,
                        a: clear_color[3] as f64,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &s.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        self.encode_items(
            &mut pass,
            items,
            &s.pipeline,
            &self.transparent_pipeline,
            &s.dome_pipeline,
        );
        drop(pass);
    }

    /// Begin the HUD overlay pass on the same swapchain image (load = Load:
    /// it composites over the finished scene pass; no depth test/attachment).
    /// The returned borrow ends (drop the pass) before `end_surface_frame`.
    pub fn surface_overlay_pass(frame: &mut SurfaceFrame) -> Option<wgpu::RenderPass<'_>> {
        let encoder = frame.encoder.as_mut()?;
        Some(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("overlay"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &frame.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        }))
    }

    /// Submit the recorded frame and present it.
    pub fn end_surface_frame(&mut self, mut frame: SurfaceFrame) -> Result<(), RendererError> {
        self.surface
            .as_ref()
            .ok_or_else(|| RendererError::Surface("end_surface_frame on headless".into()))?;
        let encoder = frame
            .encoder
            .take()
            .ok_or_else(|| RendererError::Surface("frame already ended".into()))?;
        self.queue.submit(std::iter::once(encoder.finish()));
        // wgpu 31: present lives on the Queue and takes the texture by value.
        self.queue.present(frame.surface_texture);
        Ok(())
    }

    /// T22 capture: like [`Renderer::surface_capture`] (same offscreen
    /// COPY_SRC target, same camera/items), but additionally runs `overlay`
    /// as a second Load-op pass on the offscreen color before read-back —
    /// that is how `--capture` lands the egui HUD in the PNG: the presented
    /// swapchain image carries no COPY_SRC usage (WebGPU rule), so the
    /// frame is re-encoded offscreen with the HUD re-painted through a
    /// painter built for the offscreen's Rgba8Unorm format. Scene pixels
    /// match `surface_capture` exactly; the overlay is the only delta.
    pub fn capture_with_overlay(
        &mut self,
        items: &[DrawItem],
        clear_color: [f32; 4],
        overlay: impl FnOnce(&mut wgpu::RenderPass, &wgpu::Device, &wgpu::Queue),
    ) -> Vec<u8> {
        self.write_frame_uniform();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("capture"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene-capture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear_color[0] as f64,
                            g: clear_color[1] as f64,
                            b: clear_color[2] as f64,
                            a: clear_color[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            let opaque = self.offscreen_pipeline.as_ref().unwrap_or(&self.pipeline);
            let blend = self
                .transparent_offscreen_pipeline
                .as_ref()
                .unwrap_or(&self.transparent_pipeline);
            let dome = self
                .dome_offscreen_pipeline
                .as_ref()
                .unwrap_or(&self.dome_pipeline);
            self.encode_items(&mut pass, items, opaque, blend, dome);
        }
        {
            // Same Load-op overlay contract as surface_overlay_pass, just
            // on the offscreen target (no depth: HUD is untested quads).
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay-capture"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            overlay(&mut pass, &self.device, &self.queue);
        }
        let bpr = ((self.width as usize * 4) + crate::COPY_ALIGN - 1) / crate::COPY_ALIGN
            * crate::COPY_ALIGN;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture-staging"),
            size: (bpr * self.height as usize) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr as u32),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(std::iter::once(encoder.finish()));
        let padded = self.read_back(&staging).expect("GPU readback");
        let stride = self.width as usize * 4;
        let mut out = vec![0u8; stride * self.height as usize];
        for y in 0..self.height as usize {
            out[y * stride..(y + 1) * stride].copy_from_slice(&padded[y * bpr..y * bpr + stride]);
        }
        out
    }

    /// T20 capture: render `items` with the current camera into the
    /// COPY_SRC offscreen target (the one pixel-tested path), read it back
    /// and write a PNG to `path`. Works on surface AND headless renderers.
    ///
    /// shortcut: the swapchain image carries no COPY_SRC usage (WebGPU
    /// rule), so the capture re-renders the SAME items/camera offscreen
    /// instead of copying the presented texture — pixel-identical scene,
    /// HUD overlay excluded. Upgrade when a target allows swapchain copies.
    pub fn surface_capture(
        &mut self,
        items: &[DrawItem],
        clear_color: [f32; 4],
        path: &std::path::Path,
    ) -> Result<(), RendererError> {
        let rgba = self.render_items(items, clear_color);
        crate::save_png(path, self.width, self.height, &rgba)
    }
}
