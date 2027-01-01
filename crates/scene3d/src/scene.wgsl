// Main shader: physically based surfaces, shadows, background, catcher and editor help.
const PI = 3.14159265359;
struct Light {
  pos: vec4f,     // xyz, kind (0 directional, 1 point, 2 spot)
  dir: vec4f,     // towards the light, cosine of the outer cone
  color: vec4f,   // linear × intensity, cosine of the inner cone
  shadow: vec4f,  // first map or -1, size of the light, then directional: depth range / width; others: near
  more: vec4f,    // directional: width of the map; others: far, tangent of half the map's angle
}
struct Shadow { vp: mat4x4f, inv_t: mat4x4f }
struct Frame {
  view_proj: mat4x4f, inv_view_proj: mat4x4f,
  cam: vec4f,     // position, exposure multiplier
  env: vec4f,     // intensity, cos and sin of the rotation, 1 when the panorama is a file
  opts: vec4f,    // lights, tonemap, width, height
  grid: vec4f,    // cell size, blend between sizes, fade radius
  lights: array<Light, 8>,
  shadows: array<Shadow, 16>,
}
struct Object { model: mat4x4f, material: u32, joints: i32, morph_at: u32, morph_count: u32, verts: u32, flip: f32, pad: vec2f }
struct Mat {
  base: vec4f, emissive: vec4f /* rgb, alpha cutoff */, mr: vec4f /* metal, roughness, normal scale, occlusion */,
  uv: array<array<vec4f, 2>, 5>, // rows of the matrix; w of each: UV set, texture present
  flags: vec4u, // unlit, alpha mode, bit 0: base is premultiplied, bit 1: emissive is premultiplied
}
@group(0) @binding(0) var<uniform> F: Frame;
@group(0) @binding(1) var<storage, read> objects: array<Object>;
@group(0) @binding(2) var<storage, read> mats: array<Mat>;
@group(0) @binding(3) var<storage, read> joints: array<mat4x4f>;
@group(0) @binding(4) var<storage, read> morph_weights: array<vec2f>;
// Group 1 is either the world around, or the camera of a depth-only pass.
@group(1) @binding(0) var env_spec: texture_cube<f32>;
@group(1) @binding(1) var env_irr: texture_cube<f32>;
@group(1) @binding(2) var env_pano: texture_2d<f32>;
@group(1) @binding(3) var env_smp: sampler;
@group(1) @binding(4) var lut: texture_2d<f32>;
@group(1) @binding(5) var lut_smp: sampler;
@group(1) @binding(6) var shadow_map: texture_depth_2d_array;
@group(1) @binding(7) var shadow_cmp: sampler_comparison;
@group(1) @binding(8) var<uniform> pass_vp: mat4x4f;
@group(1) @binding(9) var occlusion: texture_2d<f32>;
@group(2) @binding(0) var t_base: texture_2d<f32>;
@group(2) @binding(1) var t_mr: texture_2d<f32>;
@group(2) @binding(2) var t_normal: texture_2d<f32>;
@group(2) @binding(3) var t_emissive: texture_2d<f32>;
@group(2) @binding(4) var t_occlusion: texture_2d<f32>;
@group(2) @binding(5) var s_base: sampler;
@group(2) @binding(6) var s_mr: sampler;
@group(2) @binding(7) var s_normal: sampler;
@group(2) @binding(8) var s_emissive: sampler;
@group(2) @binding(9) var s_occlusion: sampler;
@group(3) @binding(0) var<storage, read> morphs: array<vec4f>;

struct VIn {
  @location(0) pos: vec3f, @location(1) normal: vec3f, @location(2) tangent: vec4f, @location(3) uv: vec2f, @location(4) uv1: vec2f,
  @location(5) color: vec4f, @location(6) joints: vec4u, @location(7) weights: vec4f,
}
struct VOut {
  @builtin(position) clip: vec4f, @location(0) world: vec3f, @location(1) normal: vec3f, @location(2) tangent: vec4f, @location(3) uv: vec4f, @location(4) color: vec4f,
  @location(5) @interpolate(flat) object: u32, @location(6) local: vec3f,
}
fn cofactor(m: mat4x4f) -> mat3x3f { return mat3x3f(cross(m[1].xyz, m[2].xyz), cross(m[2].xyz, m[0].xyz), cross(m[0].xyz, m[1].xyz)); }
fn place(v: VIn, i: u32, vi: u32, vp: mat4x4f) -> VOut {
  let o = objects[i];
  var p = v.pos; var n = v.normal;
  for (var k = 0u; k < o.morph_count; k++) {
    let m = morph_weights[o.morph_at + k]; let at = (u32(m.x) * o.verts + vi) * 2u;
    p += morphs[at].xyz * m.y; n += morphs[at + 1u].xyz * m.y;
  }
  var m = o.model;
  if (o.joints >= 0) {
    let b = u32(o.joints);
    m = m * (joints[b + v.joints.x] * v.weights.x + joints[b + v.joints.y] * v.weights.y + joints[b + v.joints.z] * v.weights.z + joints[b + v.joints.w] * v.weights.w);
  }
  var r: VOut;
  let w = m * vec4f(p, 1.);
  r.world = w.xyz; r.clip = vp * w; r.normal = cofactor(m) * n * o.flip; r.tangent = vec4f((m * vec4f(v.tangent.xyz, 0.)).xyz, v.tangent.w * o.flip);
  r.uv = vec4f(v.uv, v.uv1); r.color = v.color; r.object = i; r.local = v.pos;
  return r;
}
@vertex fn vs_main(v: VIn, @builtin(instance_index) i: u32, @builtin(vertex_index) vi: u32) -> VOut { return place(v, i, vi, F.view_proj); }
@vertex fn vs_pass(v: VIn, @builtin(instance_index) i: u32, @builtin(vertex_index) vi: u32) -> VOut { return place(v, i, vi, pass_vp); }

fn uv_of(m: u32, slot: u32, uv: vec4f) -> vec2f {
  let a = mats[m].uv[slot][0]; let b = mats[m].uv[slot][1];
  let q = vec3f(select(uv.xy, uv.zw, a.w > .5), 1.);
  return vec2f(dot(a.xyz, q), dot(b.xyz, q));
}
fn base_of(i: VOut, m: u32) -> vec4f {
  var t = textureSample(t_base, s_base, uv_of(m, 0u, i.uv));
  if ((mats[m].flags.z & 1u) != 0u) { t = vec4f(t.rgb / max(t.a, 1e-4), t.a); }
  return mats[m].base * i.color * t;
}

// Khronos PBR Neutral: a filmic shoulder that leaves the colours of ordinary surfaces recognisable.
fn tonemap(c0: vec3f) -> vec3f {
  let start = .8 - .04; let x = min(c0.r, min(c0.g, c0.b));
  var c = c0 - select(.04, x - 6.25 * x * x, x < .08);
  let peak = max(c.r, max(c.g, c.b));
  if (peak < start) { return c; }
  let d = 1. - start; let np = 1. - d * d / (peak + d - start);
  c *= np / peak;
  return mix(c, vec3f(np), 1. - 1. / (.15 * (peak - np) + 1.));
}
fn finish(c: vec3f) -> vec3f { let e = max(c, vec3f(0.)) * F.cam.w; return min(select(e, tonemap(e), F.opts.y > .5), vec3f(60000.)); }

// ---------------------------------------------------------------- Shadows
fn noise(p: vec2f) -> f32 { return fract(52.9829189 * fract(dot(p, vec2f(.06711056, .00583715)))); }
fn disk(k: f32, n: f32, turn: f32) -> vec2f { let a = k * 2.39996323 + turn; return sqrt((k + .5) / n) * vec2f(cos(a), sin(a)); }
fn linear_depth(z: f32, near: f32, far: f32) -> f32 { return near * far / (far - z * (far - near)); }
// 1 lit, 0 in shadow. `ng` is the normal of the real triangle. Blurs more the further the thing that casts is.
fn shadow(li: u32, p0: vec3f, ng0: vec3f, pix: vec2f) -> f32 {
  let l = F.lights[li];
  if (l.shadow.x < 0.) { return 1.; }
  var layer = i32(l.shadow.x); let kind = u32(l.pos.w);
  if (kind == 1u) {
    let d = p0 - l.pos.xyz; let a = abs(d);
    if (a.x >= a.y && a.x >= a.z) { layer += select(1, 0, d.x > 0.); } else if (a.y >= a.z) { layer += select(3, 2, d.y > 0.); } else { layer += select(5, 4, d.z > 0.); }
  }
  let dims = vec2f(textureDimensions(shadow_map)); let texel = 1. / dims.x;
  var to_l = l.dir.xyz; if (kind != 0u) { to_l = normalize(l.pos.xyz - p0); }
  let ng = ng0 * select(-1., 1., dot(ng0, to_l) >= 0.);
  let vp = F.shadows[layer].vp;
  var q = vp * vec4f(p0, 1.);
  // One texel away from the surface, in world units.
  let unit = select(2. * q.w * l.more.y, l.more.x, kind == 0u) * texel;
  let p = p0 + ng * unit * .75;
  q = vp * vec4f(p, 1.);
  if (q.w <= 0.) { return 1.; }
  let c = q.xyz / q.w;
  if (any(abs(c.xy) > vec2f(1.)) || c.z <= 0. || c.z > 1.) { return 1.; }
  let uv = c.xy * vec2f(.5, -.5) + .5;
  // The surface seen from the light is a plane: follow it while blurring, so it never shadows itself.
  let pl = F.shadows[layer].inv_t * vec4f(ng, -dot(ng, p));
  var grad = vec2f(-pl.x, pl.y) / pl.z * 2.;
  if (!(dot(grad, grad) < 400.)) { grad = vec2f(0.); }
  let turn = noise(pix) * 2. * PI;
  let size = l.shadow.y; let near = l.shadow.z; let far = l.more.x;
  let zr = linear_depth(c.z, near, far);
  // Change of depth per metre, to give margins in world units.
  let per_m = select(near * far / ((far - near) * zr * zr), 1. / (near * far), kind == 0u);
  let reach = select(.02, clamp(size * near * c.z, 2. * texel, .03), kind == 0u);
  var sum = 0.; var n = 0.;
  for (var k = 0u; k < 16u; k++) {
    let o = disk(f32(k), 16., turn) * reach;
    let z = textureLoad(shadow_map, vec2i(clamp((uv + o) * dims, vec2f(0.), dims - 1.)), layer, 0);
    if (z < c.z + dot(grad, o) - unit * per_m) { sum += z; n += 1.; }
  }
  if (n == 0.) { return 1.; }
  let avg = sum / n;
  var r: f32;
  if (kind == 0u) { r = (c.z - avg) * near * size; } else { let zb = linear_depth(avg, near, far); r = size * (zr - zb) / zb / (2. * zr * l.more.y); }
  r = clamp(r, 1.25 * texel, .03);
  var lit = 0.;
  for (var k = 0u; k < 32u; k++) {
    let o = disk(f32(k), 32., turn) * r;
    lit += textureSampleCompareLevel(shadow_map, shadow_cmp, uv + o, layer, c.z + dot(grad, o) - unit * per_m * .25);
  }
  return lit / 32.;
}
// Direction to the light and how much arrives, before shadows.
struct Lit { l: vec3f, e: vec3f }
fn arrive(li: u32, p: vec3f) -> Lit {
  let l = F.lights[li]; let kind = u32(l.pos.w);
  if (kind == 0u) { return Lit(l.dir.xyz, l.color.rgb); }
  let d = l.pos.xyz - p; let d2 = max(dot(d, d), 1e-4); let dir = d / sqrt(d2);
  var k = 1. / d2;
  if (kind == 2u) { k *= smoothstep(l.dir.w, l.color.w, dot(dir, l.dir.xyz)); }
  return Lit(dir, l.color.rgb * k);
}

// ---------------------------------------------------------------- Surfaces
fn env_dir(d: vec3f) -> vec3f { return vec3f(d.x * F.env.y - d.z * F.env.z, d.y, d.x * F.env.z + d.z * F.env.y); }
struct Surface { color: vec3f, alpha: f32 }
fn surface(i: VOut, front: bool) -> Surface {
  let m = objects[i.object].material; let mt = mats[m];
  let base = base_of(i, m);
  // Everything that needs derivatives goes before any branch.
  let ng = normalize(cross(dpdy(i.world), dpdx(i.world)));
  let mr_t = textureSample(t_mr, s_mr, uv_of(m, 1u, i.uv)).rgb;
  let nt = textureSample(t_normal, s_normal, uv_of(m, 2u, i.uv)).xyz;
  var em_t = textureSample(t_emissive, s_emissive, uv_of(m, 3u, i.uv));
  let occ_t = mix(1., textureSample(t_occlusion, s_occlusion, uv_of(m, 4u, i.uv)).r, mt.mr.w);
  let n0 = normalize(i.normal); let dx = dpdx(n0); let dy = dpdy(n0);
  let emissive = mt.emissive.rgb * em_t.rgb;
  if (mt.flags.x != 0u) { return Surface(base.rgb + emissive, base.a); }

  let v = normalize(F.cam.xyz - i.world);
  let side = select(-1., 1., front == (objects[i.object].flip > 0.));
  var n = n0 * side;
  if (mt.uv[2][1].w > .5) {
    let t = normalize(i.tangent.xyz - n0 * dot(n0, i.tangent.xyz)); let b = cross(n0, t) * i.tangent.w;
    var q = nt * 2. - 1.; q = vec3f(q.xy * mt.mr.z, q.z);
    n = normalize(t * q.x + b * q.y + n0 * max(q.z, .02)) * side;
  }
  // Detailed normals may point away from the eye.
  n = normalize(n + v * max(0., .001 - dot(n, v)));
  let nv = max(dot(n, v), 1e-3);
  let metal = clamp(mt.mr.x * mr_t.b, 0., 1.); let rough = clamp(mt.mr.y * mr_t.g, 0., 1.);
  // Curved edges smaller than a pixel would sparkle: make them rougher.
  let a = clamp(sqrt(pow(max(rough, .045), 4.) + min(.5 * (dot(dx, dx) + dot(dy, dy)), .18)), 0., 1.);
  let r = sqrt(a); let a2 = a * a;
  let f0 = mix(vec3f(.04), base.rgb, metal); let diff = base.rgb * (1. - metal);
  let ab = textureSampleLevel(lut, lut_smp, vec2f(nv, r), 0.).xy;

  // Ambient with the energy of several bounces (Fdez-Agüera).
  let refl = reflect(-v, n); let dir = env_dir(normalize(mix(refl, n, a * a)));
  let spec_light = textureSampleLevel(env_spec, env_smp, dir, r * 7.).rgb;
  let irr = textureSampleLevel(env_irr, env_smp, env_dir(n), 0.).rgb;
  let occ = min(occ_t, textureLoad(occlusion, vec2i(i.clip.xy), 0).r);
  // Light keeps bouncing inside a crease, more so if the surface is light (Jimenez).
  let bounce = max(vec3f(occ), ((occ * (2.0404 * base.rgb - .3324) + (-4.7951 * base.rgb + .6417)) * occ + (2.7552 * base.rgb + .6903)) * occ);
  let single = f0 * ab.x + ab.y; let ems = 1. - (ab.x + ab.y); let avg = f0 + (1. - f0) / 21.;
  let many = single * avg / (1. - ems * avg) * ems;
  // What hides the light also reflects some of it, so mirrors never go black in the corners.
  let so = mix(occ, 1., .35);
  let spec_occ = clamp(pow(nv + so, exp2(-16. * a - 1.)) - 1. + so, 0., 1.) * clamp(1. + dot(refl, n0 * side) * 4., 0., 1.);
  var c = (single * spec_light * spec_occ + (many + diff * (1. - single - many)) * irr * bounce) * F.env.x;

  let boost = 1. + f0 * (1. / max(ab.x + ab.y, .1) - 1.);
  for (var k = 0u; k < u32(F.opts.x); k++) {
    let x = arrive(k, i.world); let nl = dot(n, x.l);
    if (nl <= 0. || all(x.e <= vec3f(0.))) { continue; }
    let h = normalize(v + x.l); let nh = max(dot(n, h), 0.); let vh = max(dot(v, h), 0.);
    let d = nh * nh * (a2 - 1.) + 1.; let D = a2 / (PI * d * d);
    let V = .5 / max(nl * sqrt(nv * nv * (1. - a2) + a2) + nv * sqrt(nl * nl * (1. - a2) + a2), 1e-5);
    let fr = f0 + (1. - f0) * pow(1. - vh, 5.);
    let s = shadow(k, i.world, ng, i.clip.xy);
    // Intensity 1 facing a white matte surface gives white, so the π of the Lambert law is inside the intensity.
    c += (diff * (1. - fr) + fr * boost * D * V * PI) * x.e * nl * s;
  }
  return Surface(c + emissive, base.a);
}
@fragment fn fs_opaque(i: VOut, @builtin(front_facing) front: bool) -> @location(0) vec4f { return vec4f(finish(surface(i, front).color), 1.); }
// Cut-out surfaces, and the solid part of blended ones so that they sort themselves. Edges use the samples of the pixel.
struct CutOut { @location(0) color: vec4f, @builtin(sample_mask) mask: u32 }
@fragment fn fs_cut(i: VOut, @builtin(front_facing) front: bool) -> CutOut {
  let s = surface(i, front); let m = objects[i.object].material; let cut = mats[m].emissive.w;
  let k = clamp((s.alpha - cut) / max(fwidth(s.alpha), 1e-3) + .5, 0., 1.);
  var mask = select(0u, 15u, s.alpha >= .996);
  if (mats[m].flags.y == 1u) { mask = array<u32, 5>(0u, 1u, 9u, 11u, 15u)[u32(k * 4. + .5)]; }
  if (mask == 0u) { discard; }
  return CutOut(vec4f(finish(s.color), 1.), mask);
}
@fragment fn fs_blend(i: VOut, @builtin(front_facing) front: bool) -> @location(0) vec4f {
  let s = surface(i, front);
  if (s.alpha >= .996 || s.alpha <= 0.) { discard; }
  return vec4f(finish(s.color) * s.alpha, s.alpha);
}
@fragment fn fs_depth_cut(i: VOut) {
  let m = objects[i.object].material;
  if (base_of(i, m).a < select(.5, mats[m].emissive.w, mats[m].flags.y == 1u)) { discard; }
}
@fragment fn fs_mask(i: VOut) -> @location(0) vec4f { return vec4f(1.); }

// Black, as opaque as the light that is missing. The plane is 1×1 in its own space.
@fragment fn fs_catcher(i: VOut) -> @location(0) vec4f {
  let n = normalize(i.normal); var all = 0.; var gone = 0.; var casts = 0.;
  for (var k = 0u; k < u32(F.opts.x); k++) {
    let l = F.lights[k]; let kind = u32(l.pos.w);
    if (kind == 1u) { continue; }
    if (l.shadow.x >= 0.) { casts = .7; }
    let x = arrive(k, i.world); let nl = max(dot(n, x.l), 0.); let lum = vec3f(.2126, .7152, .0722);
    // A spot counts whole in the total, so its border fades instead of cutting the shadow.
    let d = l.pos.xyz - i.world;
    all += nl * dot(l.color.rgb, lum) * select(1., 1. / max(dot(d, d), 1e-4), kind == 2u);
    if (nl > 0.) { gone += nl * dot(x.e, lum) * (1. - shadow(k, i.world, n, i.clip.xy)); }
  }
  let e = vec2f(.5) - abs(i.local.xz); let fade = smoothstep(0., .12, e.x) * smoothstep(0., .12, e.y);
  // Where things touch the floor, unless nobody throws shadows.
  let contact = mix(1., textureLoad(occlusion, vec2i(i.clip.xy), 0).r, casts);
  return vec4f(0., 0., 0., (1. - (1. - clamp(gone / max(all, 1e-5), 0., 1.)) * contact) * fade * mats[objects[i.object].material].base.a);
}

// ---------------------------------------------------------------- Background
struct Full { @builtin(position) pos: vec4f, @location(0) uv: vec2f }
@vertex fn vs_full(@builtin(vertex_index) i: u32) -> Full { let q = vec2f(f32((i << 1u) & 2u), f32(i & 2u)); return Full(vec4f(q * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.), q); }
@fragment fn fs_backdrop(i: Full) -> @location(0) vec4f { return textureSampleLevel(t_base, s_base, i.uv, 0.); }
@fragment fn fs_sky(i: Full) -> @location(0) vec4f {
  let q = vec2f(i.uv.x * 2. - 1., 1. - i.uv.y * 2.);
  let a = F.inv_view_proj * vec4f(q, 1., 1.); let d = env_dir(normalize(a.xyz / a.w - F.cam.xyz));
  // The studio is only a hint of a room behind; a real panorama is shown sharp.
  let c = select(textureSampleLevel(env_spec, env_smp, d, 4.5).rgb * .8, textureSampleLevel(env_pano, env_smp, vec2f(.5 + atan2(d.x, -d.z) / (2. * PI), acos(clamp(d.y, -1., 1.)) / PI), 0.).rgb, F.env.w > .5);
  return vec4f(finish(c * F.env.x), 1.);
}

// ---------------------------------------------------------------- Editor help
struct Line { @location(0) a: vec4f, @location(1) b: vec4f, @location(2) color: vec4f }
struct LOut { @builtin(position) pos: vec4f, @location(0) @interpolate(linear) side: f32, @location(1) color: vec4f, @location(2) @interpolate(flat) half: f32 }
@vertex fn vs_line(l: Line, @builtin(vertex_index) i: u32) -> LOut {
  var a = F.view_proj * vec4f(l.a.xyz, 1.); var b = F.view_proj * vec4f(l.b.xyz, 1.);
  // Cut what is behind the eye.
  let eps = 1e-3;
  if (a.w < eps && b.w < eps) { return LOut(vec4f(0., 0., 2., 1.), 0., vec4f(0.), 0.); }
  if (a.w < eps) { a = mix(a, b, (eps - a.w) / (b.w - a.w)); } else if (b.w < eps) { b = mix(b, a, (eps - b.w) / (a.w - b.w)); }
  let size = F.opts.zw; let d = (b.xy / b.w - a.xy / a.w) * size; let n = normalize(vec2f(-d.y, d.x) + vec2f(1e-6, 0.));
  let half = l.a.w * .5 + 1.;
  let s = array<f32, 6>(-1., 1., -1., -1., 1., 1.)[i]; let e = array<f32, 6>(0., 0., 1., 1., 0., 1.)[i];
  var p = select(a, b, e > .5);
  p = vec4f(p.xy + n * s * half * 2. / size * p.w, p.z, p.w);
  return LOut(p, s * half, l.color, half);
}
@fragment fn fs_line(i: LOut) -> @location(0) vec4f { return i.color * clamp(i.half - abs(i.side), 0., 1.); }
struct GOut { @builtin(position) pos: vec4f, @location(0) world: vec3f }
@vertex fn vs_grid(@builtin(vertex_index) i: u32) -> GOut {
  let q = array<vec2f, 6>(vec2f(-1., -1.), vec2f(-1., 1.), vec2f(1., -1.), vec2f(1., -1.), vec2f(-1., 1.), vec2f(1., 1.))[i] * F.grid.z;
  let p = vec3f(q.x + F.cam.x, 0., q.y + F.cam.z);
  // A hair closer, so that a floor at the same height does not hide it in patches.
  var c = F.view_proj * vec4f(p, 1.); c.z *= 1.0004;
  return GOut(c, p);
}
fn lines(p: vec2f, fw: vec2f, cell: f32) -> f32 {
  let w = fw / cell; let d = abs(fract(p / cell - .5) - .5) / max(w, vec2f(1e-6));
  let l = clamp(1.2 - d, vec2f(0.), vec2f(1.)) * smoothstep(vec2f(.5), vec2f(.12), w);
  return max(l.x, l.y);
}
@fragment fn fs_grid(i: GOut) -> @location(0) vec4f {
  let p = i.world.xz; let fw = fwidth(p); let c = F.grid.x;
  var g = max(lines(p, fw, c) * .09 * F.grid.y, max(lines(p, fw, c * 10.) * mix(.22, .09, 1. - F.grid.y), lines(p, fw, c * 100.) * .22));
  var col = vec3f(.55);
  let ax = clamp(1.6 - abs(p.yx) / fw.yx, vec2f(0.), vec2f(1.)); // x axis lies on z = 0
  if (ax.x > 0.) { col = mix(col, vec3f(.80, .05, .06), ax.x); g = max(g, ax.x * .9); }
  if (ax.y > 0.) { col = mix(col, vec3f(.04, .16, .85), ax.y); g = max(g, ax.y * .9); }
  let far = length(i.world.xz - F.cam.xz) / F.grid.z; let v = normalize(F.cam.xyz - i.world);
  let k = g * (1. - smoothstep(.15, .95, far)) * smoothstep(0., .06, abs(v.y));
  return vec4f(col * k, k);
}
// Border around the white part of a mask.
@fragment fn fs_outline(i: Full) -> @location(0) vec4f {
  let px = 1. / vec2f(textureDimensions(t_base)); let here = textureSampleLevel(t_base, s_base, i.uv, 0.).r;
  var m = 0.;
  for (var k = 0u; k < 16u; k++) { let a = f32(k) * PI / 8.; for (var r = 1.; r < 3.; r += 1.) { m += textureSampleLevel(t_base, s_base, i.uv + vec2f(cos(a), sin(a)) * px * r, 0.).r; } }
  let k = clamp(m / 9., 0., 1.) * (1. - here);
  return vec4f(vec3f(1., .30, .02) * k, k);
}
