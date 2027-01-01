// Coverage of the masks of a clip, in picture space.
struct U {
  /// Picture size, pixels per picture unit, number of masks.
  size: vec4f,
}
@group(0) @binding(0) var<uniform> u: U;
// `data`, per mask: [shape, feather, invert, number of points] [centre, half size] [cos, sin, first row of points, _].
// Shapes: 0 rectangle, 1 ellipse, 2 polygon. Points are packed two per row. Everything in picture units.

fn point(first: u32, i: u32) -> vec2f { let r = data[first + i / 2u]; return select(r.zw, r.xy, (i & 1u) == 0u); }
fn sd_polygon(p: vec2f, first: u32, n: u32) -> f32 {
  var d = 1e12; var s = 1.;
  var b = point(first, n - 1u);
  for (var i = 0u; i < n; i++) {
    let a = point(first, i);
    let e = b - a; let w = p - a;
    let q = w - e * clamp(dot(w, e) / max(dot(e, e), 1e-9), 0., 1.);
    d = min(d, dot(q, q));
    let c = vec3<bool>((p.y >= a.y), (p.y < b.y), (e.x * w.y > e.y * w.x));
    if (all(c) || all(!c)) { s = -s; }
    b = a;
  }
  return s * sqrt(d);
}
/// Close to the real distance near the border, which is where it matters.
fn sd_ellipse(p: vec2f, r: vec2f) -> f32 {
  let k = length(p / r); let g = length(p / (r * r));
  if (g < 1e-9) { return -min(r.x, r.y); }
  return k * (k - 1.) / g;
}
@fragment fn fs_mask(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let p = f.xy / u.size.z;
  var sum = 0.;
  for (var i = 0u; i < u32(u.size.w); i++) {
    let h = data[i * 3u]; let g = data[i * 3u + 1u]; let r = data[i * 3u + 2u];
    let q0 = p - g.xy;
    let q = vec2f(q0.x * r.x + q0.y * r.y, q0.y * r.x - q0.x * r.y);
    var d: f32;
    switch (u32(h.x)) {
      case 0u: { let e = abs(q) - g.zw; d = length(max(e, vec2f(0.))) + min(max(e.x, e.y), 0.); }
      case 1u: { d = sd_ellipse(q, max(g.zw, vec2f(1e-3))); }
      default: { d = sd_polygon(q, u32(r.z), u32(h.w)); }
    }
    let soft = h.y * u.size.z * .5;
    var k = clamp(.5 - d * u.size.z, 0., 1.);
    if (soft > .5) { k = smoothstep(soft, -soft, d * u.size.z); }
    sum += select(k, 1. - k, h.z > .5);
  }
  return vec4f(min(sum, 1.));
}
