// SPDX-License-Identifier: GPL-3.0-only
//! Owner and custom drawing. The controls stay standard ones, so keyboard and
//! screen readers work; only their looks are ours. Buttons are in `button`,
//! list rows in `rows`; here are the rest and what they share.

use windows::Win32::Foundation::{COLORREF, HWND, LRESULT, RECT};
use windows::Win32::Graphics::Gdi::{
    DT_CENTER, DT_EDITCONTROL, DT_END_ELLIPSIS, DT_LEFT, DT_RIGHT, DT_SINGLELINE, DT_VCENTER,
    DT_WORDBREAK, HDC, SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    DI_NORMAL, DestroyIcon, DrawIconEx, GetClientRect, GetDlgCtrlID, GetWindowTextW, HICON,
    IMAGE_ICON, LR_DEFAULTCOLOR, LoadImageW,
};

use crate::draw::{Area, Canvas};

use super::ID_FILTER;
use super::icons;
use super::look::{Kind, Look, Mark, Tone, buffered, pixel, text};

pub(super) fn window_text(window: HWND) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: the slice carries its own length.
    let len = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

/// Logical pixels as the canvas wants them.
pub(super) fn pxf(look: &Look, v: i32) -> f32 {
    look.px(v) as f32
}

pub(super) fn line_of(look: &Look) -> f32 {
    look.px(1).max(1) as f32
}

/// A square of `side` logical pixels at `left`, centred vertically in `all`.
pub(super) fn middle(look: &Look, all: Area, left: f32, side: i32) -> Area {
    let side = pxf(look, side);
    let top = ((all.top + all.bottom - side) / 2.0).floor();
    Area::new(left, top, left + side, top + side)
}

pub(super) fn rect_of(area: Area) -> RECT {
    RECT {
        left: area.left as i32,
        top: area.top as i32,
        right: area.right as i32,
        bottom: area.bottom as i32,
    }
}

/// The tile under the icon of a program without one.
pub(super) fn program(look: &Look, canvas: &mut Canvas, at: Area, path: Option<&str>) {
    let size = (at.right - at.left) as i32;
    if path.is_some_and(|p| icons::get(p, size).is_some()) {
        return;
    }
    canvas.fill(at, pxf(look, 6), pixel(look.palette.raised));
    canvas.outline(at, pxf(look, 6), line_of(look), pixel(look.palette.strong));
}

/// Which program a tile is for.
pub(super) struct Tile<'a> {
    pub path: Option<&'a str>,
    pub name: &'a str,
    pub dim: bool,
}

/// What goes on top of [`program`] once the pixels are done: the program's
/// icon, or its first letter.
pub(super) fn program_words(look: &Look, dc: HDC, at: RECT, tile: &Tile) {
    let size = at.right - at.left;
    if let Some(icon) = tile.path.and_then(|p| icons::get(p, size)) {
        // SAFETY: a cached icon and a valid DC.
        let _ = unsafe { DrawIconEx(dc, at.left, at.top, icon, size, size, 0, None, DI_NORMAL) };
        return;
    }
    let letter: String = tile
        .name
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    let color = match tile.dim {
        true => look.palette.faint,
        false => look.palette.dim,
    };
    let flags = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
    text(dc, &letter, at, look.fonts.bold, color, flags);
}

/// A static that is one line of text (or a wrapped note) with a mark in front.
struct Note<'a> {
    look: &'a Look,
    mark: Mark,
    words: String,
}

impl Note<'_> {
    /// Room the mark takes, in logical pixels.
    fn lead(&self) -> i32 {
        if self.mark.icon.is_some() {
            20
        } else if self.mark.dot.is_some() {
            15
        } else {
            0
        }
    }

    fn shapes(&self, canvas: &mut Canvas, all: Area) {
        let look = self.look;
        // With wrapped words the mark stays with the first line.
        let row = match self.mark.wrap {
            true => Area::new(0.0, 0.0, all.right, pxf(look, 18)),
            false => all,
        };
        let left = match self.mark.right {
            true => {
                let words = look.measure(HWND::default(), &self.words, look.fonts.small);
                all.right - pxf(look, words + self.lead())
            }
            false => 0.0,
        };
        let color = pixel(self.mark.ink.color(&look.palette));
        if let Some(icon) = self.mark.icon {
            canvas.icon(icon, middle(look, row, left, 14), color);
        }
        match self.mark.dot {
            Some(true) => {
                let centre = (left + pxf(look, 4), (row.top + row.bottom) / 2.0);
                canvas.disc(centre, pxf(look, 4), color);
            }
            Some(false) => {
                let ring = middle(look, row, left, 8);
                canvas.outline(ring, pxf(look, 4), pxf(look, 2), color);
            }
            None => {}
        }
    }

    fn draw_words(&self, dc: HDC, all: RECT) {
        let (look, mark) = (self.look, &self.mark);
        let c = &look.palette;
        let from = RECT {
            left: look.px(self.lead()),
            ..all
        };
        let single = DT_VCENTER | DT_SINGLELINE;
        if mark.wrap {
            let flags = DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL;
            text(dc, &self.words, from, look.fonts.small, c.text, flags);
        } else if mark.right {
            let flags = single | DT_RIGHT;
            text(dc, &self.words, from, look.fonts.small, c.dim, flags);
        } else {
            self.sentence(dc, from);
        }
    }

    /// Left aligned words; with a second part, the first one is strong.
    fn sentence(&self, dc: HDC, from: RECT) {
        let (look, mark) = (self.look, &self.mark);
        let c = &look.palette;
        let font = match mark.rest.is_empty() {
            true => look.fonts.small,
            false => look.fonts.bold,
        };
        let tint = match mark.dot {
            Some(_) => c.dim,
            None => mark.ink.color(c),
        };
        let flags = DT_VCENTER | DT_SINGLELINE | DT_LEFT | DT_END_ELLIPSIS;
        text(dc, &self.words, from, font, tint, flags);
        if mark.rest.is_empty() {
            return;
        }
        let width = look.measure(HWND::default(), &self.words, font);
        let after = RECT {
            left: from.left + look.px(width + 6),
            ..from
        };
        text(dc, &mark.rest, after, look.fonts.small, c.dim, flags);
    }
}

/// A static we draw ourselves.
pub(super) fn label(look: &Look, draw: &DRAWITEMSTRUCT) {
    let id = u16::try_from(draw.CtlID).unwrap_or(0);
    let kind = look.kinds.borrow().get(&id).copied().unwrap_or(Kind::Rich);
    let mark = look.mark(id);
    let behind = look.behind(id);
    let words = window_text(draw.hwndItem);
    match kind {
        Kind::ProgramIcon => icon_tile(look, draw, behind, (mark.path.as_deref(), &words)),
        Kind::Logo => logo(draw, behind),
        _ => {
            let words = mark.text.clone().unwrap_or(words);
            let note = Note { look, mark, words };
            buffered(
                draw.hDC,
                &draw.rcItem,
                |canvas, all| {
                    canvas.clear(pixel(behind));
                    note.shapes(canvas, all);
                },
                |dc, all| note.draw_words(dc, all),
            );
        }
    }
}

/// The big icon of the program being edited.
fn icon_tile(
    look: &Look,
    draw: &DRAWITEMSTRUCT,
    behind: COLORREF,
    (path, name): (Option<&str>, &str),
) {
    let side = (draw.rcItem.right - draw.rcItem.left) as f32;
    let tile = Tile {
        path,
        name,
        dim: false,
    };
    buffered(
        draw.hDC,
        &draw.rcItem,
        |canvas, _| {
            canvas.clear(pixel(behind));
            program(look, canvas, Area::new(0.0, 0.0, side, side), path);
        },
        |dc, all| program_words(look, dc, all, &tile),
    );
}

/// The program's icon from its own resource, at the size of the control.
fn logo(draw: &DRAWITEMSTRUCT, behind: COLORREF) {
    buffered(
        draw.hDC,
        &draw.rcItem,
        |canvas, _| canvas.clear(pixel(behind)),
        |dc, all| draw_resource_icon(dc, all.right),
    );
}

fn draw_resource_icon(dc: HDC, side: i32) {
    // SAFETY: the handle of the running program.
    let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    // SAFETY: an integer resource ID passed as a pointer.
    let loaded = unsafe {
        LoadImageW(
            Some(instance.into()),
            windows::core::PCWSTR(super::ICON_RESOURCE as *const u16),
            IMAGE_ICON,
            side,
            side,
            LR_DEFAULTCOLOR,
        )
    };
    let Ok(icon) = loaded.map(|handle| HICON(handle.0)) else {
        return;
    };
    // SAFETY: the icon just loaded; destroyed after drawing.
    unsafe {
        let _ = DrawIconEx(dc, 0, 0, icon, side, side, 0, None, DI_NORMAL);
        let _ = DestroyIcon(icon);
    }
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
