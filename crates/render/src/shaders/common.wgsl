// Shared by every pipeline of this crate. All of them use the same bind group layout.
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var t0: texture_2d<f32>;
@group(0) @binding(3) var t1: texture_2d<f32>;
@group(0) @binding(4) var t2: texture_2d<f32>;
@group(0) @binding(5) var t3: texture_2d<f32>;
@group(0) @binding(6) var v0: texture_3d<f32>;
@group(0) @binding(7) var<storage, read> data: array<vec4f>;

@vertex fn vs_full(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  return vec4f(p * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.);
}
fn enc(c: vec3f) -> vec3f { let x = max(c, vec3f(0.)); return select(1.055 * pow(x, vec3f(1. / 2.4)) - .055, x * 12.92, x <= vec3f(.0031308)); }
fn dec(c: vec3f) -> vec3f { let x = max(c, vec3f(0.)); return select(pow((x + .055) / 1.055, vec3f(2.4)), x / 12.92, x <= vec3f(.04045)); }
fn enc1(v: f32) -> f32 { let x = max(v, 0.); return select(1.055 * pow(x, 1. / 2.4) - .055, x * 12.92, x <= .0031308); }
fn dec1(v: f32) -> f32 { let x = max(v, 0.); return select(pow((x + .055) / 1.055, 2.4), x / 12.92, x <= .04045); }
fn luma(c: vec3f) -> f32 { return dot(c, vec3f(.2126, .7152, .0722)); }
fn over(top: vec4f, below: vec4f) -> vec4f { return top + below * (1. - top.a); }
/// Point `p` (texels of mip 0) of a texture, bilinear.
fn at(t: texture_2d<f32>, p: vec2f) -> vec4f { return textureSampleLevel(t, smp, p / vec2f(textureDimensions(t)), 0.); }
/// Signed distance to a rounded box centred at the origin. Negative inside.
fn sd_box(p: vec2f, half_size: vec2f, r: f32) -> f32 {
  let q = abs(p) - half_size + r;
  return length(max(q, vec2f(0.))) + min(max(q.x, q.y), 0.) - r;
}
