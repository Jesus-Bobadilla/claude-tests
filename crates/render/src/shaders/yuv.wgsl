// Decoded frame to working picture: upright, linear, Rec.709, premultiplied.
struct U {
  /// Size of the result, size of the source.
  size: vec4f,
  /// Quarter turns, source (0 YUV, 1 RGBA), transfer (0 sRGB, 1 linear, 2 PQ, 3 HLG), resample (0/1).
  kind: vec4f,
  /// Luma offset and scale, chroma offset and scale. They turn byte pairs read as 0..1 into Y'CbCr.
  range: vec4f,
  /// R from Cr, G from Cb, G from Cr, B from Cb.
  matrix: vec4f,
  /// Chroma texels per luma pixel, and where the first chroma sample is.
  chroma: vec4f,
  /// x: 1 when primaries are Rec.2020.
  gamut: vec4f,
}
@group(0) @binding(0) var<uniform> u: U;

/// Samples over 8 bits come as two bytes, low first.
fn code(t: texture_2d<f32>, p: vec2i) -> f32 { let v = textureLoad(t, clamp(p, vec2i(0), vec2i(textureDimensions(t)) - 1), 0); return v.r * 255. + v.g * 65280.; }
// Filtered by hand: the sampler has 8 bits of fraction, not enough for a split 10 bit value.
fn code_linear(t: texture_2d<f32>, p: vec2f) -> f32 {
  let q = p - .5; let i = vec2i(floor(q)); let f = fract(q);
  return mix(mix(code(t, i), code(t, i + vec2i(1, 0)), f.x), mix(code(t, i + vec2i(0, 1)), code(t, i + vec2i(1, 1)), f.x), f.y);
}
fn rgba(p: vec2i) -> vec4f { let c = textureLoad(t0, clamp(p, vec2i(0), vec2i(u.size.zw) - 1), 0); return vec4f(c.rgb * c.a, c.a); }

fn pq(v: vec3f) -> vec3f { // to linear, 1 = 203 nits, the white of an SDR picture
  let p = pow(clamp(v, vec3f(0.), vec3f(1.)), vec3f(1. / 78.84375));
  return pow(max(p - .8359375, vec3f(0.)) / (18.8515625 - 18.6875 * p), vec3f(1. / .1593017578125)) * (10000. / 203.);
}
fn hlg(v: vec3f) -> vec3f {
  let s = select((exp((v - .55991073) / .17883277) + .28466892) / 12., v * v / 3., v <= vec3f(.5));
  let y = max(dot(s, vec3f(.2627, .678, .0593)), 1e-6);
  return s * pow(y, .2) * (1000. / 203.);
}
fn linear_of(c: vec3f) -> vec3f {
  var l: vec3f;
  switch (u32(u.kind.z)) {
    case 1u: { l = c; }
    case 2u: { l = pq(c); }
    case 3u: { l = hlg(max(c, vec3f(0.))); }
    default: { l = dec(c); }
  }
  if (u.gamut.x > .5) { l = max(mat3x3f(1.660491, -.124550, -.018151, -.587641, 1.132900, -.100579, -.072850, -.008349, 1.118730) * l, vec3f(0.)); }
  if (u.kind.z > 1.5) {
    // HDR to SDR: untouched up to 75 % and a smooth shoulder above, on the brightest channel to keep the hue.
    let m = max(l.r, max(l.g, l.b));
    if (m > .75) { l *= (1. - .25 * exp((.75 - m) * 4.)) / m; }
  }
  return l;
}

@fragment fn fs_frame(@builtin(position) f: vec4f) -> @location(0) vec4f {
  var q = f.xy / u.size.xy;
  switch (u32(u.kind.x)) {
    case 1u: { q = vec2f(q.y, 1. - q.x); }
    case 2u: { q = 1. - q; }
    case 3u: { q = vec2f(1. - q.y, q.x); }
    default: {}
  }
  let p = q * u.size.zw;
  let sharp = u.kind.w < .5;
  if (u.kind.y > .5) {
    var c: vec4f;
    if (sharp) { c = rgba(vec2i(floor(p))); } else {
      let s = p - .5; let i = vec2i(floor(s)); let k = fract(s);
      c = mix(mix(rgba(i), rgba(i + vec2i(1, 0)), k.x), mix(rgba(i + vec2i(0, 1)), rgba(i + vec2i(1, 1)), k.x), k.y);
    }
    if (c.a <= 0.) { return vec4f(0.); }
    return vec4f(linear_of(c.rgb / c.a) * c.a, c.a);
  }
  var y: f32;
  if (sharp) { y = code(t0, vec2i(floor(p))); } else { y = code_linear(t0, p); }
  let cp = p * u.chroma.xy + u.chroma.zw;
  let cb = (code_linear(t1, cp) - u.range.z) * u.range.w;
  let cr = (code_linear(t2, cp) - u.range.z) * u.range.w;
  y = (y - u.range.x) * u.range.y;
  return vec4f(linear_of(vec3f(y + u.matrix.x * cr, y - u.matrix.y * cb - u.matrix.z * cr, y + u.matrix.w * cb)), 1.);
}
