// Ambient occlusion from the depth of the picture (after McGuire's "Scalable Ambient Obscurance"): darkens creases and
// the contact between things. Its size is a fraction of the picture's height, so it looks the same at any resolution.
struct A { inv_vp: mat4x4f, eye: vec4f /* position, radius in pixels */, k: vec4f /* radius per metre of distance, width, height */ }
@group(0) @binding(0) var<uniform> u: A;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var raw: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(f32((i << 1u) & 2u) * 2. - 1., 1. - f32(i & 2u) * 2., 0., 1.); }
fn at(p: vec2i) -> f32 { return textureLoad(depth, clamp(p, vec2i(0), vec2i(u.k.yz) - 1), 0); }
fn place(p: vec2i, z: f32) -> vec3f {
  let q = (vec2f(p) + .5) / u.k.yz; let w = u.inv_vp * vec4f(q.x * 2. - 1., 1. - q.y * 2., z, 1.);
  return w.xyz / w.w;
}
fn side(c: vec2i, p: vec3f, d: vec2i) -> vec3f {
  let a = place(c + d, at(c + d)) - p; let b = p - place(c - d, at(c - d));
  return select(b, a, dot(a, a) < dot(b, b));
}
@fragment fn ao(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let c = vec2i(f.xy); let z = at(c);
  if (z >= 1.) { return vec4f(1.); }
  let p = place(c, z); let far = length(p - u.eye.xyz);
  var n = normalize(cross(side(c, p, vec2i(0, 1)), side(c, p, vec2i(1, 0))));
  n *= select(-1., 1., dot(n, u.eye.xyz - p) > 0.);
  let r = u.k.x * far; let r2 = r * r;
  // 4×4 pattern that the blur below averages out completely.
  let m = vec2u(c) & vec2u(3u); let turn = f32(array<u32, 16>(0u, 8u, 2u, 10u, 12u, 4u, 14u, 6u, 3u, 11u, 1u, 9u, 15u, 7u, 13u, 5u)[m.y * 4u + m.x]) / 16. * 6.2832;
  var sum = 0.;
  for (var i = 0; i < 16; i++) {
    let a = (f32(i) + .5) / 16.; let t = f32(i) * 2.39996 + turn;
    let q = c + vec2i(vec2f(cos(t), sin(t)) * a * u.eye.w); let zq = at(q);
    if (any(q < vec2i(0)) || any(q >= vec2i(u.k.yz)) || zq >= 1.) { continue; }
    let v = place(q, zq) - p; let vv = dot(v, v);
    sum += pow(max(1. - vv / r2, 0.), 3.) * max((dot(v, n) - .02 * r) * r / (vv + .01 * r2), 0.);
  }
  return vec4f(exp(-sum * 2.6 / 16.));
}
@fragment fn blur(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let c = vec2i(f.xy); let z = at(c);
  if (z >= 1.) { return vec4f(1.); }
  let p = place(c, z); let r = u.k.x * length(p - u.eye.xyz);
  var s = 0.; var w = 0.;
  for (var y = -2; y < 2; y++) { for (var x = -2; x < 2; x++) {
    let q = clamp(c + vec2i(x, y), vec2i(0), vec2i(u.k.yz) - 1); let d = length(place(q, at(q)) - p) / r;
    let k = max(1. - d * 2., .0001);
    s += textureLoad(raw, q, 0).r * k; w += k;
  } }
  return vec4f(s / w);
}
