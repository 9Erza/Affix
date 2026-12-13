// SPDX-License-Identifier: GPL-3.0-only
//! The tray menu, drawn like the settings window. A popup created on demand
//! and destroyed when it closes. The items are real buttons, so screen readers
//! can read them; the highlight is the keyboard focus, which the mouse moves
//! too. Documented calls only.
//!
//! The popup posts the chosen command to its owner, which runs it and then
//! calls [`close`]. It adds no message filter, so the elevated copy takes no
//! input here from programs without administrator rights (SECURITY.md 8).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE, DT_VCENTER, GetMonitorInfoW, HDC,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    CDDS_PREPAINT, CDIS_FOCUS, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, NM_CUSTOMDRAW, NMCUSTOMDRAW, NMHDR,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, GetKeyState, SetFocus, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_RETURN,
    VK_SHIFT, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BN_CLICKED, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetDlgCtrlID,
    GetDlgItem, GetForegroundWindow, HMENU, IDC_ARROW, KillTimer, LoadCursorW, MSG, PostMessageW,
    RegisterClassW, SW_SHOWNORMAL, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetForegroundWindow,
    SetTimer, SetWindowPos, ShowWindow, WA_INACTIVE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_ACTIVATE,
    WM_CLOSE, WM_COMMAND, WM_ERASEBKGND, WM_KEYDOWN, WM_MOUSEMOVE, WM_NOTIFY, WM_SETFONT, WM_TIMER,
    WNDCLASSW, WS_CHILD, WS_EX_CONTROLPARENT, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

use crate::draw::{Area, Canvas, Icon};
use crate::flyout::{self, Bounds};
use crate::theme::Palette;
use crate::ui::{Look, buffered, pixel, text};

const CLASS: PCWSTR = w!("9Erza.Affix.Menu");
const WATCH_TIMER: usize = 1;

// Logical pixels.
const EDGE: i32 = 6;
const ITEM: i32 = 36;
const SEPARATOR: i32 = 9;
const ICON_LEFT: i32 = 12;
const ICON: i32 = 16;
const TEXT_LEFT: i32 = 40;
const TEXT_RIGHT: i32 = 24;
const MIN_WIDTH: i32 = 216;
/// Between the menu and the edge of the work area.
const GAP: i32 = 8;

pub struct Item {
    /// Not 0: that means "dismissed with Esc".
    pub id: u16,
    pub text: String,
    pub icon: Option<Icon>,
    pub enabled: bool,
    /// A line above it.
    pub separated: bool,
}

struct Popup {
    window: HWND,
    owner: HWND,
    /// Posted to the owner with the command in `wParam`.
    message: u32,
    items: Vec<Item>,
    look: Rc<Look>,
    /// Where the lines go, in physical pixels from the top.
    lines: Vec<i32>,
    /// Windows 11 draws rounded corners and the border itself.
    rounded: bool,
    /// What had the foreground when the menu could not take it.
    instead: Cell<Option<HWND>>,
}

thread_local! {
    static POPUP: RefCell<Option<Rc<Popup>>> = const { RefCell::new(None) };
}

fn popup() -> Option<Rc<Popup>> {
    POPUP.with(|p| p.try_borrow().ok().and_then(|p| p.clone()))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Posted to the owner (in `wParam`, with the menu's message) after the menu
/// closed. Not an item ID: those fit in 16 bits.
pub const CLOSED: usize = 0x1_0000;

pub fn is_open() -> bool {
    popup().is_some()
}

/// Destroys the menu if it is open.
pub fn close() {
    // Taken out first: destroying sends messages back here. The fonts live in
    // `popup` until the buttons are gone.
    if let Some(popup) = POPUP.with(|p| p.borrow_mut().take()) {
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(popup.window) };
        // SAFETY: a message without pointers to the menu's owner.
        let _ =
            unsafe { PostMessageW(Some(popup.owner), popup.message, WPARAM(CLOSED), LPARAM(0)) };
    }
}

/// Where the menu goes from its anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    /// Next to a tray icon: above it when there is room.
    Tray,
    /// A list under a button.
    Below,
}

/// Shows the menu at `anchor` (screen pixels), replacing an open one.
pub fn open(
    owner: HWND,
    message: u32,
    (anchor, placement): (POINT, Placement),
    palette: Palette,
    items: Vec<Item>,
) -> windows::core::Result<()> {
    close();
    // SAFETY: the handle of the running program.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        // SAFETY: a stock cursor.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }?,
        lpszClassName: CLASS,
        ..Default::default()
    };
    // SAFETY: a complete structure. Failure here means "already registered".
    unsafe { RegisterClassW(&class) };
    // At the anchor first: the DPI of that monitor sizes everything.
    // SAFETY: a registered class and constant strings.
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_CONTROLPARENT,
            CLASS,
            w!("Affix"),
            WS_POPUP,
            anchor.x,
            anchor.y,
            1,
            1,
            Some(owner),
            None,
            Some(instance),
            None,
        )
    }?;
    // SAFETY: our own window.
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    let look = Look::new(palette, dpi);

    let corners = DWMWCP_ROUND;
    // SAFETY: the attribute is this type, of the given size. Windows 10
    // refuses it and keeps square corners.
    let rounded = unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corners).cast(),
            size_of_val(&corners) as u32,
        )
    }
    .is_ok();
    // SAFETY: the attribute is a COLORREF of the given size.
    let _ = unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_BORDER_COLOR,
            (&raw const palette.strong).cast(),
            size_of_val(&palette.strong) as u32,
        )
    };

    let width = items
        .iter()
        .map(|i| TEXT_LEFT + look.measure(window, &i.text, look.fonts.normal) + TEXT_RIGHT)
        .max()
        .unwrap_or(0)
        .max(MIN_WIDTH - 2 * EDGE)
        + 2 * EDGE;
    let mut y = EDGE;
    let mut lines = Vec::new();
    for item in &items {
        if item.separated {
            lines.push(look.px(y + SEPARATOR / 2));
            y += SEPARATOR;
        }
        let label = wide(&item.text);
        // SAFETY: a standard button inside our window; the ID travels as the
        // menu handle, as Windows expects for child windows.
        let button = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("BUTTON"),
                PCWSTR(label.as_ptr()),
                WINDOW_STYLE(WS_CHILD.0 | WS_VISIBLE.0),
                look.px(EDGE),
                look.px(y),
                look.px(width - 2 * EDGE),
                look.px(ITEM),
                Some(window),
                Some(HMENU(usize::from(item.id) as *mut _)),
                Some(instance),
                None,
            )
        };
        if let Ok(button) = button {
            let font = WPARAM(look.fonts.normal.0 as usize);
            // SAFETY: the font lives as long as the popup.
            unsafe {
                SendMessageW(button, WM_SETFONT, Some(font), None);
                let _ = EnableWindow(button, item.enabled);
            }
        }
        y += ITEM;
    }
    let size = (look.px(width), look.px(y + EDGE));

    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is writable and its size is set.
    let _ = unsafe {
        GetMonitorInfoW(
            MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
    };
    let work = Bounds {
        left: info.rcWork.left,
        top: info.rcWork.top,
        right: info.rcWork.right,
        bottom: info.rcWork.bottom,
    };
    let gap = look.px(GAP);
    let (x, y) = match placement {
        Placement::Tray => flyout::place((anchor.x, anchor.y), size, work, gap),
        Placement::Below => flyout::below((anchor.x, anchor.y), size, work, gap),
    };

    let shown = Rc::new(Popup {
        window,
        owner,
        message,
        items,
        look,
        lines,
        rounded,
        instead: Cell::new(None),
    });
    POPUP.with(|p| *p.borrow_mut() = Some(Rc::clone(&shown)));
    // SAFETY: our own window. Without the foreground it would not hear that
    // the user clicked elsewhere.
    unsafe {
        let _ = SetWindowPos(
            window,
            None,
            x,
            y,
            size.0,
            size.1,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window);
        let _ = SetFocus(Some(window));
    }
    // SAFETY: no pointers.
    let front = unsafe { GetForegroundWindow() };
    if front != window {
        // Refused: close as soon as the user goes anywhere else.
        shown.instead.set(Some(front));
        // SAFETY: our own window.
        unsafe { SetTimer(Some(window), WATCH_TIMER, 250, None) };
    }
    Ok(())
}

impl Popup {
    fn button(&self, n: usize) -> Option<HWND> {
        let id = i32::from(self.items.get(n)?.id);
        // SAFETY: our own window.
        unsafe { GetDlgItem(Some(self.window), id) }.ok()
    }

    /// The highlighted item.
    fn focused(&self) -> Option<usize> {
        // SAFETY: no pointers.
        let focus = unsafe { GetFocus() };
        (0..self.items.len()).find(|&n| self.button(n) == Some(focus))
    }

    /// Gives the focus to a button, or to the popup for "nothing".
    fn highlight(&self, window: HWND) {
        // SAFETY: no pointers; the window is the popup or one of its buttons.
        unsafe {
            if GetFocus() != window {
                let _ = SetFocus(Some(window));
            }
        }
    }

    fn post(&self, command: u16) {
        // SAFETY: a message without pointers to our own window.
        let _ = unsafe {
            PostMessageW(
                Some(self.owner),
                self.message,
                WPARAM(usize::from(command)),
                LPARAM(0),
            )
        };
    }

    fn move_to(&self, current: Option<usize>, forward: bool) {
        let enabled: Vec<bool> = self.items.iter().map(|i| i.enabled).collect();
        let next = flyout::step(&enabled, current, forward);
        if let Some(button) = next.and_then(|n| self.button(n)) {
            self.highlight(button);
        }
    }

    fn key(&self, key: u16) -> bool {
        let focused = self.focused();
        // SAFETY: no pointers.
        let shift = unsafe { GetKeyState(i32::from(VK_SHIFT.0)) } < 0;
        match key {
            k if k == VK_ESCAPE.0 => self.post(0),
            k if k == VK_DOWN.0 => self.move_to(focused, true),
            k if k == VK_UP.0 => self.move_to(focused, false),
            k if k == VK_TAB.0 => self.move_to(focused, !shift),
            k if k == VK_HOME.0 => self.move_to(None, true),
            k if k == VK_END.0 => self.move_to(None, false),
            k if k == VK_RETURN.0 => {
                if let Some(item) = focused.and_then(|n| self.items.get(n)) {
                    self.post(item.id);
                }
            }
            // Space is the button's own.
            _ => return false,
        }
        true
    }

    fn background(&self, dc: HDC) {
        let mut rect = RECT::default();
        // SAFETY: `rect` is writable.
        let _ = unsafe { GetClientRect(self.window, &mut rect) };
        let c = &self.look.palette;
        let line = self.look.px(1).max(1) as f32;
        let inset = self.look.px(EDGE + ICON_LEFT) as f32;
        let shapes = |canvas: &mut Canvas, all: Area| {
            canvas.clear(pixel(c.surface));
            for &y in &self.lines {
                let y = y as f32;
                let rule = Area::new(inset, y, all.right - inset, y + line);
                canvas.fill(rule, 0.0, pixel(c.line));
            }
            if !self.rounded {
                canvas.outline(all, 0.0, line, pixel(c.strong));
            }
        };
        buffered(dc, &rect, shapes, |_, _| {});
    }

    fn draw_item(&self, draw: &NMCUSTOMDRAW) {
        let id = draw.hdr.idFrom;
        let Some(item) = self.items.iter().find(|i| usize::from(i.id) == id) else {
            return;
        };
        let c = &self.look.palette;
        let px = |v: i32| self.look.px(v) as f32;
        let on = item.enabled && draw.uItemState.0 & CDIS_FOCUS.0 != 0;
        let (words_color, icon_color) = match (item.enabled, on, c.contrast) {
            (false, ..) => (c.faint, c.faint),
            (_, true, true) => (c.on_accent, c.on_accent),
            (_, true, false) => (c.text, c.accent),
            _ => (c.text, c.dim),
        };
        let shapes = |canvas: &mut Canvas, all: Area| {
            canvas.clear(pixel(c.surface));
            if on {
                let fill = if c.contrast { c.accent } else { c.raised };
                canvas.fill(all, px(6), pixel(fill));
            }
            let top = ((all.bottom - px(ICON)) / 2.0).floor();
            let at = Area::new(px(ICON_LEFT), top, px(ICON_LEFT + ICON), top + px(ICON));
            if let Some(icon) = item.icon {
                canvas.icon(icon, at, pixel(icon_color));
            }
        };
        let words = |dc: HDC, all: RECT| {
            let rect = RECT {
                left: self.look.px(TEXT_LEFT),
                ..all
            };
            let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
            let font = self.look.fonts.normal;
            text(dc, &item.text, rect, font, words_color, flags);
        };
        buffered(draw.hdc, &draw.rc, shapes, words);
    }
}

/// Keyboard and mouse of the open menu, from the message loop. True when the
/// message needs nothing more.
pub fn handle_message(message: &MSG) -> bool {
    let Some(popup) = popup() else { return false };
    let target = message.hwnd;
    let ours =
        target == popup.window || (0..popup.items.len()).any(|n| popup.button(n) == Some(target));
    if !ours {
        return false;
    }
    match message.message {
        WM_KEYDOWN => popup.key(message.wParam.0 as u16),
        WM_MOUSEMOVE => {
            // Over a disabled item or the margin the move arrives at the popup
            // itself: nothing is highlighted then.
            popup.highlight(target);
            false
        }
        _ => false,
    }
}

fn handle(popup: &Popup, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    match message {
        WM_COMMAND if (w.0 >> 16) as u32 == BN_CLICKED => {
            // SAFETY: only reads the ID of the sending button.
            let id = unsafe { GetDlgCtrlID(HWND(l.0 as *mut _)) };
            if let Some(item) = popup.items.iter().find(|i| i32::from(i.id) == id) {
                popup.post(item.id);
            }
        }
        WM_NOTIFY => {
            // SAFETY: WM_NOTIFY carries a pointer to at least an NMHDR.
            let header = unsafe { &*(l.0 as *const NMHDR) };
            if header.code != NM_CUSTOMDRAW {
                return None;
            }
            // SAFETY: only our buttons send custom draw, with this structure.
            let draw = unsafe { &*(l.0 as *const NMCUSTOMDRAW) };
            if draw.dwDrawStage != CDDS_PREPAINT {
                return Some(LRESULT(CDRF_DODEFAULT as isize));
            }
            popup.draw_item(draw);
            return Some(LRESULT(CDRF_SKIPDEFAULT as isize));
        }
        WM_ERASEBKGND => {
            popup.background(HDC(w.0 as *mut _));
            return Some(LRESULT(1));
        }
        // Focus went elsewhere. Closing waits for the next message: a command
        // may be opening the settings window right now.
        WM_ACTIVATE if (w.0 & 0xFFFF) as u32 == WA_INACTIVE => {
            // SAFETY: a message without pointers to our own window.
            let _ = unsafe { PostMessageW(Some(popup.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        WM_TIMER if w.0 == WATCH_TIMER => {
            // SAFETY: no pointers.
            let front = unsafe { GetForegroundWindow() };
            let moved = popup.instead.get().is_some_and(|before| before != front);
            if moved && front != popup.window {
                // SAFETY: our own timer.
                let _ = unsafe { KillTimer(Some(popup.window), WATCH_TIMER) };
                close();
            }
        }
        WM_CLOSE => close(),
        _ => return None,
    }
    Some(LRESULT(0))
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // A clone, so that closing from inside keeps the fonts alive until done.
    let handled = popup()
        .filter(|p| p.window == window)
        .and_then(|p| handle(&p, message, w, l));
    match handled {
        Some(result) => result,
        // SAFETY: the arguments are passed on unchanged.
        None => unsafe { DefWindowProcW(window, message, w, l) },
    }
}
