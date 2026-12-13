// SPDX-License-Identifier: GPL-3.0-only
//! The rule editor: header, mode, the processors and the footer. Also the
//! empty state and the height the window needs.

use windows::Win32::UI::WindowsAndMessaging::{WS_GROUP, WS_TABSTOP};

use crate::config::Mode;
use crate::draw::Icon;
use crate::editor::{self, Item};
use crate::layout::{self, Line};
use crate::topology;
use crate::watcher::Live;

use super::build::Builder;
use super::look::{Ink, Kind, Mark, Tone};
use super::processors;
use super::{
    CONTENT, CONTENT_W, ID_AFFINITY, ID_BIND_PATH, ID_BROWSE, ID_CPU_SETS, ID_DISCARD, ID_ENABLED,
    ID_REMOVE, ID_SAVE, ID_STATUS, SIDEBAR, State, WIDTH, sidebar,
};
use super::{ID_ADD_RUNNING, app};

/// The client height when everything fits.
pub(super) const BASE: i32 = 420;
/// Under the processors: space, the note, space, the footer.
pub(super) const FOOTER: i32 = 53;

/// Where the processor map goes and how tall the window is.
pub(super) struct Geometry {
    pub(super) height: i32,
    pub(super) compact: bool,
    pub(super) lines: Vec<Line>,
    /// First line shown, and how many; all of them unless the screen is low.
    pub(super) first: usize,
    pub(super) count: usize,
    pub(super) note: Option<Note>,
    pub(super) note_h: i32,
}

/// What stands under the processors.
pub(super) struct Note {
    pub(super) text: String,
    pub(super) warning: bool,
}

fn note(s: &State) -> Option<Note> {
    let warning = |text| {
        Some(Note {
            text,
            warning: true,
        })
    };
    if let Some((text, true)) = &s.message {
        return warning(text.clone());
    }
    if s.topology.multi_group() {
        return warning(s.i18n.t("topology.multi_group").to_owned());
    }
    let item = s.selected.and_then(|n| s.items.get(n))?;
    let cores = editor::physical_cores(&s.topology, &item.rule.cpus);
    if item.rule.cpus.is_empty() {
        return warning(s.i18n.t("ui.selected_none").to_owned());
    }
    if cores < 2 {
        return warning(s.i18n.t("ui.few_cores").to_owned());
    }
    let text = s.i18n.t_args(
        "ui.selected",
        &[
            ("cpus", &topology::ranges(&item.rule.cpus)),
            ("cores", &cores.to_string()),
        ],
    );
    Some(Note {
        text,
        warning: false,
    })
}

/// Height of the header, the mode row and the processor heading.
fn head(compact: bool) -> i32 {
    if compact { 150 } else { 170 }
}

/// `room` = the tallest client area the screen holds.
pub(super) fn geometry(s: &State, b: &Builder, room: i32) -> Geometry {
    let note = note(s);
    let note_h = note.as_ref().map_or(0, |n| {
        if n.warning {
            b.wrapped_height(&n.text, CONTENT_W - 40).max(18) + 12
        } else {
            b.wrapped_height(&n.text, CONTENT_W).max(18)
        }
    });
    let groups = editor::grid(&s.topology);
    let shown = !s.topology.multi_group();
    let mut compact = false;
    loop {
        let lines = if shown {
            layout::core_map(&groups, CONTENT_W, compact)
        } else {
            Vec::new()
        };
        let needed = head(compact) + layout::height(&lines) + 10 + note_h + 8 + FOOTER;
        if needed > room && !compact {
            compact = true;
            continue;
        }
        let height = needed.max(BASE).min(room);
        // Too tall even so: whole lines scroll.
        let (first, count) = if needed > room {
            let free = height - (needed - layout::height(&lines));
            window_of(&lines, s.scroll, free)
        } else {
            (0, lines.len())
        };
        return Geometry {
            height,
            compact,
            lines,
            first,
            count,
            note,
            note_h,
        };
    }
}

/// The first line shown when the user wants `wanted`, and how many fit in
/// `free`: at least one, and never past the end.
pub(super) fn window_of(lines: &[Line], wanted: usize, free: i32) -> (usize, usize) {
    let fits = |from: usize| {
        let mut used = -layout::LINE_GAP;
        lines[from..]
            .iter()
            .take_while(|line| {
                used += line.height() + layout::LINE_GAP;
                used <= free
            })
            .count()
            .max(1)
    };
    let last = (0..lines.len())
        .find(|&from| from + fits(from) >= lines.len())
        .unwrap_or(0);
    let first = wanted.min(last);
    (first, if lines.is_empty() { 0 } else { fits(first) })
}

fn item_of(s: &State) -> Option<&Item> {
    s.selected.and_then(|n| s.items.get(n))
}

pub(super) fn build(s: &State, b: &mut Builder, geo: &Geometry, live: &[Live]) {
    match item_of(s) {
        Some(item) => {
            let editor = Editor { s, item };
            editor.header(b, geo.compact, live);
            let top = if geo.compact { 56 } else { 64 };
            let bottom = editor.mode_row(b, top, geo.compact);
            processors::build(s, b, item, (geo, bottom));
        }
        None => empty(s, b, geo.height),
    }
    footer(s, b, geo.height);
}

/// The rule being edited.
struct Editor<'a> {
    s: &'a State,
    item: &'a Item,
}

impl Editor<'_> {
    /// Icon, name, how it is matched, the switch and the status.
    fn header(&self, b: &mut Builder, compact: bool, live: &[Live]) {
        let up = if compact { 4 } else { 0 };
        let mark = Mark {
            path: sidebar::program_path(self.item, &self.s.paths),
            ..Mark::default()
        };
        let place = (CONTENT, 12 - up, 40, 40);
        b.drawn(&self.item.rule.exe, Kind::ProgramIcon, mark, place);

        let switch_x = self.enabled_switch(b, up);
        self.name(b, switch_x, up);

        let left = CONTENT + 52;
        let (text, mark, clickable) = status_line(self.s, self.item, live);
        let place = (left, 37 - up, switch_x - 8 - left, 18);
        b.marked(&text, ID_STATUS, Kind::RichButton, mark, place);
        b.enable(ID_STATUS, clickable);
    }

    /// The switch at the right edge; the answer is where it starts.
    fn enabled_switch(&self, b: &mut Builder, up: i32) -> i32 {
        let enabled = self.item.rule.enabled;
        let on = self.s.i18n.t(if enabled { "ui.on" } else { "ui.off" });
        let width = b.width(on, b.look.fonts.small) + 48;
        let x = WIDTH - 20 - width;
        let style = WS_TABSTOP.0 | WS_GROUP.0;
        let place = (x, 20 - up, width, 24);
        b.check(on, ID_ENABLED, Kind::Switch, (enabled, style), place);
        x
    }

    /// The program's name and the drop-down that says which copies it means.
    fn name(&self, b: &mut Builder, switch_x: i32, up: i32) {
        let (s, rule) = (self.s, &self.item.rule);
        let left = CONTENT + 52;
        let bound = rule.path.is_some();
        let how = s.i18n.t(if bound {
            "ui.match_path_short"
        } else {
            "ui.match_name_short"
        });
        let room = switch_x - 10 - left;
        let name_w = b
            .width(&rule.exe, b.look.fonts.title)
            .min((room / 2).max(room - 210));
        b.label(&rule.exe, Kind::Title, (left, 10 - up, name_w, 26));
        let drop_x = left + name_w + 10;
        let drop_w = (b.width(how, b.look.fonts.small) + 34).min(switch_x - 10 - drop_x);
        let mark = Mark {
            tail: Some(Icon::ChevronDown),
            ..Mark::default()
        };
        let place = (drop_x, 13 - up, drop_w, 22);
        b.marked(how, ID_BIND_PATH, Kind::Dropdown, mark, place);
        b.tooltip(ID_BIND_PATH, self.item.path.as_deref().unwrap_or(how));
        b.enable(ID_BIND_PATH, bound || self.item.path.is_some());
    }

    /// CPU Sets or Affinity; the answer is where the processors start.
    fn mode_row(&self, b: &mut Builder, top: i32, compact: bool) -> i32 {
        let (s, mode) = (self.s, self.item.rule.mode);
        b.frame((SIDEBAR + 1, top, WIDTH - SIDEBAR - 1, 1), Tone::Line);
        let height = if compact { 48 } else { 56 };
        let y = top + 1 + (height - 32) / 2;
        let title = s.i18n.t("ui.mode");
        let w = b.width(title, b.look.fonts.bold);
        b.label(title, Kind::Heading, (CONTENT, y + 7, w, 20));
        let entries = [
            (ID_CPU_SETS, s.i18n.t("ui.mode_cpu_sets")),
            (ID_AFFINITY, s.i18n.t("ui.mode_affinity")),
        ];
        let active = usize::from(mode == Mode::Affinity);
        let end = b.segments(&entries, active, (CONTENT + w + 12, y));
        let hint = s.i18n.t(match mode {
            Mode::Affinity => "ui.hint_affinity",
            Mode::CpuSets => "ui.hint_cpu_sets",
        });
        let x = end + 12;
        b.label(hint, Kind::Dim, (x, y, WIDTH - 20 - x, 34));
        let bottom = top + 1 + height;
        b.frame((SIDEBAR + 1, bottom, WIDTH - SIDEBAR - 1, 1), Tone::Line);
        bottom + 1
    }
}

/// The words of the status line, its look and whether it opens the list of
/// running copies.
pub(super) fn status_line(s: &State, item: &Item, live: &[Live]) -> (String, Mark, bool) {
    let status = sidebar::status_of(s, item, live);
    let told = sidebar::told(&s.i18n, &status);
    let mark = Mark {
        icon: Some(told.icon),
        ink: told.ink,
        text: Some(told.strong.clone()),
        rest: told.rest.clone(),
        ..Mark::default()
    };
    (told.spoken(), mark, status.instances.len() > 1)
}

/// No rule yet: what Affix does and the two ways to start.
fn empty(s: &State, b: &mut Builder, height: i32) {
    let middle = SIDEBAR + 1 + (WIDTH - SIDEBAR - 1) / 2;
    let top = (height - FOOTER - 250) / 2;
    b.drawn(
        "Affix",
        Kind::Logo,
        Mark::default(),
        (middle - 32, top, 64, 64),
    );
    b.centered(
        s.i18n.t("ui.empty_title"),
        Kind::Title,
        (CONTENT, top + 80, CONTENT_W, 28),
    );
    b.centered(
        s.i18n.t("ui.empty_text"),
        Kind::Dim,
        (CONTENT + 60, top + 116, CONTENT_W - 120, 40),
    );
    let add = s.i18n.t("ui.add_running");
    let browse = s.i18n.t("ui.browse");
    let add_w = b.width(add, b.look.fonts.bold) + 48;
    let browse_w = b.width(browse, b.look.fonts.normal) + 48;
    let x = middle - (add_w + 8 + browse_w) / 2;
    let y = top + 180;
    let plus = Mark {
        icon: Some(Icon::Plus),
        ..Mark::default()
    };
    b.marked(add, ID_ADD_RUNNING, Kind::Primary, plus, (x, y, add_w, 32));
    let folder = Mark {
        icon: Some(Icon::Folder),
        ..Mark::default()
    };
    let place = (x + add_w + 8, y, browse_w, 32);
    b.marked(browse, ID_BROWSE, Kind::Button, folder, place);
    // Never from the administrator copy (SECURITY.md 8).
    b.enable(ID_BROWSE, !app::mode().elevated());
    if s.message.as_ref().is_some_and(|m| m.1) {
        let text = s.message.as_ref().map_or("", |m| &m.0);
        b.centered(text, Kind::Dim, (CONTENT, y + 44, CONTENT_W, 36));
    }
}

/// Remove on the left; what is unsaved, Discard and Save on the right.
fn footer(s: &State, b: &mut Builder, height: i32) {
    let dirty = s.dirty();
    let selected = item_of(s).is_some();
    if !selected && !dirty {
        return;
    }
    b.frame(
        (SIDEBAR + 1, height - FOOTER, WIDTH - SIDEBAR - 1, 1),
        Tone::Line,
    );
    let y = height - 42;
    if selected {
        let text = s.i18n.t("ui.remove");
        let w = b.width(text, b.look.fonts.normal) + 40;
        let mark = Mark {
            icon: Some(Icon::Trash),
            ..Mark::default()
        };
        let place = (SIDEBAR + 13, y, w, 32);
        b.marked(text, ID_REMOVE, Kind::Danger, mark, place);
    }
    let mut x = WIDTH - 16 - 88;
    b.button(s.i18n.t("ui.save"), ID_SAVE, Kind::Primary, (x, y, 88, 32));
    b.enable(ID_SAVE, dirty && !s.topology.multi_group());
    if dirty {
        x -= 96;
        let place = (x, y, 88, 32);
        b.button(s.i18n.t("ui.discard"), ID_DISCARD, Kind::Button, place);
    }
    saved_state(s, b, (x - 8, y + 7));
}

/// "Unsaved changes", or what the last save said; it ends at `right`.
fn saved_state(s: &State, b: &mut Builder, (right, y): (i32, i32)) {
    let state = if s.dirty() {
        Some((s.i18n.t("ui.unsaved_short").to_owned(), None, Ink::Warn))
    } else {
        s.message
            .as_ref()
            .filter(|m| !m.1)
            .map(|m| (m.0.clone(), Some(Icon::CheckCircle), Ink::Success))
    };
    if let Some((text, icon, ink)) = state {
        let mark = Mark {
            icon,
            ink,
            dot: icon.is_none().then_some(true),
            right: true,
            ..Mark::default()
        };
        let left = SIDEBAR + 140;
        b.drawn(&text, Kind::Rich, mark, (left, y, right - left, 18));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::samples;

    #[test]
    fn a_low_screen_shows_whole_lines_and_reaches_the_last_one() {
        let lines = layout::core_map(&editor::grid(&samples::ryzen_9950x3d()), 160, true);
        assert!(lines.len() > 2);
        let two = lines[0].height() + lines[1].height() + layout::LINE_GAP;
        assert_eq!(window_of(&lines, 0, two), (0, 2));
        let (first, count) = window_of(&lines, 99, two);
        assert_eq!(first + count, lines.len());
        // Even a sliver shows something.
        assert_eq!(window_of(&lines, 0, 1).1, 1);
        assert_eq!(window_of(&[], 3, 100), (0, 0));
    }
}
