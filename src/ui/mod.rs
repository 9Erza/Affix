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
mod button;
mod editor_pane;
mod icons;
mod look;
mod messages;
mod paint;
mod panes;
mod processors;
mod rows;
mod sidebar;
mod window;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetFocus, SetFocus};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::app;
use crate::config::Config;
use crate::editor::{self, Item};
use crate::i18n::I18n;
use crate::process;
use crate::safety::normalize_exe;
use crate::topology::Topology;
use crate::update;
use crate::watcher::{Control, Live};

use look::Row;
pub(crate) use look::{Look, buffered, pixel, text};

pub use actions::browse_process;
use window::refresh;
pub use window::{close, dialog_message, open};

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
