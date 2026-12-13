// SPDX-License-Identifier: GPL-3.0-only
//! The processors of the edited rule: preset buttons, the map of L3 groups and
//! cores, and the note under it.

use windows::Win32::UI::WindowsAndMessaging::{WS_GROUP, WS_TABSTOP};

use crate::draw::Icon;
use crate::editor::{Core, Filter, Item};
use crate::layout::{self, Block, Title};
use crate::topology::{CoreType, PresetId};

use super::build::{Builder, Place};
use super::editor_pane::{FOOTER, Geometry, Note};
use super::look::{Ink, Kind, Mark, Tone};
use super::{CONTENT, CONTENT_W, ID_CORE, ID_LP, ID_NO_E, ID_NO_SMT, ID_PRESET, ID_SCROLL, State};

pub(super) fn build(s: &State, b: &mut Builder, item: &Item, (geo, top): (&Geometry, i32)) {
    let heading_y = top + if geo.compact { 8 } else { 12 };
    b.label(
        s.i18n.t("ui.processors"),
        Kind::Heading,
        (CONTENT, heading_y + 3, 160, 20),
    );
    if !s.topology.multi_group() {
        chip_row(b, &chips(s, item), heading_y);
    }
    let map = Map { s, item };
    map.lines(b, geo, heading_y + 36);
    if let Some(note) = &geo.note {
        note_box(b, note, (geo.height - FOOTER - 8 - geo.note_h, geo.note_h));
    }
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
    let presets = s.topology.presets();
    let all = presets.iter().position(|p| p.id == PresetId::All);
    let mut chips: Vec<Chip> = all
        .map(|n| Chip {
            id: ID_PRESET + n as u16,
            text: s.i18n.t("ui.all").to_owned(),
            on: None,
            usable: true,
            tip: None,
        })
        .into_iter()
        .collect();
    let smt = s.i18n.t(s.topology.smt_key());
    let switches = [
        (ID_NO_SMT, Filter::NoSmt, "ui.no_smt", "ui.no_smt_tip"),
        (ID_NO_E, Filter::NoECores, "ui.no_e", "ui.no_e_tip"),
    ];
    let offered = switches
        .into_iter()
        .filter(|(_, filter, ..)| filter.offered(&s.topology));
    chips.extend(offered.map(|(id, filter, key, tip)| Chip {
        id,
        text: s.i18n.t_args(key, &[("smt", smt)]),
        on: Some(filter.is_on(&s.topology, &item.rule.cpus)),
        usable: filter.usable(&s.topology, &item.rule.cpus),
        tip: Some(s.i18n.t(tip).to_owned()),
    }));
    chips
}

fn chip_width(b: &Builder, chip: &Chip) -> i32 {
    match chip.on {
        Some(true) => b.width(&chip.text, b.look.fonts.bold) + 37,
        _ => b.width(&chip.text, b.look.fonts.normal) + 20,
    }
}

/// The chips, ending at the right edge.
fn chip_row(b: &mut Builder, chips: &[Chip], y: i32) {
    let widths: Vec<i32> = chips.iter().map(|c| chip_width(b, c)).collect();
    let total: i32 = widths.iter().map(|w| w + 6).sum();
    let mut x = CONTENT + CONTENT_W - total + 6;
    for (chip, w) in chips.iter().zip(widths) {
        add_chip(b, chip, (x, y, w, 26));
        x += w + 6;
    }
}

fn add_chip(b: &mut Builder, chip: &Chip, place: Place) {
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
}

/// A warning in its box, or the quiet list of what is selected.
fn note_box(b: &mut Builder, note: &Note, (y, height): (i32, i32)) {
    if !note.warning {
        b.label(&note.text, Kind::Dim, (CONTENT, y, CONTENT_W, height));
        return;
    }
    b.frame((CONTENT, y, CONTENT_W, height), Tone::Warning);
    let mark = Mark {
        icon: Some(Icon::Triangle),
        ink: Ink::Warn,
        wrap: true,
        ..Mark::default()
    };
    let place = (CONTENT + 10, y + 6, CONTENT_W - 20, height - 10);
    b.drawn(&note.text, Kind::Rich, mark, place);
}

/// The map of the processors with the rule's selection.
struct Map<'a> {
    s: &'a State,
    item: &'a Item,
}

impl Map<'_> {
    /// The lines that fit, and a scroll bar when some do not.
    fn lines(&self, b: &mut Builder, geo: &Geometry, map_top: i32) {
        let mut y = map_top;
        for line in geo.lines.iter().skip(geo.first).take(geo.count) {
            for block in &line.blocks {
                self.block(b, block, y);
            }
            y += line.height() + layout::LINE_GAP;
        }
        if geo.count >= geo.lines.len() {
            return;
        }
        let place = (CONTENT + CONTENT_W + 3, map_top, 14, y - map_top);
        let range = (
            geo.first as i32,
            geo.lines.len() as i32 - 1,
            geo.count as i32,
        );
        b.scrollbar(ID_SCROLL, place, range);
        b.tooltip(ID_SCROLL, self.s.i18n.t("ui.map_scroll"));
    }

    /// One L3 group or kind of cores.
    fn block(&self, b: &mut Builder, block: &Block, y: i32) {
        self.heading(b, block, y);
        for (core, &left) in block.cores.iter().zip(&block.lefts) {
            let left = CONTENT + left;
            for thread in 0..core.lps.len() {
                let top =
                    y + block.cells_top() + thread as i32 * (block.cell_h + layout::THREAD_GAP);
                let place = (left, top, block.cell_w, block.cell_h);
                self.cell(b, (core, thread), place);
            }
            let top = y + block.labels_top();
            let place = (left - 1, top, block.cell_w + 2, block.label_h);
            self.core_name(b, core, place);
        }
    }

    fn heading(&self, b: &mut Builder, block: &Block, y: i32) {
        let Some(title) = &block.title else { return };
        let text = self.heading_words(title);
        if text.is_empty() {
            return;
        }
        let x = CONTENT + block.x;
        let w = (b.width(&text, b.look.fonts.tiny) + 2).min(block.w);
        let place = (x, y, w, layout::HEADING);
        // The same preset may head two blocks; one button is enough.
        match self.preset_of(title).filter(|&id| b.item(id).is_none()) {
            Some(id) => {
                b.button(&text, id, Kind::Group, place);
                b.tooltip(id, self.s.i18n.t("ui.l3_tip"));
            }
            None => {
                b.label(&text, Kind::Group, place);
            }
        }
        if w + 8 < block.w {
            b.frame((x + w + 8, y + 8, block.w - w - 8, 1), Tone::Line);
        }
    }

    /// "Performance cores · HT · L3 group 0 · 96 MB · 3D V-Cache", as much as
    /// applies.
    fn heading_words(&self, title: &Title) -> String {
        let cache = self.cache_words(title).map(|mut cache| {
            if title.vcache {
                cache.push_str(" · 3D V-Cache");
            }
            cache
        });
        let parts: Vec<String> = [self.kind_words(title), cache]
            .into_iter()
            .flatten()
            .collect();
        parts.join(" · ")
    }

    fn kind_words(&self, title: &Title) -> Option<String> {
        let i18n = &self.s.i18n;
        let name = i18n.t(match title.kind? {
            CoreType::Performance => "preset.p_cores",
            CoreType::Efficiency => "preset.e_cores",
            CoreType::LowPower => "ui.cores_lpe",
        });
        Some(match title.smt {
            true => format!("{name} · {}", i18n.t(self.s.topology.smt_key())),
            false => name.to_owned(),
        })
    }

    fn cache_words(&self, title: &Title) -> Option<String> {
        let i18n = &self.s.i18n;
        if title.numbered {
            return Some(match title.l3 {
                Some(n) => i18n.t_args(
                    "ui.l3",
                    &[
                        ("index", &n.to_string()),
                        ("size", &title.size_mb.to_string()),
                    ],
                ),
                None => i18n.t("ui.l3_none").to_owned(),
            });
        }
        // One cache and one kind of cores: the cache is the only news.
        let only_news = title.l3.is_some() && title.kind.is_none();
        only_news.then(|| i18n.t_args("ui.l3_single", &[("size", &title.size_mb.to_string())]))
    }

    /// The preset a click on the heading selects.
    fn preset_of(&self, title: &Title) -> Option<u16> {
        let wanted = match (title.l3, title.kind) {
            (Some(n), _) if title.numbered => PresetId::Llc(n),
            (_, Some(CoreType::Performance)) => PresetId::PCores,
            (_, Some(CoreType::Efficiency)) => PresetId::ECores,
            _ => return None,
        };
        let presets = self.s.topology.presets();
        let at = presets.iter().position(|p| p.id == wanted)?;
        Some(ID_PRESET + at as u16)
    }

    /// One thread of a core.
    fn cell(&self, b: &mut Builder, (core, thread): (&Core, usize), place: Place) {
        let lp = core.lps[thread];
        let key = match thread {
            0 => "ui.cell_name",
            _ => "ui.cell_name_thread",
        };
        let args = [
            ("lp", &*lp.to_string()),
            ("core", &*core.number.to_string()),
        ];
        let name = self.s.i18n.t_args(key, &args);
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
        let on = self.item.rule.cpus.contains(&lp);
        b.check(&name, id, kind, (on, WS_TABSTOP.0 | group), place);
    }

    /// The label under a core: a click takes all of its threads.
    fn core_name(&self, b: &mut Builder, core: &Core, place: Place) {
        let i18n = &self.s.i18n;
        let number = core.number.to_string();
        let name = i18n.t_args("ui.core_name", &[("number", &number)]);
        let mark = Mark {
            text: Some(i18n.t_args("ui.core_short", &[("number", &number)])),
            ..Mark::default()
        };
        let id = ID_CORE + core.number as u16;
        b.marked(&name, id, Kind::CoreName, mark, place);
        b.tooltip(id, i18n.t("ui.core_tip"));
    }
}
