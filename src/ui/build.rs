// SPDX-License-Identifier: GPL-3.0-only
//! Creating the controls of a page. Places are (x, y, width, height) in
//! logical pixels; all controls are standard ones.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Controls::{
    SetScrollInfo, SetWindowTheme, TOOLTIPS_CLASSW, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW,
    TTM_SETMARGIN, TTM_SETMAXTIPWIDTH, TTM_SETTIPBKCOLOR, TTM_SETTIPTEXTCOLOR, TTS_ALWAYSTIP,
    TTS_NOPREFIX, TTTOOLINFOW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR, w};

use super::look::{Kind, Look, Mark, Row, Tone};
use super::{send, send_text, wide};

pub(super) type Place = (i32, i32, i32, i32);

thread_local! {
    static TOOLTIP: Cell<isize> = const { Cell::new(0) };
}

/// Destroys the tooltip of the page being replaced.
pub(super) fn drop_tooltip() {
    let tip = TOOLTIP.with(|t| t.replace(0));
    if tip != 0 {
        // SAFETY: our own tooltip window; harmless if already gone.
        let _ = unsafe { DestroyWindow(HWND(tip as *mut _)) };
    }
}

/// The window went: its tooltip went with it.
pub(super) fn forget_tooltip() {
    TOOLTIP.with(|t| t.set(0));
}

pub(super) struct Builder<'a> {
    pub(super) window: HWND,
    pub(super) look: &'a Look,
    /// IDs of labels: they have no commands, they only need to be distinct.
    pub(super) labels: u16,
}

impl Builder<'_> {
    fn create(
        &self,
        class: PCWSTR,
        text: &str,
        style: u32,
        id: u16,
        kind: Kind,
        (x, y, w, h): Place,
    ) -> HWND {
        self.look.kinds.borrow_mut().insert(id, kind);
        let text = wide(text);
        let px = |v| self.look.px(v);
        self.look.places.borrow_mut().insert(id, (px(x), px(y)));
        // SAFETY: a system class, a NUL-terminated text and our own parent.
        let control = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR(text.as_ptr()),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(style),
                px(x),
                px(y),
                px(w),
                px(h),
                Some(self.window),
                Some(HMENU(usize::from(id) as *mut _)),
                None,
                None,
            )
        }
        .unwrap_or_default();
        send(control, WM_SETFONT, self.look.font(kind).0 as usize, 0);
        // Dark scroll bars. Without the theme class they just stay light.
        // SAFETY: both are NUL-terminated system class names.
        let scrolls = unsafe {
            let name = class.as_wide();
            name == w!("LISTBOX").as_wide() || name == w!("SCROLLBAR").as_wide()
        };
        if scrolls && self.look.palette.dark && !self.look.palette.contrast {
            // SAFETY: our own control and NUL-terminated strings.
            let _ = unsafe { SetWindowTheme(control, w!("DarkMode_Explorer"), None) };
        }
        control
    }

    /// A label drawn by Windows: one line, or several when the box is taller.
    pub(super) fn label(&mut self, text: &str, kind: Kind, place: Place) -> HWND {
        self.labels += 1;
        // SS_NOPREFIX, and SS_ENDELLIPSIS for one line.
        let one_line = if place.3 <= 30 { 0x4000 } else { 0 };
        self.create(
            w!("STATIC"),
            text,
            0x80 | one_line,
            self.labels,
            kind,
            place,
        )
    }

    /// A label centred in its box.
    pub(super) fn centered(&mut self, text: &str, kind: Kind, place: Place) {
        self.labels += 1;
        // SS_NOPREFIX | SS_CENTER
        self.create(w!("STATIC"), text, 0x81, self.labels, kind, place);
    }

    /// A static drawn by Affix; `text` is what screen readers say.
    pub(super) fn drawn(&mut self, text: &str, kind: Kind, mark: Mark, place: Place) -> HWND {
        self.labels += 1;
        self.look.marks.borrow_mut().insert(self.labels, mark);
        // SS_OWNERDRAW
        self.create(w!("STATIC"), text, 0x0D, self.labels, kind, place)
    }

    pub(super) fn button(&self, text: &str, id: u16, kind: Kind, place: Place) -> HWND {
        let style = BS_PUSHBUTTON as u32 | WS_TABSTOP.0 | WS_GROUP.0;
        self.create(w!("BUTTON"), text, style, id, kind, place)
    }

    /// A button with more than its words: icons, or a name of its own for
    /// screen readers.
    pub(super) fn marked(&self, text: &str, id: u16, kind: Kind, mark: Mark, place: Place) -> HWND {
        self.look.marks.borrow_mut().insert(id, mark);
        self.button(text, id, kind, place)
    }

    /// A button that stays down; `style` adds grouping.
    pub(super) fn check(
        &self,
        text: &str,
        id: u16,
        kind: Kind,
        (on, style): (bool, u32),
        place: Place,
    ) -> HWND {
        let style = style | BS_AUTOCHECKBOX as u32 | BS_PUSHLIKE as u32;
        let control = self.create(w!("BUTTON"), text, style, id, kind, place);
        send(control, BM_SETCHECK, usize::from(on), 0);
        control
    }

    /// Radio segments side by side on a track. Returns their right edge.
    pub(super) fn segments(
        &mut self,
        entries: &[(u16, &str)],
        active: usize,
        (x, y): (i32, i32),
    ) -> i32 {
        let widths = self.segment_widths(entries);
        let total = self.segments_width(entries);
        self.frame((x, y, total, 32), Tone::Track);
        let mut at = x + 3;
        for (n, (&(id, text), w)) in entries.iter().zip(widths).enumerate() {
            let first = if n == 0 { WS_GROUP.0 | WS_TABSTOP.0 } else { 0 };
            let style = BS_AUTORADIOBUTTON as u32 | BS_PUSHLIKE as u32 | first;
            let place = (at, y + 3, w, 26);
            let control = self.create(w!("BUTTON"), text, style, id, Kind::Segment, place);
            send(control, BM_SETCHECK, usize::from(n == active), 0);
            at += w + 2;
        }
        x + total
    }

    fn segment_widths(&self, entries: &[(u16, &str)]) -> Vec<i32> {
        entries
            .iter()
            .map(|e| self.width(e.1, self.look.fonts.bold) + 26)
            .collect()
    }

    /// Width of the whole track of [`Self::segments`].
    pub(super) fn segments_width(&self, entries: &[(u16, &str)]) -> i32 {
        let gaps = 2 * (entries.len() as i32 - 1) + 6;
        self.segment_widths(entries).iter().sum::<i32>() + gaps
    }

    /// An owner-drawn list.
    pub(super) fn list(&self, id: u16, rows: Vec<Row>, row: i32, extra: u32, place: Place) -> HWND {
        let style = (LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT)
            as u32
            | WS_VSCROLL.0
            | WS_GROUP.0
            | extra;
        let list = self.create(w!("LISTBOX"), "", style, id, Kind::Text, place);
        send(list, LB_SETITEMHEIGHT, 0, self.look.px(row) as isize);
        fill_list(self.look, list, id, rows);
        list
    }

    /// The single-line edit box.
    pub(super) fn edit(&self, text: &str, id: u16, place: Place) -> HWND {
        let style = ES_AUTOHSCROLL as u32 | WS_TABSTOP.0 | WS_GROUP.0;
        self.create(w!("EDIT"), text, style, id, Kind::Text, place)
    }

    /// The owner-drawn drop-down list.
    pub(super) fn combo(&self, id: u16, names: &[&str], chosen: usize, place: Place) -> HWND {
        let style = (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32
            | WS_VSCROLL.0
            | WS_TABSTOP.0
            | WS_GROUP.0;
        let combo = self.create(w!("COMBOBOX"), "", style, id, Kind::Text, place);
        self.look
            .lists
            .borrow_mut()
            .insert(id, names.iter().map(|n| Row::line(n)).collect());
        for name in names {
            send_text(combo, CB_ADDSTRING, name);
        }
        send(combo, CB_SETCURSEL, chosen, 0);
        // The closed box (-1) and the rows of the list.
        send(
            combo,
            CB_SETITEMHEIGHT,
            usize::MAX,
            self.look.px(26) as isize,
        );
        send(combo, CB_SETITEMHEIGHT, 0, self.look.px(28) as isize);
        combo
    }

    pub(super) fn scrollbar(&self, id: u16, place: Place, (at, max, page): (i32, i32, i32)) {
        let style = SBS_VERT as u32 | WS_TABSTOP.0 | WS_GROUP.0;
        let bar = self.create(w!("SCROLLBAR"), "", style, id, Kind::Text, place);
        let info = SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_ALL,
            nMin: 0,
            nMax: max,
            nPage: page.max(1) as u32,
            nPos: at,
            nTrackPos: at,
        };
        // SAFETY: a scroll bar control and a complete structure.
        unsafe { SetScrollInfo(bar, SB_CTL, &info, true) };
    }

    pub(super) fn width(&self, text: &str, font: windows::Win32::Graphics::Gdi::HFONT) -> i32 {
        self.look.measure(self.window, text, font)
    }

    /// Width of a button holding `text`.
    pub(super) fn button_width(
        &self,
        text: &str,
        font: windows::Win32::Graphics::Gdi::HFONT,
    ) -> i32 {
        self.width(text, font) + 28
    }

    pub(super) fn wrapped_height(&self, text: &str, width: i32) -> i32 {
        self.look
            .wrapped_height(self.window, text, width, self.look.fonts.small)
    }

    pub(super) fn frame(&self, (x, y, w, h): Place, tone: Tone) {
        let px = |v| self.look.px(v);
        let rect = RECT {
            left: px(x),
            top: px(y),
            right: px(x + w),
            bottom: px(y + h),
        };
        self.look.frames.borrow_mut().push((rect, tone));
    }

    pub(super) fn item(&self, id: u16) -> Option<HWND> {
        super::item(self.window, id)
    }

    pub(super) fn enable(&self, id: u16, on: bool) {
        if let Some(control) = self.item(id) {
            // SAFETY: our own control.
            let _ = unsafe { EnableWindow(control, on) };
        }
    }

    /// A tooltip for the control `id`, in the colours of the window.
    pub(super) fn tooltip(&self, id: u16, text: &str) {
        let Some(control) = self.item(id) else { return };
        self.tooltip_for(control, text);
    }

    pub(super) fn tooltip_for(&self, control: HWND, text: &str) {
        let look = self.look;
        let mut tip = HWND(TOOLTIP.with(Cell::get) as *mut _);
        if tip.0.is_null() {
            // SAFETY: a system class; owned (and destroyed) with our window.
            tip = unsafe {
                CreateWindowExW(
                    WS_EX_TOPMOST,
                    TOOLTIPS_CLASSW,
                    None,
                    WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP | TTS_NOPREFIX),
                    0,
                    0,
                    0,
                    0,
                    Some(self.window),
                    None,
                    None,
                    None,
                )
            }
            .unwrap_or_default();
            TOOLTIP.with(|t| t.set(tip.0 as isize));
            let c = &look.palette;
            // The classic look takes colours; empty names are the documented way.
            // SAFETY: our own tooltip and NUL-terminated strings.
            let _ = unsafe { SetWindowTheme(tip, w!(""), w!("")) };
            send(tip, TTM_SETTIPBKCOLOR, c.surface.0 as usize, 0);
            send(tip, TTM_SETTIPTEXTCOLOR, c.text.0 as usize, 0);
            send(tip, TTM_SETMAXTIPWIDTH, 0, look.px(320) as isize);
            let margin = RECT {
                left: look.px(6),
                top: look.px(3),
                right: look.px(6),
                bottom: look.px(3),
            };
            send(tip, TTM_SETMARGIN, 0, &raw const margin as isize);
            send(tip, WM_SETFONT, look.fonts.small.0 as usize, 0);
        }
        let mut text = wide(text);
        let info = TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_IDISHWND | TTF_SUBCLASS,
            hwnd: self.window,
            uId: control.0 as usize,
            lpszText: PWSTR(text.as_mut_ptr()),
            ..Default::default()
        };
        // The control copies the text.
        send(tip, TTM_ADDTOOLW, 0, &raw const info as isize);
    }
}

pub(super) fn fill_list(look: &Look, list: HWND, id: u16, rows: Vec<Row>) {
    let texts: Vec<String> = rows.iter().map(Row::spoken).collect();
    look.lists.borrow_mut().insert(id, rows);
    send(list, LB_RESETCONTENT, 0, 0);
    for text in texts {
        send_text(list, LB_ADDSTRING, &text);
    }
}
