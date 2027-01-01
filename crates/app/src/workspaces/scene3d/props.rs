//! Everything that can be changed in the chosen object, in plain words, or in the whole scene when nothing is chosen.
use super::{
    Goal, State, apply, ask_file, edit, edit_once, go,
    looks::{Ambient, Look},
    our_picture, s, shots, start,
    templates::screen_material,
    tree, use_model, view,
};
use crate::{
    app::App,
    i18n::{number, tf},
    theme::{self, icon},
    widgets::{
        self, color,
        param::{self, AnimEdit, RowOut, Spec},
    },
};
use egui::{Align2, Color32, Rect, RichText, Ui, pos2, vec2};
use glam::Vec3;
use std::sync::Arc;
use ve_core::{anim::Animatable, *};
use ve_scene3d::ModelInfo;

/// What every row needs to read and write.
struct Cx<'a> {
    app: &'a mut App,
    st: &'a mut State,
    sc: &'a Scene3D,
    p: &'a Project,
    id: NodeId,
}
impl Cx<'_> {
    /// Changes the object. What is changed without letting go of the pointer is one step.
    fn edit(&mut self, label: &str, key: &str, f: impl FnOnce(&mut Node)) {
        let n = self.id;
        edit(self.app, self.sc.id, label, &format!("{} {key}", n.0), |x| {
            if let Some(n) = x.node_mut(n) {
                f(n);
            }
        });
    }
    fn result<T: Animatable>(
        &mut self,
        o: RowOut,
        key: &str,
        get: impl FnOnce(&mut Node) -> Option<&mut Animated<T>>,
    ) {
        let (t, rec) = (self.st.clock.time, self.st.recording());
        if let Some(e) = o.edit {
            self.edit("value", key, |n| {
                if let Some(a) = get(n) {
                    apply(&e, a, t, rec);
                }
            });
        }
        if let Some(t) = o.seek {
            super::stop(self.app, self.st);
            go(self.app, self.st, self.sc, t);
        }
    }
    /// A slider with its diamond.
    fn row<T: Animatable>(
        &mut self,
        ui: &mut Ui,
        spec: &Spec,
        a: &Animated<T>,
        channel: usize,
        key: &str,
        get: impl FnOnce(&mut Node) -> Option<&mut Animated<T>>,
    ) {
        let o = param::row(ui, spec, a, channel, self.st.clock.time, true);
        self.result(o, key, get);
    }
    fn color<T: Animatable>(
        &mut self,
        ui: &mut Ui,
        label: &str,
        a: &Animated<T>,
        key: &str,
        get: impl FnOnce(&mut Node) -> Option<&mut Animated<T>>,
    ) {
        let (t, rec) = (self.st.clock.time, self.st.recording());
        let (edits, seek) = color::row(ui, label, a, t);
        if !edits.is_empty() {
            self.edit("value", key, |n| {
                if let Some(a) = get(n) {
                    for e in &edits {
                        apply(e, a, t, rec);
                    }
                }
            });
        }
        if let Some(t) = seek {
            super::stop(self.app, self.st);
            go(self.app, self.st, self.sc, t);
        }
    }
}

/// Draws the panel of the right.
pub(super) fn show(app: &mut App, st: &mut State, ui: &mut Ui, p: &Project, sc: &Scene3D) {
    egui::ScrollArea::vertical().id_salt(("scene3d props", st.selected)).auto_shrink(false).show(ui, |ui| {
        ui.set_max_width(ui.available_width() - 8.0);
        egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 12, top: 8, bottom: 12 }).show(
            ui,
            |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                match st.selected.and_then(|n| sc.node(n)) {
                    Some(n) => object(&mut Cx { app, st, sc, p, id: n.id }, ui, n),
                    None => scene(app, st, ui, sc),
                }
            },
        );
    });
}

fn title(ui: &mut Ui, ic: &str, text: &str, extra: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(32.0);
        let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::hover());
        ui.painter().text(r.center(), Align2::CENTER_CENTER, ic, theme::regular(19.0), theme::ACCENT);
        let w = ui.available_width() - 64.0;
        let g = widgets::elide(ui, text, theme::semibold(15.0), theme::TEXT, w);
        let (r, _) = ui.allocate_exact_size(vec2(w, 24.0), egui::Sense::hover());
        ui.painter().galley(pos2(r.left() + 2.0, r.center().y - g.size().y * 0.5), g, theme::TEXT);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), extra);
    });
}
/// Button as wide as the panel.
fn wide(ui: &mut Ui, ic: &str, text: &str, tip: &str) -> egui::Response {
    let w = ui.available_width();
    ui.add(
        egui::Button::new(RichText::new(format!("{ic}  {text}")).font(theme::medium(13.0)))
            .fill(theme::RAISED)
            .min_size(vec2(w, 32.0))
            .corner_radius(8),
    )
    .on_hover_text(tip)
}
fn note(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme::TEXT_FAINT)).wrap());
}

fn object(cx: &mut Cx, ui: &mut Ui, n: &Node) {
    title(ui, tree::icon_of(n), &n.name, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if widgets::icon_button(ui, icon::TRASH, s("menu.remove")).clicked() {
            tree::remove(cx.app, cx.st, cx.sc.id, n.id);
        }
        if widgets::icon_button(
            ui,
            if n.visible { icon::EYE } else { icon::EYE_SLASH },
            s(if n.visible { "menu.hide" } else { "menu.show" }),
        )
        .clicked()
        {
            tree::toggle_visible(cx.app, cx.sc.id, n.id);
        }
    });
    match &n.kind {
        NodeKind::Shape { shape, material } => {
            if let Shape::Text { text, depth } = shape {
                text_of(cx, ui, text, *depth);
            }
            if *shape == Shape::Screen {
                screen(cx, ui, material);
            }
            if *shape == Shape::Screen {
                place(cx, ui, n, true);
            }
            material_of(cx, ui, n, std::slice::from_ref(material), None, *shape != Shape::Screen);
            if *shape != Shape::Screen {
                place(cx, ui, n, true);
            }
        }
        NodeKind::Model(m) => model(cx, ui, n, m),
        NodeKind::Light(l) => {
            light(cx, ui, l);
            place(cx, ui, n, false);
        }
        NodeKind::Camera(c) => {
            camera(cx, ui, n, c);
            place(cx, ui, n, false);
        }
        NodeKind::ShadowCatcher { opacity } => {
            note(ui, s("floor.what"));
            widgets::section(
                ui,
                "scene3d floor",
                icon::GHOST,
                s("sec.shadow"),
                true,
                |_| {},
                |ui| {
                    cx.row(
                        ui,
                        &Spec::new(s("floor.opacity"), 0.0, 1.0, 0.5).percent(),
                        opacity,
                        0,
                        "opacity",
                        |n| {
                            if let NodeKind::ShadowCatcher { opacity } = &mut n.kind {
                                Some(opacity)
                            } else {
                                None
                            }
                        },
                    )
                },
            );
            place(cx, ui, n, true);
        }
        NodeKind::Empty => {
            note(ui, s("group.what"));
            replace(cx, ui, "replace.here");
            place(cx, ui, n, true);
        }
    }
}

/// Place, turn and size.
fn place(cx: &mut Cx, ui: &mut Ui, n: &Node, size: bool) {
    place_sized(cx, ui, n, size, None);
}
/// The same. `long` is how much the longest side of a model measures in its file: then its size is given in metres.
fn place_sized(cx: &mut Cx, ui: &mut Ui, n: &Node, size: bool, long: Option<f32>) {
    widgets::section(
        ui,
        "scene3d place",
        icon::ARROWS_OUT_CARDINAL,
        s("sec.place"),
        true,
        |_| {},
        |ui| {
            let far = if size { 5.0 } else { 10.0 };
            for (i, k) in ["pos.x", "pos.y", "pos.z"].into_iter().enumerate() {
                cx.row(
                    ui,
                    &Spec::new(s(k), -far, far, 0.0).unit("m").decimals(2).hard(-1e4, 1e4),
                    &n.position,
                    i,
                    "position",
                    |n| Some(&mut n.position),
                );
            }
            if size {
                // The same factor for the three sides, whatever they are.
                let k = long.unwrap_or(1.0);
                let one = Animated {
                    base: n.scale.base.x * k,
                    keys: n
                        .scale
                        .keys
                        .iter()
                        .map(|x| Keyframe { t: x.t, value: x.value.x * k, interp: x.interp })
                        .collect(),
                };
                let spec = if long.is_some() {
                    Spec::new(s("size"), 0.1, 10.0, 1.6).unit("m").decimals(2)
                } else {
                    Spec::new(s("size"), 0.01, 4.0, 1.0).percent()
                };
                let o = param::row(ui, &spec.log(true).hard(0.0001, 1e4), &one, 0, cx.st.clock.time, true);
                if let Some(AnimEdit::Set { value, .. }) = o.edit {
                    let value = value / k;
                    let (t, rec) = (cx.st.clock.time, cx.st.recording());
                    cx.edit("size", "scale", |n| {
                        let v = n.scale.at(t);
                        let v = if v.x.abs() > 1e-9 { v * (value / v.x) } else { Vec3::splat(value) };
                        super::set(&mut n.scale, t, v, rec);
                    });
                } else {
                    cx.result(o, "scale", |n| Some(&mut n.scale));
                }
            }
            for (i, k) in [(1, "turn.y"), (0, "turn.x"), (2, "turn.z")] {
                cx.row(
                    ui,
                    &Spec::new(s(k), -180.0, 180.0, 0.0).unit("°").decimals(0).hard(-1e5, 1e5),
                    &n.rotation,
                    i,
                    "rotation",
                    |n| Some(&mut n.rotation),
                );
            }
            if size {
                fine(ui, "scene3d place fine", |ui| {
                    for (i, k) in ["size.x", "size.y", "size.z"].into_iter().enumerate() {
                        cx.row(
                            ui,
                            &Spec::new(s(k), 0.01, 4.0, 1.0).percent().log(true).hard(0.0001, 1e4),
                            &n.scale,
                            i,
                            "scale",
                            |n| Some(&mut n.scale),
                        );
                    }
                });
            }
        },
    );
}
/// Details that are not needed every day.
fn fine(ui: &mut Ui, id: &str, body: impl FnOnce(&mut Ui)) {
    let key = egui::Id::unique(("fine", id));
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    let b = ui.add(
        egui::Button::new(
            RichText::new(format!(
                "{}  {}",
                if open { icon::CARET_DOWN } else { icon::CARET_RIGHT },
                s("fine")
            ))
            .font(theme::medium(12.5))
            .color(theme::TEXT_DIM),
        )
        .fill(Color32::TRANSPARENT),
    );
    if b.clicked() {
        open ^= true;
        ui.data_mut(|d| d.insert_temp(key, open));
    }
    if open {
        ui.push_id(id, body);
    }
}

fn text_of(cx: &mut Cx, ui: &mut Ui, text: &str, depth: f32) {
    widgets::section(
        ui,
        "scene3d text",
        icon::TEXT_T,
        s("sec.text"),
        true,
        |_| {},
        |ui| {
            let mut v = text.to_owned();
            let w = ui.available_width();
            if ui
                .add(
                    egui::TextEdit::multiline(&mut v)
                        .desired_rows(2)
                        .desired_width(w)
                        .font(theme::medium(15.0))
                        .margin(egui::Margin::symmetric(9, 7)),
                )
                .changed()
            {
                cx.edit("text", "text", |n| {
                    if let NodeKind::Shape { shape: Shape::Text { text, .. }, .. } = &mut n.kind {
                        *text = v;
                    }
                });
            }
            let mut d = depth;
            if param::slider(
                ui,
                &Spec::new(s("text.depth"), 0.01, 1.0, 0.25).percent().hard(0.0, 5.0),
                &mut d,
            ) {
                cx.edit("value", "depth", |n| {
                    if let NodeKind::Shape { shape: Shape::Text { depth, .. }, .. } = &mut n.kind {
                        *depth = d;
                    }
                });
            }
        },
    );
}

/// What a screen shows.
fn screen(cx: &mut Cx, ui: &mut Ui, m: &Material) {
    widgets::section(
        ui,
        "scene3d screen",
        icon::MONITOR_PLAY,
        s("sec.screen"),
        true,
        |_| {},
        |ui| {
            picture_row(cx, ui, m, 0, &[]);
            if let Some(TextureRef::Video { media, offset }) = m.base_texture {
                let len = cx.p.media(media).map_or(10.0, |m| m.info.duration.secs()).max(0.1) as f32;
                let mut v = offset.secs() as f32;
                if param::slider(
                    ui,
                    &Spec::new(s("screen.offset"), 0.0, len, 0.0).unit("s").decimals(1),
                    &mut v,
                ) {
                    cx.edit("value", "offset", |n| {
                        with_material(n, 0, &[], |m| {
                            if let Some(TextureRef::Video { offset, .. }) = &mut m.base_texture {
                                *offset = Time::from_secs(v as f64);
                            }
                        })
                    });
                }
            }
        },
    );
}

/// Changes a material of an object. In models, the one of the file is copied the first time.
fn with_material(n: &mut Node, i: usize, file: &[Material], f: impl FnOnce(&mut Material)) {
    if let Some(m) = material_mut(n, i, file) {
        f(m);
    }
}
fn material_mut<'a>(n: &'a mut Node, i: usize, file: &[Material]) -> Option<&'a mut Material> {
    match &mut n.kind {
        NodeKind::Shape { material, .. } => Some(material),
        NodeKind::Model(m) => {
            Some(m.materials.entry(i).or_insert_with(|| file.get(i).cloned().unwrap_or_default()))
        }
        _ => None,
    }
}
/// Puts a picture or a video on a material.
pub(super) fn set_picture(
    app: &mut App,
    st: &State,
    scene: SceneId,
    node: NodeId,
    i: usize,
    (id, kind): (MediaId, MediaKind),
) {
    let file = materials_of(app, st, scene, node);
    edit_once(app, scene, "picture", |x| {
        if let Some(n) = x.node_mut(node) {
            let is_screen = matches!(n.kind, NodeKind::Shape { shape: Shape::Screen, .. });
            with_material(n, i, &file, |m| {
                m.base_texture = screen_material(Some((id, kind))).base_texture;
                m.painted = None;
                // The colour multiplies the picture.
                if is_screen {
                    m.unlit = true;
                    m.base_color = [1.0; 4].into();
                } else if !m.base_color.is_animated() {
                    m.base_color = [1.0, 1.0, 1.0, m.base_color.base[3]].into();
                }
            });
        }
    });
}
/// Materials as they are in the file of a model. Empty for shapes.
fn materials_of(app: &App, st: &State, scene: SceneId, node: NodeId) -> Vec<Material> {
    let p = app.editor.project();
    let Some(NodeKind::Model(m)) = p.scene(scene).and_then(|x| x.node(node)).map(|n| &n.kind) else {
        return vec![];
    };
    p.media(m.media)
        .and_then(|m| st.models.get(&m.path)?.get()?.as_ref().ok())
        .map(|i| i.materials.clone())
        .unwrap_or_default()
}

/// Picture over the colour: which one is now, and the others there are.
fn picture_row(cx: &mut Cx, ui: &mut Ui, m: &Material, i: usize, file: &[Material]) {
    let now = match m.base_texture {
        Some(TextureRef::Image(x) | TextureRef::Video { media: x, .. }) => cx.p.media(x),
        _ => None,
    };
    let name = match (&m.base_texture, now) {
        (_, Some(x)) => x.name.clone(),
        (Some(TextureRef::Embedded(_)), _) => s("picture.file").into(),
        (Some(_), None) => s("picture.lost").into(),
        (None, _) => s("picture.none").into(),
    };
    widgets::field(ui, s("picture"), |ui| {
        let h = 40.0;
        if let Some(x) = now
            && matches!(x.kind, MediaKind::Image | MediaKind::Video)
            && let Some(t) = cx.app.pictures.thumb(ui.ctx(), &mut cx.app.engine, x.id, Time::ZERO, 90)
        {
            let k = t.aspect_ratio().clamp(0.5, 1.8);
            let (r, _) = ui.allocate_exact_size(vec2(h * k, h), egui::Sense::hover());
            egui::Image::new(&t).corner_radius(5).paint_at(ui, r);
        }
        let w = ui.available_width();
        let b = ui
            .add(
                egui::Button::new(RichText::new(&name).size(13.0))
                    .right_text(RichText::new(icon::CARET_DOWN).size(13.0).color(theme::TEXT_DIM))
                    .truncate()
                    .fill(theme::RAISED)
                    .min_size(vec2(w, 30.0))
                    .corner_radius(7),
            )
            .on_hover_text(s("picture.tip"));
        widgets::popup(&b, |ui| {
            ui.set_max_width(280.0);
            if widgets::menu_item(ui, icon::FOLDER_OPEN, s("picture.search"), "").clicked() {
                ask_file(cx.st, ui.ctx(), Goal::Texture(cx.sc.id, cx.id, i));
                ui.close();
            }
            if m.base_texture.is_some() && widgets::menu_item(ui, icon::X, s("picture.remove"), "").clicked()
            {
                cx.edit("picture", "picture", |n| with_material(n, i, file, |m| m.base_texture = None));
                ui.close();
            }
            let list: Vec<&MediaItem> = cx
                .p
                .media
                .iter()
                .filter(|m| m.kind == MediaKind::Image || (m.kind == MediaKind::Video && m.info.has_video))
                .collect();
            if list.is_empty() {
                return;
            }
            ui.separator();
            egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                for x in list {
                    let b = egui::Button::new(
                        RichText::new(format!(
                            "{}   {}",
                            if x.kind == MediaKind::Video { icon::FILM_STRIP } else { icon::IMAGE },
                            x.name
                        ))
                        .size(13.0),
                    )
                    .truncate()
                    .fill(Color32::TRANSPARENT)
                    .min_size(vec2(260.0, 28.0));
                    if ui.add(b).clicked() {
                        set_picture(cx.app, cx.st, cx.sc.id, cx.id, i, (x.id, x.kind));
                        ui.close();
                    }
                }
            });
        });
    });
}

/// Colour and finish. `file` are the materials as they came, for models.
fn material_of(
    cx: &mut Cx,
    ui: &mut Ui,
    n: &Node,
    all: &[Material],
    file: Option<&Arc<ModelInfo>>,
    open: bool,
) {
    if all.is_empty() {
        return;
    }
    let i = cx.st.material.min(all.len() - 1);
    let m = &all[i];
    let base: &[Material] = file.map_or(&[], |f| &f.materials);
    widgets::section(
        ui,
        "scene3d material",
        icon::PAINT_BUCKET,
        s("sec.material"),
        open,
        |_| {},
        |ui| {
            if all.len() > 1 {
                let names: Vec<String> = all
                    .iter()
                    .enumerate()
                    .map(|(i, m)| {
                        if m.name.is_empty() {
                            tf("scene3d.material.part", &[("n", &(i + 1).to_string())])
                        } else {
                            m.name.clone()
                        }
                    })
                    .collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                if let Some(x) = widgets::field(ui, s("material.which"), |ui| {
                    widgets::combo(ui, "scene3d part", i, &names)
                }) {
                    cx.st.material = x;
                }
            }
            // Names that everybody knows, with their picture.
            let cols = 4;
            let w = ((ui.available_width() - 6.0 * (cols as f32 - 1.0)) / cols as f32).floor();
            let dir = shots::cache(&cx.app.config);
            egui::Grid::new("looks").spacing(vec2(6.0, 6.0)).min_col_width(w).show(ui, |ui| {
                for (k, l) in Look::ALL.into_iter().enumerate() {
                    let (resp, pic) =
                        widgets::tile(ui, vec2(w, w * 0.78 + 24.0), l.name(), m.name == l.name());
                    if let Some(t) =
                        cx.st.shots.get(cx.app, ui.ctx(), &format!("look {l:?}"), (150, 124), || {
                            shots::ball(l.material(None), &dir, l)
                        })
                    {
                        tree::picture(ui, pic, t);
                    }
                    if resp.on_hover_text(tf("scene3d.look.tip", &[("name", l.name())])).clicked() {
                        dress(cx, l, i, base);
                    }
                    if (k + 1) % cols == 0 {
                        ui.end_row();
                    }
                }
            });
            ui.add_space(4.0);
            if m.painted.is_none() {
                cx.color(ui, s("material.color"), &m.base_color, "color", |n| {
                    material_mut(n, i, base).map(|m| &mut m.base_color)
                });
            }
            if m.painted.is_none() && !matches!(n.kind, NodeKind::Shape { shape: Shape::Screen, .. }) {
                picture_row(cx, ui, m, i, base);
            }
            if m.painted.is_some() {
                note(ui, s("material.painted"));
                if wide(ui, icon::ERASER, s("material.unpaint"), s("material.unpaint.tip")).clicked() {
                    edit_once(cx.app, cx.sc.id, "unpaint", |x| {
                        if let Some(m) = x.node_mut(cx.id).and_then(|n| material_mut(n, i, base)) {
                            m.painted = None;
                        }
                    });
                }
            }
            let can = file.is_none_or(|f| f.has_uv);
            ui.add_enabled_ui(can, |ui| {
                if wide(ui, icon::PAINT_BRUSH, s("material.paint"), s("material.paint.tip"))
                    .on_disabled_hover_text(s("material.paint.no_uv"))
                    .clicked()
                {
                    crate::workspaces::texture::open(cx.app, cx.sc.id, cx.id, i);
                }
            });
            fine(ui, "scene3d material fine", |ui| {
                cx.row(
                    ui,
                    &Spec::new(s("material.metal"), 0.0, 1.0, 0.0).percent(),
                    &m.metallic,
                    0,
                    "metal",
                    |n| material_mut(n, i, base).map(|m| &mut m.metallic),
                );
                cx.row(
                    ui,
                    &Spec::new(s("material.rough"), 0.0, 1.0, 0.5).percent(),
                    &m.roughness,
                    0,
                    "rough",
                    |n| material_mut(n, i, base).map(|m| &mut m.roughness),
                );
                cx.color(ui, s("material.glow"), &m.emissive, "glow", |n| {
                    material_mut(n, i, base).map(|m| &mut m.emissive)
                });
                cx.row(
                    ui,
                    &Spec::new(s("material.glow_power"), 0.0, 10.0, 1.0).decimals(1).hard(0.0, 100.0),
                    &m.emissive_strength,
                    0,
                    "glow power",
                    |n| material_mut(n, i, base).map(|m| &mut m.emissive_strength),
                );
                cx.row(
                    ui,
                    &Spec::new(s("material.opacity"), 0.0, 1.0, 1.0).percent(),
                    &m.base_color,
                    3,
                    "color",
                    |n| material_mut(n, i, base).map(|m| &mut m.base_color),
                );
                let mut uv = m.uv_scale;
                if param::slider(
                    ui,
                    &Spec::new(s("material.repeat"), 0.1, 10.0, 1.0)
                        .unit("×")
                        .decimals(1)
                        .log(true)
                        .hard(0.01, 200.0),
                    &mut uv,
                ) {
                    cx.edit("value", "uv", |n| with_material(n, i, base, |m| m.uv_scale = uv));
                }
                if widgets::switch(ui, s("material.unlit"), m.unlit)
                    .on_hover_text(s("material.unlit.tip"))
                    .clicked()
                {
                    let v = !m.unlit;
                    cx.edit("value", "unlit", |n| with_material(n, i, base, |m| m.unlit = v));
                }
                if widgets::switch(ui, s("material.sides"), m.double_sided)
                    .on_hover_text(s("material.sides.tip"))
                    .clicked()
                {
                    let v = !m.double_sided;
                    cx.edit("value", "sides", |n| with_material(n, i, base, |m| m.double_sided = v));
                }
            });
            if let NodeKind::Model(x) = &n.kind
                && x.materials.contains_key(&i)
                && wide(ui, icon::ARROW_COUNTER_CLOCKWISE, s("material.original"), s("material.original.tip"))
                    .clicked()
            {
                cx.edit("material", "original", |n| {
                    if let NodeKind::Model(m) = &mut n.kind {
                        m.materials.remove(&i);
                    }
                });
            }
        },
    );
}
/// Gives a ready-made material. What was painted by hand stays.
fn dress(cx: &mut Cx, l: Look, i: usize, base: &[Material]) {
    // The picture of wood or marble becomes one more of the project, so that it travels with it.
    let media = l.picture().and_then(|name| {
        if let Some(m) =
            cx.app.editor.project().media.iter().find(|m| m.path.file_name().is_some_and(|f| f == name))
        {
            return Some((m.id, None));
        }
        let path = our_picture(cx.app, name)?;
        let id = MediaId::new();
        let info = MediaInfo { width: 768, height: 768, ..Default::default() };
        Some((
            id,
            Some(MediaItem { id, name: l.name().into(), path, kind: MediaKind::Image, info, proxy: None }),
        ))
    });
    let (scene, node) = (cx.sc.id, cx.id);
    cx.app.edit("scene3d.undo.material", |p| {
        let id = media.map(|(id, new)| {
            p.media.extend(new);
            id
        });
        if let Some(m) =
            p.scene_mut(scene).and_then(|x| x.node_mut(node)).and_then(|n| material_mut(n, i, base))
        {
            let keep = (m.painted, m.uv_scale, m.normal_texture.take());
            *m = l.material(id);
            (m.painted, m.uv_scale, m.normal_texture) = keep;
        }
    });
}

/// Puts a model of the person where a shape or a group is.
fn replace(cx: &mut Cx, ui: &mut Ui, text: &str) {
    let b = wide(ui, icon::SWAP, s(text), s("replace.tip"));
    let goal = Goal::Replace(cx.sc.id, cx.id);
    if !cx.p.media.iter().any(|m| m.kind == MediaKind::Model) {
        if b.clicked() {
            ask_file(cx.st, ui.ctx(), goal);
        }
        return;
    }
    widgets::popup(&b, |ui| {
        ui.set_max_width(280.0);
        if widgets::menu_item(ui, icon::FOLDER_OPEN, s("add.import"), "").clicked() {
            ask_file(cx.st, ui.ctx(), goal);
            ui.close();
        }
        for m in cx.p.media.iter().filter(|m| m.kind == MediaKind::Model) {
            if widgets::menu_item(ui, icon::CUBE_FOCUS, &m.name, "").clicked() {
                if matches!(cx.st.model(cx.app, Some(ui.ctx()), &m.path), Some(Ok(_))) {
                    use_model(cx.app, cx.st, m.id, goal);
                } else {
                    cx.st.waiting.push((m.path.clone(), goal));
                }
                ui.close();
            }
        }
    });
}

fn model(cx: &mut Cx, ui: &mut Ui, n: &Node, m: &ModelNode) {
    let Some(item) = cx.p.media(m.media) else {
        note(ui, s("model.lost"));
        replace(cx, ui, "replace.other");
        place(cx, ui, n, true);
        return;
    };
    let info = match cx.st.model(cx.app, Some(ui.ctx()), &item.path) {
        None => {
            note(ui, s("view.loading"));
            None
        }
        Some(Err(e)) => {
            let e = e.clone();
            note(ui, &format!("{}\n{e}", s("model.broken")));
            None
        }
        Some(Ok(i)) => Some(i.clone()),
    };
    if let Some(i) = &info {
        widgets::section(
            ui,
            "scene3d moves",
            icon::PERSON_SIMPLE_RUN,
            s("sec.moves"),
            true,
            |_| {},
            |ui| {
                if i.animations.is_empty() {
                    note(ui, s("moves.none"));
                    return;
                }
                let names: Vec<String> = std::iter::once(s("moves.still").to_owned())
                    .chain(i.animations.iter().enumerate().map(|(k, (a, d))| {
                        format!(
                            "{}   ({} s)",
                            if a.is_empty() {
                                tf("scene3d.moves.n", &[("n", &(k + 1).to_string())])
                            } else {
                                a.clone()
                            },
                            number(d.secs(), 1)
                        )
                    }))
                    .collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let now = m.animation.as_ref().map_or(0, |a| a.index + 1);
                if let Some(k) = widgets::field(ui, s("moves.which"), |ui| {
                    widgets::combo(ui, "scene3d animation", now, &names)
                }) {
                    cx.edit("moves", "moves", |n| {
                        if let NodeKind::Model(m) = &mut n.kind {
                            m.animation = k.checked_sub(1).map(|index| ModelAnimation {
                                index,
                                ..m.animation.clone().unwrap_or(ModelAnimation {
                                    index,
                                    speed: 1.0,
                                    offset: Time::ZERO,
                                    looped: true,
                                })
                            });
                        }
                    });
                }
                let Some(a) = &m.animation else { return };
                let with = |cx: &mut Cx, f: &dyn Fn(&mut ModelAnimation)| {
                    cx.edit("moves", "moves value", |n| {
                        if let NodeKind::Model(ModelNode { animation: Some(a), .. }) = &mut n.kind {
                            f(a);
                        }
                    })
                };
                let (mut v, mut o) = (a.speed, a.offset.secs() as f32);
                if param::slider(
                    ui,
                    &Spec::new(s("moves.speed"), 0.1, 4.0, 1.0).percent().log(true).hard(0.0, 100.0),
                    &mut v,
                ) {
                    with(cx, &|a| a.speed = v);
                }
                if widgets::switch(ui, s("moves.loop"), a.looped).clicked() {
                    with(cx, &|a| a.looped ^= true);
                }
                let len = i.animations.get(a.index).map_or(1.0, |x| x.1.secs() as f32).max(0.1);
                fine(ui, "scene3d moves fine", |ui| {
                    if param::slider(
                        ui,
                        &Spec::new(s("moves.offset"), 0.0, len, 0.0).unit("s").decimals(2).hard(-1e4, 1e4),
                        &mut o,
                    ) {
                        with(cx, &|a| a.offset = Time::from_secs(o as f64));
                    }
                });
            },
        );
    }
    if let Some(i) = &info {
        let all: Vec<Material> =
            i.materials.iter().enumerate().map(|(k, x)| m.materials.get(&k).unwrap_or(x).clone()).collect();
        material_of(cx, ui, n, &all, Some(i), true);
    }
    place_sized(
        cx,
        ui,
        n,
        true,
        info.as_ref().map(|i| i.size.max_element()).filter(|v| *v > 0.0 && v.is_finite()),
    );
    ui.add_space(6.0);
    replace(cx, ui, "replace.other");
    if let Some(i) = &info {
        note(ui, &tf("scene3d.model.about", &[("name", &item.name), ("n", &number(i.triangles as f64, 0))]));
        for w in &i.warnings {
            ui.add(
                egui::Label::new(
                    RichText::new(format!("{}  {w}", icon::WARNING)).size(12.0).color(theme::KEY),
                )
                .wrap(),
            );
        }
    }
}

fn light(cx: &mut Cx, ui: &mut Ui, l: &Light) {
    fn of(n: &mut Node) -> Option<&mut Light> {
        if let NodeKind::Light(l) = &mut n.kind { Some(l) } else { None }
    }
    widgets::section(
        ui,
        "scene3d light",
        icon::LIGHTBULB,
        s("sec.light"),
        true,
        |_| {},
        |ui| {
            if let Some(k) = widgets::segmented(
                ui,
                l.kind,
                &[
                    (LightKind::Directional, s("node.sun"), s("thing.sun.hint")),
                    (LightKind::Point, s("node.bulb"), s("thing.bulb.hint")),
                    (LightKind::Spot, s("node.spot"), s("thing.spot.hint")),
                ],
            ) {
                cx.edit("light", "kind", |n| {
                    if let Some(l) = of(n) {
                        l.kind = k;
                    }
                });
            }
            ui.add_space(4.0);
            cx.color(ui, s("light.color"), &l.color, "light color", |n| of(n).map(|l| &mut l.color));
            let max = if l.kind == LightKind::Directional { 5.0 } else { 30.0 };
            cx.row(
                ui,
                &Spec::new(s("light.power"), 0.0, max, 1.0).decimals(1).log(true).hard(0.0, 1000.0),
                &l.intensity,
                0,
                "light power",
                |n| of(n).map(|l| &mut l.intensity),
            );
            if l.kind == LightKind::Spot {
                let (mut a, mut b) = (l.angle, l.softness);
                if param::slider(
                    ui,
                    &Spec::new(s("light.angle"), 5.0, 150.0, 45.0).unit("°").decimals(0).hard(1.0, 175.0),
                    &mut a,
                ) {
                    cx.edit("value", "angle", |n| {
                        if let Some(l) = of(n) {
                            l.angle = a;
                        }
                    });
                }
                if param::slider(ui, &Spec::new(s("light.soft"), 0.0, 1.0, 0.3).percent(), &mut b) {
                    cx.edit("value", "soft", |n| {
                        if let Some(l) = of(n) {
                            l.softness = b;
                        }
                    });
                }
            }
            if widgets::switch(ui, s("light.shadows"), l.shadows).clicked() {
                cx.edit("light", "shadows", |n| {
                    if let Some(l) = of(n) {
                        l.shadows ^= true;
                    }
                });
            }
            if l.kind == LightKind::Directional {
                note(ui, s("light.sun_note"));
            }
        },
    );
}

fn camera(cx: &mut Cx, ui: &mut Ui, n: &Node, c: &Camera) {
    fn of(n: &mut Node) -> Option<&mut Camera> {
        if let NodeKind::Camera(c) = &mut n.kind { Some(c) } else { None }
    }
    let active = cx.sc.camera == Some(n.id);
    if active {
        note(ui, s("camera.active"));
    } else if wide(ui, icon::VIDEO_CAMERA, s("camera.activate"), s("camera.activate.tip")).clicked() {
        let id = n.id;
        edit_once(cx.app, cx.sc.id, "camera", |x| x.camera = Some(id));
        cx.st.view.free = false;
    }
    if cx.st.view.free {
        if wide(ui, icon::CROSSHAIR, s("camera.use_view"), s("camera.use_view.tip")).clicked() {
            view::use_view(cx.app, cx.st, cx.sc, n.id);
        }
    } else {
        note(ui, s("camera.how"));
    }
    widgets::section(
        ui,
        "scene3d camera",
        icon::VIDEO_CAMERA,
        s("sec.camera"),
        true,
        |_| {},
        |ui| {
            cx.row(
                ui,
                &Spec::new(s("camera.fov"), 10.0, 100.0, 40.0).unit("°").decimals(0).hard(1.0, 170.0),
                &c.fov,
                0,
                "fov",
                |n| of(n).map(|c| &mut c.fov),
            );
            note(ui, s("camera.fov.note"));
            let things: Vec<&Node> = cx
                .sc
                .nodes
                .iter()
                .filter(|x| {
                    x.id != n.id && !matches!(x.kind, NodeKind::Camera(_) | NodeKind::ShadowCatcher { .. })
                })
                .collect();
            let names: Vec<&str> = std::iter::once(s("camera.look.free"))
                .chain(things.iter().map(|n| n.name.as_str()))
                .collect();
            let now = c.look_at.and_then(|l| things.iter().position(|x| x.id == l)).map_or(0, |i| i + 1);
            if let Some(i) =
                widgets::field(ui, s("camera.look"), |ui| widgets::combo(ui, "scene3d look", now, &names))
            {
                let v = i.checked_sub(1).and_then(|i| things.get(i)).map(|n| n.id);
                cx.edit("camera", "look", |n| {
                    if let Some(c) = of(n) {
                        c.look_at = v;
                    }
                });
            }
        },
    );
}

/// The whole scene: its light, what is behind, and how long it lasts.
fn scene(app: &mut App, st: &mut State, ui: &mut Ui, sc: &Scene3D) {
    let id = sc.id;
    let e = &sc.environment;
    let t = st.clock.time;
    title(ui, icon::CUBE_TRANSPARENT, s("scene.title"), |_| {});
    note(ui, s("scene.hint"));
    ui.add_space(2.0);
    widgets::section(
        ui,
        "scene3d ambient",
        icon::CLOUD_SUN,
        s("sec.ambient"),
        true,
        |_| {},
        |ui| {
            let now = Ambient::of(e);
            let w = ((ui.available_width() - 6.0) * 0.5).floor();
            egui::Grid::new("ambients").spacing(vec2(6.0, 6.0)).min_col_width(w).show(ui, |ui| {
                for (k, a) in Ambient::ALL.into_iter().enumerate() {
                    let (resp, pic) = widgets::tile(ui, vec2(w, w * 0.46 + 24.0), a.name(), now == Some(a));
                    match st.workshop.sky(ui.ctx(), a) {
                        Some(x) => {
                            let u = (pic.aspect_ratio() / (176.0 / 96.0)).recip() * 0.5;
                            ui.painter().image(
                                x,
                                pic,
                                Rect::from_min_max(pos2(0.0, 0.5 - u.min(0.5)), pos2(1.0, 0.5 + u.min(0.5))),
                                Color32::WHITE,
                            );
                        }
                        None if a == Ambient::Studio => {
                            start::gradient(
                                ui.painter(),
                                pic,
                                Color32::from_rgb(0x8D, 0x93, 0xA0),
                                Color32::from_rgb(0xD9, 0xDB, 0xE0),
                            );
                            for x in [0.26, 0.74] {
                                let r = Rect::from_center_size(
                                    pos2(pic.left() + pic.width() * x, pic.top() + pic.height() * 0.38),
                                    vec2(pic.width() * 0.22, pic.height() * 0.42),
                                );
                                ui.painter().rect_filled(r.expand(3.0), 6.0, Color32::from_white_alpha(70));
                                ui.painter().rect_filled(r, 4.0, Color32::WHITE);
                            }
                        }
                        None => {}
                    }
                    if resp.clicked() {
                        let path = a.file().and_then(|f| our_picture(app, f));
                        if a == Ambient::Studio || path.is_some() {
                            edit_once(app, id, "ambient", |x| a.apply(x, path));
                        }
                    }
                    if k % 2 == 1 {
                        ui.end_row();
                    }
                }
            });
            ui.add_space(2.0);
            let o = param::row(
                ui,
                &Spec::new(s("ambient.power"), 0.0, 3.0, 1.0).percent().hard(0.0, 20.0),
                &e.intensity,
                0,
                t,
                false,
            );
            if let Some(x) = o.edit {
                edit(app, id, "ambient", "ambient power", |s| x.apply(&mut s.environment.intensity, t));
            }
            fine(ui, "scene3d ambient fine", |ui| {
                let mut r = e.rotation;
                if e.hdri.is_some()
                    && param::slider(
                        ui,
                        &Spec::new(s("ambient.turn"), -180.0, 180.0, 0.0).unit("°").decimals(0),
                        &mut r,
                    )
                {
                    edit(app, id, "ambient", "ambient turn", |x| x.environment.rotation = r);
                }
                let o = param::row(
                    ui,
                    &Spec::new(s("ambient.exposure"), -3.0, 3.0, 0.0).decimals(1).hard(-10.0, 10.0),
                    &e.exposure,
                    0,
                    t,
                    false,
                );
                if let Some(x) = o.edit {
                    edit(app, id, "ambient", "exposure", |s| x.apply(&mut s.environment.exposure, t));
                }
                if widgets::switch(ui, s("ambient.film"), e.tonemap)
                    .on_hover_text(s("ambient.film.tip"))
                    .clicked()
                {
                    edit_once(app, id, "ambient", |x| x.environment.tonemap ^= true);
                }
                if wide(ui, icon::GLOBE, s("sky.own"), s("sky.own.tip")).clicked() {
                    ask_file(st, ui.ctx(), Goal::Sky(id));
                }
            });
        },
    );
    widgets::section(
        ui,
        "scene3d behind",
        icon::IMAGE,
        s("sec.behind"),
        true,
        |_| {},
        |ui| {
            let now = if e.visible {
                2
            } else if e.background.is_some() {
                1
            } else {
                0
            };
            if let Some(v) = widgets::segmented(
                ui,
                now,
                &[
                    (0, s("behind.video"), s("behind.video.tip")),
                    (1, s("behind.color"), s("behind.color.tip")),
                    (2, s("behind.sky"), s("behind.sky.tip")),
                ],
            ) {
                edit_once(app, id, "behind", |x| {
                    x.environment.visible = v == 2;
                    x.environment.background = (v == 1).then_some([0.12, 0.14, 0.2]);
                });
            }
            if let (false, Some(mut c)) = (e.visible, e.background) {
                ui.add_space(4.0);
                if widgets::field(ui, s("material.color"), |ui| color::swatch3(ui, &mut c)) {
                    edit(app, id, "behind", "behind", |x| x.environment.background = Some(c));
                }
            }
        },
    );
    widgets::section(
        ui,
        "scene3d length",
        icon::CLOCK,
        s("sec.length"),
        true,
        |_| {},
        |ui| {
            let mut d = sc.duration.secs() as f32;
            if param::slider(
                ui,
                &Spec::new(s("length"), 1.0, 30.0, 5.0).unit("s").decimals(1).log(true).hard(0.1, 3600.0),
                &mut d,
            ) {
                app.edit_merged("scene3d.undo.length", "scene3d length", |p| {
                    tree::set_duration(p, id, Time::from_secs(d as f64))
                });
            }
            note(ui, s("length.note"));
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_material_of_a_file_is_copied_the_first_time() {
        let file = [Material { name: "piel".into(), uv_scale: 3.0, ..Default::default() }];
        let mut n = Node::new(
            "n",
            NodeKind::Model(ModelNode { media: MediaId(1), animation: None, materials: Default::default() }),
        );
        with_material(&mut n, 0, &file, |m| m.unlit = true);
        let NodeKind::Model(m) = &n.kind else { unreachable!() };
        assert_eq!(
            (m.materials[&0].name.as_str(), m.materials[&0].uv_scale, m.materials[&0].unlit),
            ("piel", 3.0, true)
        );
        with_material(&mut n, 7, &file, |m| m.unlit = true);
        let mut g = Node::new("g", NodeKind::Empty);
        with_material(&mut g, 0, &file, |_| panic!("a group has no material"));
    }
}
