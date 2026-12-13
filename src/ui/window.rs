// SPDX-License-Identifier: GPL-3.0-only
//! The life of the window: opened, built from `State`, updated in place while
//! the watcher reports, sized and kept on screen.

use std::collections::HashMap;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, RDW_ALLCHILDREN,
    RDW_ERASE, RDW_FRAME, RDW_INVALIDATE, RedrawWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::PCWSTR;

use crate::config::Config;
use crate::editor;
use crate::i18n::I18n;
use crate::theme;
use crate::topology::{self, Topology};
use crate::watcher::Live;
use crate::{app, autostart, process, update};

use super::build::{self, Builder, fill_list};
use super::look::{Look, Mark};
use super::messages::{subclass_combo, window_proc};
use super::{
    CLASS, Host, ICON_RESOURCE, ID_ADD_RUNNING, ID_FILTER, ID_LABEL, ID_LANGUAGE, ID_LINK,
    ID_PAUSE, ID_PROGRAMS, ID_RULES, ID_STATUS, LOOK, Page, STATE, STATUS_TIMER, STYLE, State,
    WIDTH, WINDOW, WM_KEYDOWN, Watch, actions, current, editor_pane, focus, focused_id, invalidate,
    item, look, panes, send, sidebar, wide, window_text, with_state,
};

fn code(e: windows::core::Error) -> String {
    format!("0x{:08X}", e.code().0)
}

/// Shows the window, creating it when needed. Err = Windows error code.
pub fn open(host: Host) -> Result<(), String> {
    if let Some(window) = current() {
        // SAFETY: our own window.
        unsafe {
            let _ = ShowWindow(window, SW_RESTORE);
            let _ = SetForegroundWindow(window);
        }
        return Ok(());
    }
    // SAFETY: the handle of the running program.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.map_err(code)?.into();
    register(instance)?;
    let loaded = load();
    let window = create(instance, loaded.i18n.t("ui.title"))?;
    WINDOW.with(|w| w.set(window.0 as isize));
    start(State::new(window, host, loaded));
    Ok(())
}

fn register(instance: HINSTANCE) -> Result<(), String> {
    let icon = |metric| {
        // SAFETY: no pointers.
        let size = unsafe { GetSystemMetrics(metric) };
        // SAFETY: an integer resource ID passed as a pointer.
        unsafe {
            LoadImageW(
                Some(instance),
                PCWSTR(ICON_RESOURCE as *const u16),
                IMAGE_ICON,
                size,
                size,
                LR_SHARED,
            )
        }
        .map_or_else(|_| HICON::default(), |h| HICON(h.0))
    };
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        // SAFETY: a stock cursor.
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.map_err(code)?,
        hIcon: icon(SM_CXICON),
        hIconSm: icon(SM_CXSMICON),
        lpszClassName: CLASS,
        ..Default::default()
    };
    // SAFETY: a complete structure. Failure here means "already registered".
    unsafe { RegisterClassExW(&class) };
    Ok(())
}

fn create(instance: HINSTANCE, title: &str) -> Result<HWND, String> {
    let title = wide(title);
    // SAFETY: a registered class and a NUL-terminated title.
    unsafe {
        CreateWindowExW(
            WS_EX_CONTROLPARENT,
            CLASS,
            PCWSTR(title.as_ptr()),
            STYLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .map_err(code)
}

/// The configuration as the window starts with it.
struct Loaded {
    config: Config,
    broken: bool,
    /// The file had to be restored from its copy.
    recovered: bool,
    i18n: I18n,
    message: Option<(String, bool)>,
}

fn load() -> Loaded {
    let (config, broken, problem, recovered) = match app::load_config() {
        Ok(loaded) => (loaded.config, false, None, loaded.recovered_from),
        Err(app::LoadError::Missing(_)) => (Config::default(), false, None, None),
        Err(e) => (Config::default(), true, Some(e), None),
    };
    let i18n = app::language(&config.settings.language).0;
    let elevated = || app::mode().elevated();
    let message = problem
        .map(|e| (e.message(&i18n), true))
        .or_else(|| {
            recovered
                .as_ref()
                .map(|file| (app::recovered_message(&i18n, file), true))
        })
        .or_else(|| elevated().then(|| (i18n.t("ui.elevated_note").to_owned(), false)));
    Loaded {
        config,
        broken,
        recovered: recovered.is_some(),
        i18n,
        message,
    }
}

impl State {
    fn new(window: HWND, host: Host, loaded: Loaded) -> Self {
        let Loaded {
            config,
            broken,
            recovered,
            i18n,
            mut message,
        } = loaded;
        if recovered {
            // SAFETY: a message without pointers.
            let _ = unsafe { PostMessageW(Some(host.tray), host.reload, WPARAM(0), LPARAM(0)) };
        }
        let topology = topology::read().unwrap_or_else(|e| {
            let code = code(e);
            message = Some((i18n.t_args("error.topology", &[("code", &code)]), true));
            Topology::default()
        });
        let items = editor::items(&config.rules);
        Self {
            window,
            host,
            selected: (!items.is_empty()).then_some(0),
            items,
            i18n,
            saved: config,
            broken,
            page: Page::Rules,
            message,
            discard_armed: false,
            topology,
            windows_dir: process::windows_dir().unwrap_or_default(),
            programs: Vec::new(),
            filter: String::new(),
            shown: Vec::new(),
            watch: Watch::Off,
            rows: Vec::new(),
            watch_line: 0,
            paths: HashMap::new(),
            autostart: autostart::run_enabled(),
            admin: app::mode().elevated() || autostart::elevated_enabled(),
            waiting: false,
            update: update::status(),
            scroll: 0,
        }
    }
}

/// Builds the new window and shows it.
fn start(mut state: State) {
    let window = state.window;
    if let Some(control) = &state.host.control {
        control.publish(true);
    }
    restyle(window, &state.saved.settings.theme);
    state.ask_tray();
    STATE.with(|s| *s.borrow_mut() = Some(state));
    with_state(|s| {
        render(s);
        center(s.window);
    });
    // SAFETY: our own window.
    unsafe {
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(window);
        SetTimer(Some(window), STATUS_TIMER, 1000, None);
    }
}

/// Closes the window if it is open.
pub fn close() {
    if let Some(window) = current() {
        // SAFETY: our own window.
        let _ = unsafe { DestroyWindow(window) };
    }
}

/// Keyboard shortcuts and navigation; true when the message was the window's.
pub fn dialog_message(message: &MSG) -> bool {
    let Some(window) = current() else {
        return false;
    };
    let shortcut = message.message == WM_KEYDOWN
        && belongs(window, message.hwnd)
        && actions::shortcut(window, focused_id(), message.wParam.0 as u16);
    // SAFETY: our window and a message just received.
    shortcut || unsafe { IsDialogMessageW(window, message) }.as_bool()
}

/// `other` is the window or one of its controls.
fn belongs(window: HWND, other: HWND) -> bool {
    // SAFETY: no pointers.
    other == window || unsafe { IsChild(window, other) }.as_bool()
}

fn center(window: HWND) {
    let work = work_area(window);
    let own = bounds(window);
    let x = work.left + (work.right - work.left - (own.right - own.left)) / 2;
    let y = work.top + (work.bottom - work.top - (own.bottom - own.top)) / 2;
    move_to(window, x.max(work.left), y.max(work.top));
}

fn bounds(window: HWND) -> RECT {
    let mut own = RECT::default();
    // SAFETY: `own` is writable.
    let _ = unsafe { GetWindowRect(window, &mut own) };
    own
}

pub(super) fn move_to(window: HWND, x: i32, y: i32) {
    // SAFETY: our own window.
    let _ = unsafe { SetWindowPos(window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER) };
}

/// New colours and fonts (theme or DPI change). The window must be rebuilt.
pub(super) fn restyle(window: HWND, setting: &str) {
    let palette = theme::palette(setting);
    // SAFETY: our own window.
    let dpi = unsafe { GetDpiForWindow(window) }.max(96);
    theme::title_bar(window, &palette);
    let fresh = Look::new(palette, dpi);
    // The old fonts stay alive until the controls using them are gone.
    let old = LOOK.with(|l| l.borrow_mut().replace(fresh));
    destroy_children(window);
    drop(old);
}

fn destroy_children(window: HWND) {
    // SAFETY: our window; each child is destroyed once.
    while let Ok(child) = unsafe { GetWindow(window, GW_CHILD) } {
        // SAFETY: as above.
        if unsafe { DestroyWindow(child) }.is_err() {
            break;
        }
    }
}

// ---------------------------------------------------------------- building

/// Destroys every control and builds the window again.
pub(super) fn render(s: &mut State) {
    let Some(look) = look() else { return };
    let window = s.window;
    let focus_id = focused_id();
    let scroll = [ID_RULES, ID_PROGRAMS].map(|id| (id, top_of(window, id)));
    let live = s.live();

    send(window, WM_SETREDRAW, 0, 0);
    destroy_children(window);
    build::drop_tooltip();
    look.clear();
    let title = wide(s.i18n.t("ui.title"));
    // SAFETY: NUL-terminated.
    let _ = unsafe { SetWindowTextW(window, PCWSTR(title.as_ptr())) };
    let height = controls(s, &look, &live);
    subclass_combo(window);
    resize(window, &look, WIDTH, height);
    keep_on_screen(window);

    for (id, index) in scroll {
        if let Some(list) = item(window, id) {
            send(list, LB_SETTOPINDEX, index, 0);
        }
    }
    send(window, WM_SETREDRAW, 1, 0);
    // SAFETY: our own window.
    let _ = unsafe {
        RedrawWindow(
            Some(window),
            None,
            None,
            RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN,
        )
    };
    restore_focus(s, focus_id);
}

/// The first visible row of a list; 0 without the list.
fn top_of(window: HWND, id: u16) -> usize {
    let top = item(window, id).map_or(0, |l| send(l, LB_GETTOPINDEX, 0, 0));
    top.max(0) as usize
}

/// Creates the controls; the answer is the height they need.
fn controls(s: &mut State, look: &Look, live: &[Live]) -> i32 {
    let room = room(s.window, look);
    let mut b = Builder {
        window: s.window,
        look,
        labels: ID_LABEL,
    };
    // Every pane is as tall as the rule editor, so switching does not jump.
    let geometry = editor_pane::geometry(s, &b, room);
    let height = geometry.height;
    sidebar::build(s, &mut b, height, live);
    match s.page {
        Page::Rules => {
            editor_pane::build(s, &mut b, &geometry, live);
        }
        Page::Picker => panes::picker(s, &mut b, height),
        Page::Settings => panes::settings(s, &mut b),
        Page::About => panes::about(s, &mut b),
    }
    height
}

fn restore_focus(s: &State, before: u16) {
    // The controls of a pane just left do not get the focus back.
    let stale = s.page == Page::Picker && before < ID_FILTER;
    let kept = (before != 0 && !stale).then(|| focus(s.window, before));
    if kept == Some(true) {
        return;
    }
    let first = match s.page {
        Page::Rules if s.items.is_empty() => ID_ADD_RUNNING,
        Page::Rules => ID_RULES,
        Page::Picker => ID_FILTER,
        Page::Settings => ID_LANGUAGE,
        Page::About => ID_LINK,
    };
    focus(s.window, first);
}

// ---------------------------------------------------------------- updating

/// What the watcher and the tray report, shown without rebuilding.
pub(super) fn refresh() {
    with_state(|s| {
        let Some(look) = look() else { return };
        s.ask_tray();
        let live = s.live();
        refresh_rules(s, &look, &live);
        refresh_watcher(s, &look);
        refresh_status(s, &look, &live);
    });
}

fn refresh_rules(s: &mut State, look: &Look, live: &[Live]) {
    let rows = sidebar::rows(s, live);
    if rows == s.rows {
        return;
    }
    let Some(list) = item(s.window, ID_RULES) else {
        return;
    };
    let top = send(list, LB_GETTOPINDEX, 0, 0);
    let selected = send(list, LB_GETCURSEL, 0, 0);
    s.rows = rows;
    fill_list(look, list, ID_RULES, s.rows.clone());
    send(list, LB_SETTOPINDEX, top.max(0) as usize, 0);
    send(list, LB_SETCURSEL, selected.max(-1) as usize, 0);
    invalidate(list);
}

/// New words and a new mark for a control that stays.
fn show(look: &Look, window: HWND, id: u16, (words, mark): (&str, Mark)) {
    let Some(control) = item(window, id) else {
        return;
    };
    look.marks.borrow_mut().insert(id, mark);
    if window_text(control) != words {
        let words = wide(words);
        // SAFETY: NUL-terminated.
        let _ = unsafe { SetWindowTextW(control, PCWSTR(words.as_ptr())) };
    }
    invalidate(control);
}

fn enable(window: HWND, id: u16, on: bool) {
    if let Some(control) = item(window, id) {
        // SAFETY: our own control.
        let _ = unsafe { EnableWindow(control, on) };
    }
}

/// The watcher line and the pause button.
fn refresh_watcher(s: &State, look: &Look) {
    let (word, line, tip, button) = sidebar::watching(s);
    if look.mark(s.watch_line).dot != line.dot {
        show(look, s.window, s.watch_line, (&word, line));
        show(look, s.window, ID_PAUSE, (&tip, button));
    }
    enable(s.window, ID_PAUSE, s.watch != Watch::Off);
}

/// The status under the name of the edited program.
fn refresh_status(s: &State, look: &Look, live: &[Live]) {
    let chosen = s.selected.and_then(|n| s.items.get(n));
    let (Page::Rules, Some(rule)) = (s.page, chosen) else {
        return;
    };
    let (words, mark, clickable) = editor_pane::status_line(s, rule, live);
    let old = look.mark(ID_STATUS);
    if (&old.text, &old.rest) != (&mark.text, &mark.rest) {
        show(look, s.window, ID_STATUS, (&words, mark));
        enable(s.window, ID_STATUS, clickable);
    }
}

// ---------------------------------------------------------------- size

/// The work area of the window's monitor.
fn work_area(window: HWND) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: our window; `info` is writable and its size is set.
    let _ = unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
            &mut info,
        )
    };
    info.rcWork
}

/// The window around a client area of this size.
fn framed(look: &Look, width: i32, height: i32) -> RECT {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: look.px(width),
        bottom: look.px(height),
    };
    // SAFETY: `rect` is writable.
    let _ =
        unsafe { AdjustWindowRectExForDpi(&mut rect, STYLE, false, WINDOW_EX_STYLE(0), look.dpi) };
    rect
}

/// The tallest client area that fits the screen, in logical pixels.
fn room(window: HWND, look: &Look) -> i32 {
    let work = work_area(window);
    let frame = framed(look, 0, 0);
    (work.bottom - work.top - (frame.bottom - frame.top)) * 96 / look.dpi as i32
}

/// Moves a window that grew back inside the screen.
fn keep_on_screen(window: HWND) {
    let work = work_area(window);
    let own = bounds(window);
    let x = own
        .left
        .min(work.right - (own.right - own.left))
        .max(work.left);
    let y = own
        .top
        .min(work.bottom - (own.bottom - own.top))
        .max(work.top);
    if (x, y) != (own.left, own.top) {
        move_to(window, x, y);
    }
}

fn resize(window: HWND, look: &Look, width: i32, height: i32) {
    let rect = framed(look, width, height);
    // SAFETY: our own window.
    let _ = unsafe {
        SetWindowPos(
            window,
            None,
            0,
            0,
            rect.right - rect.left,
            rect.bottom - rect.top,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
}
