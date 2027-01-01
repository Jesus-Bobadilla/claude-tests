// Draws one picture on a canvas: samples it, runs the per-pixel effects, cuts it out and blends it.
struct U {
  /// Target width, height. z: pixels of the target per unit of the picture. w: number of mip levels above 0 to use.
  target_size: vec4f,
  corners: array<vec4f, 2>,
  /// Target pixel to picture point: rows (a, b, tx).
  pic_x: vec4f, pic_y: vec4f,
  /// Target pixel to source texel.
  src_x: vec4f, src_y: vec4f,
  /// Visible part of the picture: left, top, right, bottom.
  rect: vec4f,
  /// Sub-sample offsets, in texels.
  taps: vec4f,
  /// Opacity, lod, antialiased border (0/1), use mask (0/1).
  misc: vec4f,
  /// Source (0 texture, 1 gradient), blend mode, adjustment (0/1), number of rows in `ops`.
  mode: vec4f,
  /// Picture width and height. Used by masks.
  pic: vec4f,
  color0: vec4f, color1: vec4f,
  /// Gradient: direction / length, offset.
  grad: vec4f,
  ops: array<vec4f, 64>,
}
@group(0) @binding(0) var<uniform> u: U;
override HAS_OPS: bool = true;
override BLEND: bool = false;
/// Coverage of shapes cut by effects (round corners), joined with the border of the picture at the end.
var<private> shape: f32 = 1.;

@vertex fn vs_quad(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  let k = array<u32, 6>(0u, 1u, 2u, 2u, 1u, 3u)[i];
  let c = u.corners[k >> 1u];
  let p = select(c.zw, c.xy, (k & 1u) == 0u);
  return vec4f(p / u.target_size.xy * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.);
}

fn source(pos: vec3f, pic: vec2f) -> vec4f {
  if (u.mode.x > .5) {
    let k = clamp(dot(pic, u.grad.xy) + u.grad.z, 0., 1.);
    let c = mix(u.color0, u.color1, k);
    return vec4f(dec(c.rgb / max(c.a, 1e-6)) * c.a, c.a);
  }
  let size = vec2f(textureDimensions(t0));
  let s = vec2f(dot(u.src_x.xyz, pos), dot(u.src_y.xyz, pos)) / size;
  let lod = u.misc.y;
  if (all(u.taps == vec4f(0.))) { return textureSampleLevel(t0, smp, s, lod); }
  let a = u.taps.xy / size; let b = u.taps.zw / size;
  return .25 * (textureSampleLevel(t0, smp, s + a + b, lod) + textureSampleLevel(t0, smp, s + a - b, lod)
    + textureSampleLevel(t0, smp, s - a + b, lod) + textureSampleLevel(t0, smp, s - a - b, lod));
}

// ---- Per-pixel effects. They see linear light with straight alpha.

fn sigmoid(x: vec3f, g: f32) -> vec3f {
  let lo = .5 * pow(max(2. * x, vec3f(0.)), vec3f(g));
  let hi = 1. - .5 * pow(max(2. * (1. - x), vec3f(0.)), vec3f(g));
  return select(select(lo, hi, x > vec3f(.5)), x, x >= vec3f(1.));
}
fn op_basic(c: vec3f, i: u32) -> vec3f {
  let a = u.ops[i]; let b = u.ops[i + 1u]; let d = u.ops[i + 2u];
  // a: exposure gain, contrast, saturation, vibrance. b: highlights, shadows, whites, blacks. d.x: white balance on.
  var l = c * a.x;
  if (d.x > .5) { l = max(vec3f(dot(u.ops[i + 3u].xyz, l), dot(u.ops[i + 4u].xyz, l), dot(u.ops[i + 5u].xyz, l)), vec3f(0.)); }
  if (b.x != 0. || b.y != 0.) {
    // Both move the luminance along a fixed monotone curve and scale the colour with it, so hue and detail stay.
    let y = max(enc1(luma(l)), 1e-4);
    if (y < 1.) {
      let n = y + b.y * y * pow(1. - y, 3.) + b.x * (1. - y) * y * y * y;
      l *= dec1(n) / dec1(y);
    }
  }
  if (b.z != 0. || b.w != 0. || a.y != 0. || a.z != 1. || a.w != 0.) {
    var e = enc(l);
    let x = min(e, vec3f(1.));
    e += b.z * x * x * x + b.w * pow(1. - x, vec3f(3.));
    e = max(e, vec3f(0.));
    if (a.y > 0.) { e = sigmoid(e, 1. + 1.1 * a.y); }
    if (a.y < 0.) { e = .5 + (e - .5) * (1. + .65 * a.y); }
    if (a.z != 1. || a.w != 0.) {
      let hi = max(e.r, max(e.g, e.b)); let lo = min(e.r, min(e.g, e.b));
      let s = (hi - lo) / max(hi, 1e-4);
      let k = a.z * (1. + a.w * (1. - s));
      let y = enc1(luma(dec(e)));
      e = y + (e - y) * k;
    }
    l = dec(e);
  }
  return l;
}
fn op_curves(c: vec3f) -> vec3f {
  let e = enc(c);
  let n = f32(textureDimensions(t3).x);
  let x = clamp(e, vec3f(0.), vec3f(1.)) * (n - 1.);
  let i = vec3u(floor(x)); let k = x - floor(x); let j = min(i + 1u, vec3u(u32(n) - 1u));
  let a = vec3f(textureLoad(t3, vec2u(i.r, 0u), 0).r, textureLoad(t3, vec2u(i.g, 0u), 0).g, textureLoad(t3, vec2u(i.b, 0u), 0).b);
  let b = vec3f(textureLoad(t3, vec2u(j.r, 0u), 0).r, textureLoad(t3, vec2u(j.g, 0u), 0).g, textureLoad(t3, vec2u(j.b, 0u), 0).b);
  // The table holds the difference with the identity: that keeps full precision near white.
  return dec(e + mix(a, b, k));
}
fn op_wheels(c: vec3f, i: u32) -> vec3f {
  let lift = u.ops[i].xyz; let gamma = u.ops[i + 1u].xyz; let gain = u.ops[i + 2u].xyz;
  let e = enc(c);
  let x = max(e * gain + lift * (1. - min(e, vec3f(1.))), vec3f(0.));
  return dec(select(pow(x, gamma), x, gamma == vec3f(1.)));
}
fn hue_of(e: vec3f) -> vec3f { // hue 0..6, chroma, max
  let hi = max(e.r, max(e.g, e.b)); let d = hi - min(e.r, min(e.g, e.b));
  if (d < 1e-5) { return vec3f(0., 0., hi); }
  var h = 4. + (e.r - e.g) / d;
  if (hi == e.r) { h = (e.g - e.b) / d; } else if (hi == e.g) { h = 2. + (e.b - e.r) / d; }
  return vec3f(h - 6. * floor(h / 6.), d, hi);
}
fn op_hsl(c: vec3f, i: u32) -> vec3f {
  let e = enc(c);
  let h = hue_of(e);
  if (h.y <= 0.) { return c; }
  // Centres of the eight ranges, in degrees. Between two neighbours the weights are a smooth mix that adds up to 1.
  var centre = array<f32, 9>(0., 30., 60., 120., 180., 240., 275., 315., 360.);
  let deg = h.x * 60.;
  var k = 0u;
  for (var n = 0u; n < 8u; n++) { if (deg >= centre[n]) { k = n; } }
  let m = smoothstep(centre[k], centre[k + 1u], deg);
  let sat = h.y / max(h.z, 1e-4);
  // The hue of an almost grey pixel is noise: brightness must not depend on it.
  let adj = mix(u.ops[i + k].xyz, u.ops[i + (k + 1u) % 8u].xyz, m) * vec3f(vec2f(smoothstep(0., .12, sat)), smoothstep(0., .6, sat));
  if (all(adj == vec3f(0.))) { return c; }
  let nh = h.x + adj.x * .5 + 6.;
  // HSV back to RGB with the same chroma and value.
  let q = abs(fract(vec3f(nh) / 6. + vec3f(0., 2. / 3., 1. / 3.)) * 6. - 3.) - 1.;
  var o = h.z - h.y + h.y * clamp(q, vec3f(0.), vec3f(1.));
  let y = enc1(luma(dec(o)));
  o = max(y + (o - y) * (1. + adj.y), vec3f(0.));
  return dec(o) * exp2(adj.z * 1.5);
}
fn lut_at(p: vec3i) -> vec3f { return textureLoad(v0, p, 0).rgb; }
fn op_lut(c: vec3f, i: u32) -> vec3f {
  let a = u.ops[i]; let lo = u.ops[i + 1u].xyz; let inv = u.ops[i + 2u].xyz; // a: size, is 1D, intensity
  let e = enc(c);
  let x = clamp((e - lo) * inv, vec3f(0.), vec3f(1.)) * (a.x - 1.);
  let b = vec3i(min(floor(x), vec3f(a.x - 2.))); let f = x - vec3f(b);
  var o: vec3f;
  if (a.y > .5) {
    let p = vec3f(lut_at(vec3i(b.r, 0, 0)).r, lut_at(vec3i(b.g, 0, 0)).g, lut_at(vec3i(b.b, 0, 0)).b);
    let q = vec3f(lut_at(vec3i(b.r + 1, 0, 0)).r, lut_at(vec3i(b.g + 1, 0, 0)).g, lut_at(vec3i(b.b + 1, 0, 0)).b);
    o = mix(p, q, f);
  } else {
    // Tetrahedral: the grey diagonal is interpolated on its own, so neutrals stay neutral.
    let first = vec3i(f >= vec3f(max(f.r, max(f.g, f.b))));
    var s1 = first;
    if (first.x == 1) { s1 = vec3i(1, 0, 0); } else if (first.y == 1) { s1 = vec3i(0, 1, 0); }
    let least = vec3i(f <= vec3f(min(f.r, min(f.g, f.b))));
    var z = least;
    if (least.z == 1) { z = vec3i(0, 0, 1); } else if (least.y == 1) { z = vec3i(0, 1, 0); }
    let s2 = vec3i(1) - z;
    let hi = max(f.r, max(f.g, f.b)); let mn = min(f.r, min(f.g, f.b)); let mid = f.r + f.g + f.b - hi - mn;
    o = lut_at(b) * (1. - hi) + lut_at(b + s1) * (hi - mid) + lut_at(b + s2) * (mid - mn) + lut_at(b + vec3i(1)) * mn;
  }
  return dec(mix(e, o, a.z));
}
fn op_duotone(c: vec3f, i: u32) -> vec3f {
  let dark = u.ops[i]; let light = u.ops[i + 1u];
  let y = clamp(enc1(luma(c)), 0., 1.);
  return dec(mix(enc(c), mix(dark.xyz, light.xyz, y), dark.w));
}
fn chroma(e: vec3f) -> vec2f { let y = luma(e); return vec2f((e.b - y) / 1.8556, (e.r - y) / 1.5748); }
fn op_key(c: vec4f, i: u32) -> vec4f {
  let a = u.ops[i]; let b = u.ops[i + 1u]; // a: key chroma xy, key luma, |chroma|. b: tolerance, softness, spill.
  if (a.w < 1e-3) { return c; }
  var e = enc(c.rgb);
  let y = luma(e);
  let v = chroma(e);
  // Shadows and folds of the screen have the same hue with less light: compare as if it were lit like the key.
  let n = v * (a.z + .12) / (max(y, 0.) + .12);
  let d = distance(n, a.xy) / a.w;
  let keep = smoothstep(b.x, b.x + max(2. * b.y, .002), d);
  // Light reflected by the screen: what is left along the key hue, once it dominates the perpendicular axis.
  let dir = a.xy / a.w;
  let along = dot(v, dir); let across = abs(v.x * dir.y - v.y * dir.x);
  let w = v - dir * max(along - across, 0.) * mix(b.z, min(b.z * 3., 1.), 1. - keep);
  let r = y + 1.5748 * w.y; let bl = y + 1.8556 * w.x;
  e = vec3f(r, (y - .2126 * r - .0722 * bl) / .7152, bl);
  return vec4f(select(dec(e), c.rgb, all(w == v)), c.a * keep);
}
fn op_vignette(c: vec3f, p: vec2f, i: u32) -> vec3f {
  let a = u.ops[i]; let r = u.ops[i + 1u]; // a: amount, size, softness
  let q = (p - .5 * (r.xy + r.zw)) / (r.zw - r.xy) * 1.41421356;
  let v = smoothstep(a.y * (1. - a.z), a.y * (1. + a.z) + 1e-4, length(q));
  if (a.x >= 0.) { return c * (1. - a.x * v); }
  return dec(mix(enc(c), vec3f(1.), -a.x * v));
}
fn hash(p: vec3u) -> vec2f {
  var v = p * 1664525u + 1013904223u;
  v.x += v.y * v.z; v.y += v.z * v.x; v.z += v.x * v.y;
  v ^= v >> vec3u(16u);
  v.x += v.y * v.z; v.y += v.z * v.x;
  return vec2f(v.xy >> vec2u(8u)) / 16777216.;
}
fn grain_at(p: vec2i, seed: u32) -> f32 { let h = hash(vec3u(bitcast<vec2u>(p), seed)); return h.x + h.y - 1.; }
fn op_grain(c: vec3f, p: vec2f, i: u32) -> vec3f {
  let a = u.ops[i]; // amplitude, 1 / size, seed
  let q = p * a.y; let b = vec2i(floor(q)); let f = smoothstep(vec2f(0.), vec2f(1.), fract(q));
  let s = u32(a.z);
  let n = mix(mix(grain_at(b, s), grain_at(b + vec2i(1, 0), s), f.x), mix(grain_at(b + vec2i(0, 1), s), grain_at(b + vec2i(1, 1), s), f.x), f.y);
  let e = enc(c);
  let y = clamp(enc1(luma(c)), 0., 1.);
  // Film grain lives in the midtones.
  return dec(e + n * a.x * mix(.35, 1., 4. * y * (1. - y)));
}
fn op_round(c: vec4f, p: vec2f, i: u32) -> vec4f {
  let a = u.ops[i]; let col = u.ops[i + 1u]; let r = u.ops[i + 2u]; // a: radius, border width
  let half_size = .5 * (r.zw - r.xy);
  let d = sd_box(p - .5 * (r.xy + r.zw), half_size, a.x);
  let px = u.target_size.z;
  shape = min(shape, clamp(.5 - d * px, 0., 1.));
  if (a.y <= 0.) { return c; }
  let k = clamp(.5 + (d + a.y) * px, 0., 1.) * col.a;
  let o = over(vec4f(col.rgb * k, k), vec4f(c.rgb * c.a, c.a));
  return vec4f(o.rgb / max(o.a, 1e-6), o.a);
}
fn run_ops(pm: vec4f, p: vec2f) -> vec4f {
  var c = vec4f(0., 0., 0., pm.a);
  if (pm.a > 0.) { c = vec4f(pm.rgb / pm.a, pm.a); }
  let n = u32(u.mode.w);
  var i = 0u;
  for (var guard = 0u; guard < 32u && i < n; guard++) {
    let h = u.ops[i];
    let k = i + 1u;
    switch (u32(h.x)) {
      case 1u: { c = vec4f(op_basic(c.rgb, k), c.a); }
      case 2u: { c = vec4f(op_curves(c.rgb), c.a); }
      case 3u: { c = vec4f(op_wheels(c.rgb, k), c.a); }
      case 4u: { c = vec4f(op_hsl(c.rgb, k), c.a); }
      case 5u: { c = vec4f(op_lut(c.rgb, k), c.a); }
      case 6u: { c = vec4f(dec(mix(enc(c.rgb), vec3f(enc1(luma(c.rgb))), h.z)), c.a); }
      case 7u: { c = vec4f(op_duotone(c.rgb, k), c.a); }
      case 8u: { let e = enc(c.rgb); c = vec4f(dec(mix(e, 1. - min(e, vec3f(1.)), h.z)), c.a); }
      case 9u: { c = op_key(c, k); }
      case 10u: { c = vec4f(op_vignette(c.rgb, p, k), c.a); }
      case 11u: { c = vec4f(op_grain(c.rgb, p, k), c.a); }
      case 12u: { c = op_round(c, p, k); }
      default: {}
    }
    i += u32(h.y);
  }
  return vec4f(c.rgb * c.a, c.a);
}

// ---- Blend modes, on sRGB encoded values like every picture editor.

fn hard(a: vec3f, b: vec3f) -> vec3f { return select(1. - 2. * (1. - a) * (1. - b), 2. * a * b, a <= vec3f(.5)); }
fn soft(s: vec3f, b: vec3f) -> vec3f {
  let d = select(sqrt(b), ((16. * b - 12.) * b + 4.) * b, b <= vec3f(.25));
  return select(b + (2. * s - 1.) * (d - b), b - (1. - 2. * s) * b * (1. - b), s <= vec3f(.5));
}
fn blend_fn(mode: u32, s_in: vec3f, b_in: vec3f) -> vec3f {
  let s = clamp(s_in, vec3f(0.), vec3f(1.)); let b = clamp(b_in, vec3f(0.), vec3f(1.));
  switch (mode) {
    case 1u: { return s * b; }
    case 2u: { return s + b - s * b; }
    case 3u: { return hard(b, s); }
    case 4u: { return soft(s, b); }
    case 5u: { return s_in + b_in; }
    case 6u: { return max(b - s, vec3f(0.)); }
    case 7u: { return min(s, b); }
    case 8u: { return max(s, b); }
    case 9u: { return abs(s - b); }
    case 10u: { return select(select(min(b / max(1. - s, vec3f(1e-5)), vec3f(1.)), vec3f(1.), s >= vec3f(1.)), vec3f(0.), b <= vec3f(0.)); }
    case 11u: { return select(select(1. - min((1. - b) / max(s, vec3f(1e-5)), vec3f(1.)), vec3f(0.), s <= vec3f(0.)), vec3f(1.), b >= vec3f(1.)); }
    default: { return s_in; }
  }
}
/// Both premultiplied and linear.
fn composite(mode: u32, s: vec4f, b: vec4f) -> vec4f {
  if (mode == 0u || s.a <= 0. || b.a <= 0.) { return over(s, b); }
  let m = dec(blend_fn(mode, enc(s.rgb / s.a), enc(b.rgb / b.a)));
  return vec4f(b.rgb * (1. - s.a) + s.rgb * (1. - b.a) + m * s.a * b.a, s.a + b.a - s.a * b.a);
}

@fragment fn fs_layer(@builtin(position) frag: vec4f) -> @location(0) vec4f {
  let pos = vec3f(frag.xy, 1.);
  let pic = vec2f(dot(u.pic_x.xyz, pos), dot(u.pic_y.xyz, pos));
  var c = source(pos, pic);
  if (HAS_OPS) { c = run_ops(c, pic); }
  var k = shape;
  if (u.misc.z > .5) {
    let px = 1. / vec2f(length(u.pic_x.xy), length(u.pic_y.xy));
    let a = clamp((pic - u.rect.xy) * px + .5, vec2f(0.), vec2f(1.)) + clamp((u.rect.zw - pic) * px + .5, vec2f(0.), vec2f(1.)) - 1.;
    k = min(k, max(a.x, 0.) * max(a.y, 0.));
  }
  if (u.misc.w > .5) { k *= textureSampleLevel(t2, smp, pic / u.pic.xy, 0.).r; }
  k *= u.misc.x;
  if (!BLEND) { return c * k; }
  let back = textureLoad(t1, vec2i(frag.xy), 0);
  let mode = u32(u.mode.y);
  if (u.mode.z > .5) {
    if (mode == 0u) { return mix(back, c, k); }
    return mix(back, composite(mode, c, back), k);
  }
  return composite(mode, c * k, back);
}
