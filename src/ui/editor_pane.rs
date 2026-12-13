// SPDX-License-Identifier: GPL-3.0-only
//! The rule editor: header, mode, the processors and the footer. Also the
//! empty state and the height the window needs.

use windows::Win32::UI::WindowsAndMessaging::{WS_GROUP, WS_TABSTOP};

use crate::config::Mode;
use crate::draw::Icon;
use crate::editor::{self, Filter, Item};
use crate::layout::{self, Block, Line};
use crate::topology::{self, CoreType, PresetId};
use crate::watcher::Live;

use super::build::{Builder, Place};
use super::look::{Ink, Kind, Mark, Tone};
use super::{
    CONTENT, CONTENT_W, ID_AFFINITY, ID_BIND_PATH, ID_BROWSE, ID_CORE, ID_CPU_SETS, ID_DISCARD,
    ID_ENABLED, ID_LP, ID_NO_E, ID_NO_SMT, ID_PRESET, ID_REMOVE, ID_SAVE, ID_SCROLL, ID_STATUS,
    SIDEBAR, State, WIDTH, sidebar,
};
use super::{ID_ADD_RUNNING, app};

/// The client height when everything fits.
pub(super) const BASE: i32 = 420;
/// Under the processors: space, the note, space, the footer.
const FOOTER: i32 = 53;

/// Where the processor map goes and how tall the window is.
pub(super) struct Geometry {
    pub(super) height: i32,
    compact: bool,
    lines: Vec<Line>,
    /// First line shown, and how many; all of them unless the screen is low.
    first: usize,
    count: usize,
    note: Option<Note>,
    note_h: i32,
}

/// What stands under the processors.
struct Note {
    text: String,
    warning: bool,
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

pub(super) fn build(s: &State, b: &mut Builder, geo: &Geometry, live: &[Live]) -> Option<u16> {
    let status_line = match item_of(s) {
        Some(item) => {
            header(s, b, item, geo.compact, live);
            let top = if geo.compact { 56 } else { 64 };
            let bottom = mode_row(s, b, item, top, geo.compact);
            processors(s, b, item, geo, bottom);
            Some(ID_STATUS)
        }
        None => {
            empty(s, b, geo.height);
            None
        }
    };
    footer(s, b, geo.height);
    status_line
}

fn header(s: &State, b: &mut Builder, item: &Item, compact: bool, live: &[Live]) {
    let up = if compact { 4 } else { 0 };
    let mark = Mark {
        path: sidebar::program_path(item, &s.paths),
        ..Mark::default()
    };
    b.drawn(
        &item.rule.exe,
        Kind::ProgramIcon,
        mark,
        (CONTENT, 12 - up, 40, 40),
    );

    let left = CONTENT + 52;
    let right = WIDTH - 20;
    let on = s.i18n.t(if item.rule.enabled { "ui.on" } else { "ui.off" });
    let switch_w = b.width(on, b.look.fonts.small) + 48;
    let switch_x = right - switch_w;
    let place = (switch_x, 20 - up, switch_w, 24);
    b.check(
        on,
        ID_ENABLED,
        Kind::Switch,
        (item.rule.enabled, WS_TABSTOP.0 | WS_GROUP.0),
        place,
    );

    let bound = item.rule.path.is_some();
    let how = s.i18n.t(if bound {
        "ui.match_path_short"
    } else {
        "ui.match_name_short"
    });
    let room = switch_x - 10 - left;
    let name_w = b
        .width(&item.rule.exe, b.look.fonts.title)
        .min((room / 2).max(room - 210));
    b.label(&item.rule.exe, Kind::Title, (left, 10 - up, name_w, 26));
    let drop_x = left + name_w + 10;
    let drop_w = (b.width(how, b.look.fonts.small) + 34).min(switch_x - 10 - drop_x);
    let mark = Mark {
        tail: Some(Icon::ChevronDown),
        ..Mark::default()
    };
    b.marked(
        how,
        ID_BIND_PATH,
        Kind::Dropdown,
        mark,
        (drop_x, 13 - up, drop_w, 22),
    );
    b.tooltip(ID_BIND_PATH, item.path.as_deref().unwrap_or(how));
    b.enable(ID_BIND_PATH, bound || item.path.is_some());

    let (text, mark, clickable) = status_line(s, item, live);
    let place = (left, 37 - up, switch_x - 8 - left, 18);
    b.marked(&text, ID_STATUS, Kind::RichButton, mark, place);
    b.enable(ID_STATUS, clickable);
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

fn mode_row(s: &State, b: &mut Builder, item: &Item, top: i32, compact: bool) -> i32 {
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
    let active = usize::from(item.rule.mode == Mode::Affinity);
    let end = b.segments(&entries, active, (CONTENT + w + 12, y));
    let hint = s.i18n.t(match item.rule.mode {
        Mode::Affinity => "ui.hint_affinity",
        Mode::CpuSets => "ui.hint_cpu_sets",
    });
    let x = end + 12;
    b.label(hint, Kind::Dim, (x, y, WIDTH - 20 - x, 34));
    let bottom = top + 1 + height;
    b.frame((SIDEBAR + 1, bottom, WIDTH - SIDEBAR - 1, 1), Tone::Line);
    bottom + 1
}

/// A small button over the processors.
struct Chip {
    id: u16,
    text: String,
    /// None = a plain button.
    on: Option<bool>,
    usable: bool,
    tip: Option<String>,
}

fn chips(s: &State, item: &Item) -> Vec<Chip> {
    let mut chips = Vec::new();
    let presets = s.topology.presets();
    if let Some(n) = presets.iter().position(|p| p.id == PresetId::All) {
        chips.push(Chip {
            id: ID_PRESET + n as u16,
            text: s.i18n.t("ui.all").to_owned(),
            on: None,
            usable: true,
            tip: None,
        });
    }
    let smt = s.i18n.t(s.topology.smt_key());
    let switches = [
        (ID_NO_SMT, Filter::NoSmt, "ui.no_smt", "ui.no_smt_tip"),
        (ID_NO_E, Filter::NoECores, "ui.no_e", "ui.no_e_tip"),
    ];
    for (id, filter, key, tip) in switches {
        if !filter.offered(&s.topology) {
            continue;
        }
        chips.push(Chip {
            id,
            text: s.i18n.t_args(key, &[("smt", smt)]),
            on: Some(filter.is_on(&s.topology, &item.rule.cpus)),
            usable: filter.usable(&s.topology, &item.rule.cpus),
            tip: Some(s.i18n.t(tip).to_owned()),
        });
    }
    chips
}

fn processors(s: &State, b: &mut Builder, item: &Item, geo: &Geometry, top: i32) {
    let heading_y = top + if geo.compact { 8 } else { 12 };
    b.label(
        s.i18n.t("ui.processors"),
        Kind::Heading,
        (CONTENT, heading_y + 3, 160, 20),
    );
    if !s.topology.multi_group() {
        let chips = chips(s, item);
        let widths: Vec<i32> = chips
            .iter()
            .map(|c| {
                let font = if c.on == Some(true) {
                    b.look.fonts.bold
                } else {
                    b.look.fonts.normal
                };
                b.width(&c.text, font) + if c.on == Some(true) { 37 } else { 20 }
            })
            .collect();
        let total: i32 = widths.iter().map(|w| w + 6).sum();
        let mut x = CONTENT + CONTENT_W - total + 6;
        for (chip, w) in chips.into_iter().zip(widths) {
            let place = (x, heading_y, w, 26);
            match chip.on {
                Some(on) => {
                    let mark = Mark {
                        icon: on.then_some(Icon::Check),
                        ..Mark::default()
                    };
                    b.look.marks.borrow_mut().insert(chip.id, mark);
                    let style = WS_TABSTOP.0 | WS_GROUP.0;
                    b.check(&chip.text, chip.id, Kind::Toggle, (on, style), place);
                }
                None => {
                    b.button(&chip.text, chip.id, Kind::Chip, place);
                }
            }
            if let Some(tip) = &chip.tip {
                b.tooltip(chip.id, tip);
            }
            b.enable(chip.id, chip.usable);
            x += w + 6;
        }
    }
    let map_top = heading_y + 36;
    let mut y = map_top;
    for line in geo.lines.iter().skip(geo.first).take(geo.count) {
        for block in &line.blocks {
            core_block(s, b, item, block, y);
        }
        y += line.height() + layout::LINE_GAP;
    }
    if geo.count < geo.lines.len() {
        let place = (CONTENT + CONTENT_W + 3, map_top, 14, y - map_top);
        let range = (
            geo.first as i32,
            geo.lines.len() as i32 - 1,
            geo.count as i32,
        );
        b.scrollbar(ID_SCROLL, place, range);
        b.tooltip(ID_SCROLL, s.i18n.t("ui.map_scroll"));
    }
    if let Some(note) = &geo.note {
        let y = geo.height - FOOTER - 8 - geo.note_h;
        if note.warning {
            b.frame((CONTENT, y, CONTENT_W, geo.note_h), Tone::Warning);
            let mark = Mark {
                icon: Some(Icon::Triangle),
                ink: Ink::Warn,
                wrap: true,
                ..Mark::default()
            };
            let place = (CONTENT + 10, y + 6, CONTENT_W - 20, geo.note_h - 10);
            b.drawn(&note.text, Kind::Rich, mark, place);
        } else {
            b.label(&note.text, Kind::Dim, (CONTENT, y, CONTENT_W, geo.note_h));
        }
    }
}

/// The heading of a block: what it is, and the preset a click selects.
fn title_of(s: &State, block: &Block) -> Option<(String, Option<u16>)> {
    let title = block.title.as_ref()?;
    let smt = s.i18n.t(s.topology.smt_key());
    let mut text = String::new();
    if let Some(kind) = title.kind {
        text = match kind {
            CoreType::Performance => s.i18n.t("preset.p_cores"),
            CoreType::Efficiency => s.i18n.t("preset.e_cores"),
            CoreType::LowPower => s.i18n.t("ui.cores_lpe"),
        }
        .to_owned();
        if title.smt {
            text = format!("{text} · {smt}");
        }
    }
    let cache = match title.l3 {
        Some(n) if title.numbered => Some(s.i18n.t_args(
            "ui.l3",
            &[
                ("index", &n.to_string()),
                ("size", &title.size_mb.to_string()),
            ],
        )),
        // One cache and one kind of cores: the cache is the only news.
        Some(_) if title.kind.is_none() => Some(
            s.i18n
                .t_args("ui.l3_single", &[("size", &title.size_mb.to_string())]),
        ),
        Some(_) => None,
        None if title.numbered => Some(s.i18n.t("ui.l3_none").to_owned()),
        None => None,
    };
    if let Some(mut cache) = cache {
        if title.vcache {
            cache.push_str(" · 3D V-Cache");
        }
        text = if text.is_empty() {
            cache
        } else {
            format!("{text} · {cache}")
        };
    }
    if text.is_empty() {
        return None;
    }
    let wanted = match (title.l3, title.kind) {
        (Some(n), _) if title.numbered => Some(PresetId::Llc(n)),
        (_, Some(CoreType::Performance)) => Some(PresetId::PCores),
        (_, Some(CoreType::Efficiency)) => Some(PresetId::ECores),
        _ => None,
    };
    let preset = wanted.and_then(|id| {
        let at = s.topology.presets().iter().position(|p| p.id == id)?;
        Some(ID_PRESET + at as u16)
    });
    Some((text, preset))
}

fn core_block(s: &State, b: &mut Builder, item: &Item, block: &Block, y: i32) {
    let x = CONTENT + block.x;
    if let Some((text, preset)) = title_of(s, block) {
        let w = (b.width(&text, b.look.fonts.tiny) + 2).min(block.w);
        let place = (x, y, w, layout::HEADING);
        // The same preset may head two blocks; one button is enough.
        match preset.filter(|&id| b.item(id).is_none()) {
            Some(id) => {
                b.button(&text, id, Kind::Group, place);
                b.tooltip(id, s.i18n.t("ui.l3_tip"));
            }
            None => {
                b.label(&text, Kind::Group, place);
            }
        }
        if w + 8 < block.w {
            b.frame((x + w + 8, y + 8, block.w - w - 8, 1), Tone::Line);
        }
    }
    for (core, &left) in block.cores.iter().zip(&block.lefts) {
        let left = CONTENT + left;
        let number = core.number.to_string();
        for (thread, &lp) in core.lps.iter().enumerate() {
            let name = s.i18n.t_args(
                if thread == 0 {
                    "ui.cell_name"
                } else {
                    "ui.cell_name_thread"
                },
                &[("lp", &lp.to_string()), ("core", &number)],
            );
            let top = y + block.cells_top() + thread as i32 * (block.cell_h + layout::THREAD_GAP);
            let id = ID_LP + lp as u16;
            let mark = Mark {
                text: Some(lp.to_string()),
                ..Mark::default()
            };
            b.look.marks.borrow_mut().insert(id, mark);
            let kind = Kind::Cell {
                first: thread == 0,
                last: thread + 1 == core.lps.len(),
            };
            // Arrows move within a core, Tab goes on.
            let group = if thread == 0 { WS_GROUP.0 } else { 0 };
            let on = item.rule.cpus.contains(&lp);
            let place: Place = (left, top, block.cell_w, block.cell_h);
            b.check(&name, id, kind, (on, WS_TABSTOP.0 | group), place);
        }
        let name = s.i18n.t_args("ui.core_name", &[("number", &number)]);
        let short = s.i18n.t_args("ui.core_short", &[("number", &number)]);
        let mark = Mark {
            text: Some(short),
            ..Mark::default()
        };
        let id = ID_CORE + core.number as u16;
        let place = (
            left - 1,
            y + block.labels_top(),
            block.cell_w + 2,
            block.label_h,
        );
        b.marked(&name, id, Kind::CoreName, mark, place);
        b.tooltip(id, s.i18n.t("ui.core_tip"));
    }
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
    let state = if dirty {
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
        b.drawn(&text, Kind::Rich, mark, (left, y + 7, x - 8 - left, 18));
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
