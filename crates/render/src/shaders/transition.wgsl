// Joins two canvases. Either may be fully transparent.
struct U {
  /// Kind, progress, width, height.
  a: vec4f,
  /// Colour of the dips, linear. w: 1 when there is a second picture.
  color: vec4f,
}
@group(0) @binding(0) var<uniform> u: U;

fn picture(t: texture_2d<f32>, p: vec2f) -> vec4f {
  let inside = clamp(p + .5, vec2f(0.), vec2f(1.)) * clamp(u.a.zw - p + .5, vec2f(0.), vec2f(1.));
  return at(t, p) * inside.x * inside.y;
}
@fragment fn fs_transition(@builtin(position) f: vec4f) -> @location(0) vec4f {
  let size = u.a.zw; let k = u.a.y; let p = f.xy; let i = vec2i(p);
  let a = textureLoad(t0, i, 0); let b = textureLoad(t1, i, 0);
  // Antialiased edge that travels `len` pixels: 0 at the beginning, 1 at the end.
  var m = 0.;
  switch (u32(u.a.x)) {
    case 0u: { m = k; } // dissolve
    case 1u: { // dip to a colour
      let c = vec4f(u.color.rgb, 1.) * max(a.a, b.a);
      if (k < .5) { return mix(a, c, k * 2.); }
      return mix(c, b, k * 2. - 1.);
    }
    case 2u: { m = clamp(p.x - size.x * (1. - k) + .5, 0., 1.); } // wipe left
    case 3u: { m = clamp(size.x * k - p.x + .5, 0., 1.); }
    case 4u: { m = clamp(p.y - size.y * (1. - k) + .5, 0., 1.); } // wipe up
    case 5u: { m = clamp(size.y * k - p.y + .5, 0., 1.); }
    case 6u: { return over(picture(t1, p - vec2f(size.x * (1. - k), 0.)), a); } // slide left: enters over the other
    case 7u: { return over(picture(t1, p + vec2f(size.x * (1. - k), 0.)), a); }
    case 8u: { return picture(t1, p - vec2f(size.x * (1. - k), 0.)) + picture(t0, p + vec2f(size.x * k, 0.)); } // push left
    case 9u: { return picture(t1, p - vec2f(0., size.y * (1. - k))) + picture(t0, p + vec2f(0., size.y * k)); } // push up
    case 10u: { // zoom through the first picture into the second
      let mid = size * .5;
      // The second arrives before the end and hides the first, so no empty border is ever seen.
      let from_ = picture(t0, (p - mid) / (1. + k) + mid) * (1. - smoothstep(select(.2, .8, u.color.a > .5), 1., k));
      let to_ = picture(t1, (p - mid) / mix(.5, 1., smoothstep(0., .8, k)) + mid) * smoothstep(.1, .5, k);
      return over(to_, from_);
    }
    case 11u: { // circle
      let r = length(size) * .5 + 1.;
      m = clamp(r * k - length(p - size * .5) + .5, 0., 1.);
      if (k >= 1.) { m = 1.; }
      if (k <= 0.) { m = 0.; }
    }
    case 12u: { m = smoothstep(.3, .7, k); } // blur, already applied to both
    case 13u: { return over(picture(t0, p + vec2f(size.x * k, 0.)), b); } // leave to the left, over what comes
    case 14u: { return over(picture(t0, p - vec2f(size.x * k, 0.)), b); }
    default: { m = k; }
  }
  return mix(a, b, m);
}
