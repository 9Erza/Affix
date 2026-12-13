// SPDX-License-Identifier: GPL-3.0-only
//! The panes that take the editor's place: Settings, About and the list of
//! running programs.

use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::WindowsAndMessaging::{LB_SETCURSEL, WS_GROUP, WS_TABSTOP};

use crate::draw::Icon;
use crate::{VERSION, update};

use super::build::Builder;
use super::look::{Ink, Kind, Mark, Row, Tone};
use super::{
    CONTENT, CONTENT_W, ID_AUTO_UPDATE, ID_AUTOSTART, ID_AUTOSTART_ADMIN, ID_BROWSE, ID_CANCEL,
    ID_CHECK_UPDATE, ID_FILTER, ID_LANGUAGE, ID_LINK, ID_PICK, ID_PROGRAMS, ID_THEME,
    LINK_RELEASES, LINKS, SIDEBAR, State, WIDTH, app, send,
};

/// "auto", "light", "dark": the order of the theme segments.
pub(super) const THEMES: [(&str, &str); 3] = [
    ("auto", "ui.theme_opt_auto"),
    ("light", "ui.theme_opt_light"),
    ("dark", "ui.theme_opt_dark"),
];

const INNER: i32 = CONTENT + 16;
const INNER_W: i32 = CONTENT_W - 32;

/// A switch with its words above what it means, inside a card.
fn switch_row(b: &mut Builder, (id, title, hint): (u16, &str, &str), on: bool, y: i32) -> i32 {
    let text_w = INNER_W - 60;
    b.label(title, Kind::Text, (INNER, y + 8, text_w, 20));
    let hint_h = b.wrapped_height(hint, text_w).max(18);
    b.label(hint, Kind::Dim, (INNER, y + 28, text_w, hint_h));
    // The words are the label; the control keeps them for screen readers.
    let mark = Mark {
        text: Some(String::new()),
        ..Mark::default()
    };
    b.look.marks.borrow_mut().insert(id, mark);
    let place = (INNER + INNER_W - 40, y + 14, 40, 24);
    b.check(
        title,
        id,
        Kind::Switch,
        (on, WS_TABSTOP.0 | WS_GROUP.0),
        place,
    );
    28 + hint_h + 8
}

pub(super) fn settings(s: &State, b: &mut Builder) {
    let t = |key| s.i18n.t(key);
    b.label(t("ui.settings"), Kind::Title, (CONTENT, 14, CONTENT_W, 26));
    b.frame((CONTENT, 52, CONTENT_W, 101), Tone::Card);
    b.label(t("ui.language"), Kind::Text, (INNER, 67, 160, 20));
    let languages = s.i18n.languages();
    let names: Vec<&str> = std::iter::once(t("ui.language_auto"))
        .chain(languages.iter().map(|l| l.1))
        .collect();
    let chosen = languages
        .iter()
        .position(|l| l.0 == s.saved.settings.language)
        .map_or(0, |n| n + 1);
    b.combo(
        ID_LANGUAGE,
        &names,
        chosen,
        (INNER + INNER_W - 180, 62, 180, 240),
    );
    b.frame((INNER, 102, INNER_W, 1), Tone::Line);
    b.label(t("ui.theme"), Kind::Text, (INNER, 118, 160, 20));
    let entries: Vec<(u16, &str)> = THEMES
        .iter()
        .enumerate()
        .map(|(n, &(_, key))| (ID_THEME + 1 + n as u16, t(key)))
        .collect();
    let active = THEMES
        .iter()
        .position(|theme| theme.0 == s.saved.settings.theme)
        .unwrap_or(0);
    let width = b.segments_width(&entries);
    b.segments(&entries, active, (INNER + INNER_W - width, 112));

    let top = 165;
    let elevated = app::mode().elevated();
    let card = b.look.frames.borrow().len();
    let mut y = top + 6;
    let on = s.autostart && !s.admin;
    let row = (ID_AUTOSTART, t("ui.autostart"), t("ui.autostart_hint"));
    y += switch_row(b, row, on, y);
    b.enable(ID_AUTOSTART, !s.admin && !s.waiting && !elevated);
    b.frame((INNER, y, INNER_W, 1), Tone::Line);
    let row = (
        ID_AUTOSTART_ADMIN,
        t("ui.autostart_admin"),
        t("ui.admin_hint"),
    );
    y += switch_row(b, row, s.admin, y);
    b.enable(ID_AUTOSTART_ADMIN, !s.waiting);
    b.frame((CONTENT, top, CONTENT_W, y - top), Tone::Card);
    // The card goes under its separator.
    b.look.frames.borrow_mut()[card..].rotate_right(1);
    if let Some((text, error)) = &s.message {
        let mark = Mark {
            icon: Some(if *error {
                Icon::Triangle
            } else {
                Icon::CheckCircle
            }),
            ink: if *error { Ink::Warn } else { Ink::Success },
            wrap: true,
            ..Mark::default()
        };
        b.drawn(text, Kind::Rich, mark, (CONTENT, y + 10, CONTENT_W, 40));
    }
}

pub(super) fn about(s: &State, b: &mut Builder) {
    let t = |key| s.i18n.t(key);
    b.drawn("Affix", Kind::Logo, Mark::default(), (CONTENT, 14, 56, 56));
    let left = CONTENT + 70;
    b.label(t("app.name"), Kind::Name, (left, 12, 300, 30));
    b.label(
        t("app.tagline"),
        Kind::Text,
        (left, 43, WIDTH - 20 - left, 20),
    );
    let version = s.i18n.t_args("ui.version", &[("version", VERSION)]);
    b.label(&version, Kind::Dim, (left, 64, 300, 18));

    let license = t("about.license");
    let license_h = b.wrapped_height(license, INNER_W);
    // The attribution is never cut off (NOTICE.md): it may wrap.
    let card_h = 58 + license_h + 8;
    b.frame((CONTENT, 90, CONTENT_W, card_h), Tone::Card);
    let attribution = t("about.attribution");
    b.label(attribution, Kind::Text, (INNER, 98, INNER_W, 42));
    b.label(license, Kind::Dim, (INNER, 144, INNER_W, license_h));

    let mut x = CONTENT;
    let mut y = 90 + card_h + 10;
    for (n, (key, _)) in LINKS.iter().take(usize::from(LINK_RELEASES)).enumerate() {
        let id = ID_LINK + n as u16;
        let support = *key == "about.support";
        let w = b.width(t(key), b.look.fonts.normal) + if support { 34 } else { 16 };
        if x + w > CONTENT + CONTENT_W {
            x = CONTENT;
            y += 36;
        }
        let mark = Mark {
            icon: support.then_some(Icon::Heart),
            ..Mark::default()
        };
        b.marked(t(key), id, Kind::Button, mark, (x, y, w, 30));
        // A browser must not be started with administrator rights.
        b.enable(id, !app::mode().elevated());
        x += w + 6;
    }
    updates(s, b, y + 40);
}

/// The update check on the About pane: off until asked for (SECURITY.md 6),
/// and absent from the administrator copy.
fn updates(s: &State, b: &mut Builder, top: i32) {
    if app::mode().elevated() {
        return;
    }
    let t = |key| s.i18n.t(key);
    let card = b.look.frames.borrow().len();
    let row = (ID_AUTO_UPDATE, t("ui.update_auto"), t("ui.update_hint"));
    let mut y = top + 2;
    y += switch_row(b, row, s.saved.settings.check_updates, y);
    b.frame((INNER, y, INNER_W, 1), Tone::Line);
    let text = t("ui.update_now");
    let w = b.button_width(text, b.look.fonts.normal);
    b.button(text, ID_CHECK_UPDATE, Kind::Button, (INNER, y + 9, w, 30));
    b.enable(ID_CHECK_UPDATE, s.update != update::Status::Checking);
    let (words, icon, ink) = match &s.update {
        update::Status::Unknown => (None, None, Ink::Dim),
        update::Status::Checking => (Some(t("ui.update_checking").to_owned()), None, Ink::Dim),
        update::Status::Current => (
            Some(t("ui.update_current").to_owned()),
            Some(Icon::CheckCircle),
            Ink::Success,
        ),
        update::Status::Failed => (
            Some(t("ui.update_failed").to_owned()),
            Some(Icon::Triangle),
            Ink::Warn,
        ),
        update::Status::Newer(version) => (
            Some(s.i18n.t_args("ui.update_newer", &[("version", version)])),
            Some(Icon::Info),
            Ink::Warn,
        ),
    };
    let mut height = 48;
    if let Some(words) = words {
        let mark = Mark {
            icon,
            ink,
            ..Mark::default()
        };
        let x = INNER + w + 12;
        b.drawn(
            &words,
            Kind::Rich,
            mark,
            (x, y + 15, INNER + INNER_W - x, 18),
        );
    }
    if matches!(s.update, update::Status::Newer(_)) {
        let (key, _) = LINKS[usize::from(LINK_RELEASES)];
        let link_w = b.button_width(t(key), b.look.fonts.normal);
        let id = ID_LINK + LINK_RELEASES;
        b.button(t(key), id, Kind::Button, (INNER, y + 45, link_w, 30));
        height += 36;
    }
    b.frame((CONTENT, top, CONTENT_W, y + height - top), Tone::Card);
    b.look.frames.borrow_mut()[card..].rotate_right(1);
}

/// Positions in `programs` that match the filter.
pub(super) fn filtered(s: &State) -> Vec<usize> {
    let wanted = s.filter.to_lowercase();
    s.programs
        .iter()
        .enumerate()
        .filter(|(_, (name, path))| {
            name.to_lowercase().contains(&wanted)
                || path
                    .as_deref()
                    .is_some_and(|p| p.to_lowercase().contains(&wanted))
        })
        .map(|(n, _)| n)
        .collect()
}

pub(super) fn program_rows(s: &State) -> Vec<Row> {
    // Not a program: `shown` is empty, so it cannot be picked.
    if s.shown.is_empty() {
        return vec![Row {
            main: s.i18n.t("ui.pick_none").to_owned(),
            dim: true,
            ..Row::default()
        }];
    }
    s.shown
        .iter()
        .filter_map(|&n| s.programs.get(n))
        .map(|(name, path)| Row {
            main: name.clone(),
            detail: path
                .clone()
                .unwrap_or_else(|| s.i18n.t("ui.path_unknown").to_owned()),
            icon: Some(path.clone()),
            ..Row::default()
        })
        .collect()
}

pub(super) fn picker(s: &mut State, b: &mut Builder, height: i32) {
    s.shown = filtered(s);
    let t = |key| s.i18n.t(key);
    b.label(
        t("ui.pick_title"),
        Kind::Title,
        (CONTENT, 12, CONTENT_W, 26),
    );
    b.label(t("ui.pick_hint"), Kind::Dim, (CONTENT, 40, CONTENT_W, 34));
    b.frame((CONTENT, 78, CONTENT_W, 32), Tone::Field);
    let search = Mark {
        icon: Some(Icon::Search),
        ink: Ink::Faint,
        ..Mark::default()
    };
    // The label before the box names it for screen readers.
    b.drawn("", Kind::Rich, search, (CONTENT + 10, 85, 16, 18));
    b.label(t("ui.search"), Kind::Dim, (CONTENT, 78, 0, 0));
    let edit = b.edit(&s.filter, ID_FILTER, (CONTENT + 32, 85, CONTENT_W - 44, 19));
    let end = s.filter.encode_utf16().count();
    send(edit, EM_SETSEL, end, end as isize);
    let footer = height - 53;
    let place = (CONTENT, 118, CONTENT_W, footer - 126);
    let list = b.list(ID_PROGRAMS, program_rows(s), 46, WS_TABSTOP.0, place);
    send(list, LB_SETCURSEL, 0, 0);
    b.frame((SIDEBAR + 1, footer, WIDTH - SIDEBAR - 1, 1), Tone::Line);
    let y = height - 42;
    let browse = t("ui.browse");
    let w = b.width(browse, b.look.fonts.normal) + 48;
    let folder = Mark {
        icon: Some(Icon::Folder),
        ..Mark::default()
    };
    b.marked(browse, ID_BROWSE, Kind::Button, folder, (CONTENT, y, w, 32));
    b.enable(ID_BROWSE, !app::mode().elevated());
    let x = WIDTH - 16 - 88;
    b.button(t("ui.pick_add"), ID_PICK, Kind::Primary, (x, y, 88, 32));
    b.button(t("ui.back"), ID_CANCEL, Kind::Button, (x - 96, y, 88, 32));
}
