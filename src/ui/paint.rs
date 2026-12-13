// SPDX-License-Identifier: GPL-3.0-only
//! Owner and custom drawing. The controls stay standard ones, so keyboard and
//! screen readers work; only their looks are ours.

use windows::Win32::Foundation::{COLORREF, HWND, LRESULT, RECT};
use windows::Win32::Graphics::Gdi::{
    DT_CENTER, DT_EDITCONTROL, DT_END_ELLIPSIS, DT_LEFT, DT_PATH_ELLIPSIS, DT_RIGHT, DT_SINGLELINE,
    DT_VCENTER, DT_WORDBREAK, HDC, SetBkColor, SetTextColor,
};
use windows::Win32::UI::Controls::{
    CDIS_DISABLED, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDIS_SHOWKEYBOARDCUES, DRAWITEMSTRUCT,
    NMCUSTOMDRAW, ODS_SELECTED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, DI_NORMAL, DrawIconEx, GetClientRect, GetDlgCtrlID, GetWindowTextW, SendMessageW,
};

use crate::draw::{Area, Canvas, Icon};
use crate::theme::Palette;

use super::icons;
use super::look::{Kind, Look, Mark, Row, Tone, buffered, pixel, text};
use super::{ID_FILTER, ID_PROGRAMS};

fn window_text(window: HWND) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: the slice carries its own length.
    let len = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

/// Logical pixels as the canvas wants them.
fn pxf(look: &Look, v: i32) -> f32 {
    look.px(v) as f32
}

fn line_of(look: &Look) -> f32 {
    look.px(1).max(1) as f32
}

/// A square of `side` logical pixels at `left`, centred vertically in `all`.
fn middle(look: &Look, all: Area, left: f32, side: i32) -> Area {
    let side = pxf(look, side);
    let top = ((all.top + all.bottom - side) / 2.0).floor();
    Area::new(left, top, left + side, top + side)
}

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
        let has = |flag: windows::Win32::UI::Controls::NMCUSTOMDRAW_DRAW_STATE_FLAGS| {
            draw.uItemState.0 & flag.0 != 0
        };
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
    fn plain(c: &Palette, behind: COLORREF, p: &Press) -> Self {
        let fill = if p.pushed() { c.raised } else { behind };
        Self {
            fill,
            border: None,
            fore: c.text,
            radius: 6,
        }
    }

    fn outlined(c: &Palette, p: &Press) -> Self {
        let fill = if p.pushed() { c.raised } else { c.surface };
        Self {
            border: Some(c.strong),
            fill,
            ..Self::plain(c, fill, p)
        }
    }

    fn filled(c: &Palette, p: &Press) -> Self {
        Self {
            fill: if p.pushed() { c.accent_hover } else { c.accent },
            border: None,
            fore: c.on_accent,
            radius: 6,
        }
    }

    fn of(kind: Kind, c: &Palette, behind: COLORREF, p: &Press) -> Self {
        let mut skin = match kind {
            Kind::Primary if p.off => Self {
                fill: c.raised,
                fore: c.faint,
                ..Self::plain(c, behind, p)
            },
            Kind::Primary => Self::filled(c, p),
            Kind::Cell { .. } if p.on => Self::filled(c, p),
            Kind::Cell { .. } => Self {
                fore: c.dim,
                ..Self::outlined(c, p)
            },
            Kind::Toggle if p.on && !p.off => Self {
                fill: c.soft,
                border: Some(c.accent),
                fore: if c.contrast { c.on_accent } else { c.text },
                radius: 6,
            },
            Kind::Button | Kind::Chip | Kind::Toggle | Kind::Dropdown => Self::outlined(c, p),
            Kind::Segment if p.on => Self {
                fill: if c.contrast { c.accent } else { c.raised },
                border: Some(c.strong),
                fore: if c.contrast { c.on_accent } else { c.text },
                radius: 6,
            },
            Kind::Segment => Self {
                fore: c.dim,
                ..Self::plain(c, behind, p)
            },
            Kind::Nav(true) => Self {
                fill: c.raised,
                ..Self::plain(c, behind, p)
            },
            Kind::Danger => Self {
                fore: c.danger,
                ..Self::plain(c, behind, p)
            },
            _ => Self::plain(c, behind, p),
        };
        if p.off && !matches!(kind, Kind::Primary) {
            skin.fore = c.faint;
        }
        if c.contrast && matches!(kind, Kind::Toggle) && p.on {
            skin.fill = c.accent;
        }
        skin
    }
}

fn switch(canvas: &mut Canvas, look: &Look, p: &Press, at: Area) {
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
fn cell(canvas: &mut Canvas, look: &Look, all: Area, skin: &Skin, (first, last): (bool, bool)) {
    let (outer, inner) = (pxf(look, 8), pxf(look, 3));
    let (top, bottom) = (
        if first { outer } else { inner },
        if last { outer } else { inner },
    );
    let border = skin.border.map(|b| (line_of(look), pixel(b)));
    canvas.capsule(all, [top, top, bottom, bottom], pixel(skin.fill), border);
}

fn focus_ring(canvas: &mut Canvas, look: &Look, all: Area, radius: i32, color: COLORREF) {
    canvas.outline(
        all.inset(pxf(look, 1)),
        pxf(look, radius),
        pxf(look, 2).max(2.0),
        pixel(color),
    );
}

/// Where the track of a switch goes: at the right end.
fn switch_area(look: &Look, all: Area) -> Area {
    let (width, height) = (pxf(look, 36), pxf(look, 18));
    let top = ((all.bottom - height) / 2.0).floor();
    let right = all.right - pxf(look, 2);
    Area::new(right - width, top, right, top + height)
}

/// Icons of a button and the words between them.
struct Face<'a> {
    look: &'a Look,
    kind: Kind,
    mark: Mark,
    label: String,
}

impl Face<'_> {
    fn icon_color(&self, skin: &Skin, p: &Press) -> COLORREF {
        let c = &self.look.palette;
        match self.kind {
            Kind::Toggle if p.on && !c.contrast => c.accent,
            Kind::IconButton if !p.on => c.dim,
            Kind::Nav(_) => c.dim,
            Kind::RichButton => self.mark.ink.color(c),
            _ => skin.fore,
        }
    }

    fn font(&self, p: &Press) -> windows::Win32::Graphics::Gdi::HFONT {
        let f = &self.look.fonts;
        match self.kind {
            Kind::Primary => f.bold,
            Kind::Cell { .. } if p.on => f.cell,
            Kind::Toggle | Kind::Segment if p.on => f.bold,
            Kind::Nav(true) => f.bold,
            Kind::Group | Kind::CoreName => f.tiny,
            Kind::Dropdown => f.small,
            _ => f.normal,
        }
    }

    fn shapes(&self, canvas: &mut Canvas, all: Area, skin: &Skin, p: &Press) {
        let look = self.look;
        let c = &look.palette;
        let icon_color = pixel(self.icon_color(skin, p));
        match self.kind {
            Kind::Switch => switch(canvas, look, p, switch_area(look, all)),
            Kind::Cell { first, last } => {
                cell(canvas, look, all, skin, (first, last));
                if p.focus {
                    focus_ring(canvas, look, all, 6, c.text);
                }
            }
            _ => {
                let radius = pxf(look, skin.radius);
                canvas.fill(all, radius, pixel(skin.fill));
                if let Some(border) = skin.border {
                    canvas.outline(all, radius, line_of(look), pixel(border));
                }
                if self.kind == Kind::IconButton
                    && let Some(icon) = self.mark.icon
                {
                    let side = pxf(look, 15);
                    let at = middle(look, all, (all.right - side) / 2.0, 15);
                    canvas.icon(icon, at, icon_color);
                } else if let Some(icon) = self.mark.icon {
                    canvas.icon(icon, middle(look, all, self.lead(all), 14), icon_color);
                }
                if let Some(icon) = self.mark.tail {
                    let at = middle(look, all, all.right - pxf(look, 20), 12);
                    canvas.icon(icon, at, icon_color);
                }
                if p.focus {
                    focus_ring(canvas, look, all, skin.radius, c.text);
                }
            }
        }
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

    fn words(&self, dc: HDC, all: RECT, skin: &Skin, p: &Press) {
        let look = self.look;
        let c = &look.palette;
        let label = self.mark.text.as_deref().unwrap_or(&self.label);
        let font = self.font(p);
        let single = DT_VCENTER | DT_SINGLELINE;
        let from = |left: i32| RECT { left, ..all };
        match self.kind {
            Kind::IconButton => {}
            Kind::Switch => {
                let color = if p.off { c.faint } else { c.dim };
                let rect = RECT {
                    right: all.right - look.px(46),
                    ..all
                };
                text(dc, label, rect, look.fonts.small, color, single | DT_RIGHT);
            }
            Kind::Group => {
                text(dc, label, all, font, c.dim, single | DT_LEFT);
            }
            Kind::RichButton => {
                let left = look.px(20);
                let strong = look.measure(HWND::default(), label, look.fonts.bold);
                let color = self.mark.ink.color(c);
                text(
                    dc,
                    label,
                    from(left),
                    look.fonts.bold,
                    color,
                    single | DT_LEFT,
                );
                let flags = single | DT_LEFT | DT_END_ELLIPSIS;
                let at = from(left + look.px(strong + 6));
                text(dc, &self.mark.rest, at, look.fonts.small, c.dim, flags);
            }
            Kind::Button | Kind::Primary if self.mark.icon.is_some() => {
                let area = Area::new(0.0, 0.0, all.right as f32, all.bottom as f32);
                let left = self.lead(area) as i32 + look.px(20);
                text(dc, label, from(left), font, skin.fore, single | DT_LEFT);
            }
            Kind::Nav(_) => {
                text(
                    dc,
                    label,
                    from(look.px(33)),
                    font,
                    skin.fore,
                    single | DT_LEFT,
                );
            }
            Kind::Danger if self.mark.icon.is_some() => {
                text(
                    dc,
                    label,
                    from(look.px(29)),
                    font,
                    skin.fore,
                    single | DT_LEFT,
                );
            }
            Kind::Toggle if p.on => {
                text(
                    dc,
                    label,
                    from(look.px(28)),
                    font,
                    skin.fore,
                    single | DT_LEFT,
                );
            }
            Kind::Dropdown => {
                let rect = RECT {
                    left: look.px(8),
                    right: all.right - look.px(22),
                    ..all
                };
                let flags = single | DT_LEFT | DT_END_ELLIPSIS;
                text(dc, label, rect, font, c.dim, flags);
            }
            _ => {
                let rect = RECT {
                    right: all.right
                        - if self.mark.tail.is_some() {
                            look.px(14)
                        } else {
                            0
                        },
                    left: if self.mark.icon.is_some() {
                        look.px(20)
                    } else {
                        0
                    },
                    ..all
                };
                text(dc, label, rect, font, skin.fore, single | DT_CENTER);
            }
        }
    }
}

/// A button asking to be drawn.
pub(super) fn button(look: &Look, draw: &NMCUSTOMDRAW) {
    let id = u16::try_from(draw.hdr.idFrom).unwrap_or(0);
    let kind = look
        .kinds
        .borrow()
        .get(&id)
        .copied()
        .unwrap_or(Kind::Button);
    let p = Press::of(draw);
    let behind = look.behind(id);
    let skin = Skin::of(kind, &look.palette, behind, &p);
    let face = Face {
        look,
        kind,
        mark: look.mark(id),
        label: window_text(draw.hdr.hwndFrom),
    };
    buffered(
        draw.hdc,
        &draw.rc,
        |canvas, all| {
            canvas.clear(pixel(behind));
            face.shapes(canvas, all, &skin, &p);
        },
        |dc, all| face.words(dc, all, &skin, &p),
    );
}

/// The icon of the program at `path`, or a tile with its first letter.
fn program(look: &Look, canvas: &mut Canvas, at: Area, path: Option<&str>) -> bool {
    let size = (at.right - at.left) as i32;
    let known = path.is_some_and(|p| icons::get(p, size).is_some());
    if !known {
        canvas.fill(at, pxf(look, 6), pixel(look.palette.raised));
        canvas.outline(at, pxf(look, 6), line_of(look), pixel(look.palette.strong));
    }
    known
}

/// What goes on top of [`program`] once the pixels are done.
fn program_words(look: &Look, dc: HDC, at: RECT, path: Option<&str>, name: &str, dim: bool) {
    let size = at.right - at.left;
    if let Some(icon) = path.and_then(|p| icons::get(p, size)) {
        // SAFETY: a cached icon and a valid DC.
        let _ = unsafe { DrawIconEx(dc, at.left, at.top, icon, size, size, 0, None, DI_NORMAL) };
        return;
    }
    let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    let color = if dim {
        look.palette.faint
    } else {
        look.palette.dim
    };
    let flags = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
    text(dc, &letter, at, look.fonts.bold, color, flags);
}

fn rect_of(area: Area) -> RECT {
    RECT {
        left: area.left as i32,
        top: area.top as i32,
        right: area.right as i32,
        bottom: area.bottom as i32,
    }
}

/// A static we draw ourselves.
pub(super) fn label(look: &Look, draw: &DRAWITEMSTRUCT) {
    let id = u16::try_from(draw.CtlID).unwrap_or(0);
    let kind = look.kinds.borrow().get(&id).copied().unwrap_or(Kind::Rich);
    let mark = look.mark(id);
    let c = &look.palette;
    let behind = look.behind(id);
    let words = window_text(draw.hwndItem);
    let strong = mark.text.clone().unwrap_or_else(|| words.clone());
    let icon_size = draw.rcItem.right - draw.rcItem.left;
    match kind {
        Kind::ProgramIcon => {
            let square = Area::new(0.0, 0.0, icon_size as f32, icon_size as f32);
            buffered(
                draw.hDC,
                &draw.rcItem,
                |canvas, _| {
                    canvas.clear(pixel(behind));
                    program(look, canvas, square, mark.path.as_deref());
                },
                |dc, all| program_words(look, dc, all, mark.path.as_deref(), &words, false),
            );
        }
        Kind::Logo => logo(draw, behind),
        _ => {
            let lead = if mark.icon.is_some() {
                20
            } else if mark.dot.is_some() {
                15
            } else {
                0
            };
            let color = mark.ink.color(c);
            buffered(
                draw.hDC,
                &draw.rcItem,
                |canvas, all| {
                    canvas.clear(pixel(behind));
                    // With wrapped words the icon stays with the first line.
                    let row = if mark.wrap {
                        Area::new(0.0, 0.0, all.right, pxf(look, 18))
                    } else {
                        all
                    };
                    let left = if mark.right {
                        let strong = look.measure(HWND::default(), &strong, look.fonts.small);
                        all.right - pxf(look, strong + lead)
                    } else {
                        0.0
                    };
                    if let Some(icon) = mark.icon {
                        canvas.icon(icon, middle(look, row, left, 14), pixel(color));
                    }
                    if let Some(solid) = mark.dot {
                        let centre = (left + pxf(look, 4), (row.top + row.bottom) / 2.0);
                        if solid {
                            canvas.disc(centre, pxf(look, 4), pixel(color));
                        } else {
                            let ring = middle(look, row, left, 8);
                            canvas.outline(ring, pxf(look, 4), pxf(look, 2), pixel(color));
                        }
                    }
                },
                |dc, all| {
                    let from = RECT {
                        left: look.px(lead),
                        ..all
                    };
                    if mark.wrap {
                        let flags = DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL;
                        text(dc, &strong, from, look.fonts.small, c.text, flags);
                        return;
                    }
                    let single = DT_VCENTER | DT_SINGLELINE;
                    if mark.right {
                        text(
                            dc,
                            &strong,
                            from,
                            look.fonts.small,
                            c.dim,
                            single | DT_RIGHT,
                        );
                        return;
                    }
                    let font = if mark.rest.is_empty() {
                        look.fonts.small
                    } else {
                        look.fonts.bold
                    };
                    let tint = if mark.dot.is_some() { c.dim } else { color };
                    let flags = single | DT_LEFT | DT_END_ELLIPSIS;
                    text(dc, &strong, from, font, tint, flags);
                    if !mark.rest.is_empty() {
                        let width = look.measure(HWND::default(), &strong, font);
                        let after = RECT {
                            left: look.px(lead + width + 6),
                            ..all
                        };
                        text(dc, &mark.rest, after, look.fonts.small, c.dim, flags);
                    }
                },
            );
        }
    }
}

/// The program's icon from its own resource, at the size of the control.
fn logo(draw: &DRAWITEMSTRUCT, behind: COLORREF) {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, HICON, IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
    };
    buffered(
        draw.hDC,
        &draw.rcItem,
        |canvas, _| canvas.clear(pixel(behind)),
        |dc, all| {
            // SAFETY: the handle of the running program.
            let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else {
                return;
            };
            let side = all.right;
            // SAFETY: an integer resource ID passed as a pointer. The icon is
            // destroyed after drawing.
            unsafe {
                if let Ok(icon) = LoadImageW(
                    Some(instance.into()),
                    windows::core::PCWSTR(super::ICON_RESOURCE as *const u16),
                    IMAGE_ICON,
                    side,
                    side,
                    LR_DEFAULTCOLOR,
                ) {
                    let icon = HICON(icon.0);
                    let _ = DrawIconEx(dc, 0, 0, icon, side, side, 0, None, DI_NORMAL);
                    let _ = DestroyIcon(icon);
                }
            }
        },
    );
}

/// The colours of a list row's words.
fn row_colors(c: &Palette, selected: bool, dim: bool) -> (COLORREF, COLORREF) {
    match (selected && c.contrast, dim) {
        (true, _) => (c.on_accent, c.on_accent),
        (false, true) => (c.dim, c.dim),
        (false, false) => (c.text, c.dim),
    }
}

fn row_shapes(look: &Look, canvas: &mut Canvas, all: Area, row: &Row, selected: bool, list: u16) {
    let c = &look.palette;
    let card = Area::new(0.0, pxf(look, 1), all.right, all.bottom - pxf(look, 1));
    let centre = (card.top + card.bottom) / 2.0;
    if selected {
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
        let color = if c.contrast { c.on_accent } else { c.accent };
        canvas.fill(pill, pxf(look, 2), pixel(color));
    }
    if let Some(path) = &row.icon {
        let at = middle(look, card, pxf(look, 10), 24);
        program(look, canvas, at, path.as_deref());
    }
    let left = pxf(look, 44);
    let top = pxf(look, 28);
    for dot in &row.map {
        let area = Area::new(
            left + pxf(look, dot.x),
            top + pxf(look, dot.y),
            left + pxf(look, dot.x + dot.w),
            top + pxf(look, dot.y + dot.h),
        );
        let on = if row.dim { c.faint } else { c.accent };
        let on = if selected && c.contrast {
            c.on_accent
        } else {
            on
        };
        // High contrast has no quiet colour: unused is hollow.
        if c.contrast {
            let color = if selected { c.on_accent } else { c.text };
            canvas.outline(area, 0.0, line_of(look), pixel(color));
        } else {
            canvas.fill(area, pxf(look, 1), pixel(c.strong));
        }
        if dot.fill > 0.0 {
            let width = ((area.right - area.left) * dot.fill).max(pxf(look, 2));
            let used = Area::new(area.left, area.top, area.left + width, area.bottom);
            canvas.fill(used, pxf(look, 1), pixel(on));
        }
    }
    if let Some((icon, ink)) = row.state {
        let at = middle(look, card, all.right - pxf(look, 23), 14);
        let color = if selected && c.contrast {
            c.on_accent
        } else {
            ink.color(c)
        };
        canvas.icon(icon, at, pixel(color));
    }
    if selected && list == ID_PROGRAMS {
        let at = middle(look, card, all.right - pxf(look, 23), 13);
        let arrow = [
            (at.right, at.top),
            (at.right, centre),
            (at.left, centre),
            (at.left + pxf(look, 4), centre - pxf(look, 3)),
            (at.left, centre),
            (at.left + pxf(look, 4), centre + pxf(look, 3)),
        ];
        let color = if c.contrast { c.on_accent } else { c.faint };
        canvas.line(&arrow, line_of(look), pixel(color));
    }
}

fn row_words(look: &Look, dc: HDC, all: RECT, row: &Row, selected: bool, list: u16) {
    let c = &look.palette;
    let (main, detail) = row_colors(c, selected, row.dim);
    let single = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
    if row.icon.is_none() {
        let inner = RECT {
            left: look.px(12),
            ..all
        };
        text(dc, &row.main, inner, look.fonts.normal, main, single);
        return;
    }
    if let Some(path) = &row.icon {
        let area = Area::new(0.0, 0.0, all.right as f32, all.bottom as f32);
        let at = rect_of(middle(look, area, pxf(look, 10), 24));
        program_words(look, dc, at, path.as_deref(), &row.main, row.dim);
    }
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
    let font = if selected {
        look.fonts.bold
    } else {
        look.fonts.normal
    };
    text(dc, &row.main, upper, font, main, single);
    if row.detail.is_empty() {
        return;
    }
    let lower = RECT {
        top: look.px(24),
        bottom: all.bottom - look.px(4),
        ..inner
    };
    let trim = if list == ID_PROGRAMS {
        DT_PATH_ELLIPSIS
    } else {
        DT_END_ELLIPSIS
    };
    let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | trim;
    text(dc, &row.detail, lower, look.fonts.small, detail, flags);
}

/// A row of a list box or of the language combo box.
pub(super) fn row(look: &Look, draw: &DRAWITEMSTRUCT) {
    let c = &look.palette;
    let id = u16::try_from(draw.CtlID).unwrap_or(0);
    let selected = draw.itemState.0 & ODS_SELECTED.0 != 0;
    let combo = id == super::ID_LANGUAGE;
    let behind = if combo { c.surface } else { look.behind(id) };
    let lists = look.lists.borrow();
    let row = lists
        .get(&id)
        .and_then(|rows| rows.get(draw.itemID as usize));
    buffered(
        draw.hDC,
        &draw.rcItem,
        |canvas, all| {
            canvas.clear(pixel(behind));
            let Some(row) = row else { return };
            if combo {
                if selected {
                    let fill = if c.contrast { c.accent } else { c.raised };
                    canvas.fill(all.inset(pxf(look, 2)), pxf(look, 6), pixel(fill));
                }
            } else {
                row_shapes(look, canvas, all, row, selected, id);
            }
        },
        |dc, all| {
            let Some(row) = row else { return };
            row_words(look, dc, all, row, selected, id);
        },
    );
}

/// The closed combo box, which Windows cannot draw dark by documented means.
pub(super) fn combo(look: &Look, dc: HDC, rect: RECT, name: &str, hot: bool, focused: bool) {
    let c = &look.palette;
    let behind = look.behind(super::ID_LANGUAGE);
    buffered(
        dc,
        &rect,
        |canvas, all| {
            canvas.clear(pixel(behind));
            let radius = pxf(look, 6);
            let fill = if hot { c.raised } else { c.surface };
            canvas.fill(all, radius, pixel(fill));
            canvas.outline(all, radius, line_of(look), pixel(c.strong));
            if focused {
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
            text(dc, name, rect, look.fonts.normal, c.text, flags);
        },
    );
}

/// Colours of the plain statics, the edit box and the list boxes.
pub(super) fn control_colors(look: &Look, dc: HDC, control: HWND) -> LRESULT {
    let c = &look.palette;
    // SAFETY: a window handle from the message.
    let id = u16::try_from(unsafe { GetDlgCtrlID(control) }).unwrap_or(0);
    let color = match look.kinds.borrow().get(&id) {
        Some(Kind::Dim | Kind::Group) => c.dim,
        _ => c.text,
    };
    // The open language list is a window of its own, without an ID of ours.
    let back = if id == 0 { c.surface } else { look.behind(id) };
    let brush = if back == c.surface {
        look.surface_brush
    } else if back == c.side {
        look.side_brush
    } else if back == c.warn_soft {
        look.warn_brush
    } else {
        look.bg_brush
    };
    // SAFETY: the DC of the message.
    unsafe {
        SetTextColor(dc, color);
        SetBkColor(dc, back);
    }
    LRESULT(brush.0 as isize)
}

pub(super) fn background(look: &Look, window: HWND, dc: HDC) {
    let mut rect = RECT::default();
    // SAFETY: `rect` is writable.
    let _ = unsafe { GetClientRect(window, &mut rect) };
    let c = &look.palette;
    // SAFETY: no pointers.
    let focused = unsafe { GetDlgCtrlID(GetFocus()) };
    let line = line_of(look);
    buffered(
        dc,
        &rect,
        |canvas, _| {
            canvas.clear(pixel(c.bg));
            for (r, tone) in look.frames.borrow().iter() {
                let frame = Area::new(r.left as f32, r.top as f32, r.right as f32, r.bottom as f32);
                match tone {
                    Tone::Side => canvas.fill(frame, 0.0, pixel(c.side)),
                    Tone::Line => canvas.fill(frame, 0.0, pixel(c.line)),
                    Tone::Card => {
                        canvas.fill(frame, pxf(look, 8), pixel(c.surface));
                        canvas.outline(frame, pxf(look, 8), line, pixel(c.line));
                    }
                    Tone::Track => {
                        canvas.fill(frame, pxf(look, 8), pixel(c.side));
                        canvas.outline(frame, pxf(look, 8), line, pixel(c.line));
                    }
                    Tone::Warning => {
                        canvas.fill(frame, pxf(look, 6), pixel(c.warn_soft));
                        if c.contrast {
                            canvas.outline(frame, pxf(look, 6), line, pixel(c.line));
                        }
                    }
                    Tone::Field => {
                        canvas.fill(frame, pxf(look, 6), pixel(c.surface));
                        if focused == i32::from(ID_FILTER) {
                            canvas.outline(frame, pxf(look, 6), pxf(look, 2), pixel(c.accent));
                        } else {
                            canvas.outline(frame, pxf(look, 6), line, pixel(c.strong));
                        }
                    }
                }
            }
        },
        |_, _| {},
    );
}
