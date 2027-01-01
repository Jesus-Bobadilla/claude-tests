// Letters from an atlas, and the box behind them.
struct U {
  /// Target size.
  size: vec4f,
  /// Premultiplied linear. Letters: fill colour. Box: its colour.
  color: vec4f,
  /// Box: centre and half size in pixels.
  rect: vec4f,
  /// Box: radius. Letters: 0 draws outlines, 1 draws fills.
  misc: vec4f,
}
@group(0) @binding(0) var<uniform> u: U;
struct Glyph { @builtin(position) pos: vec4f, @location(0) uv: vec2f, @location(1) @interpolate(flat) info: vec2f }

// `data`, per letter: [x, y, w, h in pixels] [x, y, w, h in the atlas] [opacity, is colour, _, _].
@vertex fn vs_glyph(@builtin(vertex_index) v: u32, @builtin(instance_index) i: u32) -> Glyph {
  let c = vec2f(f32(v & 1u), f32(v >> 1u));
  let d = data[i * 3u]; let s = data[i * 3u + 1u]; let m = data[i * 3u + 2u];
  return Glyph(vec4f((d.xy + d.zw * c) / u.size.xy * vec2f(2., -2.) + vec2f(-1., 1.), 0., 1.), s.xy + s.zw * c, m.xy);
}
@fragment fn fs_glyph(g: Glyph) -> @location(0) vec4f {
  let c = at(t0, g.uv);
  if (g.info.y > .5) {
    // Colour letters have no outline. The atlas holds them premultiplied and encoded.
    if (u.misc.x < .5) { return vec4f(0.); }
    return vec4f(dec(c.rgb), c.a) * g.info.x * u.misc.y;
  }
  return u.color * select(c.g, c.r, u.misc.x > .5) * g.info.x;
}
@fragment fn fs_box(@builtin(position) f: vec4f) -> @location(0) vec4f {
  return u.color * clamp(.5 - sd_box(f.xy - u.rect.xy, u.rect.zw, u.misc.x), 0., 1.);
}
