//! Left panel: the user's files and everything ready to be added.
use crate::{
    app::App,
    i18n::{t, tf},
    library::{self, Element, Item},
    picker::{Purpose, Request},
    shortcuts::Command,
    theme::{self, Kind, icon},
    widgets,
};
use egui::{
    Align2, Color32, DragAndDrop, Rect, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    pos2, vec2,
};
use std::collections::HashSet;
use ve_core::{effects::Category, *};

/// What the panel shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Tab {
    #[default]
    Media,
    Text,
    Transitions,
    Effects,
    Elements,
}
impl Tab {
    /// From top to bottom.
    pub const ALL: [Tab; 5] = [Tab::Media, Tab::Text, Tab::Transitions, Tab::Effects, Tab::Elements];
    /// Visible name.
    pub fn name(self) -> &'static str {
        t(match self {
            Tab::Media => "tab.media",
            Tab::Text => "tab.text",
            Tab::Transitions => "tab.transitions",
            Tab::Effects => "tab.effects",
            Tab::Elements => "tab.elements",
        })
    }
    fn icon(self) -> &'static str {
        match self {
            Tab::Media => icon::FOLDER_SIMPLE,
            Tab::Text => icon::TEXT_T,
            Tab::Transitions => icon::SWAP,
            Tab::Effects => icon::MAGIC_WAND,
            Tab::Elements => icon::SHAPES,
        }
    }
}

/// State of the panel.
#[derive(Default)]
pub struct State {
    pub tab: Tab,
    filter: Option<MediaKind>,
    search: String,
    renaming: Option<(MediaId, String)>,
    /// Files that are not where they should be, and when that was checked.
    missing: HashSet<MediaId>,
    checked: Option<(u64, f64)>,
}
impl State {
    /// Whether the file of an item was not found last time.
    pub fn is_missing(&self, id: MediaId) -> bool {
        self.missing.contains(&id)
    }
}

const RAIL: f32 = 78.0;

/// Draws the panel.
pub fn show(app: &mut App, ui: &mut Ui) {
    let r = ui.available_rect_before_wrap();
    let rail = Rect::from_min_size(r.min, vec2(RAIL, r.height()));
    ui.painter().vline(rail.right(), r.y_range(), Stroke::new(1.0, theme::BORDER));
    for (i, tab) in Tab::ALL.into_iter().enumerate() {
        let b = Rect::from_min_size(rail.min + vec2(6.0, 8.0 + i as f32 * 62.0), vec2(RAIL - 12.0, 58.0));
        let on = app.media.tab == tab;
        let resp = ui.interact(b, ui.scope_id().with(("rail", i)), Sense::click());
        resp.widget_info(|| WidgetInfo::selected(Role::Button, true, on, tab.name()));
        if on || resp.hovered() {
            ui.painter().rect_filled(b, 9.0, if on { theme::ACCENT_SOFT } else { theme::RAISED });
        }
        widgets::focus_ring(ui, &resp, b, 9.0);
        let c = if on {
            theme::ACCENT
        } else if resp.hovered() {
            theme::TEXT
        } else {
            theme::TEXT_DIM
        };
        ui.painter().text(
            b.center() - vec2(0.0, 9.0),
            Align2::CENTER_CENTER,
            tab.icon(),
            theme::regular(22.0),
            c,
        );
        ui.painter().text(
            b.center() + vec2(0.0, 16.0),
            Align2::CENTER_CENTER,
            tab.name(),
            theme::medium(10.5),
            if on { theme::TEXT } else { c },
        );
        if resp.clicked() {
            app.media.tab = tab;
        }
    }
    let body = Rect::from_min_max(pos2(rail.right() + 12.0, r.top() + 10.0), r.max - vec2(8.0, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(body).id_salt(app.media.tab as u8), |ui| {
        ui.set_clip_rect(ui.clip_rect().intersect(r));
        match app.media.tab {
            Tab::Media => media(app, ui),
            Tab::Text => texts(app, ui),
            Tab::Transitions => transitions(app, ui),
            Tab::Effects => effects(app, ui),
            Tab::Elements => elements(app, ui),
        }
    });
    ghost(app, ui);
}

/// What is being dragged, next to the pointer.
fn ghost(app: &App, ui: &Ui) {
    let (Some(item), Some(p)) = (DragAndDrop::payload::<Item>(ui.ctx()), ui.ctx().pointer_latest_pos())
    else {
        return;
    };
    let (ic, name, c) = match &*item {
        Item::Media(v) => {
            let m = v.first().and_then(|i| app.editor.project().media(*i));
            let k = m.map_or(Kind::Video, |m| Kind::of_media(m.kind));
            (
                k.icon(),
                if v.len() > 1 {
                    tf("media.many", &[("n", &v.len().to_string())])
                } else {
                    m.map(|m| m.name.clone()).unwrap_or_default()
                },
                k.color(),
            )
        }
        Item::Text(i) => (
            icon::TEXT_T,
            library::texts().get(*i).map(|x| x.name.to_owned()).unwrap_or_default(),
            Kind::Text.color(),
        ),
        Item::Transition(k) => (icon::SWAP, library::transition_name(*k).into(), theme::RAISED_2),
        Item::Effect(e) => (library::effect_icon(e), library::effect_name(e).into(), theme::RAISED_2),
        Item::Element(e) => (icon::SHAPES, e.name().into(), Kind::Shape.color()),
    };
    let paint =
        ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag ghost")));
    let g = paint.layout_no_wrap(format!("{ic}  {name}"), theme::medium(12.5), Color32::WHITE);
    let r = Rect::from_min_size(p + vec2(14.0, 12.0), g.size() + vec2(20.0, 12.0));
    paint.rect_filled(r.translate(vec2(0.0, 3.0)), 8.0, Color32::from_black_alpha(90));
    paint.rect_filled(r, 8.0, c);
    paint.galley(r.min + vec2(10.0, 6.0), g, Color32::WHITE);
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
}

/// Click, double click and drag of something that can be added. `once` adds with a single click.
fn offer(app: &mut App, resp: &Response, item: Item, once: bool) {
    resp.dnd_set_drag_payload(item.clone());
    if if once { resp.clicked() } else { resp.double_clicked() } {
        app.add(&item);
        // A new text is there to be written.
        if let (Item::Text(_), [c]) = (&item, &app.sel.clips[..]) {
            app.viewer.edit_text(*c);
        }
    }
}

fn title(ui: &mut Ui, text: &str, hint: &str) {
    ui.label(RichText::new(text).font(theme::semibold(16.0)));
    ui.add(egui::Label::new(RichText::new(hint).size(12.0).color(theme::TEXT_FAINT)).wrap());
    ui.add_space(4.0);
}
fn group(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).font(theme::semibold(12.0)).color(theme::TEXT_DIM));
}

/// Grid of equal tiles with names of some `lines`. `f` draws the one with the given index and size.
fn grid(
    ui: &mut Ui,
    n: usize,
    min: f32,
    ratio: f32,
    lines: usize,
    mut f: impl FnMut(&mut Ui, usize, egui::Vec2),
) {
    let gap = 8.0;
    let w = ui.available_width() - 6.0;
    let cols = ((w + gap) / (min + gap)).floor().max(1.0) as usize;
    let size = vec2((w - gap * (cols - 1) as f32) / cols as f32, 0.0);
    let size = vec2(size.x, size.x * ratio + widgets::tile_name(lines));
    ui.spacing_mut().item_spacing = vec2(gap, gap);
    for row in 0..n.div_ceil(cols) {
        ui.horizontal(|ui| {
            for i in row * cols..((row + 1) * cols).min(n) {
                f(ui, i, size);
            }
        });
    }
}

/// Text that remains readable over a picture.
fn badge(p: &egui::Painter, at: egui::Pos2, align: Align2, text: &str, size: f32, c: Color32) {
    let g = p.layout_no_wrap(text.to_owned(), theme::medium(size), c);
    let r = align.anchor_size(at, g.size() + vec2(8.0, 3.0));
    p.rect_filled(r, 4.0, Color32::from_black_alpha(165));
    p.galley(r.center() - g.size() * 0.5, g, c);
}
/// `1:05` or `1:02:05`.
pub fn short_time(x: Time) -> String {
    let s = x.secs().round() as i64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn check_missing(app: &mut App, now: f64) {
    let rev = app.editor.revision();
    // Asking the disk in every frame would be slow with network folders.
    if app.media.checked.is_some_and(|(r, at)| r == rev || now - at < 2.0) {
        return;
    }
    app.media.checked = Some((rev, now));
    app.media.missing = io::missing_media(app.editor.project()).into_iter().collect();
}

fn media(app: &mut App, ui: &mut Ui) {
    check_missing(app, ui.input(|i| i.time));
    let ctx = ui.ctx().clone();
    let b = egui::Button::new(
        RichText::new(format!("{}  {}", icon::PLUS, t("media.import"))).font(theme::semibold(13.5)),
    )
    .fill(theme::RAISED)
    .min_size(vec2(ui.available_width(), 34.0))
    .corner_radius(8);
    if ui.add(b).on_hover_text(app.keys.tip(Command::Import)).clicked() {
        app.ask_import(&ctx);
    }
    let p = app.editor.snapshot();
    if p.media.is_empty() && app.importing.is_empty() {
        return empty(app, ui);
    }
    widgets::search(ui, &mut app.media.search, t("media.search"));
    let all = [
        (None, t("media.all"), ""),
        (Some(MediaKind::Video), icon::FILM_STRIP, t("media.video")),
        (Some(MediaKind::Audio), icon::MUSIC_NOTES, t("media.audio")),
        (Some(MediaKind::Image), icon::IMAGE, t("media.image")),
        (Some(MediaKind::Model), icon::CUBE, t("media.model")),
    ];
    if let Some(f) = widgets::segmented(ui, app.media.filter, &all) {
        app.media.filter = f;
    }
    if !app.media.missing.is_empty() {
        egui::Frame::new().fill(theme::DANGER.gamma_multiply(0.16)).corner_radius(8).inner_margin(8).show(
            ui,
            |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::WARNING).color(theme::DANGER).size(16.0));
                    ui.label(tf("media.missing", &[("n", &app.media.missing.len().to_string())]));
                    if ui.link(t("media.missing.find")).clicked() {
                        app.dialog = Some(crate::dialogs::Dialog::Missing);
                    }
                })
            },
        );
    }
    let q = app.media.search.to_lowercase();
    let shown: Vec<&MediaItem> = p
        .media
        .iter()
        .filter(|m| app.media.filter.is_none_or(|f| f == m.kind) && m.name.to_lowercase().contains(&q))
        .collect();
    let waiting: Vec<String> = app
        .importing
        .iter()
        .map(|x| x.0.file_name().unwrap_or_default().to_string_lossy().into_owned())
        .collect();
    let used: HashSet<MediaId> = p
        .sequences
        .iter()
        .flat_map(|s| s.clips())
        .filter_map(|c| if let Source::Media(m) = c.source { Some(m) } else { None })
        .collect();
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        if shown.is_empty() && waiting.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new(t("media.nothing_found")).color(theme::TEXT_FAINT))
            });
        }
        grid(ui, shown.len() + waiting.len(), 96.0, 0.62, 1, |ui, i, size| {
            if let Some(m) = shown.get(i) {
                media_tile(app, ui, m, size, used.contains(&m.id));
                return;
            }
            let (_, pic) = widgets::tile(ui, size, &waiting[i - shown.len()], false);
            ui.put(
                Rect::from_center_size(pic.center(), vec2(22.0, 22.0)),
                egui::Spinner::new().color(theme::ACCENT),
            );
        });
        ui.add_space(8.0);
        let rest = ui.allocate_response(ui.available_size().max(vec2(0.0, 20.0)), Sense::click());
        if rest.clicked() {
            app.sel.media.clear();
        }
    });
}

fn empty(app: &mut App, ui: &mut Ui) {
    let r = Rect::from_min_size(
        ui.cursor().min + vec2(0.0, 4.0),
        vec2(ui.available_width() - 4.0, ui.available_height().min(330.0) - 14.0),
    );
    let resp = ui.allocate_rect(r, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, t("media.import")));
    let c = if resp.hovered() { theme::ACCENT } else { theme::TEXT_FAINT };
    let p = ui.painter();
    let (a, b, d, e) = (r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom());
    p.rect_filled(
        r,
        12.0,
        if resp.hovered() { theme::ACCENT_SOFT.gamma_multiply(0.5) } else { theme::SUNKEN },
    );
    p.extend(egui::Shape::dashed_line(
        &[a + vec2(8.0, 0.5), b + vec2(-8.0, 0.5), d + vec2(-8.0, -0.5), e + vec2(8.0, -0.5)][0..2],
        Stroke::new(1.5, c),
        7.0,
        6.0,
    ));
    p.extend(egui::Shape::dashed_line(
        &[b + vec2(-0.5, 8.0), d + vec2(-0.5, -8.0)],
        Stroke::new(1.5, c),
        7.0,
        6.0,
    ));
    p.extend(egui::Shape::dashed_line(
        &[d + vec2(-8.0, -0.5), e + vec2(8.0, -0.5)],
        Stroke::new(1.5, c),
        7.0,
        6.0,
    ));
    p.extend(egui::Shape::dashed_line(
        &[e + vec2(0.5, -8.0), a + vec2(0.5, 8.0)],
        Stroke::new(1.5, c),
        7.0,
        6.0,
    ));
    p.text(
        r.center() - vec2(0.0, 40.0),
        Align2::CENTER_CENTER,
        icon::UPLOAD_SIMPLE,
        theme::regular(38.0),
        if resp.hovered() { theme::ACCENT } else { theme::TEXT_DIM },
    );
    let g = p.layout(t("media.empty").into(), theme::medium(14.0), theme::TEXT, r.width() - 30.0);
    let at = r.center() + vec2(-g.size().x * 0.5, -6.0);
    let h = g.size().y;
    let mut j = egui::text::LayoutJob::simple(
        t("media.empty").into(),
        theme::medium(14.0),
        theme::TEXT,
        r.width() - 30.0,
    );
    j.halign = egui::Align::Center;
    p.galley(pos2(r.center().x, at.y), p.layout_job(j), theme::TEXT);
    p.text(
        pos2(r.center().x, at.y + h + 16.0),
        Align2::CENTER_CENTER,
        t("media.empty.click"),
        theme::regular(12.0),
        theme::TEXT_FAINT,
    );
    if resp.clicked() {
        app.ask_import(ui.ctx());
    }
}

fn media_tile(app: &mut App, ui: &mut Ui, m: &MediaItem, size: egui::Vec2, used: bool) {
    let selected = app.sel.media.contains(&m.id);
    if let Some((id, name)) = &mut app.media.renaming
        && *id == m.id
    {
        let (r, _) = ui.allocate_exact_size(size, Sense::hover());
        let resp = ui.put(
            Rect::from_min_max(pos2(r.left(), r.bottom() - 26.0), r.max),
            egui::TextEdit::singleline(name).font(theme::medium(12.0)).margin(egui::Margin::symmetric(5, 4)),
        );
        if resp.lost_focus() {
            let (id, name) = (*id, name.trim().to_owned());
            app.media.renaming = None;
            if !name.is_empty() && !ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                app.edit("undo.rename", |p| {
                    if let Some(m) = p.media_mut(id) {
                        m.name = name;
                    }
                });
            }
        } else {
            resp.request_focus();
        }
        return;
    }
    let (resp, pic) = widgets::tile(ui, size, &m.name, selected);
    let k = Kind::of_media(m.kind);
    let missing = app.media.is_missing(m.id);
    if ui.is_rect_visible(pic) {
        let p = ui.painter_at(pic);
        let mut drawn = false;
        if matches!(m.kind, MediaKind::Video | MediaKind::Image) && !missing {
            // Moving over it shows the rest of the video.
            let f = resp.hover_pos().filter(|_| m.kind == MediaKind::Video).map_or(0.1, |p| {
                ((p.x - pic.left()) / pic.width() * 12.0).floor().clamp(0.0, 11.0) as f64 / 12.0
            });
            let ctx = ui.ctx().clone();
            let first = m.info.duration.scale(0.1);
            let tex = app
                .pictures
                .thumb(&ctx, &mut app.engine, m.id, m.info.duration.scale(f), 120)
                .or_else(|| app.pictures.thumb(&ctx, &mut app.engine, m.id, first, 120));
            if let Some(tex) = tex {
                let s = tex.resolution_vec2();
                let fit = s * (pic.width() / s.x).min(pic.height() / s.y);
                p.image(
                    tex.id(),
                    Rect::from_center_size(pic.center(), fit),
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                    Color32::WHITE,
                );
                drawn = true;
            }
        }
        if m.kind == MediaKind::Model && !missing {
            drawn = crate::workspaces::scene3d::model_picture(app, ui, m, pic);
        }
        if m.kind == MediaKind::Audio && !missing {
            match app.engine.waveform(m.id) {
                Some(w) => {
                    drawn = true;
                    super::timeline::wave(
                        &p,
                        pic.shrink2(vec2(6.0, 12.0)),
                        &w,
                        theme::mix(k.color(), Color32::WHITE, 0.25),
                        |x| (m.info.duration.scale(x as f64), 1.0),
                    );
                }
                None => app.pictures.wait(),
            }
        }
        if !drawn {
            p.rect_filled(pic, 7.0, theme::mix(theme::SUNKEN, k.color(), 0.35));
            p.text(
                pic.center(),
                Align2::CENTER_CENTER,
                if missing { icon::LINK_BREAK } else { k.icon() },
                theme::regular(26.0),
                if missing { theme::DANGER } else { Color32::from_white_alpha(170) },
            );
        }
        badge(&p, pic.left_top() + vec2(4.0, 4.0), Align2::LEFT_TOP, k.icon(), 12.0, Color32::WHITE);
        if m.info.duration.0 > 0 {
            badge(
                &p,
                pic.right_bottom() - vec2(4.0, 4.0),
                Align2::RIGHT_BOTTOM,
                &short_time(m.info.duration),
                10.5,
                Color32::WHITE,
            );
        }
        if used {
            badge(&p, pic.right_top() + vec2(-4.0, 4.0), Align2::RIGHT_TOP, icon::CHECK, 11.0, theme::OK);
        }
        if m.proxy.is_some() {
            badge(
                &p,
                pic.left_bottom() + vec2(4.0, -4.0),
                Align2::LEFT_BOTTOM,
                icon::LIGHTNING,
                11.0,
                theme::KEY,
            );
        }
        if let Some(x) = app.proxies.get(&m.id) {
            let b = Rect::from_min_max(pic.left_bottom() - vec2(0.0, 4.0), pic.right_bottom());
            p.rect_filled(b, 0.0, Color32::from_black_alpha(150));
            p.rect_filled(
                Rect::from_min_size(b.min, vec2(b.width() * x.clamp(0.0, 1.0), 4.0)),
                0.0,
                theme::ACCENT,
            );
        }
        if missing {
            ui.painter().rect_stroke(pic, 7.0, Stroke::new(1.5, theme::DANGER), StrokeKind::Inside);
        }
    }
    if resp.clicked() || resp.secondary_clicked() {
        let many = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        app.sel.clips.clear();
        app.sel.transition = None;
        if many {
            if selected {
                app.sel.media.retain(|x| *x != m.id);
            } else {
                app.sel.media.push(m.id);
            }
        } else if !(selected && resp.secondary_clicked()) {
            app.sel.media = vec![m.id];
        }
    }
    let group = if selected { app.sel.media.clone() } else { vec![m.id] };
    offer(app, &resp, Item::Media(group.clone()), false);
    let resp = resp.on_hover_ui(|ui| details(ui, m, missing));
    resp.context_menu(|ui| {
        let ctx = ui.ctx().clone();
        if widgets::menu_item(ui, icon::PLUS, t("media.add"), "").clicked() {
            app.add(&Item::Media(group.clone()));
            ui.close();
        }
        if widgets::menu_item(ui, icon::PENCIL_SIMPLE, t("menu.rename"), "").clicked() {
            app.media.renaming = Some((m.id, m.name.clone()));
            ui.close();
        }
        if widgets::menu_item(ui, icon::LINK, t("media.relink"), "").clicked() {
            app.picker.open(
                &ctx,
                Purpose::Relink(m.id),
                Request {
                    title: tf("picker.relink", &[("name", &m.name)]),
                    folder: m.path.parent().filter(|p| p.exists()).map(Into::into),
                    ..Default::default()
                },
            );
            ui.close();
        }
        if m.kind == MediaKind::Video {
            let (making, has) = (app.proxies.contains_key(&m.id), m.proxy.is_some());
            let name = t(if making {
                "media.proxy.cancel"
            } else if has {
                "media.proxy.drop"
            } else {
                "media.proxy.make"
            });
            if widgets::menu_item(ui, icon::LIGHTNING, name, "").on_hover_text(t("media.proxy.tip")).clicked()
            {
                if making {
                    app.engine.cancel_proxy(m.id);
                    app.proxies.remove(&m.id);
                } else if has {
                    let id = m.id;
                    app.editor.amend(|p| {
                        if let Some(m) = p.media_mut(id) {
                            m.proxy = None
                        }
                    });
                } else {
                    app.proxies.insert(m.id, 0.0);
                    app.engine.make_proxy(m.id);
                }
                ui.close();
            }
        }
        ui.separator();
        if widgets::menu_danger(ui, icon::TRASH, t("media.remove"), &app.keys.short(Command::Delete))
            .clicked()
        {
            app.ask_remove_media(group.clone());
            ui.close();
        }
    });
}

fn details(ui: &mut Ui, m: &MediaItem, missing: bool) {
    ui.label(RichText::new(&m.name).font(theme::semibold(13.0)));
    if missing {
        ui.label(RichText::new(t("media.missing.one")).color(theme::DANGER));
    }
    let i = &m.info;
    let mut v = vec![];
    if i.width > 0 {
        v.push(format!("{} × {}", i.width, i.height));
    }
    if i.has_video && m.kind == MediaKind::Video {
        v.push(format!("{} fps", crate::i18n::number(i.fps.as_f64(), 2)));
    }
    if i.duration.0 > 0 {
        v.push(short_time(i.duration));
    }
    if i.has_audio {
        v.push(format!("{} kHz", crate::i18n::number(i.sample_rate as f64 / 1000.0, 1)));
    }
    if !i.codec.is_empty() {
        v.push(i.codec.clone());
    }
    if !v.is_empty() {
        ui.label(RichText::new(v.join("  ·  ")).size(12.0).color(theme::TEXT_DIM));
    }
    ui.label(RichText::new(m.path.display().to_string()).size(11.0).color(theme::TEXT_FAINT));
    ui.label(RichText::new(t("media.tip")).size(11.0).color(theme::TEXT_FAINT));
}

fn texts(app: &mut App, ui: &mut Ui) {
    title(ui, t("tab.text"), t("texts.hint"));
    let list = library::texts();
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        let mut i = 0;
        while i < list.len() {
            let n = list[i..].iter().take_while(|x| x.group == list[i].group).count();
            group(ui, list[i].group);
            ui.push_id(i, |ui| {
                grid(ui, n, 100.0, 0.5625, 1, |ui, k, size| {
                    let x = &list[i + k];
                    let (resp, pic) = widgets::tile(ui, size, x.name, false);
                    if ui.is_rect_visible(pic) {
                        text_sample(ui, pic, x);
                    }
                    offer(app, &resp, Item::Text(i + k), true);
                    resp.on_hover_text(t("add.tip"));
                })
            });
            i += n;
        }
        ui.add_space(10.0);
    });
}
/// Small version of a title. Close to the real one, which is drawn by the engine.
fn text_sample(ui: &Ui, pic: Rect, x: &library::TextPreset) {
    let p = ui.painter_at(pic);
    p.rect_filled(pic, 7.0, Color32::from_rgb(0x33, 0x3A, 0x49));
    // Subtitles and lower thirds would not be readable at their real size.
    let k = pic.height() / 1080.0 * if x.offset.y > 0.2 { 1.9 } else { 1.35 };
    let s = &x.style;
    let size = (s.size * k).clamp(7.0, 30.0);
    let font = match s.weight {
        0..=449 => theme::regular(size),
        450..=549 => theme::medium(size),
        550..=699 => theme::semibold(size),
        _ => theme::bold(size),
    };
    let font =
        if s.font.contains("Mono") { egui::FontId::new(size, egui::FontFamily::Monospace) } else { font };
    let mut j = egui::text::LayoutJob::default();
    j.append(
        &s.text,
        0.0,
        egui::TextFormat {
            font_id: font,
            color: theme::rgba(s.color),
            extra_letter_spacing: s.letter_spacing * k,
            ..Default::default()
        },
    );
    j.wrap.max_width = pic.width() - 12.0;
    j.halign = match s.align {
        TextAlign::Left => egui::Align::LEFT,
        TextAlign::Center => egui::Align::Center,
        TextAlign::Right => egui::Align::RIGHT,
    };
    let g = p.layout_job(j);
    let (w, h) = (g.rect.width(), g.rect.height());
    let pad = if s.box_color[3] > 0.0 { s.box_padding * k * 0.8 } else { 0.0 };
    let cx = pic.center().x.min(pic.right() - w * 0.5 - pad - 5.0);
    let c = if x.offset.x < 0.0 {
        pos2(pic.left() + w * 0.5 + pad + 7.0, pic.center().y + pic.height() * 0.22)
    } else {
        pos2(cx, pic.center().y + if x.offset.y > 0.2 { pic.height() * 0.28 } else { 0.0 })
    };
    let b = Rect::from_center_size(c, vec2(w, h)).expand(pad);
    if s.box_color[3] > 0.0 {
        p.rect_filled(b, s.box_radius * k, theme::rgba(s.box_color));
    }
    let at = pos2(
        match s.align {
            TextAlign::Left => c.x - w * 0.5,
            TextAlign::Center => c.x,
            TextAlign::Right => c.x + w * 0.5,
        },
        c.y - h * 0.5,
    );
    if s.outline_width > 0.0 {
        let o = theme::rgba(s.outline_color);
        for d in [vec2(-1.0, 0.0), vec2(1.0, 0.0), vec2(0.0, -1.0), vec2(0.0, 1.0)] {
            p.galley_with_override_text_color(at + d, g.clone(), o);
        }
    }
    p.galley(at, g, Color32::WHITE);
}

fn transitions(app: &mut App, ui: &mut Ui) {
    title(ui, t("tab.transitions"), t("transitions.hint"));
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        grid(ui, TransitionKind::ALL.len(), 84.0, 0.62, 2, |ui, i, size| {
            let k = TransitionKind::ALL[i];
            let (resp, pic) = widgets::tile_lines(ui, size, library::transition_name(k), false, 2);
            if ui.is_rect_visible(pic) {
                let x = if resp.hovered() {
                    ui.ctx().request_repaint();
                    (ui.input(|i| i.time) as f32 * 0.7).fract()
                } else {
                    0.45
                };
                transition_sample(&ui.painter_at(pic), pic, k, (x * 1.3 - 0.15).clamp(0.0, 1.0));
            }
            offer(app, &resp, Item::Transition(k), true);
            resp.on_hover_text(t("transitions.tip"));
        });
        ui.add_space(10.0);
    });
}
/// Drawing of a transition at some progress, from a blue picture to an orange one.
pub fn transition_sample(p: &egui::Painter, r: Rect, k: TransitionKind, x: f32) {
    let (a, b) = (Color32::from_rgb(0x3D, 0x5A, 0x8C), Color32::from_rgb(0xD9, 0x7B, 0x4F));
    let pic = |p: &egui::Painter, r: Rect, c: Color32, name: &str, alpha: f32| {
        p.rect_filled(r, 0.0, c.gamma_multiply(alpha));
        p.text(
            r.center(),
            Align2::CENTER_CENTER,
            name,
            theme::bold(r.height() * 0.42),
            Color32::WHITE.gamma_multiply(0.75 * alpha),
        );
    };
    let part = |f: Rect| p.with_clip_rect(f.intersect(p.clip_rect()));
    let (w, h) = (r.width(), r.height());
    use TransitionKind::*;
    match k {
        Dissolve => {
            pic(p, r, a, "A", 1.0);
            pic(p, r, b, "B", x);
        }
        FadeBlack | FadeWhite => {
            if x < 0.5 {
                pic(p, r, a, "A", 1.0)
            } else {
                pic(p, r, b, "B", 1.0)
            };
            let c = if k == FadeBlack { Color32::BLACK } else { Color32::WHITE };
            p.rect_filled(r, 0.0, c.gamma_multiply(1.0 - (x - 0.5).abs() * 2.0));
        }
        WipeLeft => {
            pic(p, r, a, "A", 1.0);
            pic(&part(Rect::from_min_max(pos2(r.right() - w * x, r.top()), r.max)), r, b, "B", 1.0);
        }
        WipeRight => {
            pic(p, r, a, "A", 1.0);
            pic(&part(Rect::from_min_size(r.min, vec2(w * x, h))), r, b, "B", 1.0);
        }
        WipeUp => {
            pic(p, r, a, "A", 1.0);
            pic(&part(Rect::from_min_max(pos2(r.left(), r.bottom() - h * x), r.max)), r, b, "B", 1.0);
        }
        WipeDown => {
            pic(p, r, a, "A", 1.0);
            pic(&part(Rect::from_min_size(r.min, vec2(w, h * x))), r, b, "B", 1.0);
        }
        SlideLeft => {
            pic(p, r, a, "A", 1.0);
            pic(p, r.translate(vec2(w * (1.0 - x), 0.0)), b, "B", 1.0);
        }
        SlideRight => {
            pic(p, r, a, "A", 1.0);
            pic(p, r.translate(vec2(-w * (1.0 - x), 0.0)), b, "B", 1.0);
        }
        PushLeft => {
            pic(p, r.translate(vec2(-w * x, 0.0)), a, "A", 1.0);
            pic(p, r.translate(vec2(w * (1.0 - x), 0.0)), b, "B", 1.0);
        }
        PushUp => {
            pic(p, r.translate(vec2(0.0, -h * x)), a, "A", 1.0);
            pic(p, r.translate(vec2(0.0, h * (1.0 - x))), b, "B", 1.0);
        }
        Zoom => {
            pic(p, r, b, "B", 1.0);
            pic(p, r.scale_from_center(1.0 + x * 1.2), a, "A", 1.0 - x);
        }
        Circle => {
            pic(p, r, a, "A", 1.0);
            p.circle_filled(r.center(), x * w * 0.62, b);
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "B",
                theme::bold(h * 0.42),
                Color32::WHITE.gamma_multiply(if x > 0.3 { 0.75 } else { 0.0 }),
            );
        }
        Blur => {
            let n = 6;
            let s = (1.0 - (x - 0.5).abs() * 2.0) * w * 0.09;
            for i in 0..n {
                let d = vec2((i as f32 / (n - 1) as f32 - 0.5) * 2.0 * s, 0.0);
                let (c, l) = if x < 0.5 { (a, "A") } else { (b, "B") };
                pic(p, r.translate(d), c, l, if i == 0 { 1.0 } else { 0.35 });
            }
        }
    }
}

fn effects(app: &mut App, ui: &mut Ui) {
    title(ui, t("tab.effects"), t("effects.hint"));
    widgets::search(ui, &mut app.media.search, t("effects.search"));
    let q = app.media.search.to_lowercase();
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        for (c, name) in [
            (Category::Basic, "effects.color"),
            (Category::Filter, "effects.filter"),
            (Category::Composite, "effects.composite"),
            (Category::Audio, "effects.audio"),
        ] {
            let same = |d: &&effects::EffectDef| {
                d.category == c || (c == Category::Basic && d.category == Category::Color)
            };
            let list: Vec<_> = effects::registry()
                .iter()
                .filter(same)
                .filter(|d| library::effect_name(d.id).to_lowercase().contains(&q))
                .collect();
            if list.is_empty() {
                continue;
            }
            group(ui, t(name));
            let tint = match c {
                Category::Basic | Category::Color => Kind::Scene,
                Category::Filter => Kind::Text,
                Category::Composite => Kind::Shape,
                Category::Audio => Kind::Audio,
            }
            .color();
            ui.push_id(name, |ui| {
                grid(ui, list.len(), 84.0, 0.5, 2, |ui, i, size| {
                    let id = list[i].id;
                    let (resp, pic) = widgets::tile_lines(ui, size, library::effect_name(id), false, 2);
                    if ui.is_rect_visible(pic) {
                        ui.painter().rect_filled(
                            pic,
                            7.0,
                            theme::mix(theme::SUNKEN, tint, if resp.hovered() { 0.6 } else { 0.38 }),
                        );
                        ui.painter().text(
                            pic.center(),
                            Align2::CENTER_CENTER,
                            library::effect_icon(id),
                            theme::regular(23.0),
                            theme::mix(tint, Color32::WHITE, 0.75),
                        );
                    }
                    resp.dnd_set_drag_payload(Item::Effect(id));
                    if resp.clicked() {
                        app.add_effect(id);
                    }
                    resp.on_hover_text(t("effects.tip"));
                })
            });
        }
        ui.add_space(10.0);
    });
}

fn elements(app: &mut App, ui: &mut Ui) {
    title(ui, t("tab.elements"), t("elements.hint"));
    ui.spacing_mut().item_spacing.y = 8.0;
    for e in Element::ALL {
        let (r, resp) =
            ui.allocate_exact_size(vec2(ui.available_width() - 4.0, 64.0), Sense::click_and_drag());
        resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, e.name()));
        let p = ui.painter();
        p.rect_filled(r, 9.0, if resp.hovered() { theme::RAISED_2 } else { theme::RAISED });
        widgets::focus_ring(ui, &resp, r, 9.0);
        let s = Rect::from_min_size(r.min + vec2(8.0, 8.0), vec2(72.0, 48.0));
        match e {
            Element::Solid => {
                p.rect_filled(s, 6.0, Color32::from_rgb(0xED, 0x54, 0x45));
            }
            Element::Gradient => {
                let mut m = egui::Mesh::default();
                let (a, b) = (Color32::from_rgb(0x5C, 0x38, 0xD9), Color32::from_rgb(0xFA, 0x73, 0x80));
                for (q, c) in [
                    (s.left_bottom(), a),
                    (s.left_top(), theme::mix(a, b, 0.5)),
                    (s.right_bottom(), theme::mix(a, b, 0.5)),
                    (s.right_top(), b),
                ] {
                    m.colored_vertex(q, c);
                }
                m.add_triangle(0, 1, 2);
                m.add_triangle(1, 2, 3);
                p.add(egui::Shape::mesh(m));
            }
            Element::Adjustment => {
                p.rect_filled(s, 6.0, Kind::Adjustment.color());
                p.text(
                    s.center(),
                    Align2::CENTER_CENTER,
                    icon::SLIDERS_HORIZONTAL,
                    theme::regular(24.0),
                    Color32::WHITE,
                );
            }
            Element::Scene => {
                p.rect_filled(s, 6.0, Kind::Scene.color());
                p.text(s.center(), Align2::CENTER_CENTER, icon::CUBE, theme::regular(26.0), Color32::WHITE);
            }
        }
        p.text(
            pos2(s.right() + 12.0, r.top() + 18.0),
            Align2::LEFT_CENTER,
            e.name(),
            theme::semibold(13.5),
            theme::TEXT,
        );
        let g = widgets::wrapped(
            ui,
            e.hint(),
            theme::regular(11.5),
            theme::TEXT_DIM,
            r.right() - s.right() - 20.0,
            2,
            egui::Align::LEFT,
        );
        ui.painter().galley(pos2(s.right() + 12.0, r.top() + 29.0), g, theme::TEXT_DIM);
        offer(app, &resp, Item::Element(e), true);
        resp.on_hover_text(format!("{}\n{}", e.hint(), t("add.tip")));
    }
}
