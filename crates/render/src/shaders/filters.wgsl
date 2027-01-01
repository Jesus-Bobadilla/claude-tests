// Passes that need neighbouring pixels. `u` means something different in each one, see the caller.
@group(0) @binding(0) var<uniform> u: array<vec4f, 8>;

@fragment fn fs_copy(@builtin(position) f: vec4f) -> @location(0) vec4f { return textureLoad(t0, vec2i(f.xy), 0); }
/// Half size. u[0].x: 0 is a plain average of four; 0.75 is a wider tent that keeps small lights exactly where they
/// were, so blurred ones do not wobble when they move.
@fragment fn fs_down(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let p = f.xy * 2.; let o = u[0].x;
  if (o == 0.) { return at(t0, p); }
  return .25 * (at(t0, p + vec2f(o, o)) + at(t0, p + vec2f(o, -o)) + at(t0, p + vec2f(-o, o)) + at(t0, p - vec2f(o, o)));
}
/// Next mip level, whatever the parity of the size. The view holds only the level above.
@fragment fn fs_mip(@builtin(position) f: vec4f) -> @location(0) vec4f { return textureSampleLevel(t0, smp, f.xy * u[0].xy, 0.); }

/// One direction of a Gaussian. u[0]: direction, sigma.
@fragment fn fs_gauss(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let d = u[0].xy; let s = u[0].z;
  let g = -.5 / (s * s);
  var sum = textureLoad(t0, vec2i(f.xy), 0);
  var w = 1.;
  let r = i32(ceil(3. * s));
  for (var i = 1; i <= r; i += 2) {
    // Two neighbours with one read, between them.
    let a = f32(i); let wa = exp(g * a * a); let wb = exp(g * (a + 1.) * (a + 1.));
    let k = wa + wb; let o = a + wb / k;
    sum += k * (at(t0, f.xy + d * o) + at(t0, f.xy - d * o));
    w += 2. * k;
  }
  return sum / w;
}
/// Blurred pictures are kept small. u[0].x: how many pixels one of their texels covers. Cubic B-spline, so the texels never show.
fn blurred(t: texture_2d<f32>, p: vec2f, k: f32) -> vec4f {
  if (k <= 1.) { return at(t, p); }
  let x = p / k - .5; let i = floor(x); let f = x - i; let g = 1. - f;
  let w0 = g * g * g / 6.; let w1 = (4. - 3. * f * f * (2. - f)) / 6.; let w3 = f * f * f / 6.; let w2 = 1. - w0 - w1 - w3;
  let a = w0 + w1; let b = w2 + w3;
  let pa = i - .5 + w1 / a; let pb = i + 1.5 + w3 / b;
  return at(t, vec2f(pa.x, pa.y)) * a.x * a.y + at(t, vec2f(pb.x, pa.y)) * b.x * a.y + at(t, vec2f(pa.x, pb.y)) * a.x * b.y + at(t, vec2f(pb.x, pb.y)) * b.x * b.y;
}
@fragment fn fs_up(@builtin(position) f: vec4f) -> @location(0) vec4f { return blurred(t0, f.xy, u[0].x); }

/// Unsharp mask on brightness. u[0].y: amount.
@fragment fn fs_sharpen(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let c = textureLoad(t0, vec2i(f.xy), 0);
  if (c.a <= 0.) { return c; }
  let b = blurred(t1, f.xy, u[0].x);
  let e = enc(c.rgb / c.a);
  let d = enc1(luma(c.rgb / c.a)) - enc1(luma(b.rgb / max(b.a, 1e-4)));
  return vec4f(dec(e + d * u[0].y) * c.a, c.a);
}

// Pixel of the surface to picture and back: u[1], u[2] and u[3], u[4]. u[5]: visible part of the picture.
fn to_pic(p: vec2f) -> vec2f { let q = vec3f(p, 1.); return vec2f(dot(u[1].xyz, q), dot(u[2].xyz, q)); }
fn to_px(p: vec2f) -> vec2f { let q = vec3f(p, 1.); return vec2f(dot(u[3].xyz, q), dot(u[4].xyz, q)); }

/// u[0]: block size in picture units, 1 / pixels per texel of `t0` (a reduced copy whose texels are well below the block).
@fragment fn fs_pixelate(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let mid = .5 * (u[5].xy + u[5].zw);
  let c = (floor((to_pic(f.xy) - mid) / u[0].x) + .5) * u[0].x + mid;
  var sum = vec4f(0.);
  for (var y = 0; y < 4; y++) { for (var x = 0; x < 4; x++) {
    let p = clamp(c + (vec2f(f32(x), f32(y)) - 1.5) * .25 * u[0].x, u[5].xy, u[5].zw);
    sum += at(t0, to_px(p) * u[0].y);
  } }
  return sum / 16.;
}
/// Red grows and blue shrinks away from the centre, like a cheap lens. u[0].x: shift at half the width, in picture units.
@fragment fn fs_chromatic(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let p = to_pic(f.xy); let mid = .5 * (u[5].xy + u[5].zw);
  let d = (p - mid) / max(.5 * (u[5].z - u[5].x), 1e-3) * u[0].x;
  let r = at(t0, to_px(p - d)); let g = textureLoad(t0, vec2i(f.xy), 0); let b = at(t0, to_px(p + d));
  return vec4f(r.r, g.g, b.b, max(r.a, max(g.a, b.a)));
}
/// u[0].xy: 1 to flip that axis.
@fragment fn fs_mirror(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let p = to_pic(f.xy);
  return at(t0, to_px(mix(p, u[5].xy + u[5].zw - p, u[0].xy)));
}

/// Part of the picture that glows. u[0].x: threshold on encoded values.
@fragment fn fs_bright(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let c = textureLoad(t0, vec2i(f.xy), 0);
  if (c.a <= 0.) { return vec4f(0.); }
  let v = enc1(max(c.r, max(c.g, c.b)) / c.a);
  return vec4f(c.rgb * smoothstep(u[0].x - .1, u[0].x + .1, v), 0.);
}
/// u[0].y: intensity. Where there is nothing it behaves like a screen blend, and it survives an export with alpha.
@fragment fn fs_glow(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let c = textureLoad(t0, vec2i(f.xy), 0);
  let g = blurred(t1, f.xy, u[0].x).rgb * u[0].y;
  let a = clamp(max(g.r, max(g.g, g.b)), 0., 1.);
  return vec4f(c.rgb + g, c.a + (1. - c.a) * a);
}
/// u[0].yz: offset in pixels. u[1]: premultiplied linear colour. With u[0].w only the shadow is returned.
@fragment fn fs_shadow(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let k = blurred(t1, f.xy - u[0].yz, u[0].x).a;
  let s = u[1] * k;
  if (u[0].w > .5) { return s; }
  return over(textureLoad(t0, vec2i(f.xy), 0), s);
}
