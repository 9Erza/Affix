// SPDX-License-Identifier: GPL-3.0-only
//! Custom drawn buttons: push buttons, switches, core capsules, segments.

use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
    HDC, HFONT,
};
use windows::Win32::UI::Controls::{
    CDIS_DISABLED, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDIS_SHOWKEYBOARDCUES, NMCUSTOMDRAW,
    NMCUSTOMDRAW_DRAW_STATE_FLAGS,
};
use windows::Win32::UI::WindowsAndMessaging::{BM_GETCHECK, SendMessageW};

use crate::draw::{Area, Canvas};
use crate::theme::Palette;

use super::look::{Kind, Look, Mark, buffered, pixel, text};
use super::paint::{line_of, middle, pxf, window_text};

/// The state of one button, as Windows reports it.
struct Press {
    hot: bool,
    down: bool,
    off: bool,
    focus: bool,
    on: bool,
}

impl Press {
    fn of(draw: &NMCUSTOMDRAW) -> Self {
        let has = |flag: NMCUSTOMDRAW_DRAW_STATE_FLAGS| draw.uItemState.0 & flag.0 != 0;
        // SAFETY: a button asking to be drawn.
        let checked = unsafe { SendMessageW(draw.hdr.hwndFrom, BM_GETCHECK, None, None) };
        Self {
            hot: has(CDIS_HOT),
            down: has(CDIS_SELECTED),
            off: has(CDIS_DISABLED),
            focus: has(CDIS_FOCUS) && has(CDIS_SHOWKEYBOARDCUES),
            on: checked.0 == 1,
        }
    }

    fn pushed(&self) -> bool {
        !self.off && (self.hot || self.down)
    }
}

/// Fill, border and text of a button.
struct Skin {
    fill: COLORREF,
    border: Option<COLORREF>,
    fore: COLORREF,
    radius: i32,
}

impl Skin {
    fn flat(fill: COLORREF, fore: COLORREF) -> Self {
        Self {
            fill,
            border: None,
            fore,
            radius: 6,
        }
    }

    /// No shape of its own until the pointer is over it.
    fn plain(c: &Palette, behind: COLORREF, p: &Press) -> Self {
        Self::flat(if p.pushed() { c.raised } else { behind }, c.text)
    }

    fn outlined(c: &Palette, p: &Press) -> Self {
        Self {
            border: Some(c.strong),
            ..Self::flat(if p.pushed() { c.raised } else { c.surface }, c.text)
        }
    }

    /// The accent: the main button and a chosen processor.
    fn filled(c: &Palette, p: &Press) -> Self {
        let fill = if p.pushed() { c.accent_hover } else { c.accent };
        Self::flat(fill, c.on_accent)
    }

    /// A choice that is on: a preset or a segment.
    fn chosen(c: &Palette, fill: COLORREF, border: COLORREF) -> Self {
        // High contrast marks it with the highlight colours.
        let (fill, fore) = if c.contrast {
            (c.accent, c.on_accent)
        } else {
            (fill, c.text)
        };
        Self {
            border: Some(border),
            ..Self::flat(fill, fore)
        }
    }

    fn of(kind: Kind, c: &Palette, behind: COLORREF, p: &Press) -> Self {
        if let Kind::Primary = kind {
            return match p.off {
                true => Self::flat(c.raised, c.faint),
                false => Self::filled(c, p),
            };
        }
        let mut skin =
            Self::picked(kind, c, p).unwrap_or_else(|| Self::unpicked(kind, c, behind, p));
        if p.off {
            skin.fore = c.faint;
        }
        skin
    }

    /// The look of a control that is switched on.
    fn picked(kind: Kind, c: &Palette, p: &Press) -> Option<Self> {
        match kind {
            Kind::Cell { .. } if p.on => Some(Self::filled(c, p)),
            Kind::Toggle if p.on => Some(Self::chosen(c, c.soft, c.accent)),
            Kind::Segment if p.on => Some(Self::chosen(c, c.raised, c.strong)),
            Kind::Nav(true) => Some(Self::flat(c.raised, c.text)),
            _ => None,
        }
    }

    fn unpicked(kind: Kind, c: &Palette, behind: COLORREF, p: &Press) -> Self {
        let mut skin = match kind {
            Kind::Button | Kind::Chip | Kind::Toggle | Kind::Dropdown | Kind::Cell { .. } => {
                Self::outlined(c, p)
            }
            _ => Self::plain(c, behind, p),
        };
        skin.fore = match kind {
            Kind::Cell { .. } | Kind::Segment => c.dim,
            Kind::Danger => c.danger,
            _ => c.text,
        };
        skin
    }
}

/// Where the track of a switch goes: at the right end.
fn switch_area(look: &Look, all: Area) -> Area {
    let (width, height) = (pxf(look, 36), pxf(look, 18));
    let top = ((all.bottom - height) / 2.0).floor();
    let right = all.right - pxf(look, 2);
    Area::new(right - width, top, right, top + height)
}

/// One button being drawn.
struct Face<'a> {
    look: &'a Look,
    kind: Kind,
    mark: Mark,
    label: String,
    skin: Skin,
    press: Press,
}

impl Face<'_> {
    fn icon_color(&self) -> COLORREF {
        let c = &self.look.palette;
        match self.kind {
            Kind::Toggle if self.press.on && !c.contrast => c.accent,
            Kind::IconButton if !self.press.on => c.dim,
            Kind::Nav(_) => c.dim,
            Kind::RichButton => self.mark.ink.color(c),
            _ => self.skin.fore,
        }
    }

    fn font(&self) -> HFONT {
        let f = &self.look.fonts;
        let on = self.press.on;
        match self.kind {
            Kind::Primary | Kind::Nav(true) => f.bold,
            Kind::Cell { .. } if on => f.cell,
            Kind::Toggle | Kind::Segment if on => f.bold,
            Kind::Group | Kind::CoreName => f.tiny,
            Kind::Dropdown | Kind::Switch => f.small,
            _ => f.normal,
        }
    }

    fn shapes(&self, canvas: &mut Canvas, all: Area) {
        match self.kind {
            Kind::Switch => self.switch(canvas, switch_area(self.look, all)),
            Kind::Cell { first, last } => self.capsule(canvas, all, (first, last)),
            _ => self.framed(canvas, all),
        }
    }

    fn framed(&self, canvas: &mut Canvas, all: Area) {
        let look = self.look;
        let radius = pxf(look, self.skin.radius);
        canvas.fill(all, radius, pixel(self.skin.fill));
        if let Some(border) = self.skin.border {
            canvas.outline(all, radius, line_of(look), pixel(border));
        }
        self.icons(canvas, all);
        self.ring(canvas, all, self.skin.radius);
    }

    fn icons(&self, canvas: &mut Canvas, all: Area) {
        let look = self.look;
        let color = pixel(self.icon_color());
        if let Some(icon) = self.mark.icon {
            let at = match self.kind {
                Kind::IconButton => middle(look, all, (all.right - pxf(look, 15)) / 2.0, 15),
                _ => middle(look, all, self.lead(all), 14),
            };
            canvas.icon(icon, at, color);
        }
        if let Some(icon) = self.mark.tail {
            let at = middle(look, all, all.right - pxf(look, 20), 12);
            canvas.icon(icon, at, color);
        }
    }

    /// The keyboard focus.
    fn ring(&self, canvas: &mut Canvas, all: Area, radius: i32) {
        if !self.press.focus {
            return;
        }
        let look = self.look;
        canvas.outline(
            all.inset(pxf(look, 1)),
            pxf(look, radius),
            pxf(look, 2).max(2.0),
            pixel(look.palette.text),
        );
    }

    fn switch(&self, canvas: &mut Canvas, at: Area) {
        let (look, p) = (self.look, &self.press);
        let c = &look.palette;
        let radius = (at.bottom - at.top) / 2.0;
        let knob = radius - pxf(look, 4);
        let centre = at.top + radius;
        if p.on {
            let fill = match (p.off, p.hot) {
                (true, _) => c.faint,
                (_, true) => c.accent_hover,
                _ => c.accent,
            };
            canvas.fill(at, radius, pixel(fill));
            canvas.disc(
                (at.right - radius, centre),
                knob + pxf(look, 1),
                pixel(c.on_accent),
            );
        } else {
            canvas.fill(at, radius, pixel(c.surface));
            canvas.outline(at, radius, pxf(look, 2).max(1.0), pixel(c.faint));
            canvas.disc((at.left + radius, centre), knob, pixel(c.faint));
        }
        if p.focus {
            canvas.outline(
                at.inset(-pxf(look, 2)),
                radius + pxf(look, 2),
                pxf(look, 2),
                pixel(c.text),
            );
        }
    }

    /// The capsule of a core: round outside, tight where its threads meet.
    fn capsule(&self, canvas: &mut Canvas, all: Area, (first, last): (bool, bool)) {
        let look = self.look;
        let (outer, inner) = (pxf(look, 8), pxf(look, 3));
        let top = if first { outer } else { inner };
        let bottom = if last { outer } else { inner };
        let border = self.skin.border.map(|b| (line_of(look), pixel(b)));
        canvas.capsule(
            all,
            [top, top, bottom, bottom],
            pixel(self.skin.fill),
            border,
        );
        self.ring(canvas, all, 6);
    }

    /// Where the leading icon starts.
    fn lead(&self, all: Area) -> f32 {
        let look = self.look;
        match self.kind {
            Kind::Nav(_) => pxf(look, 10),
            Kind::RichButton | Kind::Group => 0.0,
            Kind::Danger => pxf(look, 8),
            Kind::Toggle => pxf(look, 9),
            _ => {
                // Icon and words together, centred.
                let words = look.measure(HWND::default(), &self.label, look.fonts.normal);
                let tail = if self.mark.tail.is_some() { 18 } else { 0 };
                let group = pxf(look, 14 + 6 + words + tail);
                ((all.right - group) / 2.0).max(pxf(look, 8)).floor()
            }
        }
    }

    fn words(&self, dc: HDC, all: RECT) {
        match self.kind {
            Kind::IconButton => {}
            Kind::RichButton => self.status_words(dc, all),
            _ => self.line(dc, all),
        }
    }

    /// The status of a rule: a strong word, then the rest of the sentence.
    fn status_words(&self, dc: HDC, all: RECT) {
        let look = self.look;
        let c = &look.palette;
        let label = self.mark.text.as_deref().unwrap_or(&self.label);
        let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE;
        let from = |left: i32| RECT { left, ..all };
        let left = look.px(20);
        let color = self.mark.ink.color(c);
        text(dc, label, from(left), look.fonts.bold, color, flags);
        let strong = look.measure(HWND::default(), label, look.fonts.bold);
        let at = from(left + look.px(strong + 6));
        let trimmed = flags | DT_END_ELLIPSIS;
        text(dc, &self.mark.rest, at, look.fonts.small, c.dim, trimmed);
    }

    fn line(&self, dc: HDC, all: RECT) {
        let c = &self.look.palette;
        let label = self.mark.text.as_deref().unwrap_or(&self.label);
        let quiet = matches!(self.kind, Kind::Switch | Kind::Group | Kind::Dropdown);
        let color = match quiet && !self.press.off {
            true => c.dim,
            false => self.skin.fore,
        };
        let (rect, align) = self.place(all);
        let flags = align | DT_VCENTER | DT_SINGLELINE;
        text(dc, label, rect, self.font(), color, flags);
    }

    /// Where one line of words goes, and how it is aligned.
    fn place(&self, all: RECT) -> (RECT, DRAW_TEXT_FORMAT) {
        let px = |v| self.look.px(v);
        if let Some(left) = self.indent(all) {
            return (RECT { left, ..all }, DT_LEFT);
        }
        match self.kind {
            Kind::Switch => {
                let right = all.right - px(46);
                (RECT { right, ..all }, DT_RIGHT)
            }
            Kind::Dropdown => {
                let (left, right) = (px(8), all.right - px(22));
                (RECT { left, right, ..all }, DT_LEFT | DT_END_ELLIPSIS)
            }
            _ => {
                // Centred in what the icons leave free.
                let left = self.mark.icon.map_or(0, |_| px(20));
                let right = all.right - self.mark.tail.map_or(0, |_| px(14));
                (RECT { left, right, ..all }, DT_CENTER)
            }
        }
    }

    /// The left edge of left aligned words; None for the other kinds.
    fn indent(&self, all: RECT) -> Option<i32> {
        let px = |v| self.look.px(v);
        let icon = self.mark.icon.is_some();
        match self.kind {
            Kind::Group => Some(0),
            Kind::Nav(_) => Some(px(33)),
            Kind::Toggle if self.press.on => Some(px(28)),
            Kind::Danger if icon => Some(px(29)),
            Kind::Button | Kind::Primary if icon => {
                let area = Area::new(0.0, 0.0, all.right as f32, all.bottom as f32);
                Some(self.lead(area) as i32 + px(20))
            }
            _ => None,
        }
    }
}

/// A button asking to be drawn.
pub(super) fn draw(look: &Look, draw: &NMCUSTOMDRAW) {
    let id = u16::try_from(draw.hdr.idFrom).unwrap_or(0);
    let kind = look
        .kinds
        .borrow()
        .get(&id)
        .copied()
        .unwrap_or(Kind::Button);
    let press = Press::of(draw);
    let behind = look.behind(id);
    let face = Face {
        look,
        kind,
        mark: look.mark(id),
        label: window_text(draw.hdr.hwndFrom),
        skin: Skin::of(kind, &look.palette, behind, &press),
        press,
    };
    buffered(
        draw.hdc,
        &draw.rc,
        |canvas, all| {
            canvas.clear(pixel(behind));
            face.shapes(canvas, all);
        },
        |dc, all| face.words(dc, all),
    );
}
