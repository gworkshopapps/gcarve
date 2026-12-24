//! The question when a save to the account was refused, because the project was saved from another window or computer in
//! the meantime (`Reply::Stale`, server/versions.go). Shared by the apps. Nothing is written over before an answer.

use crate::{i18n, theme, widgets};
use eframe::egui::{self, RichText};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Conflict {
    /// the project on the server
    pub id: String,
    /// its name here
    pub name: String,
    /// the version that is stored now, and when it was saved (unix seconds)
    pub rev: i64,
    pub updated: i64,
    /// it is not there any more: deleted on the other computer
    pub gone: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Choice {
    /// save mine as a copy beside it (`Cloud::save_copy`; when `gone`, as a new project)
    KeepBoth,
    /// open the stored one instead, mine is dropped
    UseStored,
    /// write mine over it (`Cloud::save_version` with `rev` as the base and `replace`); the server keeps the other one
    Replace,
    /// closed: mine stays open and unsaved
    NotNow,
}

/// Draws the question; an answer once. Enter = keep both.
pub fn ask(ctx: &egui::Context, c: &Conflict) -> Option<Choice> {
    let (mut open, mut out) = (true, None);
    let title = if c.gone { i18n::t("Deleted in the meantime") } else { i18n::t("Saved somewhere else") };
    widgets::Dialog::new(title).id("save-conflict").open(&mut open).width(520.0).show(ctx, |ui| {
        let at = chrono::DateTime::from_timestamp(c.updated, 0).map(|d| d.with_timezone(&chrono::Local)).unwrap_or_default();
        let when = if at.date_naive() == chrono::Local::now().date_naive() { at.format("%-I:%M %p").to_string() } else { at.format("%b %-d, %-I:%M %p").to_string() };
        let text = if c.gone {
            i18n::tf("“{name}” was deleted from your account in another window or on another computer. Save it again to keep it.", &[("name", &c.name)])
        } else {
            i18n::tf("“{name}” was saved from another window or computer at {when}. Your version is not saved yet.", &[("name", &c.name), ("when", &when)])
        };
        ui.add(egui::Label::new(text).wrap());
        ui.add_space(6.0);
        if !c.gone {
            for (what, how) in [
                (i18n::t("Keep both"), i18n::t("saves yours as a copy beside it")),
                (i18n::t("Use that one"), i18n::t("opens the other version; your changes here are dropped")),
                (i18n::t("Replace it"), i18n::t("saves yours in its place; the other one stays under Earlier versions")),
            ] {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(what).strong());
                    ui.label(RichText::new(how).color(theme::text_dim()));
                });
            }
        }
        out = if c.gone {
            widgets::buttons(ui, &[(i18n::t("Save it again"), true), (i18n::t("Cancel"), false)]).map(|b| [Choice::KeepBoth, Choice::NotNow][b])
        } else {
            widgets::buttons(ui, &[(i18n::t("Keep both"), true), (i18n::t("Use that one"), false), (i18n::t("Replace it"), false)]).map(|b| [Choice::KeepBoth, Choice::UseStored, Choice::Replace][b])
        };
        if out.is_none() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && ui.memory(|m| m.focused().is_none()) {
            out = Some(Choice::KeepBoth); // (with Tab on another button, Enter presses that one)
        }
    });
    out.or((!open).then_some(Choice::NotNow))
}

/// "Sign" → "Sign (2)", or the first number no project here has
pub fn copy_name(name: &str, taken: &[crate::cloud::ProjectInfo]) -> String {
    (2..).map(|n| format!("{} ({n})", name.chars().take(112).collect::<String>())).find(|c| !taken.iter().any(|p| p.name.eq_ignore_ascii_case(c))).unwrap()
}
