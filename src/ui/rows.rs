// SPDX-License-Identifier: GPL-3.0-only
//! Owner drawn rows of the two lists and of the language combo box.

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    DT_END_ELLIPSIS, DT_LEFT, DT_PATH_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, HDC,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED};

use crate::draw::{Area, Canvas, Icon};
use crate::layout::Dot;
use crate::theme::Palette;

use super::look::{Look, Row, buffered, pixel, text};
use super::paint::{Tile, line_of, middle, program, program_words, pxf, rect_of};
use super::{ID_LANGUAGE, ID_PROGRAMS};

/// The colours of a row's words.
fn word_colors(c: &Palette, selected: bool, dim: bool) -> (COLORREF, COLORREF) {
    match (selected && c.contrast, dim) {
        (true, _) => (c.on_accent, c.on_accent),
        (false, true) => (c.dim, c.dim),
        (false, false) => (c.text, c.dim),
    }
}

/// One row of a list.
struct Line<'a> {
    look: &'a Look,
    row: &'a Row,
    selected: bool,
    list: u16,
}

impl Line<'_> {
    /// On the highlight of high contrast, `plain` cannot be read.
    fn on_highlight(&self, plain: COLORREF) -> COLORREF {
        let c = &self.look.palette;
        match self.selected && c.contrast {
            true => c.on_accent,
            false => plain,
        }
    }

    fn shapes(&self, canvas: &mut Canvas, all: Area) {
        let look = self.look;
        let card = Area::new(0.0, pxf(look, 1), all.right, all.bottom - pxf(look, 1));
        if self.selected {
            self.card(canvas, card);
        }
        if let Some(path) = &self.row.icon {
            let at = middle(look, card, pxf(look, 10), 24);
            program(look, canvas, at, path.as_deref());
        }
        for dot in &self.row.map {
            self.core(canvas, dot);
        }
        if let Some((icon, ink)) = self.row.state {
            let at = middle(look, card, all.right - pxf(look, 23), 14);
            let color = self.on_highlight(ink.color(&look.palette));
            canvas.icon(icon, at, pixel(color));
        }
        if self.selected && self.list == ID_PROGRAMS {
            self.arrow(canvas, card, all.right);
        }
    }

    fn card(&self, canvas: &mut Canvas, card: Area) {
        let look = self.look;
        let c = &look.palette;
        let centre = (card.top + card.bottom) / 2.0;
        let fill = if c.contrast { c.accent } else { c.surface };
        canvas.fill(card, pxf(look, 7), pixel(fill));
        canvas.outline(card, pxf(look, 7), line_of(look), pixel(c.line));
        // Marked by shape too, not only by colour.
        let pill = Area::new(
            0.0,
            centre - pxf(look, 8),
            pxf(look, 3),
            centre + pxf(look, 8),
        );
        canvas.fill(pill, pxf(look, 2), pixel(self.on_highlight(c.accent)));
    }

    /// One physical core of the map, as full as the rule uses it.
    fn core(&self, canvas: &mut Canvas, dot: &Dot) {
        let look = self.look;
        let c = &look.palette;
        let (left, top) = (pxf(look, 44), pxf(look, 28));
        let area = Area::new(
            left + pxf(look, dot.x),
            top + pxf(look, dot.y),
            left + pxf(look, dot.x + dot.w),
            top + pxf(look, dot.y + dot.h),
        );
        // High contrast has no quiet colour: unused is hollow.
        if c.contrast {
            let color = self.on_highlight(c.text);
            canvas.outline(area, 0.0, line_of(look), pixel(color));
        } else {
            canvas.fill(area, pxf(look, 1), pixel(c.strong));
        }
        if dot.fill > 0.0 {
            let width = ((area.right - area.left) * dot.fill).max(pxf(look, 2));
            let used = Area::new(area.left, area.top, area.left + width, area.bottom);
            let color = if self.row.dim { c.faint } else { c.accent };
            canvas.fill(used, pxf(look, 1), pixel(self.on_highlight(color)));
        }
    }

    /// "Enter adds this program."
    fn arrow(&self, canvas: &mut Canvas, card: Area, right: f32) {
        let look = self.look;
        let c = &look.palette;
        let at = middle(look, card, right - pxf(look, 23), 13);
        let centre = (card.top + card.bottom) / 2.0;
        let head = (at.left + pxf(look, 4), pxf(look, 3));
        let path = [
            (at.right, at.top),
            (at.right, centre),
            (at.left, centre),
            (head.0, centre - head.1),
            (at.left, centre),
            (head.0, centre + head.1),
        ];
        let color = if c.contrast { c.on_accent } else { c.faint };
        canvas.line(&path, line_of(look), pixel(color));
    }

    fn words(&self, dc: HDC, all: RECT) {
        let look = self.look;
        let (main, _) = word_colors(&look.palette, self.selected, self.row.dim);
        let single = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
        let Some(path) = &self.row.icon else {
            let inner = RECT {
                left: look.px(12),
                ..all
            };
            text(dc, &self.row.main, inner, look.fonts.normal, main, single);
            return;
        };
        let area = Area::new(0.0, 0.0, all.right as f32, all.bottom as f32);
        let tile = Tile {
            path: path.as_deref(),
            name: &self.row.main,
            dim: self.row.dim,
        };
        program_words(
            look,
            dc,
            rect_of(middle(look, area, pxf(look, 10), 24)),
            &tile,
        );
        self.two_lines(dc, all);
    }

    /// The name of a program and what is under it.
    fn two_lines(&self, dc: HDC, all: RECT) {
        let look = self.look;
        let (main, detail) = word_colors(&look.palette, self.selected, self.row.dim);
        let single = DT_LEFT | DT_VCENTER | DT_SINGLELINE;
        let inner = RECT {
            left: look.px(44),
            right: all.right - look.px(28),
            ..all
        };
        let upper = RECT {
            top: look.px(6),
            bottom: look.px(25),
            ..inner
        };
        let font = match self.selected {
            true => look.fonts.bold,
            false => look.fonts.normal,
        };
        let flags = single | DT_END_ELLIPSIS;
        text(dc, &self.row.main, upper, font, main, flags);
        if self.row.detail.is_empty() {
            return;
        }
        let lower = RECT {
            top: look.px(24),
            bottom: all.bottom - look.px(4),
            ..inner
        };
        let trim = match self.list {
            ID_PROGRAMS => DT_PATH_ELLIPSIS,
            _ => DT_END_ELLIPSIS,
        };
        let flags = single | trim;
        text(dc, &self.row.detail, lower, look.fonts.small, detail, flags);
    }
}

/// A row of a list box or of the language combo box asking to be drawn.
pub(super) fn draw(look: &Look, draw: &DRAWITEMSTRUCT) {
    let c = &look.palette;
    let id = u16::try_from(draw.CtlID).unwrap_or(0);
    let selected = draw.itemState.0 & ODS_SELECTED.0 != 0;
    let combo = id == ID_LANGUAGE;
    let behind = if combo { c.surface } else { look.behind(id) };
    let lists = look.lists.borrow();
    let line = lists
        .get(&id)
        .and_then(|rows| rows.get(draw.itemID as usize))
        .map(|row| Line {
            look,
            row,
            selected,
            list: id,
        });
    buffered(
        draw.hDC,
        &draw.rcItem,
        |canvas, all| {
            canvas.clear(pixel(behind));
            let Some(line) = &line else { return };
            if !combo {
                line.shapes(canvas, all);
            } else if selected {
                let fill = if c.contrast { c.accent } else { c.raised };
                canvas.fill(all.inset(pxf(look, 2)), pxf(look, 6), pixel(fill));
            }
        },
        |dc, all| {
            if let Some(line) = &line {
                line.words(dc, all);
            }
        },
    );
}

/// What the closed language list shows.
pub(super) struct Combo {
    pub name: String,
    pub hot: bool,
    pub focused: bool,
}

/// The closed combo box, which Windows cannot draw dark by documented means.
pub(super) fn combo(look: &Look, dc: HDC, rect: RECT, combo: &Combo) {
    let c = &look.palette;
    let behind = look.behind(ID_LANGUAGE);
    buffered(
        dc,
        &rect,
        |canvas, all| {
            canvas.clear(pixel(behind));
            let radius = pxf(look, 6);
            let fill = if combo.hot { c.raised } else { c.surface };
            canvas.fill(all, radius, pixel(fill));
            canvas.outline(all, radius, line_of(look), pixel(c.strong));
            if combo.focused {
                canvas.outline(all, radius, pxf(look, 2), pixel(c.text));
            }
            let at = middle(look, all, all.right - pxf(look, 22), 12);
            canvas.icon(Icon::ChevronDown, at, pixel(c.dim));
        },
        |dc, all| {
            let rect = RECT {
                left: look.px(10),
                right: all.right - look.px(26),
                ..all
            };
            let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
            text(dc, &combo.name, rect, look.fonts.normal, c.text, flags);
        },
    );
}
