// Turns a panorama, or the built-in studio, into what image based lighting needs.
struct P { face: u32, rough: f32, samples: u32, kind: u32 }
@group(0) @binding(0) var<uniform> p: P;
@group(0) @binding(1) var smp: sampler;
@group(0) @binding(2) var pano: texture_2d<f32>;
@group(0) @binding(3) var cube: texture_cube<f32>;
struct V { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
@vertex fn vs(@builtin(vertex_index) i: u32) -> V {
  let q = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
  return V(vec4f(q * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.), q);
}
const PI = 3.14159265359;
fn face_dir(uv: vec2f) -> vec3f {
  let s = uv.x * 2. - 1.; let t = uv.y * 2. - 1.;
  switch p.face {
    case 0u: { return normalize(vec3f(1., -t, -s)); }
    case 1u: { return normalize(vec3f(-1., -t, s)); }
    case 2u: { return normalize(vec3f(s, 1., t)); }
    case 3u: { return normalize(vec3f(s, -1., -t)); }
    case 4u: { return normalize(vec3f(s, -t, 1.)); }
    default: { return normalize(vec3f(-s, -t, -1.)); }
  }
}
fn pano_uv(d: vec3f) -> vec2f { return vec2f(.5 + atan2(d.x, -d.z) / (2. * PI), acos(clamp(d.y, -1., 1.)) / PI); }

// A softbox: a rectangle far away, facing the centre, a bit brighter in the middle.
fn softbox(d: vec3f, yaw: f32, pitch: f32, half: vec2f, soft: f32) -> f32 {
  let y = radians(yaw); let q = radians(pitch);
  let n = vec3f(sin(y) * cos(q), sin(q), cos(y) * cos(q));
  let r = vec3f(cos(y), 0., -sin(y)); let u = cross(n, r);
  let k = dot(d, n);
  if (k <= .01) { return 0.; }
  let e = abs(vec2f(dot(d, r), dot(d, u)) / k) - half;
  let m = smoothstep(vec2f(soft), vec2f(-soft), e);
  let c = (e + half) / half;
  return m.x * m.y * (1. - .35 * min(dot(c, c), 1.));
}
@fragment fn studio(i: V) -> @location(0) vec4f {
  let a = (i.uv.x - .5) * 2. * PI; let t = i.uv.y * PI;
  let d = vec3f(sin(a) * sin(t), cos(t), -cos(a) * sin(t));
  // Grey room: light ceiling, darker floor, soft horizon.
  var c = mix(vec3f(.13, .128, .125), vec3f(.30, .31, .33), smoothstep(-.6, .9, d.y));
  c += vec3f(.10, .098, .095) * exp(-pow(d.y * 4., 2.));
  // Key on the left, fill on the right, a long one overhead and two strips behind for the edges. The wide one in front
  // gives flat metal, such as the face of a title, something to reflect.
  c += vec3f(1., .965, .92) * 4.6 * softbox(d, -46., 36., vec2f(.46, .36), .05);
  c += vec3f(.88, .94, 1.) * 1.7 * softbox(d, 58., 16., vec2f(.22, .70), .06);
  c += vec3f(1., .99, .97) * 1.9 * softbox(d, 180., 68., vec2f(1.1, .30), .08);
  c += vec3f(.92, .96, 1.) * 4.4 * softbox(d, 146., 12., vec2f(.11, .85), .03);
  c += vec3f(1., .97, .93) * 3.6 * softbox(d, -138., 14., vec2f(.11, .85), .03);
  c += vec3f(1., .98, .96) * 1.9 * softbox(d, 6., 15., vec2f(1.5, .46), .5);
  // A white matte ball gets about 0.7 from above, 0.55 in front and 0.15 from below.
  return vec4f(c * .46, 1.);
}
@fragment fn to_cube(i: V) -> @location(0) vec4f {
  return vec4f(min(textureSampleLevel(pano, smp, pano_uv(face_dir(i.uv)), 0.).rgb, vec3f(50000.)), 1.);
}
fn hammersley(i: u32, n: u32) -> vec2f { return vec2f((f32(i) + .5) / f32(n), f32(reverseBits(i)) * 2.3283064365386963e-10); }
fn basis(n: vec3f) -> mat3x3f {
  let up = select(vec3f(0., 1., 0.), vec3f(1., 0., 0.), abs(n.y) > .9);
  let t = normalize(cross(up, n));
  return mat3x3f(t, cross(n, t), n);
}
// kind 0: GGX of this roughness with N = V. kind 1: cosine lobe, for diffuse.
@fragment fn prefilter(i: V) -> @location(0) vec4f {
  let n = face_dir(i.uv);
  if (p.kind == 0u && p.rough <= 0.) { return textureSampleLevel(cube, smp, n, 0.); }
  let m = basis(n); let a2 = pow(p.rough, 4.);
  let texel = 4. * PI / (6. * pow(f32(textureDimensions(cube).x), 2.));
  var sum = vec3f(0.); var w = 0.;
  for (var k = 0u; k < p.samples; k++) {
    let x = hammersley(k, p.samples); let phi = 2. * PI * x.y;
    var l: vec3f; var pdf: f32; var nl: f32;
    if (p.kind == 1u) {
      nl = sqrt(1. - x.x); l = vec3f(cos(phi) * sqrt(x.x), sin(phi) * sqrt(x.x), nl); pdf = nl / PI;
    } else {
      let ch = sqrt((1. - x.x) / (1. + (a2 - 1.) * x.x)); let sh = sqrt(max(0., 1. - ch * ch));
      let h = vec3f(cos(phi) * sh, sin(phi) * sh, ch);
      l = 2. * ch * h - vec3f(0., 0., 1.); nl = l.z;
      let q = ch * ch * (a2 - 1.) + 1.; pdf = a2 / (PI * q * q) / 4.;
    }
    if (nl <= 0.) { continue; }
    // Read from the level whose texels are as big as the gap between samples: no fireflies, few samples.
    let lod = .5 * log2(1. / (f32(p.samples) * pdf * texel)) + 1.;
    let weight = select(nl, 1., p.kind == 1u);
    sum += textureSampleLevel(cube, smp, m * l, max(lod, 0.)).rgb * weight; w += weight;
  }
  return vec4f(sum / max(w, 1e-4), 1.);
}
// Split-sum table: x = N·V, y = roughness. Scale and bias for F0.
@fragment fn brdf(i: V) -> @location(0) vec4f {
  let nv = max(i.uv.x, 1e-3); let a = i.uv.y * i.uv.y; let a2 = max(a * a, 1e-7);
  let v = vec3f(sqrt(1. - nv * nv), 0., nv);
  var r = vec2f(0.); let n = 1024u;
  for (var k = 0u; k < n; k++) {
    let x = hammersley(k, n); let phi = 2. * PI * x.y;
    let ch = sqrt((1. - x.x) / (1. + (a2 - 1.) * x.x)); let sh = sqrt(max(0., 1. - ch * ch));
    let h = vec3f(cos(phi) * sh, sin(phi) * sh, ch);
    let vh = max(dot(v, h), 1e-5); let nl = 2. * vh * h.z - v.z;
    if (nl <= 0.) { continue; }
    let g = .5 / (nl * sqrt(nv * nv * (1. - a2) + a2) + nv * sqrt(nl * nl * (1. - a2) + a2));
    let s = g * 4. * nl * vh / max(ch, 1e-5); let f = pow(1. - vh, 5.);
    r += vec2f(1. - f, f) * s;
  }
  return vec4f(r / f32(n), 0., 1.);
}
