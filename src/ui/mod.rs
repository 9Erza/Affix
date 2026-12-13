// SPDX-License-Identifier: GPL-3.0-only
//! Settings window: plain Win32, created on demand and destroyed on close.
//!
//! One window: the rules on the left, a pane on the right (rule editor,
//! program list, settings, about). After a change the window is rebuilt from
//! `State`; what the watcher reports only updates it in place. Controls are
//! standard ones (keyboard and screen readers work); Affix only draws them, so
//! light and dark look alike without undocumented theme calls. All text goes
//! through i18n.
//!
//! Two thread-locals: `STATE` (what is edited) and `LOOK` (what drawing
//! needs). Painting reads only `LOOK`, so it may run while `STATE` is
//! borrowed. No borrow of `STATE` is held across a modal loop.

mod actions;
mod build;
mod editor_pane;
mod icons;
mod look;
mod paint;
mod panes;
mod sidebar;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, PoisonError};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, HDC, InvalidateRect, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MonitorFromWindow, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME,
    RDW_INVALIDATE, RedrawWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{
    CDDS_PREPAINT, CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, NM_CUSTOMDRAW, NMCUSTOMDRAW,
    NMHDR, WM_MOUSELEAVE,
};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::config::Config;
use crate::editor::{self, Item};
use crate::i18n::I18n;
use crate::safety::normalize_exe;
use crate::theme;
use crate::topology::{self, Topology};
use crate::watcher::{Control, Live};
use crate::{app, autostart, menu, process, update};

use build::{Builder, fill_list};
use look::Row;
pub(crate) use look::{Look, buffered, pixel, text};

pub use actions::browse_process;

const CLASS: PCWSTR = w!("9Erza.Affix.Settings");
/// Resource ID of the program icon.
const ICON_RESOURCE: usize = 1;
const WM_REBUILD: u32 = WM_APP + 10;
const WM_RETHEME: u32 = WM_APP + 11;
const WM_BROWSED: u32 = WM_APP + 12;
/// The UAC helper finished; wParam = how.
const WM_AUTOSTART: u32 = WM_APP + 13;
/// A choice in a dropped list; wParam = its ID.
const WM_POPUP: u32 = WM_APP + 14;
/// Program icons wait to be read.
const WM_ICONS: u32 = WM_APP + 15;
const STATUS_TIMER: usize = 1;

// Control IDs (stable: test scripts use them). 1 = IDOK, 2 = IDCANCEL.
const ID_SAVE: u16 = 1;
const ID_CANCEL: u16 = 2;
const ID_RULES: u16 = 100;
const ID_ADD_RUNNING: u16 = 101;
const ID_BROWSE: u16 = 102;
const ID_REMOVE: u16 = 103;
const ID_AUTOSTART: u16 = 104;
const ID_AUTOSTART_ADMIN: u16 = 105;
const ID_ADD: u16 = 106;
const ID_SETTINGS: u16 = 107;
const ID_PAUSE: u16 = 108;
const ID_DISCARD: u16 = 109;
const ID_ENABLED: u16 = 110;
const ID_BIND_PATH: u16 = 111;
const ID_NO_E: u16 = 112;
const ID_NO_SMT: u16 = 113;
const ID_AUTO_UPDATE: u16 = 114;
const ID_CHECK_UPDATE: u16 = 115;
const ID_MATCH_NAME: u16 = 116;
const ID_MATCH_PATH: u16 = 117;
const ID_CPU_SETS: u16 = 120;
const ID_AFFINITY: u16 = 121;
const ID_PRESET: u16 = 130;
const ID_LP: u16 = 200;
const ID_STATUS: u16 = 300;
const ID_LANGUAGE: u16 = 400;
/// The theme segments are the three after it.
const ID_THEME: u16 = 410;
const ID_ABOUT: u16 = 420;
const ID_FILTER: u16 = 500;
const ID_PROGRAMS: u16 = 501;
const ID_PICK: u16 = 502;
const ID_SCROLL: u16 = 503;
const ID_LINK: u16 = 600;
/// A core: its label takes all of its threads.
const ID_CORE: u16 = 700;
/// The entries of the list of running copies.
const ID_INSTANCE: u16 = 9000;
/// Labels have no commands; they only need distinct IDs.
const ID_LABEL: u16 = 1000;

/// Position in `LINKS` of the page with new versions.
const LINK_RELEASES: u16 = 4;

/// Affix never goes online itself: these only open the browser.
const LINKS: [(&str, &str); 5] = [
    ("ui.link_repo", "https://github.com/9Erza/Affix"),
    ("ui.link_github", "https://github.com/9Erza"),
    ("ui.link_site", "https://erza.studio"),
    ("about.support", "https://buymeacoffee.com/9erza"),
    ("ui.update_open", "https://github.com/9Erza/Affix/releases"),
];

// Logical (96 DPI) sizes: the client width, the rules pane and the pane
// next to it.
const WIDTH: i32 = 736;
const SIDEBAR: i32 = 212;
const CONTENT: i32 = SIDEBAR + 21;
const CONTENT_W: i32 = WIDTH - CONTENT - 20;

const WS_TABSTOP_STYLE: u32 = WS_TABSTOP.0;
const LB_SETCURSEL_MESSAGE: u32 = LB_SETCURSEL;

const STYLE: WINDOW_STYLE = WINDOW_STYLE(
    WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0,
);

/// What the tray gives the window.
#[derive(Clone)]
pub struct Host {
    /// Told with `reload` when the configuration was saved.
    pub tray: HWND,
    pub reload: u32,
    /// Sent to ask about the pause (wParam 1 = toggle it first).
    pub pause: u32,
    pub control: Option<Arc<Control>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Rules,
    Picker,
    Settings,
    About,
}

/// What the tray says about watching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Watch {
    /// No rule to watch yet.
    Off,
    Running,
    Paused,
}

struct State {
    window: HWND,
    host: Host,
    i18n: I18n,
    /// As on disk.
    saved: Config,
    /// The file exists but cannot be used: only "Save" may replace it.
    broken: bool,
    items: Vec<Item>,
    selected: Option<usize>,
    page: Page,
    /// (text, is an error)
    message: Option<(String, bool)>,
    discard_armed: bool,
    topology: Topology,
    windows_dir: String,
    programs: Vec<(String, Option<String>)>,
    filter: String,
    /// Positions in `programs` shown in the list.
    shown: Vec<usize>,
    watch: Watch,
    /// The rule list as shown, to change it only when something changed.
    rows: Vec<Row>,
    /// Label ID of the watcher line.
    watch_line: u16,
    /// Where running programs without a path in their rule are, by name.
    paths: HashMap<String, String>,
    /// "Start with Windows" and the administrator one, as Windows has them.
    autostart: bool,
    admin: bool,
    /// A UAC helper is running.
    waiting: bool,
    /// The update check as the About pane shows it.
    update: update::Status,
    /// First line of the processor map, when it has to scroll.
    scroll: usize,
}

impl State {
    /// There is something "Save" would write.
    fn dirty(&self) -> bool {
        self.broken || editor::rules(&self.items) != self.saved.rules
    }

    /// The watcher's report; also remembers where the programs are.
    fn live(&mut self) -> Vec<Live> {
        let live = self
            .host
            .control
            .as_ref()
            .map_or_else(Vec::new, |c| c.live());
        for one in &live {
            let name = normalize_exe(&one.exe);
            if !self.paths.contains_key(&name)
                && let Some(path) = process::image_path(one.pid)
            {
                self.paths.insert(name, path);
            }
        }
        live
    }

    fn ask_tray(&mut self) {
        self.watch = match send(self.host.tray, self.host.pause, 0, 0) {
            1 => Watch::Running,
            2 => Watch::Paused,
            _ => Watch::Off,
        };
    }
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static LOOK: RefCell<Option<Rc<Look>>> = const { RefCell::new(None) };
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    /// The mouse is over the closed language list.
    static HOVER: Cell<bool> = const { Cell::new(false) };
    /// The control under which the last list was dropped.
    static ANCHOR: Cell<u16> = const { Cell::new(0) };
}

fn look() -> Option<Rc<Look>> {
    LOOK.with(|l| l.try_borrow().ok().and_then(|l| l.clone()))
}

/// Runs `f` on the state; None when closed or already in use (a notification
/// sent while the window is being built).
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.as_mut().map(f)))
}

fn current() -> Option<HWND> {
    let raw = WINDOW.with(Cell::get);
    (raw != 0).then_some(HWND(raw as *mut _))
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn send(window: HWND, message: u32, w: usize, l: isize) -> isize {
    // SAFETY: every caller passes values, or pointers that live for the call.
    unsafe { SendMessageW(window, message, Some(WPARAM(w)), Some(LPARAM(l))) }.0
}

fn send_text(window: HWND, message: u32, text: &str) {
    let text = wide(text);
    send(window, message, 0, text.as_ptr() as isize);
}

fn post(window: HWND, message: u32) {
    // SAFETY: a message without pointers.
    let _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) };
}

fn item(window: HWND, id: u16) -> Option<HWND> {
    // SAFETY: our own window.
    unsafe { GetDlgItem(Some(window), i32::from(id)) }.ok()
}

fn window_text(window: HWND) -> String {
    let mut buffer = [0u16; 260];
    // SAFETY: the slice carries its own length.
    let len = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

fn invalidate(window: HWND) {
    // SAFETY: our own control.
    let _ = unsafe { InvalidateRect(Some(window), None, true) };
}

fn focused_id() -> u16 {
    // SAFETY: no pointers; a null window gives 0.
    u16::try_from(unsafe { GetDlgCtrlID(GetFocus()) }).unwrap_or(0)
}

fn focus(window: HWND, id: u16) -> bool {
    let Some(control) = item(window, id) else {
        return false;
    };
    // SAFETY: a child of our window.
    let _ = unsafe { SetFocus(Some(control)) };
    true
}

fn remember_anchor(id: u16) {
    ANCHOR.with(|a| a.set(id));
}

// ---------------------------------------------------------------- opening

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
    let error = |e: windows::core::Error| format!("0x{:08X}", e.code().0);
    // SAFETY: the handle of the running program.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }.map_err(error)?.into();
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
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW) }.map_err(error)?,
        hIcon: icon(SM_CXICON),
        hIconSm: icon(SM_CXSMICON),
        lpszClassName: CLASS,
        ..Default::default()
    };
    // SAFETY: a complete structure. Failure here means "already registered".
    unsafe { RegisterClassExW(&class) };

    let mut recovered = None;
    let (config, broken, problem) = match app::load_config() {
        Ok(loaded) => {
            recovered = loaded.recovered_from;
            (loaded.config, false, None)
        }
        Err(app::LoadError::Missing(_)) => (Config::default(), false, None),
        Err(e) => (Config::default(), true, Some(e)),
    };
    let i18n = app::language(&config.settings.language).0;
    let title = wide(i18n.t("ui.title"));
    // SAFETY: a registered class and a NUL-terminated title.
    let window = unsafe {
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
    .map_err(error)?;
    WINDOW.with(|w| w.set(window.0 as isize));

    let mut message = problem.map(|e| (e.message(&i18n), true));
    if message.is_none() {
        message = match &recovered {
            Some(file) => Some((app::recovered_message(&i18n, file), true)),
            None if app::mode().elevated() => Some((i18n.t("ui.elevated_note").to_owned(), false)),
            None => None,
        };
    }
    if recovered.is_some() {
        // SAFETY: a message without pointers.
        let _ = unsafe { PostMessageW(Some(host.tray), host.reload, WPARAM(0), LPARAM(0)) };
    }
    let topology = topology::read().unwrap_or_else(|e| {
        let code = error(e);
        message = Some((i18n.t_args("error.topology", &[("code", &code)]), true));
        Topology::default()
    });
    let items = editor::items(&config.rules);
    let mut state = State {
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
    };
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
    Ok(())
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
    // SAFETY: our window and a message just received.
    let ours = message.hwnd == window || unsafe { IsChild(window, message.hwnd) }.as_bool();
    if ours
        && message.message == WM_KEYDOWN
        && actions::shortcut(window, focused_id(), message.wParam.0 as u16)
    {
        return true;
    }
    // SAFETY: as above.
    unsafe { IsDialogMessageW(window, message) }.as_bool()
}

fn center(window: HWND) {
    let work = work_area(window);
    let mut own = RECT::default();
    // SAFETY: `own` is writable.
    let _ = unsafe { GetWindowRect(window, &mut own) };
    let x = work.left + (work.right - work.left - (own.right - own.left)) / 2;
    let y = work.top + (work.bottom - work.top - (own.bottom - own.top)) / 2;
    move_to(window, x.max(work.left), y.max(work.top));
}

fn move_to(window: HWND, x: i32, y: i32) {
    // SAFETY: our own window.
    let _ = unsafe { SetWindowPos(window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER) };
}

/// New colours and fonts (theme or DPI change). The window must be rebuilt.
fn restyle(window: HWND, setting: &str) {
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
fn render(s: &mut State) {
    let Some(look) = look() else { return };
    let window = s.window;
    let focus_id = focused_id();
    let top = |id| item(window, id).map_or(0, |l| send(l, LB_GETTOPINDEX, 0, 0));
    let scroll = [(ID_RULES, top(ID_RULES)), (ID_PROGRAMS, top(ID_PROGRAMS))];
    let live = s.live();

    send(window, WM_SETREDRAW, 0, 0);
    destroy_children(window);
    build::drop_tooltip();
    look.clear();
    let title = wide(s.i18n.t("ui.title"));
    // SAFETY: NUL-terminated.
    let _ = unsafe { SetWindowTextW(window, PCWSTR(title.as_ptr())) };

    let room = room(window, &look);
    let mut b = Builder {
        window,
        look: &look,
        labels: ID_LABEL,
    };
    // Every pane is as tall as the rule editor, so switching does not jump.
    let geometry = editor_pane::geometry(s, &b, room);
    let height = geometry.height;
    sidebar::build(s, &mut b, height, &live);
    match s.page {
        Page::Rules => {
            editor_pane::build(s, &mut b, &geometry, &live);
        }
        Page::Picker => panes::picker(s, &mut b, height),
        Page::Settings => panes::settings(s, &mut b),
        Page::About => panes::about(s, &mut b),
    }
    subclass_combo(window);
    resize(window, &look, WIDTH, height);
    keep_on_screen(window);

    for (id, index) in scroll {
        if let Some(list) = item(window, id) {
            send(list, LB_SETTOPINDEX, index.max(0) as usize, 0);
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
    // The controls of a pane just left do not get the focus back.
    let kept = focus_id != 0
        && !(s.page == Page::Picker && focus_id < ID_FILTER)
        && focus(window, focus_id);
    if !kept {
        let first = match s.page {
            Page::Rules if s.items.is_empty() => ID_ADD_RUNNING,
            Page::Rules => ID_RULES,
            Page::Picker => ID_FILTER,
            Page::Settings => ID_LANGUAGE,
            Page::About => ID_LINK,
        };
        focus(window, first);
    }
}

/// What the watcher and the tray report, shown without rebuilding.
fn refresh() {
    with_state(|s| {
        let Some(look) = look() else { return };
        let window = s.window;
        s.ask_tray();
        let live = s.live();

        let rows = sidebar::rows(s, &live);
        if rows != s.rows
            && let Some(list) = item(window, ID_RULES)
        {
            let top = send(list, LB_GETTOPINDEX, 0, 0);
            let selected = send(list, LB_GETCURSEL, 0, 0);
            s.rows = rows;
            fill_list(&look, list, ID_RULES, s.rows.clone());
            send(list, LB_SETTOPINDEX, top.max(0) as usize, 0);
            send(list, LB_SETCURSEL, selected.max(-1) as usize, 0);
            invalidate(list);
        }

        let show = |id: u16, words: &str, mark: look::Mark| {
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
        };
        let (word, line, tip, button) = sidebar::watching(s);
        if look.mark(s.watch_line).dot != line.dot {
            show(s.watch_line, &word, line);
            show(ID_PAUSE, &tip, button);
        }
        if let Some(control) = item(window, ID_PAUSE) {
            // SAFETY: our own control.
            let _ = unsafe { EnableWindow(control, s.watch != Watch::Off) };
        }
        let chosen = s.selected.and_then(|n| s.items.get(n));
        if let (Page::Rules, Some(rule)) = (s.page, chosen) {
            let (words, mark, clickable) = editor_pane::status_line(s, rule, &live);
            let old = look.mark(ID_STATUS);
            if (&old.text, &old.rest) != (&mark.text, &mark.rest) {
                show(ID_STATUS, &words, mark);
                if let Some(control) = item(window, ID_STATUS) {
                    // SAFETY: our own control.
                    let _ = unsafe { EnableWindow(control, clickable) };
                }
            }
        }
    });
}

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

/// The tallest client area that fits the screen, in logical pixels.
fn room(window: HWND, look: &Look) -> i32 {
    let work = work_area(window);
    let mut frame = RECT::default();
    // SAFETY: `frame` is writable.
    let _ =
        unsafe { AdjustWindowRectExForDpi(&mut frame, STYLE, false, WINDOW_EX_STYLE(0), look.dpi) };
    (work.bottom - work.top - (frame.bottom - frame.top)) * 96 / look.dpi as i32
}

/// Moves a window that grew back inside the screen.
fn keep_on_screen(window: HWND) {
    let work = work_area(window);
    let mut own = RECT::default();
    // SAFETY: `own` is writable.
    let _ = unsafe { GetWindowRect(window, &mut own) };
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
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: look.px(width),
        bottom: look.px(height),
    };
    // SAFETY: `rect` is writable.
    let _ =
        unsafe { AdjustWindowRectExForDpi(&mut rect, STYLE, false, WINDOW_EX_STYLE(0), look.dpi) };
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

// ---------------------------------------------------------------- messages

fn subclass_combo(window: HWND) {
    if let Some(combo) = item(window, ID_LANGUAGE) {
        // SAFETY: our own control; the procedure lives as long as the program.
        let _ = unsafe { SetWindowSubclass(combo, Some(combo_proc), 1, 0) };
    }
}

/// Windows cannot draw the closed list dark by documented means: we do.
unsafe extern "system" fn combo_proc(
    combo: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_MOUSEMOVE {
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
    if message == WM_MOUSELEAVE {
        HOVER.with(|h| h.set(false));
        invalidate(combo);
    }
    if message == WM_PAINT
        && let Some(look) = look()
    {
        let mut paint = PAINTSTRUCT::default();
        // SAFETY: inside WM_PAINT of this window.
        let dc = unsafe { BeginPaint(combo, &mut paint) };
        let mut rect = RECT::default();
        // SAFETY: `rect` is writable.
        let _ = unsafe { GetClientRect(combo, &mut rect) };
        // SAFETY: no pointers.
        let focused = unsafe { GetFocus() } == combo;
        let n = send(combo, CB_GETCURSEL, 0, 0);
        let name = look
            .lists
            .borrow()
            .get(&ID_LANGUAGE)
            .and_then(|rows| usize::try_from(n).ok().and_then(|n| rows.get(n)))
            .map_or_else(String::new, |r| r.main.clone());
        paint::combo(&look, dc, rect, &name, HOVER.with(Cell::get), focused);
        // SAFETY: matches BeginPaint.
        let _ = unsafe { EndPaint(combo, &paint) };
        return LRESULT(0);
    }
    // SAFETY: the arguments are passed on unchanged.
    unsafe { DefSubclassProc(combo, message, w, l) }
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
        focus(window, ANCHOR.with(Cell::get));
        return;
    }
    menu::close();
    let id = u16::try_from(choice).unwrap_or(0);
    // Running copies are only listed: choosing one does nothing.
    if id != 0 && id < ID_INSTANCE {
        actions::command(window, id, BN_CLICKED);
    }
}

fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    match message {
        WM_COMMAND => {
            let id = (w.0 & 0xFFFF) as u16;
            actions::command(window, id, ((w.0 >> 16) & 0xFFFF) as u32);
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
            paint::button(&*look()?, draw);
            return Some(LRESULT(CDRF_SKIPDEFAULT as isize));
        }
        WM_DRAWITEM => {
            // SAFETY: WM_DRAWITEM carries a pointer to this structure.
            let draw = unsafe { &*(l.0 as *const DRAWITEMSTRUCT) };
            let look = look()?;
            // Statics and lists (and the combo box) are owner drawn.
            if draw.CtlType.0 == ODT_STATIC_TYPE {
                paint::label(&look, draw);
            } else {
                paint::row(&look, draw);
            }
            if icons::pending() {
                post(window, WM_ICONS);
            }
            return Some(LRESULT(1));
        }
        WM_ICONS => {
            if icons::load() {
                // SAFETY: our own window.
                let _ = unsafe {
                    RedrawWindow(Some(window), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN)
                };
            }
        }
        WM_ERASEBKGND => {
            paint::background(&*look()?, window, HDC(w.0 as *mut _));
            return Some(LRESULT(1));
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT => {
            let control = HWND(l.0 as *mut _);
            let dc = HDC(w.0 as *mut _);
            return Some(paint::control_colors(&*look()?, dc, control));
        }
        WM_TIMER if w.0 == STATUS_TIMER => {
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
        WM_VSCROLL if l.0 != 0 => on_scroll(HWND(l.0 as *mut _), (w.0 & 0xFFFF) as i32),
        WM_MOUSEWHEEL => {
            let up = ((w.0 >> 16) & 0xFFFF) as i16 > 0;
            scrolled(|at| if up { at.saturating_sub(1) } else { at + 1 });
        }
        WM_BROWSED => {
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
        WM_DPICHANGED => {
            // SAFETY: WM_DPICHANGED carries the suggested rectangle.
            let rect = unsafe { *(l.0 as *const RECT) };
            move_to(window, rect.left, rect.top);
            menu::close();
            with_state(|s| {
                restyle(window, &s.saved.settings.theme);
                render(s);
            });
        }
        // The theme was chosen here, or Windows switched light/dark or contrast.
        WM_RETHEME | WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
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
        WM_CLOSE => actions::command(window, ID_CANCEL, BN_CLICKED),
        WM_DESTROY => {
            menu::close();
            closed();
        }
        // Sent after the children are gone: fonts and brushes can go.
        WM_NCDESTROY => {
            LOOK.with(|l| *l.borrow_mut() = None);
            return None;
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

/// `ODT_STATIC`.
const ODT_STATIC_TYPE: u32 = 5;

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match handle(window, message, w, l) {
        Some(result) => result,
        // SAFETY: the arguments are passed on unchanged.
        None => unsafe { DefWindowProcW(window, message, w, l) },
    }
}
