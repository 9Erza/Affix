// SPDX-License-Identifier: GPL-3.0-only
//! The window procedure: what Windows asks the window to do.

use std::sync::PoisonError;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, HDC, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_INVALIDATE, RedrawWindow,
};
use windows::Win32::UI::Controls::{
    CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW,
    NMHDR, WM_MOUSELEAVE,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::{menu, theme, update};

use super::window::{move_to, refresh, render, restyle};
use super::{
    ANCHOR, HOVER, ID_CANCEL, ID_INSTANCE, ID_LANGUAGE, ID_SCROLL, LOOK, Page, STATE, STATUS_TIMER,
    WINDOW, WM_AUTOSTART, WM_BROWSED, WM_ICONS, WM_POPUP, WM_REBUILD, WM_RETHEME, actions, build,
    button, focus, focused_id, icons, invalidate, item, look, paint, post, rows, send, with_state,
};

/// `ODT_STATIC`.
const ODT_STATIC_TYPE: u32 = 5;

pub(super) fn subclass_combo(window: HWND) {
    if let Some(combo) = item(window, ID_LANGUAGE) {
        // SAFETY: our own control; the procedure lives as long as the program.
        let _ = unsafe { SetWindowSubclass(combo, Some(combo_proc), 1, 0) };
    }
}

/// Windows cannot draw the closed list dark by documented means: we do. The
/// six arguments are the signature Windows calls.
unsafe extern "system" fn combo_proc(
    combo: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    match message {
        WM_MOUSEMOVE => hover(combo),
        WM_MOUSELEAVE => {
            HOVER.with(|h| h.set(false));
            invalidate(combo);
        }
        WM_PAINT if paint_combo(combo) => return LRESULT(0),
        _ => {}
    }
    // SAFETY: the arguments are passed on unchanged.
    unsafe { DefSubclassProc(combo, message, w, l) }
}

fn hover(combo: HWND) {
    let mut track = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: TME_LEAVE,
        hwndTrack: combo,
        dwHoverTime: 0,
    };
    // SAFETY: a complete structure for our own control.
    let _ = unsafe { TrackMouseEvent(&mut track) };
    if !HOVER.with(|h| h.replace(true)) {
        invalidate(combo);
    }
}

/// False when there is nothing to draw it with.
fn paint_combo(combo: HWND) -> bool {
    let Some(look) = look() else { return false };
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: inside WM_PAINT of this window.
    let dc = unsafe { BeginPaint(combo, &mut paint) };
    let mut rect = RECT::default();
    // SAFETY: `rect` is writable.
    let _ = unsafe { GetClientRect(combo, &mut rect) };
    let chosen = usize::try_from(send(combo, CB_GETCURSEL, 0, 0)).ok();
    let name = look
        .lists
        .borrow()
        .get(&ID_LANGUAGE)
        .and_then(|rows| chosen.and_then(|n| rows.get(n)))
        .map_or_else(String::new, |r| r.main.clone());
    let shown = rows::Combo {
        name,
        hot: HOVER.with(std::cell::Cell::get),
        // SAFETY: no pointers.
        focused: unsafe { GetFocus() } == combo,
    };
    rows::combo(&look, dc, rect, &shown);
    // SAFETY: matches BeginPaint.
    let _ = unsafe { EndPaint(combo, &paint) };
    true
}

fn closed() {
    WINDOW.with(|w| w.set(0));
    // Owned by the window: already destroyed with it.
    build::forget_tooltip();
    HOVER.with(|h| h.set(false));
    icons::clear();
    let state = STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.take()));
    if let Some(control) = state.as_ref().and_then(|s| s.host.control.as_ref()) {
        control.publish(false);
    }
}

/// The processor map moved by its scroll bar or the wheel.
fn scrolled(to: impl FnOnce(usize) -> usize) {
    with_state(|s| {
        if s.page != Page::Rules || item(s.window, ID_SCROLL).is_none() {
            return;
        }
        let fresh = to(s.scroll);
        if fresh != s.scroll {
            s.scroll = fresh;
            post(s.window, WM_REBUILD);
        }
    });
}

fn on_scroll(bar: HWND, request: i32) {
    let mut info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_ALL,
        ..Default::default()
    };
    // SAFETY: our scroll bar; `info` is writable and its size is set.
    if unsafe { GetScrollInfo(bar, SB_CTL, &mut info) }.is_err() {
        return;
    }
    let last = (info.nMax - info.nPage as i32 + 1).max(0);
    let to = match SCROLLBAR_COMMAND(request) {
        SB_LINEUP | SB_PAGEUP => info.nPos - 1,
        SB_LINEDOWN | SB_PAGEDOWN => info.nPos + 1,
        SB_THUMBPOSITION | SB_THUMBTRACK => info.nTrackPos,
        SB_TOP => 0,
        SB_BOTTOM => last,
        _ => return,
    };
    scrolled(|_| to.clamp(0, last) as usize);
}

/// A choice in a dropped list (0 = Esc), or its closing.
fn popup(window: HWND, choice: usize) {
    if choice == menu::CLOSED {
        focus(window, ANCHOR.with(std::cell::Cell::get));
        return;
    }
    menu::close();
    let id = u16::try_from(choice).unwrap_or(0);
    // Running copies are only listed: choosing one does nothing.
    if id != 0 && id < ID_INSTANCE {
        actions::command(window, id, BN_CLICKED);
    }
}

/// A button asks to be drawn.
fn custom_draw(l: LPARAM) -> Option<LRESULT> {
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
    button::draw(&*look()?, draw);
    Some(LRESULT(CDRF_SKIPDEFAULT as isize))
}

/// A static, a list or the combo box asks to be drawn.
fn draw_item(window: HWND, l: LPARAM) -> Option<LRESULT> {
    // SAFETY: WM_DRAWITEM carries a pointer to this structure.
    let draw = unsafe { &*(l.0 as *const DRAWITEMSTRUCT) };
    let look = look()?;
    if draw.CtlType.0 == ODT_STATIC_TYPE {
        paint::label(&look, draw);
    } else {
        rows::draw(&look, draw);
    }
    if icons::pending() {
        post(window, WM_ICONS);
    }
    Some(LRESULT(1))
}

/// Drawing and colours. None: not one of these.
fn painting(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    let dc = HDC(w.0 as *mut _);
    match message {
        WM_NOTIFY => custom_draw(l),
        WM_DRAWITEM => draw_item(window, l),
        WM_ERASEBKGND => {
            paint::background(&*look()?, window, dc);
            Some(LRESULT(1))
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT => {
            let control = HWND(l.0 as *mut _);
            Some(paint::control_colors(&*look()?, dc, control))
        }
        _ => None,
    }
}

/// What the controls report. False: not one of these.
fn input(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> bool {
    let high = ((w.0 >> 16) & 0xFFFF) as u16;
    match message {
        WM_COMMAND => actions::command(window, (w.0 & 0xFFFF) as u16, u32::from(high)),
        WM_VSCROLL if l.0 != 0 => on_scroll(HWND(l.0 as *mut _), (w.0 & 0xFFFF) as i32),
        WM_MOUSEWHEEL => {
            let up = (high as i16) > 0;
            scrolled(|at| if up { at.saturating_sub(1) } else { at + 1 });
        }
        WM_CLOSE => actions::command(window, ID_CANCEL, BN_CLICKED),
        _ => return false,
    }
    true
}

/// A file was chosen in the *Browse* process.
fn browsed() {
    let path = actions::BROWSED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(path) = path {
        with_state(|s| {
            actions::add_program(s, crate::rules::file_name(&path), Some(&path));
            render(s);
        });
    }
}

fn timer() {
    // Not under an open list: its anchor must stay.
    if !menu::is_open() {
        refresh();
    }
    with_state(|s| {
        let now = update::status();
        if s.update != now {
            s.update = now;
            if s.page == Page::About {
                post(s.window, WM_REBUILD);
            }
        }
    });
}

/// What Affix posts to itself. False: not one of these.
fn posted(window: HWND, message: u32, w: WPARAM) -> bool {
    match message {
        WM_ICONS => {
            if icons::load() {
                // SAFETY: our own window.
                let _ = unsafe {
                    RedrawWindow(Some(window), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN)
                };
            }
        }
        WM_TIMER if w.0 == STATUS_TIMER => timer(),
        WM_BROWSED => browsed(),
        WM_AUTOSTART => {
            with_state(|s| {
                actions::autostart_finished(s, w.0);
                render(s);
            });
        }
        WM_POPUP => popup(window, w.0),
        WM_REBUILD => {
            with_state(render);
        }
        _ => return false,
    }
    true
}

fn dpi_changed(window: HWND, l: LPARAM) {
    // SAFETY: WM_DPICHANGED carries the suggested rectangle.
    let rect = unsafe { *(l.0 as *const RECT) };
    move_to(window, rect.left, rect.top);
    menu::close();
    with_state(|s| {
        restyle(window, &s.saved.settings.theme);
        render(s);
    });
}

/// The theme was chosen here, or Windows switched light/dark or contrast.
fn retheme(window: HWND) {
    with_state(|s| {
        // Rebuilding destroys the focused control; give it back.
        let had = focused_id();
        let now = theme::palette(&s.saved.settings.theme);
        let old = look().map(|l| (l.palette.bg, l.palette.text));
        if old != Some((now.bg, now.text)) {
            restyle(window, &s.saved.settings.theme);
        }
        render(s);
        focus(window, had);
    });
}

/// Changes of the screen and of the window itself. False: not one of these.
fn surroundings(window: HWND, message: u32, l: LPARAM) -> bool {
    match message {
        WM_DPICHANGED => dpi_changed(window, l),
        WM_RETHEME | WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => retheme(window),
        WM_DESTROY => {
            menu::close();
            closed();
        }
        _ => return false,
    }
    true
}

/// Everything that is answered with 0.
fn handled(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> bool {
    input(window, message, w, l) || posted(window, message, w) || surroundings(window, message, l)
}

pub(super) unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
) -> LRESULT {
    if let Some(result) = painting(window, message, w, l) {
        return result;
    }
    if handled(window, message, w, l) {
        return LRESULT(0);
    }
    // Sent after the children are gone: fonts and brushes can go.
    if message == WM_NCDESTROY {
        LOOK.with(|l| *l.borrow_mut() = None);
    }
    // SAFETY: the arguments are passed on unchanged.
    unsafe { DefWindowProcW(window, message, w, l) }
}
