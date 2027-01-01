//! Controls shared by every panel.
pub mod color;
pub mod curve;
pub mod keyframes;
pub mod param;
pub mod wheel;

use crate::theme::{self, icon};
use egui::{
    Align2, Color32, CornerRadius, Popup, Response, RichText, Role, Sense, Stroke, StrokeKind, Ui,
    WidgetInfo, vec2,
};

/// Flat square button with an icon. `tip` names it for everybody, screen readers included.
pub fn icon_button(ui: &mut Ui, ic: &str, tip: &str) -> Response {
    icon_toggle(ui, ic, tip, false, 30.0)
}
/// Same, greyed out when it cannot be used.
pub fn icon_button_if(ui: &mut Ui, enabled: bool, ic: &str, tip: &str) -> Response {
    ui.add_enabled_ui(enabled, |ui| icon_button(ui, ic, tip)).inner
}
/// Smaller one, for rows.
pub fn small_icon(ui: &mut Ui, ic: &str, tip: &str) -> Response {
    icon_toggle(ui, ic, tip, false, 22.0)
}
/// Button that stays on, in a square of `size`.
pub fn icon_toggle(ui: &mut Ui, ic: &str, tip: &str, on: bool, size: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let enabled = ui.is_enabled();
    resp.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, tip));
    let hover = resp.hovered() && enabled;
    let bg = match (on, hover) {
        (true, _) => theme::ACCENT_SOFT,
        (_, true) => theme::RAISED_2,
        _ => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(r, 7.0, bg);
    focus_ring(ui, &resp, r, 7.0);
    let c = if on {
        theme::ACCENT
    } else if hover {
        Color32::WHITE
    } else {
        theme::TEXT_DIM
    };
    ui.painter().text(r.center(), Align2::CENTER_CENTER, ic, theme::regular(size * 0.58), c);
    resp.on_hover_text(tip).on_disabled_hover_text(tip)
}
/// Outline of what has the keyboard.
pub fn focus_ring(ui: &Ui, resp: &Response, r: egui::Rect, radius: f32) {
    if resp.has_focus() {
        ui.painter().rect_stroke(r, radius, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
    }
}

/// Entry of a menu: icon, name and key.
pub fn menu_item(ui: &mut Ui, ic: &str, name: &str, key: &str) -> Response {
    ui.add(
        menu_button(ic, name, theme::TEXT).right_text(RichText::new(key).size(11.5).color(theme::TEXT_FAINT)),
    )
}
/// Entry that deletes something.
pub fn menu_danger(ui: &mut Ui, ic: &str, name: &str, key: &str) -> Response {
    ui.add(
        menu_button(ic, name, theme::DANGER)
            .right_text(RichText::new(key).size(11.5).color(theme::TEXT_FAINT)),
    )
}
fn menu_button<'a>(ic: &str, name: &str, c: Color32) -> egui::Button<'a> {
    let mut j = egui::text::LayoutJob::default();
    let f = |size| egui::TextFormat {
        font_id: theme::regular(size),
        color: c,
        valign: egui::Align::Center,
        ..Default::default()
    };
    // Without an icon the space stays, so that names line up.
    j.append(
        if ic.is_empty() { icon::CHECK } else { ic },
        0.0,
        egui::TextFormat { color: if ic.is_empty() { Color32::TRANSPARENT } else { c }, ..f(15.0) },
    );
    j.append(name, 9.0, f(13.0));
    egui::Button::new(j).min_size(vec2(200.0, 26.0))
}
/// Entry that opens more entries.
pub fn submenu(ui: &mut Ui, ic: &str, name: &str, f: impl FnOnce(&mut Ui)) {
    egui::containers::menu::SubMenuButton::from_button(menu_button(ic, name, theme::TEXT)).ui(ui, |ui| {
        ui.set_min_width(180.0);
        f(ui)
    });
}

/// Main button of a dialog or an empty state.
pub fn primary(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).font(theme::semibold(14.0)).color(theme::ON_ACCENT))
            .fill(theme::ACCENT)
            .min_size(vec2(96.0, 34.0))
            .corner_radius(8),
    )
}
/// Button next to the main one.
pub fn secondary(ui: &mut Ui, text: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(text).font(theme::medium(14.0)))
            .fill(theme::RAISED)
            .min_size(vec2(96.0, 34.0))
            .corner_radius(8),
    )
}

/// Choice among a few options side by side. Returns the one clicked.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, now: T, options: &[(T, &str, &str)]) -> Option<T> {
    let w = ui.available_width();
    let (r, _) = ui.allocate_exact_size(vec2(w, 30.0), Sense::hover());
    ui.painter().rect_filled(r, 8.0, theme::SUNKEN);
    let each = w / options.len().max(1) as f32;
    let mut out = None;
    for (i, (v, label, tip)) in options.iter().enumerate() {
        let b =
            egui::Rect::from_min_size(r.min + vec2(each * i as f32, 0.0), vec2(each, r.height())).shrink(2.0);
        let on = *v == now;
        let resp = ui.interact(b, ui.scope_id().with(("seg", r.min.y as i32, i)), Sense::click());
        resp.widget_info(|| {
            WidgetInfo::selected(Role::RadioButton, true, on, if tip.is_empty() { *label } else { *tip })
        });
        if on {
            ui.painter().rect_filled(b, 6.0, theme::RAISED_2);
        } else if resp.hovered() {
            ui.painter().rect_filled(b, 6.0, theme::RAISED);
        }
        focus_ring(ui, &resp, b, 6.0);
        let c = if on { Color32::WHITE } else { theme::TEXT_DIM };
        let g = ui.painter().layout_no_wrap((*label).to_owned(), theme::medium(12.5), c);
        ui.painter().with_clip_rect(b.intersect(ui.clip_rect())).galley(b.center() - g.size() * 0.5, g, c);
        if resp.clicked() {
            out = Some(*v);
        }
        if !tip.is_empty() {
            resp.on_hover_text(*tip);
        }
    }
    out
}

/// On/off switch with its name on the left, as wide as the panel.
pub fn switch(ui: &mut Ui, label: &str, on: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, label));
    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, label, theme::regular(13.0), theme::TEXT);
    let s = egui::Rect::from_min_size(egui::pos2(r.right() - 34.0, r.center().y - 9.0), vec2(34.0, 18.0));
    let k = ui.ctx().animate_bool_responsive(resp.id, on);
    ui.painter().rect_filled(s, 9.0, theme::mix(theme::RAISED_2, theme::ACCENT, k));
    ui.painter().circle_filled(egui::pos2(s.left() + 9.0 + 16.0 * k, s.center().y), 6.5, Color32::WHITE);
    focus_ring(ui, &resp, r, 6.0);
    resp
}

/// Name on the left and something on the right.
pub fn field<R>(ui: &mut Ui, label: &str, f: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        ui.set_min_height(28.0);
        let (r, _) = ui.allocate_exact_size(vec2(param::LABEL, 24.0), Sense::hover());
        ui.painter().with_clip_rect(r.expand2(vec2(2.0, 4.0)).intersect(ui.clip_rect())).text(
            r.left_center(),
            Align2::LEFT_CENTER,
            label,
            theme::regular(13.0),
            theme::TEXT_DIM,
        );
        ui.data_mut(|d| d.insert_temp(field_id(), label.to_owned()));
        let r = f(ui);
        ui.data_mut(|d| d.remove_temp::<String>(field_id()));
        r
    })
    .inner
}
fn field_id() -> egui::Id {
    egui::Id::unique("field name")
}
/// Tells screen readers the name of the [`field`] that holds a control, which has none of its own.
pub fn name_of_field(ui: &Ui, resp: &Response, role: Role) {
    if let Some(n) = ui.data(|d| d.get_temp::<String>(field_id())) {
        resp.widget_info(|| WidgetInfo::labeled(role, true, n.clone()));
    }
}

/// Drop-down list. Returns the index chosen.
pub fn combo(ui: &mut Ui, id: impl egui::AsIdSalt, now: usize, options: &[&str]) -> Option<usize> {
    let w = ui.available_width();
    let mut out = None;
    let caret = |ui: &Ui, r: egui::Rect, v: &egui::style::WidgetVisuals, _: bool| {
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            icon::CARET_DOWN,
            theme::regular(13.0),
            v.fg_stroke.color,
        );
    };
    let r = egui::ComboBox::from_id_salt(id)
        .width(w)
        .icon(caret)
        .truncate()
        .selected_text(options.get(now).copied().unwrap_or("—"))
        .show_ui(ui, |ui| {
            for (i, o) in options.iter().enumerate() {
                if ui.selectable_label(i == now, *o).clicked() {
                    out = Some(i);
                }
            }
        });
    name_of_field(ui, &r.response, Role::ComboBox);
    out.filter(|i| *i != now)
}

/// Collapsible group of an inspector. `extra` draws on the right of the title.
pub fn section(
    ui: &mut Ui,
    id: &str,
    ic: &str,
    title: &str,
    open: bool,
    extra: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) {
    let key = egui::Id::unique(("section", id));
    let mut is = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(open);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::hover());
    let resp = ui.interact(r, key, Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::DisclosureTriangle, true, is, title));
    if resp.hovered() {
        ui.painter().rect_filled(r.expand2(vec2(6.0, 0.0)), 7.0, theme::RAISED.gamma_multiply(0.5));
    }
    if resp.clicked() {
        is = !is;
        ui.data_mut(|d| d.insert_temp(key, is));
    }
    let p = ui.painter();
    p.text(
        r.left_center() + vec2(7.0, 0.0),
        Align2::CENTER_CENTER,
        if is { icon::CARET_DOWN } else { icon::CARET_RIGHT },
        theme::regular(11.0),
        theme::TEXT_FAINT,
    );
    p.text(
        r.left_center() + vec2(27.0, 0.0),
        Align2::CENTER_CENTER,
        ic,
        theme::regular(16.0),
        theme::TEXT_DIM,
    );
    p.text(r.left_center() + vec2(43.0, 0.0), Align2::LEFT_CENTER, title, theme::semibold(13.5), theme::TEXT);
    focus_ring(ui, &resp, r, 6.0);
    let mut side = ui.new_child(
        egui::UiBuilder::new().max_rect(r).layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    side.spacing_mut().item_spacing.x = 2.0;
    extra(&mut side);
    if is {
        ui.push_id(id, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            body(ui);
        });
        ui.add_space(8.0);
    }
    let y = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0, theme::BORDER.gamma_multiply(0.6)));
    ui.add_space(1.0);
}

/// Opens a [`section`] that the user may have closed.
pub fn open_section(ui: &Ui, id: &str) {
    ui.data_mut(|d| d.insert_temp(egui::Id::unique(("section", id)), true));
}

/// Search box. Returns whether the text changed.
pub fn search(ui: &mut Ui, text: &mut String, hint: &str) -> bool {
    egui::Frame::new()
        .fill(theme::SUNKEN)
        .corner_radius(8)
        .inner_margin(egui::Margin { left: 9, right: 4, top: 1, bottom: 1 })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new(icon::MAGNIFYING_GLASS).color(theme::TEXT_FAINT).size(14.0));
                let w = ui.available_width() - if text.is_empty() { 0.0 } else { 28.0 };
                let r = ui.add(
                    egui::TextEdit::singleline(text)
                        .frame(egui::Frame::NONE)
                        .hint_text(RichText::new(hint).color(theme::TEXT_FAINT))
                        .desired_width(w)
                        .align(egui::Align2::LEFT_CENTER)
                        .margin(egui::Margin::symmetric(0, 5)),
                );
                let cleared =
                    !text.is_empty() && small_icon(ui, icon::X, crate::i18n::t("search.clear")).clicked();
                if cleared {
                    text.clear();
                }
                r.changed() || cleared
            })
            .inner
        })
        .inner
}

/// Text in up to `lines` lines, with dots when it is longer. With [`egui::Align::Center`] it is drawn around its position.
pub fn wrapped(
    ui: &Ui,
    s: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
    lines: usize,
    align: egui::Align,
) -> std::sync::Arc<egui::Galley> {
    let mut j = egui::text::LayoutJob::simple(s.to_owned(), font, color, width.max(1.0));
    (j.wrap.max_rows, j.wrap.break_anywhere, j.halign) = (lines, lines == 1, align);
    ui.painter().layout_job(j)
}

/// Shortens a text with dots in the middle of a line of `width`.
pub fn elide(
    ui: &Ui,
    s: &str,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut j = egui::text::LayoutJob::simple_singleline(s.to_owned(), font, color);
    j.wrap = egui::text::TextWrapping::truncate_at_width(width.max(1.0));
    ui.painter().layout_job(j)
}

/// Digits in columns of the same width, so that running numbers do not dance.
pub fn tabular(
    p: &egui::Painter,
    pos: egui::Pos2,
    align: Align2,
    s: &str,
    font: egui::FontId,
    c: Color32,
) -> egui::Rect {
    let digit = p.layout_no_wrap("0".into(), font.clone(), c).size();
    let glyphs: Vec<_> = s
        .chars()
        .map(|ch| {
            let g = p.layout_no_wrap(ch.to_string(), font.clone(), c);
            let w = if ch.is_ascii_digit() { digit.x } else { g.size().x };
            (g, w)
        })
        .collect();
    let r = align.anchor_size(pos, vec2(glyphs.iter().map(|g| g.1).sum(), digit.y));
    let mut x = r.left();
    for (g, w) in glyphs {
        let off = (w - g.size().x) * 0.5;
        p.galley(egui::pos2(x + off, r.top()), g, c);
        x += w;
    }
    r
}

/// Card of a grid that can be clicked or dragged. Returns the response and where to draw its picture.
pub fn tile(ui: &mut Ui, size: egui::Vec2, label: &str, selected: bool) -> (Response, egui::Rect) {
    tile_lines(ui, size, label, selected, 1)
}
/// Height that [`tile_lines`] keeps for the name.
pub fn tile_name(lines: usize) -> f32 {
    10.0 + 14.0 * lines as f32
}
/// The same, for names that may need several lines.
pub fn tile_lines(
    ui: &mut Ui,
    size: egui::Vec2,
    label: &str,
    selected: bool,
    lines: usize,
) -> (Response, egui::Rect) {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, label));
    let pic = egui::Rect::from_min_max(r.min, egui::pos2(r.right(), r.bottom() - tile_name(lines)));
    if ui.is_rect_visible(r) {
        let hover = resp.hovered() || resp.dragged();
        ui.painter().rect_filled(r, 9.0, if hover { theme::RAISED_2 } else { theme::RAISED });
        ui.painter().rect_filled(pic.shrink(3.0), 7.0, theme::SUNKEN);
        let g = wrapped(
            ui,
            label,
            theme::medium(if lines > 1 { 11.5 } else { 12.0 }),
            theme::TEXT,
            r.width() - 10.0,
            lines,
            egui::Align::Center,
        );
        ui.painter().galley(
            egui::pos2(r.center().x, r.bottom() - tile_name(lines) * 0.5 - 0.5 - g.size().y * 0.5),
            g,
            theme::TEXT,
        );
        if selected {
            ui.painter().rect_stroke(r, 9.0, Stroke::new(2.0, theme::ACCENT), StrokeKind::Inside);
        } else {
            focus_ring(ui, &resp, r, 9.0);
        }
    }
    (resp.on_hover_cursor(egui::CursorIcon::Grab), pic.shrink(3.0))
}

/// Menu that hangs from any response.
pub fn popup(resp: &Response, f: impl FnOnce(&mut Ui)) {
    Popup::menu(resp).show(|ui| {
        ui.set_min_width(180.0);
        f(ui)
    });
}

/// Same radius in the four corners.
pub fn round(r: u8) -> CornerRadius {
    CornerRadius::same(r)
}
