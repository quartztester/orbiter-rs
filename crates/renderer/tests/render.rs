// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
//! Real-GPU tests (OS-native backend: lavapipe/Vulkan on linux CI, D3D12 on
//! windows, Metal on macOS). Every render asserts on actual read-back pixels;
//! tests SKIP (with an eprintln) only where no driver/adapter exists.

use msh::{Mesh, MeshGroup, Vertex};
use obcore::Vec3;
use renderer::{save_png, ModelTransform, Renderer};

const SPHERE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/D3D9Sphere.msh"
);
const CLEAR: [f32; 4] = [0.01, 0.01, 0.02, 1.0];
const LIT_THRESHOLD: f32 = 20.0; // clear color luminance ~4, mesh min ~30

fn lum(px: &[u8]) -> f32 {
    0.299 * px[0] as f32 + 0.587 * px[1] as f32 + 0.114 * px[2] as f32
}

fn pixel(img: &[u8], w: u32, x: u32, y: u32) -> &[u8] {
    let i = ((y * w + x) * 4) as usize;
    &img[i..i + 4]
}

fn lit_count(img: &[u8], w: u32, h: u32) -> usize {
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .filter(|(x, y)| lum(pixel(img, w, *x, *y)) > LIT_THRESHOLD)
        .count()
}

fn fixture_sphere() -> Mesh {
    msh::parse_file(SPHERE).expect("fixture parses")
}

/// Renderer or graceful skip (no GPU/driver on this CI leg -> Err, not panic;
/// see renderer::tests::headless_absent_adapter_is_err_not_panic).
/// The NVIDIA driver serializes device work on one internal mutex and can
/// deadlock thread teardown when several tests drive GPUs in parallel
/// (observed: two test threads + wgpu snapshot writers stuck in
/// libnvidia-eglcore). Serialize every adapter acquisition in this binary.
static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Held for the whole test body: `let _g = gpu_lock();`.
fn gpu_lock() -> std::sync::MutexGuard<'static, ()> {
    GPU.lock().unwrap_or_else(|e| e.into_inner())
}

fn headless_or_skip(w: u32, h: u32) -> Option<Renderer> {
    match Renderer::headless(w, h) {
        Ok(r) => Some(r),
        Err(e) => {
            eprintln!("SKIP: no GPU adapter on this leg: {e}");
            None
        }
    }
}

/// (a) 64x64 sphere: non-uniform, more lit than dark, center > corner.
#[test]
fn sphere_renders_lit_offscreen() {
    let _g = gpu_lock();
    let Some(mut r) = headless_or_skip(64, 64) else {
        return;
    };
    eprintln!("adapter: {}", r.adapter_name());
    let mesh = fixture_sphere();
    let gpu = r.upload_mesh(&mesh);
    assert!(gpu.index_count() > 0, "fixture is indexed");
    let img = r.render_scene(&[(&gpu, ModelTransform::IDENTITY)], CLEAR);

    let distinct: std::collections::BTreeSet<[u8; 4]> = img
        .chunks_exact(4)
        .map(|p| [p[0], p[1], p[2], p[3]])
        .collect();
    let lit = lit_count(&img, 64, 64);
    let dark = 64 * 64 - lit;
    let center = lum(pixel(&img, 64, 32, 32));
    let corner = lum(pixel(&img, 64, 0, 0));
    eprintln!(
        "sphere64: distinct={} lit={lit} dark={dark} center={center} corner={corner}",
        distinct.len()
    );
    assert!(distinct.len() > 16, "shaded sphere must not be flat");
    assert!(lit > dark, "lit {lit} should exceed dark {dark}");
    assert!(center > corner + 40.0, "center {center} vs corner {corner}");
}

/// (b) two meshes at different x offsets: >=2 distinct horizontal lit regions.
#[test]
fn two_meshes_give_two_lit_regions() {
    let _g = gpu_lock();
    let Some(mut r) = headless_or_skip(64, 64) else {
        return;
    };
    let gpu = r.upload_mesh(&fixture_sphere());
    r.set_camera(Vec3::new(0.0, 0.0, 4.0));
    let left = ModelTransform::new(obcore::Mat3::identity(), Vec3::new(-1.2, 0.0, 0.0));
    let right = ModelTransform::new(obcore::Mat3::identity(), Vec3::new(1.2, 0.0, 0.0));
    let img = r.render_scene(&[(&gpu, left), (&gpu, right)], CLEAR);

    // Count lit runs along the middle row (runs >= 3 px to ignore noise).
    let row: Vec<bool> = (0..64)
        .map(|x| lum(pixel(&img, 64, x, 32)) > LIT_THRESHOLD)
        .collect();
    let mut runs = 0;
    let mut run = 0;
    for lit in row {
        if lit {
            run += 1;
        } else {
            if run >= 3 {
                runs += 1;
            }
            run = 0;
        }
    }
    if run >= 3 {
        runs += 1;
    }
    eprintln!("two-sphere middle-row lit runs: {runs}");
    assert!(runs >= 2, "expected >=2 separated lit regions, got {runs}");
}

/// (c) perspective coverage: identical mesh 100x farther covers fewer pixels.
#[test]
fn farther_mesh_covers_fewer_pixels() {
    let _g = gpu_lock();
    let Some(mut r) = headless_or_skip(128, 128) else {
        return;
    };
    let gpu = r.upload_mesh(&fixture_sphere());
    let near = r.render_scene(&[(&gpu, ModelTransform::IDENTITY)], CLEAR);

    // Camera sits at z=2.2 (default); put the mesh so its distance is exactly
    // 100x larger: 2.2 + 217.8 = 220.
    let far_t = ModelTransform::new(obcore::Mat3::identity(), Vec3::new(0.0, 0.0, -217.8));
    let far = r.render_scene(&[(&gpu, far_t)], CLEAR);

    let n_near = lit_count(&near, 128, 128);
    let n_far = lit_count(&far, 128, 128);
    eprintln!("coverage: near={n_near} far={n_far}");
    assert!(
        n_near > 1000,
        "near sphere should cover most of 128x128, got {n_near}"
    );
    assert!(
        n_far < n_near,
        "far {n_far} must be smaller than near {n_near}"
    );
    assert!(
        n_far * 50 < n_near,
        "area must shrink ~10000x; far={n_far} near={n_near}"
    );
}

/// (d) PNG snapshot: magic bytes + plausible size.
#[test]
fn png_snapshot_written() {
    let _g = gpu_lock();
    let Some(mut r) = headless_or_skip(32, 32) else {
        return;
    };
    let gpu = r.upload_mesh(&fixture_sphere());
    let img = r.render_scene(&[(&gpu, ModelTransform::IDENTITY)], CLEAR);
    // Unique per-process name: parallel suite legs/tests share /tmp.
    let path = std::env::temp_dir().join(format!("orbiter_renderer_t7_{}.png", std::process::id()));
    save_png(&path, 32, 32, &img).expect("save_png");
    let bytes = std::fs::read(&path).expect("read png");
    eprintln!("png {} bytes", bytes.len());
    assert!(bytes.len() > 100, "png too small: {}", bytes.len());
    assert_eq!(&bytes[..8], &[0x89, b'P', b'N', b'G', 13, 10, 26, 10]);
    let _ = std::fs::remove_file(&path);
}

/// upload_mesh handles groups without indices by generating sequential ones.
#[test]
fn indexless_mesh_gets_generated_indices() {
    let _g = gpu_lock();
    let Some(r) = headless_or_skip(32, 32) else {
        return;
    };
    let v = |x: f64, y: f64| Vertex {
        pos: Vec3::new(x, y, 0.0),
        norm: Vec3::Z,
        uv: (0.0, 0.0),
    };
    let mesh = Mesh {
        groups: vec![MeshGroup {
            vertices: vec![v(-2.0, -2.0), v(2.0, -2.0), v(0.0, 2.0)],
            indices: vec![],
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut r = r;
    let gpu = r.upload_mesh(&mesh);
    assert_eq!((gpu.vertex_count(), gpu.index_count()), (3, 3));

    // The covering triangle should light (almost) the whole frame.
    let img = r.render_scene(&[(&gpu, ModelTransform::IDENTITY)], CLEAR);
    let lit = lit_count(&img, 32, 32);
    eprintln!("indexless triangle lit {lit}/1024");
    assert!(lit > 900, "fullscreen triangle expected, lit={lit}");
}
