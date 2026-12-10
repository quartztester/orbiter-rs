// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (c) 2026 orbiter-rs contributors
// Lambert shading: one directional light + ambient; normals from vertices;
// albedo = material color x base-color texture (uv-sampled).

struct Frame {
    view: mat4x4<f32>,
    proj: mat4x4<f32>,
    light_dir: vec4<f32>, // toward the light, normalized; w unused
    ambient: vec4<f32>,   // ambient rgb
};

struct MeshUniform {
    model: mat4x4<f32>, // rotation + translation, no scale
    color: vec4<f32>,   // material albedo (multiplied with texture)
};

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var<uniform> mesh: MeshUniform;
@group(1) @binding(1) var albedo_tex: texture_2d<f32>;
@group(1) @binding(2) var albedo_samp: sampler;

struct VsIn {
    @location(0) pos: vec3<f32>,
    @location(1) norm: vec3<f32>,
    @location(2) uv: vec2<f32>,
};

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_norm: vec3<f32>,
    @location(1) uv: vec2<f32>,
};

@vertex
fn vs_main(v: VsIn) -> VsOut {
    var o: VsOut;
    let world = mesh.model * vec4<f32>(v.pos, 1.0);
    o.clip = frame.proj * (frame.view * world);
    // Uniform rotations only (no scale/skew), so the 3x3 part transforms normals.
    o.world_norm = normalize((mesh.model * vec4<f32>(v.norm, 0.0)).xyz);
    o.uv = v.uv;
    return o;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let n = normalize(in.world_norm);
    let ndl = max(dot(n, frame.light_dir.xyz), 0.0);
    let light = frame.ambient.rgb + vec3<f32>(ndl);
    let base = mesh.color * textureSample(albedo_tex, albedo_samp, in.uv);
    return vec4<f32>(base.rgb * light, base.a);
}
