//! The Qt app's controls (app/style/*.qml) as egui widgets: one implementation each, used by every screen.
//! Most of the look comes from theme::apply (egui visuals); these cover what egui can't be styled into:
//! Dialog (style/Dialog.qml + DialogButtonBox), Button (primary / flat), TextField sizing, ComboBox chevron,
//! CheckBox, Switch, RadioButton, SpinBox, TabButton, NumField badge, Menu items, ToolTip, Popup frame.

use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Color32, FontFamily, FontId, Rect, Response, Sense, Stroke, StrokeKind, Ui, Widget, WidgetText};

/// The bold family: `RichText::family(bold_family())` keeps the size (egui's `strong()` only brightens)
pub fn bold_family() -> FontFamily {
    FontFamily::Name(crate::fonts::BOLD.into())
}

/// Bold UI font (fonts.rs installs the family)
pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(crate::fonts::BOLD.into()))
}

fn galley(ui: &Ui, text: &str, f: FontId) -> std::sync::Arc<egui::Galley> {
    // no colour of its own: the colour given when it is painted counts (white on a blue button, grey when disabled)
    ui.painter().layout_no_wrap(text.to_owned(), f, Color32::PLACEHOLDER)
}

// ---- Dialog -------------------------------------------------------------------------------------------------------

/// style/Dialog.qml: centred panel (radius 10, strong border), bold title left at 20 px over a separator, content with
/// 20 px sides, buttons bottom right (`buttons` / `ok_cancel`). Modal by default (dark backdrop, Esc closes when
/// `open` is given); `modeless` = a movable window without backdrop (Variables, Align).
pub struct Dialog<'o> {
    title: String,
    id: egui::Id,
    open: Option<&'o mut bool>,
    modeless: Option<(egui::Pos2, egui::Align2)>,
    width: Option<f32>,
    close: bool,
    flush: bool,
    dock: Option<Rect>,
    steady: bool,
}

impl<'o> Dialog<'o> {
    pub fn new(title: impl Into<String>) -> Self {
        let title = title.into();
        Dialog { id: egui::Id::new(("dialog", title.clone())), title, open: None, modeless: None, width: None, close: false, flush: false, dock: None, steady: false }
    }
    /// stable id when the title changes (e.g. "New …" / "Edit …")
    pub fn id(mut self, id: impl std::hash::Hash + std::fmt::Debug) -> Self {
        self.id = egui::Id::new(("dialog", id));
        self
    }
    /// Esc sets it to false
    pub fn open(mut self, open: &'o mut bool) -> Self {
        self.open = Some(open);
        self
    }
    /// `pivot`: which corner of the dialog sits at `pos` (Qt x/y bindings, e.g. right-anchored)
    pub fn modeless(mut self, pos: egui::Pos2, pivot: egui::Align2) -> Self {
        self.modeless = Some((pos, pivot));
        self
    }
    /// fills `rect` (a side panel the app keeps free for it): square edges, no shadow, as tall as the rect
    pub fn docked(mut self, rect: Rect) -> Self {
        self.modeless = Some((rect.min, egui::Align2::LEFT_TOP));
        self.width = Some(rect.width() - 42.0);
        self.dock = Some(rect);
        self
    }
    /// standardButtons: Dialog.Close (clears `open`)
    pub fn close_footer(mut self) -> Self {
        self.close = true;
        self
    }
    /// `padding: 0` (JobsDialog.qml): content edge to edge under the title; the footer keeps its margins
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))] // the Jobs dialog is desktop-only
    pub fn flush(mut self) -> Self {
        self.flush = true;
        self
    }
    /// A window whose height follows what is ticked in it: once it is up its top stays where it is. Centred again at every
    /// change, the rows moved away under the mouse and the next click hit another one.
    pub fn steady_top(mut self) -> Self {
        self.steady = true;
        self
    }
    /// content width (without the 20 px sides)
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    pub fn show<R>(self, ctx: &egui::Context, add: impl FnOnce(&mut Ui) -> R) -> R {
        let Dialog { title, id, open, modeless, width, close, flush, dock, steady } = self;
        let closed = std::cell::Cell::new(false);
        // a dialog that can be closed always shows a × in its title bar (a modeless one has no Esc and maybe no footer)
        let closable = open.is_some();
        let frame = if dock.is_some() {
            egui::Frame::new().fill(panel()).stroke(Stroke::new(1.0, border()))
        } else {
            egui::Frame::new().fill(panel()).corner_radius(10).stroke(Stroke::new(1.0, border_strong())).shadow(ctx.global_style().visuals.window_shadow)
        };
        let title2 = title.clone();
        let body = |ui: &mut Ui| {
            frame.show(ui, |ui| {
                if let Some(d) = dock {
                    ui.set_min_height(d.height() - 2.0);
                }
                let top = ui.cursor().min;
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.allocate_exact_size(vec2(0.0, 46.0), Sense::hover());
                // the right side's 20 px go inside the scroll area, so its scroll bar sits against the dialog's edge (owner: "the
                // scroll bar is not flush")
                let pad: i8 = if flush || dock.is_some() { 0 } else { 20 };
                let m = if flush { egui::Margin { left: 1, right: 1, top: 14, bottom: 0 } } else { egui::Margin { left: 20, right: 20 - pad, top: 14, bottom: 16 } };
                let r = egui::Frame::new().inner_margin(m).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 6.0;
                    // never wider than the window either (a phone): 16 px gutters, wider content scrolls sideways
                    let max_w = ui.ctx().content_rect().width() - 32.0 - if flush { 2.0 } else { 40.0 };
                    if let Some(w) = width {
                        ui.set_width(w.min(max_w) + pad as f32);
                    }
                    // never taller than the window: the content scrolls, the Close footer stays
                    // (a modeless dialog starts below the top of the window: that much less room)
                    let down = modeless.map_or(0.0, |(pos, _)| (pos.y - ui.ctx().content_rect().top()).max(0.0));
                    let max_h = match dock {
                        Some(d) => d.height() - 46.0 - 32.0,
                        None => ui.ctx().content_rect().height() - down - 46.0 - 30.0 - if close { 62.0 } else { 0.0 } - 24.0,
                    };
                    // sideways only in a narrow window: a sideways scroll keeps an auto-sized dialog from growing to its
                    // content (Job Setup's right column collapsed on the desktop)
                    // (or one wider than this window: the machine browser's right half was cut off on a tablet)
                    // or an auto-sized one whose content came out wider last time (Job Setup in German on a small laptop: cut
                    // off on both sides, its OK out of reach)
                    let too_wide = id.with("too-wide");
                    let narrow = ui.ctx().content_rect().width() < 760.0 || width.is_some_and(|w| w > max_w) || ui.data(|d| d.get_temp::<bool>(too_wide)).unwrap_or(false);
                    let r = egui::ScrollArea::new([narrow, true]).content_margin(egui::Margin { right: pad, ..Default::default() }).max_width(max_w.max(120.0) + pad as f32).max_height(max_h.max(120.0)).min_scrolled_height(max_h.max(120.0)).show(ui, add);
                    let (over, r) = (r.content_size.x > max_w + pad as f32 + 1.0, r.inner);
                    if ui.data(|d| d.get_temp::<bool>(too_wide)).unwrap_or(false) != over {
                        ui.data_mut(|d| d.insert_temp(too_wide, over));
                        ui.ctx().request_repaint();
                    }
                    if close {
                        let hit = if flush {
                            egui::Frame::new().inner_margin(egui::Margin { left: 0, right: 19, top: 2, bottom: 11 }).show(ui, |ui| {
                                ui.set_width(ui.available_width()); // button_row aligns to the right edge of the content
                                button_row(ui, &[(crate::i18n::t("Close"), false)], 84.0).is_some()
                            }).inner
                        } else {
                            egui::Frame::new().inner_margin(egui::Margin { right: pad, ..Default::default() }).show(ui, close_button).inner
                        };
                        if hit {
                            closed.set(true);
                        }
                    }
                    r
                });
                let w = ui.min_rect().width();
                let g = ui.painter().layout_no_wrap(title2, bold(FONT_SIZE + 3.0), crate::theme::text());
                ui.painter().galley(pos2(top.x + 20.0, top.y + 23.0 - g.size().y / 2.0), g, crate::theme::text());
                if closable {
                    let x = Rect::from_center_size(pos2(top.x + w - 25.0, top.y + 23.0), vec2(28.0, 28.0));
                    let resp = ui.interact(x, id.with("close×"), Sense::click()).on_hover_text(crate::i18n::t("Close"));
                    if resp.hovered() {
                        ui.painter().rect_filled(x, 6.0, raised());
                    }
                    let (c, r) = (x.center(), 5.0);
                    let col = if resp.hovered() { crate::theme::text() } else { text_dim() };
                    for d in [vec2(r, r), vec2(r, -r)] {
                        ui.painter().line_segment([c - d, c + d], Stroke::new(1.6, col));
                    }
                    if resp.clicked() {
                        closed.set(true);
                    }
                }
                ui.painter().rect_filled(Rect::from_min_size(pos2(top.x + 1.0, top.y + 45.0), vec2(w - 2.0, 1.0)), 0.0, border());
                r.inner
            })
            .inner
        };
        match modeless {
            None => {
                let mut m = egui::Modal::new(id).backdrop_color(Color32::from_black_alpha(0x66)).frame(egui::Frame::NONE);
                if let Some(h) = ctx.memory(|m| m.area_rect(id)).map(|r| r.height()).filter(|_| steady) {
                    // (last frame shown, frames up, top): the first few frames find the height, then the top only goes up, when
                    // the window would run out at the bottom
                    let (key, frame, room) = (id.with("steady-top"), ctx.cumulative_frame_nr(), ctx.content_rect().height());
                    let (last, up, top) = ctx.data(|d| d.get_temp::<(u64, u32, f32)>(key)).unwrap_or_default();
                    let up = if last + 1 < frame { 0 } else { up + u32::from(last != frame) };
                    let top = if up < 4 { (room - h) / 2.0 } else { top.min(room - h - 8.0) }.max(8.0);
                    ctx.data_mut(|d| d.insert_temp(key, (frame, up, top)));
                    m = m.area(egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, vec2(0.0, top)));
                }
                let r = m.show(ctx, body);
                if let Some(o) = open {
                    if closed.get() || (r.is_top_modal && !r.any_popup_open && ctx.input(|i| i.key_pressed(egui::Key::Escape))) {
                        *o = false;
                    }
                }
                r.inner
            }
            Some((pos, pivot)) => {
                let mut out = None;
                egui::Window::new(&title).id(id).title_bar(false).resizable(false).frame(egui::Frame::NONE).pivot(pivot).fixed_pos(pos).show(ctx, |ui| out = Some(body(ui)));
                if let (Some(o), true) = (open, closed.get()) {
                    *o = false;
                }
                // a window that was not shown this frame (never happens with title_bar(false)) has no result
                out.unwrap_or_else(|| panic!("dialog {title} not shown"))
            }
        }
    }
}

/// A row or tile an app paints by hand: its name for screen readers, and an outline while the keyboard is on it (Tab
/// reached it, Space picked it, and nothing showed where one was).
pub fn painted_row(ui: &Ui, r: &Response, selected: bool, name: &str) {
    r.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, name));
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.shrink(1.0), 4.0, Stroke::new(1.0, crate::theme::accent()), egui::StrokeKind::Inside);
    }
}

/// "Delete “X”?" in the row itself, for a delete that no Undo brings back: Some(true) = yes, Some(false) = keep it.
pub fn sure(ui: &mut Ui, question: &str, yes: &str) -> Option<bool> {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(question).color(crate::theme::danger()));
        let (y, n) = (ui.button(yes).clicked(), ui.button(crate::i18n::t("Keep")).clicked());
        if y { Some(true) } else if n { Some(false) } else { None }
    })
    .inner
}

/// DialogButtonBox: right-aligned buttons in the given order (min 84 px, `true` = the blue primary one), 26 px above.
/// Returns the index clicked.
pub fn buttons(ui: &mut Ui, list: &[(&str, bool)]) -> Option<usize> {
    ui.add_space(26.0 - ui.spacing().item_spacing.y);
    // In a dialog taller than the window the content scrolls: when this row would be below the visible part it is
    // drawn stuck to the bottom edge instead (its place in the content is kept), so OK / Cancel are always in reach.
    // content wider than the window (a phone) scrolls sideways: the row keeps to the part that shows
    let (clip, at) = (ui.clip_rect(), ui.cursor().min);
    let right = ui.min_rect().right().min(clip.right());
    if at.y + CONTROL_HEIGHT > clip.bottom() + 0.5 && clip.height() > 3.0 * CONTROL_HEIGHT {
        ui.allocate_exact_size(vec2(1.0, CONTROL_HEIGHT), Sense::hover());
        // (inside the dialog: an area that scrolls only up and down clips at the window's edge sideways)
        let own = ui.min_rect();
        let strip = Rect::from_min_max(pos2(clip.left().max(own.left()), clip.bottom() - CONTROL_HEIGHT - 12.0), pos2(clip.right().min(own.right() + 18.0), clip.bottom()));
        ui.painter().rect_filled(strip, 0.0, panel());
        ui.painter().hline(strip.x_range(), strip.top(), Stroke::new(1.0, border()));
        let mut pinned = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(at.x, strip.top() + 8.0), pos2(right, clip.bottom()))));
        return button_row_to(&mut pinned, list, 84.0, right);
    }
    button_row_to(ui, list, 84.0, right)
}

/// Right-aligned row of buttons in the given order (`true` = primary), each at least `min_w` wide
pub fn button_row(ui: &mut Ui, list: &[(&str, bool)], min_w: f32) -> Option<usize> {
    // right edge = the content above (auto-sized dialogs and popups have no fixed width)
    let right = ui.min_rect().right();
    button_row_to(ui, list, min_w, right)
}

fn button_row_to(ui: &mut Ui, list: &[(&str, bool)], min_w: f32, right: f32) -> Option<usize> {
    let ws: Vec<f32> = list.iter().map(|(t, _)| (galley(ui, t, font(FONT_SIZE)).size().x + 28.0).max(min_w)).collect();
    let total = ws.iter().sum::<f32>() + 8.0 * (list.len().saturating_sub(1)) as f32;
    let mut hit = None;
    let bad = bad_field(ui).filter(|_| list.iter().any(|(_, primary)| *primary));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        // the reason sits on the row itself, left of the buttons (a line above pushed them out of a pinned row)
        if let Some(text) = &bad {
            let room = right - ui.cursor().left() - total - 12.0;
            if room > 60.0 {
                let msg = egui::RichText::new(crate::i18n::tf("Can't read “{text}”. Fix the outlined box, then try again.", &[("text", text)])).color(orange());
                ui.allocate_ui_with_layout(vec2(room, CONTROL_HEIGHT), egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(msg).truncate()));
            }
        }
        ui.add_space((right - ui.cursor().left() - total).max(0.0));
        for (i, (t, primary)) in list.iter().enumerate() {
            let on = !(*primary && bad.is_some());
            if ui.add_enabled_ui(on, |ui| Button::new(*t).primary(*primary).min_width(ws[i]).ui(ui)).inner.clicked() && on {
                hit = Some(i);
            }
        }
    });
    hit
}

/// A `w` px wide item flush with the right edge of the content above (right-to-left layouts would grow an
/// auto-sized dialog to the whole screen)
pub fn right<R>(ui: &mut Ui, w: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    let right = ui.min_rect().right();
    ui.horizontal(|ui| {
        ui.add_space((right - ui.cursor().left() - w).max(0.0));
        add(ui)
    })
    .inner
}

/// OK (primary, Enter) / Cancel (Esc) footer: (ok, cancel)
pub fn ok_cancel(ui: &mut Ui) -> (bool, bool) {
    ok_cancel_text(ui, "OK")
}
pub fn ok_cancel_text(ui: &mut Ui, ok_text: &str) -> (bool, bool) {
    let hit = buttons(ui, &[(ok_text, true), (crate::i18n::t("Cancel"), false)]);
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter) && !i.modifiers.shift, i.key_pressed(egui::Key::Escape)));
    let multiline = ui.ctx().memory(|m| m.focused()).and_then(|id| ui.ctx().read_response(id)).is_some_and(|r| r.rect.height() > 40.0);
    let popup = egui::Popup::is_any_open(ui.ctx()) || multiline;
    (hit == Some(0) || (enter && hit.is_none() && !popup && bad_field(ui).is_none()), hit == Some(1) || (esc && !popup))
}
/// single Close button (Esc)
pub fn close_button(ui: &mut Ui) -> bool {
    buttons(ui, &[(crate::i18n::t("Close"), false)]).is_some()
}

/// style/Popup.qml frame: panel, radius 8, strong border, 12 px padding
pub fn popup_frame() -> egui::Frame {
    egui::Frame::new().fill(panel()).corner_radius(RADIUS + 2).stroke(Stroke::new(1.0, border_strong())).inner_margin(12).shadow(egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(90) })
}

/// style/ItemDelegate.qml row: full-width, radius 5, accent when selected (white text), raised on hover; returns the
/// row's click response (widgets inside keep their own clicks)
pub fn list_row(ui: &mut Ui, selected: bool, add: impl FnOnce(&mut Ui)) -> Response {
    let bg = ui.painter().add(egui::Shape::Noop);
    // the row's click area goes in BEFORE the buttons inside it, so they sit on top and keep their clicks (it went
    // in after them and swallowed them: a post's Export button did nothing, ticket #269). Its size is last frame's.
    // ponytail: one frame late while the list scrolls; ask egui for an interaction layer below if that ever matters
    let id = ui.next_auto_id().with("row");
    let early = ui.data(|d| d.get_temp::<egui::Rect>(id)).map(|rect| ui.interact(rect, id, Sense::click()));
    let inner = ui.scope(|ui| {
        // text that can be marked with the mouse lies over the click area and took the click: only a row's empty part worked
        ui.style_mut().interaction.selectable_labels = false;
        if selected {
            ui.visuals_mut().override_text_color = Some(Color32::WHITE);
        }
        egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 10, top: 6, bottom: 6 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
    });
    let rect = inner.inner.response.rect;
    ui.data_mut(|d| d.insert_temp(id, rect));
    let r = match early {
        Some(r) if r.rect == rect => r,
        _ => {
            ui.ctx().request_repaint();
            ui.interact(rect, id.with("first"), Sense::click())
        }
    };
    let fill = if selected { accent() } else if r.hovered() { raised_hover() } else { Color32::TRANSPARENT };
    ui.painter().set(bg, egui::epaint::RectShape::filled(rect, 5.0, fill));
    r
}

// ---- Button -------------------------------------------------------------------------------------------------------

/// style/Button.qml: 30 px, raised grey with a dark border; `primary` = blue; `flat` = no fill until hovered
pub struct Button {
    text: String,
    primary: bool,
    flat: bool,
    min_width: f32,
    icon: Option<(&'static str, bool)>,
    /// a colour of its own: (colour, solid). Outlined = a tint and a border in it; solid = filled with it
    tone: Option<(Color32, bool)>,
}

impl Button {
    pub fn new(text: impl Into<String>) -> Self {
        Button { text: text.into(), primary: false, flat: false, min_width: 0.0, icon: None, tone: None }
    }
    /// app/icons glyph before the text (`after`: behind it), in the text colour: arrows the web fonts lack (⇤ ⤒ ⇄)
    pub fn icon(mut self, name: &'static str, after: bool) -> Self {
        self.icon = Some((name, after));
        self
    }
    pub fn primary(mut self, on: bool) -> Self {
        self.primary = on;
        self
    }
    pub fn flat(mut self) -> Self {
        self.flat = true;
        self
    }
    /// a colour of its own (GBurn: amber outline = moves the machine, solid = fires the laser or stops it)
    pub fn tone(mut self, colour: Color32, solid: bool) -> Self {
        self.tone = Some((colour, solid));
        self
    }
    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }
}

impl Widget for Button {
    fn ui(self, ui: &mut Ui) -> Response {
        let g = galley(ui, &self.text, font(FONT_SIZE));
        // an icon alone: just the icon with narrow sides (fits a 36 px cell), no gap for text
        let iw = if self.icon.is_some() { 14.0 + if self.text.is_empty() { 0.0 } else { 5.0 } } else { 0.0 };
        let pad = if self.text.is_empty() && self.icon.is_some() { 14.0 } else { 28.0 };
        let (rect, resp) = ui.allocate_exact_size(vec2((g.size().x + iw + pad).max(self.min_width), CONTROL_HEIGHT), Sense::click());
        let on = ui.is_enabled();
        let (hov, down) = (resp.hovered() && on, resp.is_pointer_button_down_on() && on);
        let fill = if !on {
            raised()
        } else if self.primary {
            if down { accent_down() } else if hov { accent_hover() } else { accent() }
        } else if down {
            raised_down()
        } else if hov {
            raised_hover()
        } else if self.flat {
            Color32::TRANSPARENT
        } else {
            raised()
        };
        let mut border = if self.flat && !hov { Stroke::NONE } else { Stroke::new(1.0, if resp.has_focus() { accent() } else if self.primary { accent_hover() } else { border() }) };
        let mut fill = fill;
        let mut col = if !on { text_disabled() } else if self.primary { Color32::WHITE } else { crate::theme::text() };
        if let (Some((c, solid)), true) = (self.tone, on) {
            let k = if down { 0.75 } else if hov { 0.9 } else { 1.0 };
            if solid {
                fill = Color32::from_rgb((c.r() as f32 * k) as u8, (c.g() as f32 * k) as u8, (c.b() as f32 * k) as u8);
                border = Stroke::new(1.0, fill);
                col = if c.r() as u32 + c.g() as u32 + c.b() as u32 > 480 { Color32::from_gray(24) } else { Color32::WHITE };
            } else {
                fill = c.gamma_multiply(if down { 0.38 } else if hov { 0.28 } else { 0.16 });
                border = Stroke::new(1.0, c.gamma_multiply(0.85));
                col = c;
            }
        }
        let p = ui.painter();
        p.rect(rect, RADIUS, fill, border, StrokeKind::Inside);
        let left = rect.center().x - (g.size().x + iw) / 2.0;
        let text_x = match self.icon {
            Some((name, after)) => {
                let ix = if after { left + g.size().x + 5.0 } else { left };
                crate::icons::paint(ui, name, Rect::from_min_size(pos2(ix, rect.center().y - 7.0), vec2(14.0, 14.0)), 14.0, col);
                if after { left } else { left + iw }
            }
            None => left,
        };
        p.galley(pos2(text_x, rect.center().y - g.size().y / 2.0), g, col);
        let label = if self.text.is_empty() { self.icon.map_or("", |(n, _)| n) } else { &self.text };
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, on, label));
        resp
    }
}

// ---- TextField / ComboBox ------------------------------------------------------------------------------------------

/// style/TextField.qml metrics: 28 px tall, 9 px sides (colours come from the egui visuals)
pub fn field<'t>(text: &'t mut dyn egui::TextBuffer) -> egui::TextEdit<'t> {
    egui::TextEdit::singleline(text).margin(egui::Margin { left: 9, right: 9, top: 5, bottom: 5 }).min_size(vec2(0.0, CONTROL_HEIGHT - 2.0)).font(font(FONT_SIZE))
}

/// Height for the result list of a browser dialog (bit catalog, machines): everything the window leaves after the
/// dialog's title, margins and Close row (about 170 px) and `above` px of filters over the list. The dialog then
/// fills the window instead of leaving it half empty.
pub fn list_height(ui: &Ui, above: f32) -> f32 {
    (ui.ctx().content_rect().height() - 170.0 - above).max(220.0)
}

/// A dialog's search box takes the keyboard as soon as the dialog shows (nothing else focused yet), so typing
/// filters straight away.
pub fn focus_first(ui: &Ui, r: &egui::Response) {
    // once, as it opens: asked for again at every frame, the field took the focus back before Enter or Esc could count
    let (id, now) = (r.id.with("focus_first"), ui.ctx().cumulative_pass_nr());
    let before = ui.data_mut(|d| {
        let b = d.get_temp::<u64>(id);
        d.insert_temp(id, now);
        b
    });
    if before.is_none_or(|b| b + 1 < now) {
        r.request_focus();
    }
}

/// Focused text fields get the accent border (Qt activeFocus); egui draws focus with the white selection stroke,
/// which also colours selected text, so the ring is painted over once per frame here.
pub fn focus_ring(ctx: &egui::Context) {
    let Some(id) = ctx.memory(|m| m.focused()) else { return };
    if let Some(r) = ctx.read_response(id) {
        // text fields sense click + drag (buttons only click); frameless edits are shorter than a field
        if r.sense.senses_drag() && r.rect.height() >= CONTROL_HEIGHT - 4.0 {
            ctx.layer_painter(r.layer_id).with_clip_rect(r.interact_rect.expand(1.0)).rect_stroke(r.rect, RADIUS - 1, Stroke::new(1.0, accent()), StrokeKind::Inside);
        }
    }
}

/// Call last in each frame. Focus held by a widget that drew no AccessKit node this frame (a window's invisible first
/// sizing pass: the command palette's search box) made accesskit_consumer panic with "Focused ID … is not in the
/// node list", which stops the app as soon as VoiceOver or another accessibility client is listening.
pub fn focus_in_tree(ctx: &egui::Context) {
    if let Some(id) = ctx.memory(|m| m.focused()) {
        ctx.accesskit_node_builder(id, |_| ());
    }
}

/// Call once per frame. A text field reached with Tab gets all its text selected, so typing replaces the number and
/// an arrow key goes to either end (ticket #43; a click still places the cursor). Focus moves to the next field at the
/// start or the end of the frame that saw the Tab, so the selection is set once the new field holds the focus.
pub fn select_on_tab(ctx: &egui::Context) {
    let (was, tabbed) = (egui::Id::new("tab-select-was"), egui::Id::new("tab-select-tabbed"));
    let now = ctx.memory(|m| m.focused());
    let (before, left) = ctx.data(|d| (d.get_temp::<Option<egui::Id>>(was).flatten(), d.get_temp::<u8>(tabbed).unwrap_or(0)));
    let tab_now = ctx.input(|i| i.key_pressed(egui::Key::Tab));
    let tab = tab_now || left > 0; // egui may move the focus in the very frame that sees the Tab, or at its end
    if let Some(id) = now.filter(|n| tab && Some(*n) != before) {
        if let Some(mut st) = egui::text_edit::TextEditState::load(ctx, id) {
            use egui::text::{CCursor, CCursorRange};
            st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(usize::MAX)))); // clamped to the text
            st.store(ctx, id);
            ctx.request_repaint();
        }
    }
    ctx.data_mut(|d| {
        d.insert_temp(was, now);
        // a Tab counts for the next two frames only, so a later click into a field never selects everything
        d.insert_temp(tabbed, if tab_now { 2u8 } else if now == before { left.saturating_sub(1) } else { 0 });
    });
}

/// style/ComboBox.qml: 30 px, 10 px text inset, chevron at the right. Wraps egui's ComboBox so its full 30 px
/// height counts in grids and rows (egui registers only the text height).
pub struct Combo {
    inner: egui::ComboBox,
    width: f32,
}

pub fn combo_box(id: impl std::hash::Hash + std::fmt::Debug) -> Combo {
    // a long choice (another language) is cut short in the closed box instead of widening it
    Combo { inner: egui::ComboBox::from_id_salt(id).height(320.0).truncate().icon(|ui, rect, _v, _open| chevron(ui.painter(), rect, if ui.is_enabled() { text_dim() } else { text_disabled() })), width: 100.0 }
}

impl Combo {
    pub fn selected_text(mut self, t: impl Into<WidgetText>) -> Self {
        self.inner = self.inner.selected_text(t);
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.inner = self.inner.width(w);
        self.width = w;
        self
    }
    /// how tall the open list may get (320 unless set)
    pub fn height(mut self, h: f32) -> Self {
        self.inner = self.inner.height(h);
        self
    }
    pub fn show_ui<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<Option<R>> {
        let layout = if ui.layout().prefer_right_to_left() { egui::Layout::right_to_left(egui::Align::Center) } else { egui::Layout::left_to_right(egui::Align::Center) };
        ui.allocate_ui_with_layout(vec2(self.width, CONTROL_HEIGHT), layout, |ui| {
            ui.spacing_mut().button_padding = vec2(10.0, 7.0);
            ui.spacing_mut().interact_size.y = CONTROL_HEIGHT; // egui centres an interact-height row inside: keep it flush
            let mut r = self.inner.show_ui(ui, add);
            r.response = r.response.on_hover_cursor(egui::CursorIcon::PointingHand); // it opens on a click, like a button
            r
        })
        .inner
    }
}

/// 10×6 down chevron centred in `rect`
pub fn chevron(p: &egui::Painter, rect: Rect, col: Color32) {
    let c = rect.center();
    p.add(egui::Shape::line(vec![c + vec2(-4.2, -2.2), c + vec2(0.0, 2.0), c + vec2(4.2, -2.2)], Stroke::new(1.6, col)));
}

// ---- CheckBox / Switch / RadioButton -------------------------------------------------------------------------------

/// style/CheckBox.qml: 18 px rounded box, blue when ticked with a white tick
pub struct CheckBox<'a> {
    on: &'a mut bool,
    text: WidgetText,
}

impl<'a> CheckBox<'a> {
    pub fn new(on: &'a mut bool, text: impl Into<WidgetText>) -> Self {
        CheckBox { on, text: text.into() }
    }
}

impl Widget for CheckBox<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let enabled = ui.is_enabled();
        // wraps like a Label: in the dialog column (narrow windows), not inside grids / rows, which size to their content
        let room = (ui.available_width() - 34.0).max(60.0);
        let g = self.text.into_galley(ui, None, room, egui::FontSelection::FontId(font(FONT_SIZE)));
        let tw = if g.size().x > 0.0 { 8.0 + g.size().x + 4.0 } else { 0.0 };
        let (rect, mut resp) = ui.allocate_exact_size(vec2(4.0 + 18.0 + tw, (g.size().y + 12.0).max(30.0)), Sense::click());
        if resp.clicked() {
            *self.on = !*self.on;
            resp.mark_changed();
        }
        let on = *self.on;
        let p = ui.painter();
        let bx = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - 9.0), vec2(18.0, 18.0));
        let down = resp.is_pointer_button_down_on();
        let fill = if !enabled { bg() } else if on { if down { accent_down() } else { accent() } } else if down { raised_down() } else { crate::theme::field() };
        let border = if !enabled { border() } else if on { accent_hover() } else if resp.hovered() { accent() } else { border_strong() };
        p.rect(bx, 4.0, fill, Stroke::new(1.0, border), StrokeKind::Inside);
        if on {
            let o = bx.left_top();
            p.add(egui::Shape::line(vec![o + vec2(4.0, 9.5), o + vec2(7.5, 13.0), o + vec2(14.0, 5.5)], Stroke::new(2.0, if enabled { Color32::WHITE } else { text_disabled() })));
        }
        let col = if enabled { crate::theme::text() } else { text_disabled() };
        let label = g.text().to_owned();
        p.galley(pos2(bx.right() + 8.0, rect.center().y - g.size().y / 2.0), g, col);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, &label));
        resp
    }
}

pub fn checkbox(ui: &mut Ui, on: &mut bool, label: impl Into<WidgetText>) -> Response {
    ui.add(CheckBox::new(on, label))
}

/// style/Switch.qml: 36×20 pill with a 16 px knob, label after it
pub fn switch(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    // a long label (another language, a narrow panel) wraps under itself instead of widening the row
    let room = (ui.available_width() - 52.0).max(60.0);
    let g = ui.painter().layout(label.to_owned(), font(FONT_SIZE), crate::theme::text(), room);
    let (rect, mut resp) = ui.allocate_exact_size(vec2(36.0 + 8.0 + g.size().x + 8.0, (g.size().y + 4.0).max(22.0)), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let p = ui.painter();
    let track = Rect::from_min_size(pos2(rect.left() + 4.0, rect.center().y - 10.0), vec2(36.0, 20.0));
    p.rect(track, 10.0, if *on { accent() } else { raised() }, Stroke::new(1.0, if *on { accent_hover() } else { border_strong() }), StrokeKind::Inside);
    let kx = if *on { track.right() - 10.0 } else { track.left() + 10.0 };
    p.circle_filled(pos2(kx, track.center().y), 8.0, if *on { Color32::WHITE } else { text_dim() });
    p.galley(pos2(track.right() + 8.0, rect.center().y - g.size().y / 2.0), g, crate::theme::text());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, label));
    resp
}

/// style/RadioButton.qml: 18 px ring, 8 px accent dot when checked
pub fn radio(ui: &mut Ui, checked: bool, label: &str) -> Response {
    let enabled = ui.is_enabled();
    let g = galley(ui, label, font(FONT_SIZE));
    let (rect, resp) = ui.allocate_exact_size(vec2(4.0 + 18.0 + 8.0 + g.size().x + 4.0, 30.0), Sense::click());
    let p = ui.painter();
    let c = pos2(rect.left() + 13.0, rect.center().y);
    p.circle(c, 8.5, if enabled { crate::theme::field() } else { bg() }, Stroke::new(1.0, if checked || resp.hovered() { accent() } else { border_strong() }));
    if checked {
        p.circle_filled(c, 4.0, accent());
    }
    p.galley(pos2(rect.left() + 30.0, rect.center().y - g.size().y / 2.0), g, if enabled { crate::theme::text() } else { text_disabled() });
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, enabled, checked, label));
    resp
}
pub fn radio_value<T: PartialEq>(ui: &mut Ui, cur: &mut T, v: T, label: &str) -> Response {
    let mut r = radio(ui, *cur == v, label);
    if r.clicked() && *cur != v {
        *cur = v;
        r.mark_changed();
    }
    r
}

// ---- SpinBox ------------------------------------------------------------------------------------------------------

/// style/SpinBox.qml: field with − / + buttons at the right, typed value clamped on Enter / focus loss
pub struct SpinBox<'a, N: egui::emath::Numeric> {
    v: &'a mut N,
    lo: f64,
    hi: f64,
    step: f64,
    decimals: usize,
    width: f32,
}

impl<'a, N: egui::emath::Numeric> SpinBox<'a, N> {
    pub fn new(v: &'a mut N, range: std::ops::RangeInclusive<N>) -> Self {
        SpinBox { v, lo: range.start().to_f64(), hi: range.end().to_f64(), step: 1.0, decimals: 0, width: 110.0 }
    }
    pub fn step(mut self, s: f64) -> Self {
        self.step = s;
        self
    }
    pub fn decimals(mut self, d: usize) -> Self {
        self.decimals = d;
        self
    }
    pub fn width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }
}

impl<N: egui::emath::Numeric> Widget for SpinBox<'_, N> {
    fn ui(self, ui: &mut Ui) -> Response {
        let enabled = ui.is_enabled();
        let fmt = |v: f64| format!("{v:.*}", self.decimals);
        // never narrower than the value it shows needs beside the − + buttons (64 px of padding and buttons)
        let widest: String = format!("{:>2}", fmt(self.v.to_f64())).chars().take(10).collect();
        let need = 64.0 + ui.painter().layout_no_wrap(widest, font(FONT_SIZE), crate::theme::text()).size().x + 8.0;
        let (rect, mut resp) = ui.allocate_exact_size(vec2(self.width.max(need), CONTROL_HEIGHT), Sense::hover());
        let id = resp.id;
        let p = ui.painter().clone();
        let edit_id = id.with("edit");
        let focused = ui.memory(|m| m.has_focus(edit_id));
        p.rect(rect, RADIUS, if enabled { crate::theme::field() } else { bg() }, Stroke::new(1.0, if focused { accent() } else { border() }), StrokeKind::Inside);
        // the text being typed, or text left behind that could not be read (kept and outlined, not quietly dropped)
        let mut text = ui.data(|d| d.get_temp::<String>(edit_id)).unwrap_or_else(|| fmt(self.v.to_f64()));
        let tr = Rect::from_min_max(pos2(rect.left() + 10.0, rect.top() + 1.0), pos2(rect.right() - 54.0, rect.bottom() - 1.0));
        // a child Ui, not ui.put: put moves the parent's cursor back to the field's right edge (labels after the spin box
        // would land on its buttons)
        let te = ui.new_child(egui::UiBuilder::new().max_rect(tr).layout(egui::Layout::centered_and_justified(egui::Direction::TopDown))).add(egui::TextEdit::singleline(&mut text).id(edit_id).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).vertical_align(egui::Align::Center).font(font(FONT_SIZE)).text_color(if enabled { crate::theme::text() } else { text_disabled() }));
        let (lo, hi) = (self.lo, self.hi);
        let set = |cur: &mut N, v: f64, resp: &mut Response| {
            let v = v.clamp(lo, hi);
            let v = if N::INTEGRAL { v.round() } else { v };
            if v != cur.to_f64() {
                *cur = N::from_f64(v);
                resp.mark_changed();
            }
        };
        if te.has_focus() {
            ui.data_mut(|d| d.insert_temp(edit_id, text.clone()));
        }
        select_on_focus(ui, &te, &text);
        let unreadable = !text.trim().is_empty() && gcarve_core::expr::typed_number(&text).is_none();
        if te.lost_focus() && !unreadable {
            if let Some(v) = gcarve_core::expr::typed_number(&text) {
                set(self.v, v, &mut resp);
            }
            ui.data_mut(|d| d.remove::<String>(edit_id));
        }
        if unreadable {
            flag_bad_field(ui, &resp, &text);
        }
        for (k, glyph, dir) in [(0, "+", 1.0), (1, "−", -1.0)] {
            let x = rect.right() - 4.0 - 22.0 * (k as f32 + 1.0) - 2.0 * k as f32;
            let br = Rect::from_min_size(pos2(x, rect.top() + 4.0), vec2(22.0, rect.height() - 8.0));
            let b = ui.interact(br, id.with(k), Sense::click());
            let fill = if b.is_pointer_button_down_on() && enabled { accent() } else if b.hovered() && enabled { raised_hover() } else { raised() };
            p.rect(br, 4.0, fill, Stroke::new(1.0, border()), StrokeKind::Inside);
            p.text(br.center(), egui::Align2::CENTER_CENTER, glyph, bold(14.0), if enabled { crate::theme::text() } else { text_disabled() });
            b.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, glyph));
            if b.clicked() {
                ui.data_mut(|d| d.remove::<String>(edit_id)); // a step starts from the number, not from typed text
                let nv = self.v.to_f64() + dir * self.step;
                set(self.v, nv, &mut resp);
            }
        }
        resp
    }
}

// ---- TabButton / NumField -----------------------------------------------------------------------------------------

/// style/TabButton.qml: 36 px tall, raised when selected with a 2 px accent bar along the bottom
pub fn tab(ui: &mut Ui, selected: bool, text: &str, accent: Color32) -> Response {
    let g = galley(ui, text, font(FONT_SIZE));
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 24.0, 36.0), Sense::click());
    let p = ui.painter();
    let fill = if selected { raised() } else if resp.hovered() { row_hover() } else { Color32::TRANSPARENT };
    p.rect_filled(rect, 0.0, fill);
    if selected {
        p.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - 2.0), rect.right_bottom()), 0.0, accent);
    }
    let col = if selected || resp.hovered() { crate::theme::text() } else { text_dim() };
    p.galley(rect.center() - g.size() / 2.0, g, col);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), selected, text));
    resp
}

/// NumField.qml: a text field with the unit badge inside at the right (empty text shows the unit as a placeholder)
pub fn unit_field(ui: &mut Ui, text: &mut String, suffix: &str, width: f32) -> Response {
    let badge = ui.painter().layout_no_wrap(suffix.to_owned(), font(11.0), text_dim());
    let bw = if suffix.is_empty() { 0 } else { badge.size().x as i8 + 4 };
    let r = ui.add_sized([width, CONTROL_HEIGHT - 2.0], field(text).hint_text(suffix).margin(egui::Margin { left: 9, right: 8 + bw, top: 5, bottom: 5 }));
    if !suffix.is_empty() {
        ui.painter().galley(pos2(r.rect.right() - 7.0 - badge.size().x, r.rect.center().y - badge.size().y / 2.0), badge, text_dim());
    }
    select_on_focus(ui, &r, text);
    r
}

/// A click or Tab into a value box selects what is in it, so typing replaces the old value (owner 2026-12-15:
/// a thickness typed after a click was added to the old number, "0.7500.5", and then quietly not taken). A second
/// click places the cursor; a drag still selects a part. The selection goes in once the button is up: while it
/// is held the text edit keeps moving the cursor to the pointer.
pub fn select_on_focus(ui: &Ui, r: &Response, text: &str) {
    // pending; true once the mouse has moved further than a click does. Not `r.clicked()`: for egui a press over
    // 0.8 s (or a few slow frames) is no click, and typing was then added to the old number (GBurn, 2026-12-22)
    let pend = r.id.with("select-on-focus");
    if r.gained_focus() {
        ui.data_mut(|d| d.insert_temp(pend, false));
    }
    let Some(mut moved) = ui.data(|d| d.get_temp::<bool>(pend)) else { return };
    if ui.input(|i| i.pointer.any_down()) {
        let far = ui.ctx().options(|o| o.input_options.max_click_dist);
        moved |= ui.input(|i| i.pointer.total_drag_delta()).is_some_and(|d| d.length() > far);
        ui.data_mut(|d| d.insert_temp(pend, moved));
        return;
    }
    ui.data_mut(|d| d.remove_temp::<bool>(pend));
    let mut st = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
    let dragged = moved && st.cursor.char_range().is_some_and(|c| !c.is_empty());
    if r.has_focus() && !dragged {
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
        st.store(ui.ctx(), r.id);
    }
}

/// What became of an inline name box this frame
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NameEdit {
    Editing,
    /// Enter, the tick, or a click somewhere else: take the name
    Done,
    /// Esc or the cross: leave things as they were
    Cancel,
}

/// A small tick / cross button drawn with lines (no icon needed: shared by every app)
fn mark_button(ui: &mut Ui, tick: bool, name: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(22.0, CONTROL_HEIGHT - 2.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    let col = if resp.hovered() { crate::theme::text() } else { text_dim() };
    if resp.hovered() {
        ui.painter().rect_filled(rect.shrink2(vec2(1.0, 3.0)), 4.0, raised_hover());
    }
    let (c, stroke) = (rect.center(), Stroke::new(1.8, if tick && resp.hovered() { accent() } else { col }));
    if tick {
        ui.painter().line(vec![c + vec2(-5.0, 0.5), c + vec2(-1.5, 4.0), c + vec2(5.0, -4.0)], stroke);
    } else {
        ui.painter().line_segment([c + vec2(-4.0, -4.0), c + vec2(4.0, 4.0)], stroke);
        ui.painter().line_segment([c + vec2(4.0, -4.0), c + vec2(-4.0, 4.0)], stroke);
    }
    resp.on_hover_text(name.to_owned())
}

/// The one inline name box (a sheet tab's name, a new folder, a project's or template's new name): it takes the
/// keyboard when it appears, with what is in it selected; Enter, the tick or a click elsewhere takes the name, Esc
/// or the cross gives it up. Owner 2026-12-15: a sheet could not be renamed, "it does not allow you to press enter
/// or click a checkmark". Each of these boxes asked for the keyboard again every frame, straight after Enter had
/// let go of it, so "focus lost + Enter" was never seen. The keyboard is asked for once here, and the result is
/// read before anything else touches the focus.
pub fn name_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> NameEdit {
    name_field_in(ui, text, hint, width, true)
}

/// A right-click menu that holds a text box. egui's own `context_menu` shuts on ANY click, also one into the box
/// (ticket #415: nobody could type a folder's name). This one shuts on a click outside; every row calls `ui.close()`.
pub fn context_menu_with_box(r: &Response, rows: impl FnOnce(&mut Ui)) {
    egui::Popup::context_menu(r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(rows);
}

/// `name_field` inside a menu (`context_menu_with_box`): a click on another row of the menu is not "done" (that row's click must count)
pub fn name_field_in_menu(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> NameEdit {
    ui.horizontal(|ui| name_field_in(ui, text, hint, width, false)).inner
}

fn name_field_in(ui: &mut Ui, text: &mut String, hint: &str, width: f32, click_away_takes_it: bool) -> NameEdit {
    let r = ui.add(field(text).hint_text(hint).desired_width(width));
    let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
    let (mine, left) = (r.has_focus(), r.lost_focus());
    // shown for the first time (not drawn last frame): the keyboard comes here, the old name selected
    let seen = r.id.with("name-field-seen");
    let frame = ui.ctx().cumulative_frame_nr();
    // (a menu's first frame only measures it, and the click that opens it takes the keyboard away again)
    let first = !ui.is_sizing_pass() && ui.data(|d| d.get_temp::<u64>(seen)).is_none_or(|f| f + 1 < frame);
    if !ui.is_sizing_pass() {
        ui.data_mut(|d| d.insert_temp(seen, frame));
    }
    if first {
        r.request_focus();
        let mut st = egui::TextEdit::load_state(ui.ctx(), r.id).unwrap_or_default();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()))));
        st.store(ui.ctx(), r.id);
    }
    let ok = mark_button(ui, true, crate::i18n::t("OK"));
    let no = mark_button(ui, false, crate::i18n::t("Cancel"));
    let out = if no.clicked() || (esc && (mine || left)) {
        NameEdit::Cancel
    } else if ok.clicked() || (enter && (mine || left)) || (click_away_takes_it && left && !first && !ok.contains_pointer() && !no.contains_pointer()) {
        NameEdit::Done
    } else {
        NameEdit::Editing
    };
    if out != NameEdit::Editing {
        ui.data_mut(|d| d.remove_temp::<u64>(seen));
    }
    out
}

/// A plain number box that is not a length (a count, RPM, a price): the same manners as the length boxes, i.e.
/// a click selects the value, and text `valid` refuses is outlined and stops the window's OK.
pub fn number_field(ui: &mut Ui, text: &mut String, width: f32, hint: &str, valid: impl Fn(&str) -> bool) -> Response {
    let r = ui.add(field(text).hint_text(hint).desired_width(width));
    select_on_focus(ui, &r, text);
    if !text.trim().is_empty() && !valid(text.trim()) {
        flag_bad_field(ui, &r, text);
    }
    r
}

/// A value box holding text that can't be read says so here (red outline drawn, noted for this window): the
/// OK row of the same window then refuses and names it, instead of quietly keeping the old value.
pub fn flag_bad_field(ui: &Ui, r: &Response, text: &str) {
    ui.painter().rect_stroke(r.rect, RADIUS, Stroke::new(1.5, orange()), StrokeKind::Inside);
    if ui.layer_id().order != egui::Order::Background {
        let frame = ui.ctx().cumulative_frame_nr();
        ui.data_mut(|d| d.insert_temp(egui::Id::new(("bad-field", ui.layer_id())), (frame, text.trim().to_string())));
    }
}

/// A plain number box with a unit badge that is not a length expression (Control's dialogs): the manners of the
/// length boxes, checked by `valid`.
pub fn unit_number(ui: &mut Ui, text: &mut String, suffix: &str, width: f32, valid: impl Fn(&str) -> bool) -> Response {
    let r = unit_field(ui, text, suffix, width);
    if !text.trim().is_empty() && !valid(text.trim()) {
        flag_bad_field(ui, &r, text);
    }
    r
}

/// The unreadable text of a value box drawn in this window this frame, if any. A confirm button that is not
/// drawn by `buttons` / `ok_cancel` (a hand-built row) must ask this itself and refuse while it is Some.
pub fn unreadable(ui: &Ui) -> Option<String> {
    bad_field(ui)
}

/// "Can't read …" for a hand-built button row
pub fn unreadable_note(ui: &mut Ui, text: &str) {
    ui.label(egui::RichText::new(crate::i18n::tf("Can't read “{text}”. Fix the outlined box, then try again.", &[("text", &text)])).color(orange()));
}

/// the unreadable text of a value box drawn in this window this frame, if any
fn bad_field(ui: &Ui) -> Option<String> {
    let frame = ui.ctx().cumulative_frame_nr();
    ui.data(|d| d.get_temp::<(u64, String)>(egui::Id::new(("bad-field", ui.layer_id())))).filter(|(f, _)| *f == frame).map(|(_, t)| t)
}

// ---- Menus --------------------------------------------------------------------------------------------------------

/// row rect for a 28 px menu row that ignores the menu's item spacing (Qt rows touch)
fn menu_row(ui: &mut Ui, w: f32, h: f32) -> (Rect, Response) {
    let gap = ui.spacing().item_spacing.y;
    // fill the menu's width, except while egui measures a new menu (sizing pass: the space is unbounded)
    let w = if ui.is_sizing_pass() { w } else { w.max(ui.available_width()) };
    let (r, _) = ui.allocate_exact_size(vec2(w, h - gap), Sense::hover());
    let full = r.expand2(vec2(0.0, gap / 2.0));
    let resp = ui.interact(full, ui.next_auto_id(), Sense::click());
    ui.skip_ahead_auto_ids(1);
    (full, resp)
}

/// style/MenuItem.qml: 28 px row, text at 30 px, shortcut dim at the right, blue rounded highlight; `check` draws
/// the 16 px tick box at 8 px
/// a menu row for an action that removes something (Remove Sheet, Delete Layer): red text, a red highlight
pub fn menu_item_danger(ui: &mut Ui, text: &str) -> Response {
    let id = egui::Id::new("menu-danger-row");
    ui.data_mut(|d| d.insert_temp(id, true));
    let r = menu_row_paint(ui, text, "", None, false);
    ui.data_mut(|d| d.remove_temp::<bool>(id));
    r
}

fn menu_row_paint(ui: &mut Ui, text: &str, shortcut: &str, check: Option<bool>, arrow: bool) -> Response {
    let danger = ui.data(|d| d.get_temp::<bool>(egui::Id::new("menu-danger-row"))).unwrap_or(false);
    let enabled = ui.is_enabled();
    let g = galley(ui, text, font(FONT_SIZE));
    let shortcut = &*crate::theme::keys(shortcut);
    let sg = galley(ui, shortcut, font(FONT_SIZE - 1.0));
    let want = 30.0 + g.size().x + if shortcut.is_empty() { 0.0 } else { 28.0 + sg.size().x } + 12.0 + if arrow { 14.0 } else { 0.0 };
    let (rect, resp) = menu_row(ui, want.max(180.0), 28.0);
    let hl = enabled && (resp.hovered() || resp.has_focus());
    let p = ui.painter();
    if hl {
        p.rect_filled(Rect::from_min_max(pos2(rect.left() + 2.0, rect.top()), pos2(rect.right() - 2.0, rect.bottom())), 5.0, if danger { crate::theme::danger() } else { accent() });
    }
    if let Some(on) = check {
        let b = Rect::from_min_size(pos2(rect.left() + 8.0, rect.center().y - 8.0), vec2(16.0, 16.0));
        p.rect(b, 4.0, if on { accent() } else { crate::theme::field() }, Stroke::new(1.0, if on { accent_hover() } else { border_strong() }), StrokeKind::Inside);
        if on {
            let o = b.left_top();
            p.add(egui::Shape::line(vec![o + vec2(3.5, 8.5), o + vec2(6.5, 11.5), o + vec2(12.5, 4.5)], Stroke::new(1.8, Color32::WHITE)));
        }
    }
    let col = if !enabled { text_disabled() } else if hl { Color32::WHITE } else if danger { crate::theme::danger() } else { crate::theme::text() };
    p.galley(pos2(rect.left() + 30.0, rect.center().y - g.size().y / 2.0), g, col);
    if !shortcut.is_empty() {
        let sc = if !enabled { text_disabled() } else if hl { c(0xdfe9f5) } else { text_dim() };
        p.galley(pos2(rect.right() - 12.0 - sg.size().x, rect.center().y - sg.size().y / 2.0), sg, sc);
    }
    if arrow {
        p.text(pos2(rect.right() - 10.0, rect.center().y), egui::Align2::RIGHT_CENTER, "›", font(16.0), if hl { Color32::WHITE } else { text_dim() });
    }
    match check {
        Some(on) => resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, on, text)),
        None => resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, text)),
    }
    resp
}

pub fn menu_item(ui: &mut Ui, text: &str, shortcut: &str) -> Response {
    menu_row_paint(ui, text, shortcut, None, false)
}
/// checkable item; flips `on` when clicked
pub fn menu_check(ui: &mut Ui, text: &str, shortcut: &str, on: &mut bool) -> Response {
    let mut r = menu_row_paint(ui, text, shortcut, Some(*on), false);
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r
}
/// style/MenuSeparator.qml: 9 px with a 1 px line
pub fn menu_separator(ui: &mut Ui) {
    let (r, _) = menu_row(ui, 0.0, 9.0);
    ui.painter().rect_filled(Rect::from_min_size(pos2(r.left() + 4.0, r.center().y.round()), vec2(r.width() - 8.0, 1.0)), 0.0, border());
}
/// item that opens a submenu on hover (› at the right)
pub fn submenu<R>(ui: &mut Ui, text: &str, add: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let r = menu_row_paint(ui, text, "", None, true);
    egui::containers::menu::SubMenu::new().show(ui, &r, add).map(|i| i.inner)
}

/// Menu style for egui's menu popups: Qt rows touch, no button frames
pub fn menu_style(s: &mut egui::Style) {
    egui::containers::menu::menu_style(s);
    s.spacing.item_spacing.y = 0.0;
}

// ---- ToolTip ------------------------------------------------------------------------------------------------------

/// style/ToolTip.qml: near-black, radius 5, 12 px text. `resp.tip(text)` replaces `on_hover_text`.
pub trait TipExt {
    fn tip(self, text: impl Into<WidgetText>) -> Self;
    /// tooltip shown only while the widget is disabled (why it is greyed out)
    fn disabled_tip(self, text: impl Into<WidgetText>) -> Self;
}

/// paint over egui's popup frame (6 px margin) with the Qt tooltip colours
fn tip_ui(ui: &mut Ui, text: WidgetText) {
    let text = match text {
        WidgetText::Text(t) => WidgetText::Text(crate::theme::keys(&t).into_owned()), // "Undo (⌘Z)" -> "Undo (Ctrl+Z)" off Apple
        t => t,
    };
    let r = ui.max_rect().expand(6.0);
    ui.painter().rect(r, 5.0, c(0x101216).gamma_multiply(0.96), Stroke::new(1.0, border_strong()), StrokeKind::Inside);
    ui.add_space(0.0);
    ui.style_mut().override_font_id = Some(font(FONT_SIZE - 1.0));
    // the box is dark in both looks: its text is the dark look's (inbox #368: in the light look the words were
    // dark on dark, a black rectangle). Text with its own colour (an orange error) keeps it.
    ui.visuals_mut().override_text_color = Some(crate::theme::TEXT);
    ui.add(egui::Label::new(text).wrap());
}

impl TipExt for Response {
    fn tip(self, text: impl Into<WidgetText>) -> Self {
        let text = text.into();
        self.on_hover_ui(|ui| tip_ui(ui, text))
    }
    fn disabled_tip(self, text: impl Into<WidgetText>) -> Self {
        let text = text.into();
        self.on_disabled_hover_ui(|ui| tip_ui(ui, text))
    }
}

const SHAPE_TILE: f32 = 86.0;

/// A shapes-library thumbnail: the outlines fitted in an 86 px square, the name under them (GCarve's Shapes
/// dialog, GBurn's Shapes Library).
pub fn shape_tile(ui: &mut egui::Ui, cs: &[gcarve_core::geom::Contour], name: &str, tip: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(SHAPE_TILE, SHAPE_TILE + 26.0), egui::Sense::click());
    let hovered = resp.hovered();
    let p = ui.painter_at(rect);
    p.rect(rect.shrink(1.0), 6.0, if hovered { row_hover() } else { crate::theme::field() }, Stroke::new(1.0, if hovered { accent() } else { border() }), egui::StrokeKind::Inside);
    let area = egui::Rect::from_min_size(rect.min + egui::vec2(12.0, 10.0), egui::vec2(SHAPE_TILE - 24.0, SHAPE_TILE - 24.0));
    let b = gcarve_core::clipart::bounds_all(cs);
    if !b.is_empty() {
        let k = (area.width() as f64 / b.w().max(1e-9)).min(area.height() as f64 / b.h().max(1e-9));
        let off = egui::vec2(((area.width() as f64 - b.w() * k) / 2.0) as f32, ((area.height() as f64 - b.h() * k) / 2.0) as f32);
        for c in cs {
            let pts: Vec<egui::Pos2> = gcarve_core::geom::flatten(c, b.w().max(b.h()) / 200.0).iter().map(|q| area.left_bottom() + off * egui::vec2(1.0, -1.0) + egui::vec2(((q.x - b.x0) * k) as f32, -((q.y - b.y0) * k) as f32)).collect();
            p.add(if c.closed { egui::Shape::closed_line(pts, Stroke::new(1.3, Color32::from_rgb(0x6c, 0xb6, 0xff))) } else { egui::Shape::line(pts, Stroke::new(1.3, Color32::from_rgb(0x6c, 0xb6, 0xff))) });
        }
    }
    let g = p.layout(name.to_string(), font(11.0), crate::theme::text(), SHAPE_TILE - 6.0);
    p.galley(egui::pos2(rect.center().x - g.size().x / 2.0, rect.bottom() - 32.0), g, crate::theme::text()); // up to two lines
    resp.tip(tip)
}

/// 2168 → "2,168" (counts in lists)
pub fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod list_row_tests {
    use eframe::egui;
    /// A button inside a list row gets its own click; the row only gets clicks beside it (ticket #269: a post's
    /// Export button did nothing because the row on top of it took the click).
    #[test]
    fn a_button_inside_a_row_keeps_its_click() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0));
        let seen = std::cell::Cell::new((egui::Rect::NOTHING, egui::Rect::NOTHING));
        let frame = |events: Vec<egui::Event>| {
            let (mut row, mut btn) = (false, false);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let r = super::list_row(ui, false, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("A post");
                        let b = ui.button("Export");
                        btn |= b.clicked();
                        seen.set((seen.get().0, b.rect));
                    });
                });
                row |= r.clicked();
                seen.set((r.rect, seen.get().1));
            });
            out.textures_delta.clear();
            (row, btn)
        };
        let click = |p| vec![egui::Event::PointerMoved(p), egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }, egui::Event::PointerButton { pos: p, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }];
        frame(vec![]);
        frame(vec![]);
        let (row_rect, btn_rect) = seen.get();
        assert_eq!(frame(click(btn_rect.center())), (false, true), "the button gets the click");
        frame(vec![]);
        assert_eq!(frame(click(egui::pos2(row_rect.right() - 4.0, row_rect.center().y))), (true, false), "the row gets a click beside it");
        frame(vec![]);
        // a_click_on_its_words: the text could be marked with the mouse and took the click (Choose your machine did nothing)
        assert_eq!(frame(click(egui::pos2(row_rect.left() + 20.0, row_rect.center().y))), (true, false), "the row gets a click on its words");
    }

    /// Enter in a dialog's first field is its lost focus, and Esc leaves it: the field took the focus back at once.
    #[test]
    fn the_first_field_lets_enter_and_esc_through() {
        for key in [egui::Key::Enter, egui::Key::Escape] {
            let ctx = egui::Context::default();
            let mut text = String::new();
            let mut frame = |events: Vec<egui::Event>| {
                let mut lost = false;
                ctx.run_ui(egui::RawInput { events, ..Default::default() }, |ui| {
                    let r = ui.text_edit_singleline(&mut text);
                    super::focus_first(ui, &r);
                    lost = r.lost_focus();
                })
                .textures_delta
                .clear();
                (lost, ctx.memory(|m| m.focused().is_some()))
            };
            frame(vec![]);
            assert!(frame(vec![]).1, "the field has the keyboard as the dialog opens");
            assert_eq!(frame(vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() }]), (true, false), "{key:?}");
            assert!(!frame(vec![]).1, "{key:?}: it stays free");
        }
    }
}

/// A dashed line through `points`, kept to what lies inside `clip` (the visible area). egui makes one shape per
/// dash, so a line running far off screen (zoomed right in, a model kilometers wide) asked for billions of them:
/// out of memory on the desktop, "capacity overflow" in a phone's browser (error log #411). Each segment is cut to
/// `clip` widened by one dash period, its start moved back onto the pattern so the dashes don't crawl while panning.
pub fn dashed(points: &[egui::Pos2], clip: Rect, stroke: Stroke, dash: f32, gap: f32) -> Vec<egui::Shape> {
    // in f64: at 1e12 px an f32 can't tell one screen pixel from the next
    let period = f64::from(dash + gap);
    let r = clip.expand(dash + gap);
    let (rx0, ry0, rx1, ry1) = (f64::from(r.min.x), f64::from(r.min.y), f64::from(r.max.x), f64::from(r.max.y));
    let mut out = Vec::new();
    for w in points.windows(2) {
        let (ax, ay, bx, by) = (f64::from(w[0].x), f64::from(w[0].y), f64::from(w[1].x), f64::from(w[1].y));
        let (dx, dy) = (bx - ax, by - ay);
        let len = dx.hypot(dy);
        if !(len.is_finite() && len > 0.0) {
            continue;
        }
        // Liang–Barsky: the part of a..b inside r, as t0..t1
        let (mut t0, mut t1) = (0.0_f64, 1.0_f64);
        for (p, q) in [(-dx, ax - rx0), (dx, rx1 - ax), (-dy, ay - ry0), (dy, ry1 - ay)] {
            if p == 0.0 {
                if q < 0.0 {
                    t1 = -1.0;
                }
            } else if p < 0.0 {
                t0 = t0.max(q / p);
            } else {
                t1 = t1.min(q / p);
            }
        }
        if t0 >= t1 {
            continue;
        }
        let s = ((t0 * len) / period).floor() * period / len;
        let at = |t: f64| egui::pos2((ax + dx * t) as f32, (ay + dy * t) as f32);
        egui::Shape::dashed_line_many(&[at(s), at(t1)], stroke, dash, gap, &mut out);
    }
    out
}

#[cfg(test)]
mod dashed_tests {
    use super::*;

    #[test]
    fn a_line_far_past_the_screen_gives_only_the_dashes_on_screen() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 800.0));
        let huge = [pos2(-1e12, 400.0), pos2(1e12, 400.0), pos2(1e12, 1e12)];
        let n = dashed(&huge, screen, Stroke::new(1.0, Color32::WHITE), 4.0, 2.0).len();
        assert!((160..=180).contains(&n), "{n} dashes"); // 1006 px across / 6 px a period, the corner off screen
        // on screen it matches egui's own
        let small = [pos2(10.0, 10.0), pos2(200.0, 10.0)];
        assert_eq!(dashed(&small, screen, Stroke::new(1.0, Color32::WHITE), 4.0, 2.0).len(), egui::Shape::dashed_line(&small, Stroke::new(1.0, Color32::WHITE), 4.0, 2.0).len());
        // nothing on screen, nothing drawn; broken points are skipped
        assert!(dashed(&[pos2(-50.0, -50.0), pos2(-50.0, 5000.0)], screen, Stroke::new(1.0, Color32::WHITE), 4.0, 2.0).is_empty());
        assert!(dashed(&[pos2(f32::NAN, 0.0), pos2(5.0, 5.0)], screen, Stroke::new(1.0, Color32::WHITE), 4.0, 2.0).is_empty());
    }
}
