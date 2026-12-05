// SPDX-License-Identifier: GPL-3.0-only
//! Settings window: plain Win32, created on demand and destroyed on close.
//!
//! One window with three pages (rules, program picker, about). After a change
//! the page is rebuilt from `State`. Controls are standard ones (keyboard and
//! screen readers work); Affix only draws them, so light and dark look alike
//! without undocumented theme calls. All text through i18n.
//!
//! Two thread-locals: `STATE` (what is edited) and `LOOK` (what drawing needs).
//! Painting reads only `LOOK`, so it may run while `STATE` is borrowed. No
//! borrow of `STATE` is held across a modal loop.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection,
    CreateFontIndirectW, CreateSolidBrush, DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT,
    DT_CALCRECT, DT_CENTER, DT_EDITCONTROL, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_PATH_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW,
    EndPaint, FW_NORMAL, FW_SEMIBOLD, GetDC, GetTextExtentPoint32W, GetTextFaceW, HBRUSH, HDC,
    HFONT, HGDIOBJ, InvalidateRect, LOGFONTW, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_ERASE, RDW_FRAME,
    RDW_INVALIDATE, RedrawWindow, ReleaseDC, SRCCOPY, SelectObject, SetBkColor, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
    OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows::Win32::UI::Controls::{
    CDDS_PREPAINT, CDIS_DISABLED, CDIS_FOCUS, CDIS_HOT, CDIS_SELECTED, CDIS_SHOWKEYBOARDCUES,
    CDRF_DODEFAULT, CDRF_SKIPDEFAULT, DRAWITEMSTRUCT, EM_SETSEL, NM_CUSTOMDRAW, NMCUSTOMDRAW,
    NMHDR, ODS_SELECTED, SetWindowTheme, TOOLTIPS_CLASSW, TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW,
    TTM_SETMARGIN, TTM_SETMAXTIPWIDTH, TTM_SETTIPBKCOLOR, TTM_SETTIPTEXTCOLOR, TTS_ALWAYSTIP,
    TTS_NOPREFIX, TTTOOLINFOW, WM_MOUSELEAVE,
};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SystemParametersInfoForDpi,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, GetFocus, SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, PWSTR, w};

use crate::config::{Config, Mode};
use crate::draw::{Area, Canvas, Icon};
use crate::editor::{self, Filter, Item};
use crate::i18n::I18n;
use crate::rules::RuleSet;
use crate::theme::{self, Palette};
use crate::topology::{self, CoreType, PresetId, Topology};
use crate::watcher::{Control, Live, LiveState};
use crate::{VERSION, app, autostart, elevated, process, update};

const CLASS: PCWSTR = w!("9Erza.Affix.Settings");
/// Resource ID of the program icon.
const ICON_RESOURCE: usize = 1;
const WM_REBUILD: u32 = WM_APP + 10;
const WM_BROWSED: u32 = WM_APP + 12;
const WM_RETHEME: u32 = WM_APP + 11;
/// The UAC helper finished; wParam = `AUTOSTART_*`.
const WM_AUTOSTART: u32 = WM_APP + 13;
const AUTOSTART_ON: usize = 1;
const AUTOSTART_OFF: usize = 2;
const AUTOSTART_UNCHANGED: usize = 3;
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
const ID_ENABLED: u16 = 110;
const ID_BIND_PATH: u16 = 111;
const ID_NO_E: u16 = 112;
const ID_NO_SMT: u16 = 113;
const ID_AUTO_UPDATE: u16 = 114;
const ID_CHECK_UPDATE: u16 = 115;
const ID_CPU_SETS: u16 = 120;
const ID_AFFINITY: u16 = 121;
const ID_PRESET: u16 = 130;
const ID_LP: u16 = 200;
const ID_STATUS: u16 = 300;
const ID_LANGUAGE: u16 = 400;
const ID_THEME: u16 = 410;
const ID_ABOUT: u16 = 420;
const ID_FILTER: u16 = 500;
const ID_PROGRAMS: u16 = 501;
const ID_PICK: u16 = 502;
const ID_LINK: u16 = 600;
const ID_LINKS: u16 = 610;
/// Labels have no commands; they only need distinct IDs for their colour.
const ID_LABEL: u16 = 1000;

/// In the order the theme button goes through them.
const THEMES: [(&str, &str, Icon); 3] = [
    ("auto", "ui.theme_auto", Icon::Monitor),
    ("light", "ui.theme_light", Icon::Sun),
    ("dark", "ui.theme_dark", Icon::Moon),
];

/// The icons behind the corner button: position in `LINKS`, tooltip, icon.
const CORNER: [(u16, &str, Icon); 3] = [
    (3, "about.support", Icon::Coffee),
    (0, "ui.link_repo_short", Icon::Branch),
    (2, "ui.link_site", Icon::Globe),
];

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

// Logical (96 DPI) sizes.
const WIDTH: i32 = 960;
const MIN_HEIGHT: i32 = 640;
const MARGIN: i32 = 28;
/// The tinted column with the rules, and the space inside it.
const SIDEBAR: i32 = 272;
const PAD: i32 = 16;
const LEFT: i32 = SIDEBAR - 2 * PAD;
const RIGHT_X: i32 = SIDEBAR + MARGIN;
const BAR: i32 = 72;
const BUTTON: i32 = 34;
/// Icon buttons are squares.
const SQUARE: i32 = 36;
/// Width of one core column in the processor grid.
const CORE_STEP: i32 = 46;
/// Space inside the box of one cache group, and between two boxes.
const INSET: i32 = 10;
const GAP: i32 = 10;

const STYLE: WINDOW_STYLE = WINDOW_STYLE(
    WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0,
);

/// What the tray gives the window.
#[derive(Clone)]
pub struct Host {
    /// Told with `reload` when the configuration was saved.
    pub tray: HWND,
    pub reload: u32,
    pub control: Option<Arc<Control>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Rules,
    Picker,
    About,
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
    statuses: Vec<String>,
    /// "Start with Windows" and the administrator one, as Windows has them.
    autostart: bool,
    admin: bool,
    /// A UAC helper is running.
    waiting: bool,
    /// The corner button shows the links.
    links_open: bool,
    /// The update check as the About page shows it.
    update: update::Status,
}

impl State {
    /// There is something "Save" would write.
    fn dirty(&self) -> bool {
        self.broken || editor::rules(&self.items) != self.saved.rules
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Text,
    Heading,
    Title,
    Dim,
    /// A dim word centred over a processor column.
    Caption,
    Warning,
    Error,
    Button,
    Primary,
    /// A button without a fill of its own.
    Ghost,
    /// Drawn as a switch.
    Check,
    /// A choice in a segmented control; where its ends are.
    Segment {
        first: bool,
        last: bool,
    },
    /// A logical processor.
    Cpu,
    /// A switch of the selection, with an icon; filled while on.
    Filter(Icon),
    Link,
    Icon(Icon),
}

/// A box painted on the window background.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Sidebar,
    Card,
    /// Holds the edit box.
    Field,
    /// The cores of one L3 cache, inside a card.
    Group,
}

/// One owner-drawn list row.
#[derive(Clone, Default)]
struct Row {
    main: String,
    detail: String,
    dim: bool,
}

impl Row {
    fn line(main: &str) -> Self {
        Self {
            main: main.to_owned(),
            ..Self::default()
        }
    }

    /// What screen readers say.
    fn spoken(&self) -> String {
        format!("{} {}", self.main, self.detail)
    }
}

pub(crate) struct Fonts {
    pub(crate) normal: HFONT,
    bold: HFONT,
    small: HFONT,
    heading: HFONT,
    title: HFONT,
}

/// Everything painting needs.
pub(crate) struct Look {
    pub(crate) palette: Palette,
    window_brush: HBRUSH,
    surface_brush: HBRUSH,
    control_brush: HBRUSH,
    dpi: u32,
    pub(crate) fonts: Fonts,
    kinds: RefCell<HashMap<u16, Kind>>,
    /// Small second line of a processor button.
    marks: RefCell<HashMap<u16, String>>,
    lists: RefCell<HashMap<u16, Vec<Row>>>,
    /// Boxes (physical pixels) painted on the background.
    frames: RefCell<Vec<(RECT, Tone)>>,
    /// Where each control starts, to know what is behind it.
    places: RefCell<HashMap<u16, (i32, i32)>>,
    /// The program icon painted on the About page: (x, y, side) in pixels.
    logo: Cell<Option<(i32, i32, i32)>>,
}

impl Look {
    pub(crate) fn new(palette: Palette, dpi: u32) -> Rc<Self> {
        let mut metrics = NONCLIENTMETRICSW {
            cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
            ..Default::default()
        };
        // SAFETY: `metrics` is writable and its size is set.
        let _ = unsafe {
            SystemParametersInfoForDpi(
                SPI_GETNONCLIENTMETRICS.0,
                metrics.cbSize,
                Some((&raw mut metrics).cast()),
                0,
                dpi,
            )
        };
        let base = metrics.lfMessageFont;
        // `size` in logical pixels. Segoe UI Variable is the Windows 11 face;
        // without it the message font of the system is used.
        let font = |size: i32, weight: u32, face: &str| {
            let mut logical = LOGFONTW {
                lfHeight: -(size * dpi as i32 / 96),
                lfWidth: 0,
                lfWeight: weight as i32,
                lfCharSet: DEFAULT_CHARSET,
                ..base
            };
            logical.lfFaceName = [0; 32];
            for (to, from) in logical.lfFaceName.iter_mut().zip(face.encode_utf16()) {
                *to = from;
            }
            // SAFETY: a complete structure.
            let made = unsafe { CreateFontIndirectW(&logical) };
            if has_face(made, face) {
                return made;
            }
            // SAFETY: created above and never selected.
            let _ = unsafe { DeleteObject(made.into()) };
            logical.lfFaceName = base.lfFaceName;
            // SAFETY: a complete structure.
            unsafe { CreateFontIndirectW(&logical) }
        };
        let (body, display) = ("Segoe UI Variable Text", "Segoe UI Variable Display");
        // SAFETY: plain colour values.
        let brush = |color: COLORREF| unsafe { CreateSolidBrush(color) };
        Rc::new(Self {
            palette,
            window_brush: brush(palette.window),
            surface_brush: brush(palette.surface),
            control_brush: brush(palette.control),
            dpi,
            fonts: Fonts {
                normal: font(14, FW_NORMAL.0, body),
                bold: font(14, FW_SEMIBOLD.0, body),
                small: font(11, FW_NORMAL.0, "Segoe UI Variable Small"),
                heading: font(12, FW_SEMIBOLD.0, body),
                title: font(22, FW_SEMIBOLD.0, display),
            },
            kinds: RefCell::default(),
            marks: RefCell::default(),
            lists: RefCell::default(),
            frames: RefCell::default(),
            places: RefCell::default(),
            logo: Cell::new(None),
        })
    }

    /// The colour behind the control `id`.
    fn behind(&self, id: u16) -> COLORREF {
        let Some(&(x, y)) = self.places.borrow().get(&id) else {
            return self.palette.window;
        };
        let inside = self
            .frames
            .borrow()
            .iter()
            .any(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom);
        if inside {
            self.palette.surface
        } else {
            self.palette.window
        }
    }

    pub(crate) fn px(&self, logical: i32) -> i32 {
        logical * self.dpi as i32 / 96
    }

    fn font(&self, kind: Kind) -> HFONT {
        match kind {
            Kind::Title => self.fonts.title,
            Kind::Heading => self.fonts.heading,
            _ => self.fonts.normal,
        }
    }

    /// Width of `text` in logical pixels.
    pub(crate) fn measure(&self, window: HWND, text: &str, font: HFONT) -> i32 {
        let text: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE::default();
        // SAFETY: our window; the DC is released below, `size` is writable.
        unsafe {
            let dc = GetDC(Some(window));
            let old = SelectObject(dc, font.into());
            let _ = GetTextExtentPoint32W(dc, &text, &mut size);
            SelectObject(dc, old);
            ReleaseDC(Some(window), dc);
        }
        size.cx * 96 / self.dpi as i32 + 1
    }

    fn wrapped_height(&self, window: HWND, text: &str, width: i32) -> i32 {
        let mut text: Vec<u16> = text.encode_utf16().collect();
        let mut rect = RECT {
            right: width,
            ..RECT::default()
        };
        // SAFETY: our window; the DC is released below, `rect` is writable.
        unsafe {
            let dc = GetDC(Some(window));
            let old = SelectObject(dc, self.fonts.normal.into());
            let flags = DT_CALCRECT | DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX;
            DrawTextW(dc, &mut text, &mut rect, flags);
            SelectObject(dc, old);
            ReleaseDC(Some(window), dc);
        }
        rect.bottom * 96 / self.dpi as i32 + 2
    }
}

impl Drop for Look {
    fn drop(&mut self) {
        let objects: [HGDIOBJ; 8] = [
            self.window_brush.into(),
            self.surface_brush.into(),
            self.control_brush.into(),
            self.fonts.normal.into(),
            self.fonts.bold.into(),
            self.fonts.small.into(),
            self.fonts.heading.into(),
            self.fonts.title.into(),
        ];
        for object in objects {
            // SAFETY: owned by this value and no longer selected anywhere.
            let _ = unsafe { DeleteObject(object) };
        }
    }
}

/// Whether Windows really gave `font` the face asked for.
fn has_face(font: HFONT, face: &str) -> bool {
    let mut name = [0u16; 32];
    // SAFETY: the screen DC is released below; the slice carries its length.
    let len = unsafe {
        let dc = GetDC(None);
        let old = SelectObject(dc, font.into());
        let len = GetTextFaceW(dc, Some(&mut name));
        SelectObject(dc, old);
        ReleaseDC(None, dc);
        len
    };
    let name = &name[..(len.max(1) as usize - 1).min(32)];
    String::from_utf16_lossy(name).eq_ignore_ascii_case(face)
}

/// A file picker process is running, and what it answered.
static BROWSING: AtomicBool = AtomicBool::new(false);
static BROWSED: Mutex<Option<String>> = Mutex::new(None);

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static LOOK: RefCell<Option<Rc<Look>>> = const { RefCell::new(None) };
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    static TOOLTIP: Cell<isize> = const { Cell::new(0) };
    /// The mouse is over the closed language list.
    static HOVER: Cell<bool> = const { Cell::new(false) };
}

fn look() -> Option<Rc<Look>> {
    LOOK.with(|l| l.try_borrow().ok().and_then(|l| l.clone()))
}

/// Runs `f` on the state; None when closed or already in use (a notification
/// sent while the page is being built).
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
        statuses: Vec::new(),
        autostart: autostart::run_enabled(),
        admin: app::mode().elevated() || autostart::elevated_enabled(),
        waiting: false,
        links_open: false,
        update: update::status(),
    };
    if let Some(control) = &state.host.control {
        control.publish(true);
    }
    restyle(window, &state.saved.settings.theme);
    state.statuses = statuses(&state);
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

/// Keyboard navigation; true when the message was the window's.
pub fn dialog_message(message: &MSG) -> bool {
    // SAFETY: our window and a message just received.
    current().is_some_and(|w| unsafe { IsDialogMessageW(w, message) }.as_bool())
}

fn center(window: HWND) {
    let mut own = RECT::default();
    let mut work = RECT::default();
    // SAFETY: both rectangles are writable.
    unsafe {
        let _ = GetWindowRect(window, &mut own);
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&raw mut work).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let x = work.left + (work.right - work.left - (own.right - own.left)) / 2;
    let y = work.top + (work.bottom - work.top - (own.bottom - own.top)) / 2;
    // SAFETY: our own window.
    let _ = unsafe {
        SetWindowPos(
            window,
            None,
            x.max(work.left),
            y.max(work.top),
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER,
        )
    };
}

/// New colours and fonts (theme or DPI change). The page must be rebuilt.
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

/// (x, y, width, height) in logical pixels.
type Place = (i32, i32, i32, i32);

struct Builder<'a> {
    window: HWND,
    look: &'a Look,
    labels: u16,
    /// Client width of the rules page and of its right column.
    total: i32,
    right: i32,
    /// The screen is too low for the roomy layout.
    compact: bool,
}

impl Builder<'_> {
    fn control(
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
        control
    }

    /// One line, or several when the box is taller than a line.
    fn label(&mut self, text: &str, kind: Kind, place: Place) {
        self.labels += 1;
        // SS_NOPREFIX; SS_PATHELLIPSIS for single dim lines holding paths.
        let path = kind == Kind::Dim && text.contains('\\');
        // SS_EDITCONTROL: a long path wraps inside the word.
        // SS_CENTER for captions.
        let align = u32::from(kind == Kind::Caption);
        let style = 0x80 | align | if path { 0x8000 } else { 0x2000 };
        self.control(w!("STATIC"), text, style, self.labels, kind, place);
    }

    /// Height of `text` wrapped to `width`, in logical pixels.
    fn wrapped_height(&self, text: &str, width: i32) -> i32 {
        self.look
            .wrapped_height(self.window, text, self.look.px(width))
    }

    fn width(&self, text: &str) -> i32 {
        self.look.measure(self.window, text, self.look.fonts.normal)
    }

    /// Width of a button holding `text`.
    fn button_width(&self, text: &str) -> i32 {
        (self.width(text) + 32).max(88)
    }

    fn button(&self, text: &str, id: u16, kind: Kind, x: i32, y: i32, w: i32) -> HWND {
        let style = BS_PUSHBUTTON as u32 | WS_TABSTOP.0;
        self.control(w!("BUTTON"), text, style, id, kind, (x, y, w, BUTTON))
    }

    /// A square button showing `icon`; `name` is its tooltip and what screen
    /// readers say.
    fn icon_button(&self, name: &str, id: u16, icon: Icon, x: i32, y: i32) {
        let style = BS_PUSHBUTTON as u32 | WS_TABSTOP.0 | WS_GROUP.0;
        let place = (x, y, SQUARE, SQUARE);
        let button = self.control(w!("BUTTON"), name, style, id, Kind::Icon(icon), place);
        tooltip(self.look, self.window, button, name);
    }

    /// A switch with its label. Returns the width used.
    fn check(&self, text: &str, id: u16, on: bool, x: i32, y: i32) -> i32 {
        let w = self.width(text) + 48;
        let style = BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0;
        let control = self.control(w!("BUTTON"), text, style, id, Kind::Check, (x, y, w, 24));
        send(control, BM_SETCHECK, usize::from(on), 0);
        w
    }

    /// A button that stays down; `style` adds grouping.
    fn toggle(&self, text: &str, id: u16, kind: Kind, style: u32, on: bool, place: Place) {
        let style = style | BS_PUSHLIKE as u32;
        let control = self.control(w!("BUTTON"), text, style, id, kind, place);
        send(control, BM_SETCHECK, usize::from(on), 0);
    }

    /// Equal radio segments side by side.
    fn segments(&self, entries: &[(u16, &str)], active: usize, x: i32, y: i32) {
        let bold = self.look.fonts.bold;
        let longest = entries
            .iter()
            .map(|e| self.look.measure(self.window, e.1, bold))
            .max();
        let w = longest.unwrap_or(0) + 36;
        for (n, &(id, text)) in entries.iter().enumerate() {
            let group = if n == 0 { WS_GROUP.0 | WS_TABSTOP.0 } else { 0 };
            let place = (x + n as i32 * w, y, w, SQUARE);
            let style = BS_AUTORADIOBUTTON as u32 | group;
            let kind = Kind::Segment {
                first: n == 0,
                last: n + 1 == entries.len(),
            };
            self.toggle(text, id, kind, style, n == active, place);
        }
    }

    /// An owner-drawn list; the box behind it is painted by the caller.
    fn list(&self, id: u16, rows: Vec<Row>, row: i32, extra: u32, place: Place) -> HWND {
        let style = (LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOTIFY | LBS_NOINTEGRALHEIGHT)
            as u32
            | WS_VSCROLL.0
            | WS_GROUP.0
            | extra;
        let list = self.control(w!("LISTBOX"), "", style, id, Kind::Text, place);
        send(list, LB_SETITEMHEIGHT, 0, self.look.px(row) as isize);
        fill_list(self.look, list, id, rows);
        list
    }

    fn frame(&self, (x, y, w, h): Place, tone: Tone) {
        let px = |v| self.look.px(v);
        let rect = RECT {
            left: px(x),
            top: px(y),
            right: px(x + w),
            bottom: px(y + h),
        };
        self.look.frames.borrow_mut().push((rect, tone));
    }
}

/// A tooltip for `control`, in the colours of the window.
fn tooltip(look: &Look, window: HWND, control: HWND, text: &str) {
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
                Some(window),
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
        send(tip, WM_SETFONT, look.fonts.normal.0 as usize, 0);
    }
    let mut text = wide(text);
    let info = TTTOOLINFOW {
        cbSize: size_of::<TTTOOLINFOW>() as u32,
        uFlags: TTF_IDISHWND | TTF_SUBCLASS,
        hwnd: window,
        uId: control.0 as usize,
        lpszText: PWSTR(text.as_mut_ptr()),
        ..Default::default()
    };
    // The control copies the text.
    send(tip, TTM_ADDTOOLW, 0, &raw const info as isize);
}

fn fill_list(look: &Look, list: HWND, id: u16, rows: Vec<Row>) {
    let texts: Vec<String> = rows.iter().map(Row::spoken).collect();
    look.lists.borrow_mut().insert(id, rows);
    send(list, LB_RESETCONTENT, 0, 0);
    for text in texts {
        send_text(list, LB_ADDSTRING, &text);
    }
}

/// Destroys every control and builds the current page again.
fn render(s: &mut State) {
    let Some(look) = look() else { return };
    let window = s.window;
    // SAFETY: no pointers; only used to put the focus back.
    let focused = unsafe { GetFocus() };
    // SAFETY: a window handle, possibly null.
    let focus_id = unsafe { GetDlgCtrlID(focused) };
    let top = |id| item(window, id).map_or(0, |l| send(l, LB_GETTOPINDEX, 0, 0));
    let scroll = [(ID_RULES, top(ID_RULES)), (ID_PROGRAMS, top(ID_PROGRAMS))];

    send(window, WM_SETREDRAW, 0, 0);
    destroy_children(window);
    clear(&look);
    let title = wide(s.i18n.t("ui.title"));
    // SAFETY: NUL-terminated.
    let _ = unsafe { SetWindowTextW(window, PCWSTR(title.as_ptr())) };

    let (room_w, room_h) = room(window, &look);
    let total = match s.page {
        // Wide enough for the cache groups side by side, if the screen allows.
        Page::Rules => {
            let groups = editor::grid(&s.topology);
            let cores: i32 = groups.iter().map(|g| g.cores.len() as i32).sum();
            let gaps = groups.len() as i32 * (2 * INSET + GAP);
            (RIGHT_X + MARGIN + 2 * PAD + cores * CORE_STEP + gaps).clamp(WIDTH, room_w.max(WIDTH))
        }
        Page::Picker | Page::About => WIDTH,
    };
    let mut compact = false;
    let height = loop {
        let mut page = Builder {
            window,
            look: &look,
            labels: ID_LABEL,
            total,
            right: total - MARGIN - RIGHT_X,
            compact,
        };
        let height = match s.page {
            Page::Rules => rules_page(s, &mut page),
            Page::Picker => picker_page(s, &mut page),
            Page::About => about_page(s, &mut page),
        };
        if height <= room_h || compact || s.page != Page::Rules {
            break height;
        }
        compact = true;
        destroy_children(window);
        clear(&look);
    };
    resize(window, &look, total, height);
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
    let target = u16::try_from(focus_id)
        .ok()
        .filter(|_| !(s.page == Page::Picker && focus_id < i32::from(ID_FILTER)))
        .and_then(|id| item(window, id))
        .or_else(|| {
            let first = match s.page {
                Page::Rules if s.items.is_empty() => ID_ADD_RUNNING,
                Page::Rules => ID_RULES,
                Page::Picker => ID_FILTER,
                Page::About => ID_CANCEL,
            };
            item(window, first)
        });
    // SAFETY: a child of our window.
    let _ = unsafe { SetFocus(target) };
}

fn clear(look: &Look) {
    let tip = TOOLTIP.with(|t| t.replace(0));
    if tip != 0 {
        // SAFETY: our own tooltip window.
        let _ = unsafe { DestroyWindow(HWND(tip as *mut _)) };
    }
    look.places.borrow_mut().clear();
    look.logo.set(None);
    look.kinds.borrow_mut().clear();
    look.marks.borrow_mut().clear();
    look.lists.borrow_mut().clear();
    look.frames.borrow_mut().clear();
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

/// The largest client size that fits the screen, in logical pixels.
fn room(window: HWND, look: &Look) -> (i32, i32) {
    let work = work_area(window);
    let mut frame = RECT::default();
    // SAFETY: `frame` is writable.
    let _ =
        unsafe { AdjustWindowRectExForDpi(&mut frame, STYLE, false, WINDOW_EX_STYLE(0), look.dpi) };
    let logical = |v: i32| v * 96 / look.dpi as i32;
    (
        logical(work.right - work.left - (frame.right - frame.left)),
        logical(work.bottom - work.top - (frame.bottom - frame.top)),
    )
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
        // SAFETY: our own window.
        let _ = unsafe { SetWindowPos(window, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER) };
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

fn rule_row(s: &State, item: &Item) -> Row {
    let mode = match item.rule.mode {
        Mode::Affinity => "mode.affinity",
        Mode::CpuSets => "mode.cpu_sets",
    };
    // The short name: without the explanation in brackets.
    let mode = s.i18n.t(mode).split(" (").next().unwrap_or_default();
    let mut detail = format!("{mode} · LP {}", topology::ranges(&item.rule.cpus));
    if !item.rule.enabled {
        detail = format!("{} · {detail}", s.i18n.t("ui.rule_off"));
    }
    Row {
        main: item.rule.exe.clone(),
        detail,
        dim: !item.rule.enabled,
    }
}

/// Returns the client height needed.
fn rules_page(s: &State, p: &mut Builder) -> i32 {
    let t = |key| s.i18n.t(key);
    let x = RIGHT_X;
    let mut y = 20;
    let elevated = app::mode().elevated();
    // Room taken in the top right corner by the links.
    let corner = if s.links_open {
        4 * (SQUARE + 8)
    } else {
        SQUARE + 8
    };

    // Right column first: it decides the height.
    if let Some(item) = s.selected.and_then(|n| s.items.get(n)) {
        p.label(
            &item.rule.exe,
            Kind::Title,
            (x, y, p.right - corner - 8, 32),
        );
        y += 36;
        let path = item.path.as_deref().unwrap_or(t("ui.any_path"));
        p.label(path, Kind::Dim, (x, y, p.right, 20));
        y += 32;
        let used = p.check(t("ui.enabled"), ID_ENABLED, item.rule.enabled, x, y);
        if item.path.is_some() {
            let bound = item.rule.path.is_some();
            p.check(t("ui.bind_path"), ID_BIND_PATH, bound, x + used + 24, y);
        }
        y += if p.compact { 30 } else { 40 };

        p.label(t("ui.mode"), Kind::Heading, (x, y, p.right, 18));
        y += 22;
        let modes = [
            (ID_CPU_SETS, t("mode.cpu_sets")),
            (ID_AFFINITY, t("mode.affinity")),
        ];
        let active = usize::from(item.rule.mode == Mode::Affinity);
        p.segments(&modes, active, x, y);
        y += SQUARE + 6;
        let hint = match item.rule.mode {
            Mode::CpuSets => "ui.hint_cpu_sets",
            Mode::Affinity => "ui.hint_affinity",
        };
        if p.compact {
            y += 2;
        } else {
            p.label(t(hint), Kind::Dim, (x, y, p.right, 20));
            y += 34;
        }

        p.label(t("ui.processors"), Kind::Heading, (x, y, p.right, 18));
        y += 24;
        if s.topology.multi_group() {
            p.label(
                t("topology.multi_group"),
                Kind::Warning,
                (x, y, p.right, 40),
            );
            y += 48;
        } else {
            // The card is as tall as what ends up in it.
            let top = y;
            let first_inside = p.look.frames.borrow().len();
            let inner = p.right - 2 * PAD;
            y += if p.compact { 10 } else { PAD };
            y = presets(s, p, item, x + PAD, inner, y);
            y = cpu_grid(s, p, item, x + PAD, inner, y);
            y += if p.compact { 8 } else { 10 };
            p.frame((x, top, p.right, y - top), Tone::Card);
            // Painted before what lies inside it.
            p.look.frames.borrow_mut()[first_inside..].rotate_right(1);
            y += if p.compact { 10 } else { 18 };
        }

        p.label(t("ui.instances"), Kind::Heading, (x, y, p.right, 18));
        y += 24;
        let rows = s.statuses.iter().map(|l| Row::line(l)).collect();
        let h = if p.compact { 24 } else { 56 };
        let margin = if p.compact { 4 } else { 8 };
        p.frame((x, y, p.right, h + 2 * margin), Tone::Card);
        let place = (x + 6, y + margin, p.right - 12, h);
        p.list(ID_STATUS, rows, 22, LBS_NOSEL as u32, place);
        y += h + 2 * margin + 10;
    } else {
        p.label(t("app.name"), Kind::Title, (x, y, p.right - corner - 8, 32));
        p.label(t("ui.no_rules"), Kind::Dim, (x, y + 56, p.right, 44));
        y += 112;
    }
    match &s.message {
        Some((text, error)) => {
            let h = p.wrapped_height(text, p.right).clamp(20, 90);
            let kind = if *error { Kind::Error } else { Kind::Text };
            p.label(text, kind, (x, y, p.right, h));
            y += h;
        }
        None => y += 12,
    }
    let height = (y + BAR).max(MIN_HEIGHT);

    // Sidebar.
    p.frame((0, 0, SIDEBAR, height), Tone::Sidebar);
    p.label(t("ui.rules"), Kind::Heading, (PAD + 4, 24, LEFT - 4, 18));
    // From the bottom up: theme and language, autostart, buttons.
    let footer = height - PAD - SQUARE;
    // The administrator copy has no "Start with Windows" of its own.
    let checks = if elevated { 1 } else { 2 };
    let autostarts = footer - checks * 32 - 8;
    let buttons = autostarts - 2 * (BUTTON + 8) - 12;
    let rows = s.items.iter().map(|i| rule_row(s, i)).collect();
    let place = (PAD - 6, 50, LEFT + 12, buttons - 50 - 8);
    let list = p.list(ID_RULES, rows, 52, WS_TABSTOP.0, place);
    if let Some(n) = s.selected {
        send(list, LB_SETCURSEL, n, 0);
    }
    let half = (LEFT - 8) / 2;
    p.button(
        t("ui.add_running"),
        ID_ADD_RUNNING,
        Kind::Button,
        PAD,
        buttons,
        LEFT,
    );
    let second = buttons + BUTTON + 8;
    p.button(t("ui.browse"), ID_BROWSE, Kind::Button, PAD, second, half);
    // The file picker would load other programs' extensions.
    enable(p.window, ID_BROWSE, !elevated);
    let at = PAD + half + 8;
    p.button(t("ui.remove"), ID_REMOVE, Kind::Ghost, at, second, half);
    enable(p.window, ID_REMOVE, s.selected.is_some());

    let mut y = autostarts;
    if !elevated {
        let on = s.autostart && !s.admin;
        p.check(t("ui.autostart"), ID_AUTOSTART, on, PAD + 2, y);
        // Two starts at sign-in would race.
        enable(p.window, ID_AUTOSTART, !s.admin && !s.waiting);
        y += 32;
    }
    p.check(
        t("ui.autostart_admin"),
        ID_AUTOSTART_ADMIN,
        s.admin,
        PAD + 2,
        y,
    );
    enable(p.window, ID_AUTOSTART_ADMIN, !s.waiting);

    theme_and_language(s, p, footer);
    bottom_bar(s, p, height);
    links_corner(s, p);
    height
}

fn enable(window: HWND, id: u16, on: bool) {
    if let Some(control) = item(window, id) {
        // SAFETY: our own control.
        let _ = unsafe { EnableWindow(control, on) };
    }
}

/// The preset buttons and the two switches, on one line while they fit.
fn presets(s: &State, p: &Builder, item: &Item, x: i32, width: i32, mut y: i32) -> i32 {
    let mut at = x;
    let mut place = |w: i32| {
        if at > x && at + w > x + width {
            at = x;
            y += BUTTON + 6;
        }
        let from = at;
        at += w + 8;
        (from, y)
    };
    // The rest of the presets have a switch or a cache group of their own.
    for (n, preset) in s.topology.presets().iter().enumerate() {
        if !matches!(preset.id, PresetId::All | PresetId::ECores) {
            continue;
        }
        // Shorter than the report's name, to match the switch next to it.
        let text = match preset.id {
            PresetId::ECores => s.i18n.t("ui.e_cores").to_owned(),
            id => id.label(&s.i18n, s.i18n.t(s.topology.smt_key())),
        };
        let w = p.width(&text) + 28;
        let (left, top) = place(w);
        p.button(&text, ID_PRESET + n as u16, Kind::Button, left, top, w);
    }
    let cpus = &item.rule.cpus;
    for (filter, id, key, tip, icon) in [
        (
            Filter::NoECores,
            ID_NO_E,
            "ui.no_e",
            "ui.no_e_tip",
            Icon::NoECores,
        ),
        (
            Filter::NoSmt,
            ID_NO_SMT,
            "ui.no_smt",
            "ui.no_smt_tip",
            Icon::NoSmt,
        ),
    ] {
        if !filter.offered(&s.topology) {
            continue;
        }
        let smt = s.i18n.t(s.topology.smt_key());
        let text = &s.i18n.t_args(key, &[("smt", smt)]);
        let w = p.width(text) + 52;
        let (left, top) = place(w);
        let style = BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0 | WS_GROUP.0;
        let on = filter.is_on(&s.topology, cpus);
        let at = (left, top, w, BUTTON);
        p.toggle(text, id, Kind::Filter(icon), style, on, at);
        if let Some(control) = self::item(p.window, id) {
            tooltip(p.look, p.window, control, s.i18n.t(tip));
        }
        enable(p.window, id, filter.usable(&s.topology, cpus));
    }
    y + BUTTON + if p.compact { 8 } else { 14 }
}

/// Processor buttons, one column per core, in a box per L3 cache; the boxes
/// sit side by side while they fit.
fn cpu_grid(s: &State, p: &mut Builder, item: &Item, x: i32, width: i32, top: i32) -> i32 {
    const CELL: i32 = 40;
    const ROW: i32 = 44;
    let groups = editor::grid(&s.topology);
    let presets = s.topology.presets();
    let kinds = || groups.iter().flat_map(|g| &g.cores).filter_map(|c| c.kind);
    let hybrid = kinds().next().is_some();
    let low_power = kinds().any(|k| k == CoreType::LowPower);
    // "C14 LP-E" does not fit one line of a column.
    let caption = if low_power { 34 } else { 18 };
    let boxed = groups.len() > 1;
    let inset = if boxed { INSET } else { 0 };
    let per_line = ((width - 2 * inset + CORE_STEP - CELL) / CORE_STEP).max(1);
    let (mut left, mut y, mut line_height) = (x, top, 0);
    // Boxes on one line get the same height.
    let mut boxes: Vec<(i32, i32)> = Vec::new();
    let close = |p: &Builder, boxes: &mut Vec<(i32, i32)>, y: i32, h: i32| {
        for (at, w) in boxes.drain(..) {
            p.frame((at, y, w, h), Tone::Group);
        }
    };
    for group in &groups {
        let mut heading = match group.l3 {
            Some(n) => s.i18n.t_args(
                "ui.l3",
                &[
                    ("index", &n.to_string()),
                    ("size", &group.size_mb.to_string()),
                ],
            ),
            None if boxed => s.i18n.t("ui.l3_none").to_owned(),
            None => s.i18n.t("ui.l3_unknown").to_owned(),
        };
        if group.vcache {
            heading.push_str(" · 3D V-Cache");
        }
        // With several caches the heading selects the cores of its own.
        let preset = group.l3.filter(|_| boxed).and_then(|n| {
            presets
                .iter()
                .position(|preset| preset.id == PresetId::Llc(n))
        });
        let columns = (group.cores.len() as i32).min(per_line).max(1);
        let extra = if preset.is_some() { 24 } else { 4 };
        let content = (columns * CORE_STEP - (CORE_STEP - CELL)).max(p.width(&heading) + extra);
        let wide = content + 2 * inset;
        if left > x && left + wide > x + width {
            close(p, &mut boxes, y, line_height);
            left = x;
            y += line_height + GAP;
            line_height = 0;
        }
        let cores_left = left + inset;
        let head = y + inset;
        let mut core_top = head + 24;
        if let Some(n) = preset {
            let id = ID_PRESET + n as u16;
            p.button(&heading, id, Kind::Button, cores_left, head, content);
            if let Some(control) = self::item(p.window, id) {
                tooltip(p.look, p.window, control, s.i18n.t("ui.l3_tip"));
            }
            core_top = head + BUTTON + 6;
        } else {
            p.label(&heading, Kind::Text, (cores_left, head, content, 20));
        }
        for line in group.cores.chunks(per_line as usize) {
            let threads = line.iter().map(|c| c.lps.len()).max().unwrap_or(1) as i32;
            for (n, core) in line.iter().enumerate() {
                let cx = cores_left + n as i32 * CORE_STEP;
                let mut name = s
                    .i18n
                    .t_args("ui.core", &[("number", &core.number.to_string())]);
                if let Some(kind) = core.kind {
                    name.push(if low_power { '\n' } else { ' ' });
                    name.push_str(kind.mark());
                }
                p.label(&name, Kind::Caption, (cx, core_top, CELL, caption));
                for (thread, &lp) in core.lps.iter().enumerate() {
                    let id = ID_LP + lp as u16;
                    if thread > 0 {
                        let mark = s.i18n.t(s.topology.smt_key()).to_owned();
                        p.look.marks.borrow_mut().insert(id, mark);
                    }
                    let on = item.rule.cpus.contains(&lp);
                    let top = core_top + caption + 2 + thread as i32 * ROW;
                    let place = (cx, top, CELL, CELL);
                    let group = if thread == 0 { WS_GROUP.0 } else { 0 };
                    let style = BS_AUTOCHECKBOX as u32 | WS_TABSTOP.0 | group;
                    p.toggle(&lp.to_string(), id, Kind::Cpu, style, on, place);
                }
            }
            core_top += caption + 2 + threads * ROW + 2;
        }
        line_height = line_height.max(core_top - y + inset);
        if boxed {
            boxes.push((left, wide));
        }
        left += wide + if boxed { GAP } else { 28 };
    }
    close(p, &mut boxes, y, line_height);
    y += line_height + 4;

    let legend = match (hybrid, low_power) {
        (_, true) => "ui.legend_lpe",
        (true, false) => "ui.legend_hybrid",
        _ => "ui.legend",
    };
    if !p.compact {
        let smt = s.i18n.t(s.topology.smt_key());
        let legend = s.i18n.t_args(legend, &[("smt", smt)]);
        p.label(&legend, Kind::Dim, (x, y, width, 20));
        y += 24;
    }
    let cores = editor::physical_cores(&s.topology, &item.rule.cpus);
    let selected = if item.rule.cpus.is_empty() {
        s.i18n.t("ui.selected_none").to_owned()
    } else {
        s.i18n.t_args(
            "ui.selected",
            &[
                ("cpus", &topology::ranges(&item.rule.cpus)),
                ("cores", &cores.to_string()),
            ],
        )
    };
    p.label(&selected, Kind::Text, (x, y, width, 20));
    y += 20;
    // SECURITY.md 4.
    if cores < 2 && !item.rule.cpus.is_empty() {
        let text = s.i18n.t("ui.few_cores");
        let h = p.wrapped_height(text, width).clamp(20, 44);
        p.label(text, Kind::Warning, (x, y + 2, width, h));
        y += h + 2;
    }
    y
}

/// The theme button and the language list at the foot of the sidebar.
fn theme_and_language(s: &State, p: &mut Builder, y: i32) {
    let t = |key| s.i18n.t(key);
    let (_, key, icon) = THEMES[theme_index(&s.saved.settings.theme)];
    p.icon_button(t(key), ID_THEME, icon, PAD, y);

    // Takes no room; it names the list for screen readers.
    p.label(t("ui.language"), Kind::Text, (0, 0, 0, 0));
    let style = (CBS_DROPDOWNLIST | CBS_OWNERDRAWFIXED | CBS_HASSTRINGS) as u32
        | WS_VSCROLL.0
        | WS_TABSTOP.0
        | WS_GROUP.0;
    let x = PAD + SQUARE + 8;
    let place = (x, y, LEFT - SQUARE - 8, 300);
    let combo = p.control(w!("COMBOBOX"), "", style, ID_LANGUAGE, Kind::Text, place);
    let mut languages = vec![("auto", t("ui.language_auto"))];
    languages.extend(s.i18n.languages());
    p.look.lists.borrow_mut().insert(
        ID_LANGUAGE,
        languages.iter().map(|(_, name)| Row::line(name)).collect(),
    );
    for (_, name) in &languages {
        send_text(combo, CB_ADDSTRING, name);
    }
    let chosen = languages
        .iter()
        .position(|(code, _)| code.eq_ignore_ascii_case(&s.saved.settings.language))
        .unwrap_or(0);
    send(combo, CB_SETCURSEL, chosen, 0);
    // The closed box (-1) and the rows of the list.
    send(
        combo,
        CB_SETITEMHEIGHT,
        usize::MAX,
        p.look.px(SQUARE - 6) as isize,
    );
    send(combo, CB_SETITEMHEIGHT, 0, p.look.px(28) as isize);
    // SAFETY: our control; the callback is a plain function.
    let _ = unsafe { SetWindowSubclass(combo, Some(combo_proc), 1, 0) };
}

/// Unknown values mean "follow Windows".
fn theme_index(setting: &str) -> usize {
    THEMES.iter().position(|t| t.0 == setting).unwrap_or(0)
}

/// The corner button and, when open, the links next to it.
fn links_corner(s: &State, p: &Builder) {
    // A browser must not be started with administrator rights.
    let allowed = !app::mode().elevated();
    let y = 18;
    let mut x = p.total - MARGIN - SQUARE;
    if s.links_open && allowed {
        x -= 3 * (SQUARE + 8);
    }
    p.icon_button(s.i18n.t("ui.links"), ID_LINKS, Icon::Link, x, y);
    enable(p.window, ID_LINKS, allowed);
    if s.links_open && allowed {
        for (n, key, icon) in CORNER {
            x += SQUARE + 8;
            p.icon_button(s.i18n.t(key), ID_LINK + n, icon, x, y);
        }
    }
}

fn bottom_bar(s: &State, p: &mut Builder, height: i32) {
    let t = |key| s.i18n.t(key);
    let y = height - PAD - BUTTON - 1;
    // Placed from the right edge, created left to right (the Tab order).
    let mut right = p.total - MARGIN;
    let mut places = Vec::new();
    for (key, id, kind) in [
        ("ui.save", ID_SAVE, Kind::Primary),
        ("ui.close", ID_CANCEL, Kind::Button),
        ("ui.about", ID_ABOUT, Kind::Ghost),
    ] {
        let w = p.button_width(t(key));
        right -= w;
        places.push((key, id, kind, right, w));
        right -= 8;
    }
    for (key, id, kind, x, w) in places.into_iter().rev() {
        let button = p.button(t(key), id, kind, x, y, w);
        if id == ID_SAVE {
            let enabled = s.dirty() && !s.topology.multi_group();
            // SAFETY: our own control.
            let _ = unsafe { EnableWindow(button, enabled) };
        }
    }
}

fn filtered(s: &State) -> Vec<usize> {
    let wanted = s.filter.to_lowercase();
    s.programs
        .iter()
        .enumerate()
        .filter(|(_, (name, path))| {
            name.to_lowercase().contains(&wanted)
                || path
                    .as_deref()
                    .is_some_and(|p| p.to_lowercase().contains(&wanted))
        })
        .map(|(n, _)| n)
        .collect()
}

fn program_rows(s: &State) -> Vec<Row> {
    // Not a program: `shown` is empty, so it cannot be picked.
    if s.shown.is_empty() {
        return vec![Row {
            main: s.i18n.t("ui.pick_none").to_owned(),
            detail: String::new(),
            dim: true,
        }];
    }
    s.shown
        .iter()
        .filter_map(|&n| s.programs.get(n))
        .map(|(name, path)| Row {
            main: name.clone(),
            detail: path
                .clone()
                .unwrap_or_else(|| s.i18n.t("ui.path_unknown").to_owned()),
            dim: false,
        })
        .collect()
}

fn picker_page(s: &mut State, p: &mut Builder) -> i32 {
    s.shown = filtered(s);
    let t = |key| s.i18n.t(key);
    let height = MIN_HEIGHT;
    let w = WIDTH - 2 * MARGIN;
    p.label(t("ui.pick_title"), Kind::Title, (MARGIN, 20, w, 32));
    p.label(t("ui.pick_hint"), Kind::Dim, (MARGIN, 56, w, 20));
    p.frame((MARGIN, 88, w, 40), Tone::Field);
    let filter = p.control(
        w!("EDIT"),
        &s.filter,
        ES_AUTOHSCROLL as u32 | WS_TABSTOP.0,
        ID_FILTER,
        Kind::Text,
        (MARGIN + 14, 98, w - 28, 20),
    );
    let end = s.filter.encode_utf16().count();
    send(filter, EM_SETSEL, end, end as isize);
    let top = 140;
    let bottom = height - BAR;
    p.frame((MARGIN, top, w, bottom - top), Tone::Card);
    let place = (MARGIN + 4, top + 8, w - 8, bottom - top - 16);
    let list = p.list(ID_PROGRAMS, program_rows(s), 52, WS_TABSTOP.0, place);
    send(list, LB_SETCURSEL, 0, 0);
    let y = height - PAD - BUTTON - 1;
    let back = p.button_width(t("ui.back"));
    let add = p.button_width(t("ui.pick_add"));
    let x = WIDTH - MARGIN - back - 8 - add;
    p.button(t("ui.pick_add"), ID_PICK, Kind::Primary, x, y, add);
    p.button(t("ui.back"), ID_CANCEL, Kind::Button, x + add + 8, y, back);
    height
}

fn about_page(s: &State, p: &mut Builder) -> i32 {
    let t = |key| s.i18n.t(key);
    let height = MIN_HEIGHT;
    let (x, w) = (140, WIDTH - 280);
    p.look
        .logo
        .set(Some((p.look.px(x), p.look.px(64), p.look.px(80))));
    p.label(t("app.name"), Kind::Title, (x, 164, w, 32));
    p.label(t("app.tagline"), Kind::Text, (x, 200, w, 20));
    let version = s.i18n.t_args("ui.version", &[("version", VERSION)]);
    p.label(&version, Kind::Dim, (x, 224, w, 20));
    p.frame((x, 268, w, 108), Tone::Card);
    p.label(
        t("about.attribution"),
        Kind::Text,
        (x + 20, 286, w - 40, 22),
    );
    p.label(t("about.license"), Kind::Dim, (x + 20, 320, w - 40, 44));
    let mut at = x;
    for (n, (key, _)) in LINKS.iter().take(usize::from(LINK_RELEASES)).enumerate() {
        let width = p.button_width(t(key));
        let id = ID_LINK + n as u16;
        p.button(t(key), id, Kind::Link, at, 400, width);
        // A browser must not be started with administrator rights.
        enable(p.window, id, !app::mode().elevated());
        at += width + 8;
    }
    updates(s, p, x, w);
    let back = p.button_width(t("ui.back"));
    let x = WIDTH - MARGIN - back;
    p.button(
        t("ui.back"),
        ID_CANCEL,
        Kind::Button,
        x,
        height - PAD - BUTTON - 1,
        back,
    );
    height
}

/// The update check on the About page: off until asked for (SECURITY.md 6),
/// and absent from the administrator copy.
fn updates(s: &State, p: &mut Builder, x: i32, width: i32) {
    if app::mode().elevated() {
        return;
    }
    let t = |key| s.i18n.t(key);
    let on = s.saved.settings.check_updates;
    p.check(t("ui.update_auto"), ID_AUTO_UPDATE, on, x, 456);
    p.label(t("ui.update_hint"), Kind::Dim, (x, 484, width, 20));
    let wide = p.button_width(t("ui.update_now"));
    p.button(
        t("ui.update_now"),
        ID_CHECK_UPDATE,
        Kind::Button,
        x,
        516,
        wide,
    );
    enable(
        p.window,
        ID_CHECK_UPDATE,
        s.update != update::Status::Checking,
    );
    let text = match &s.update {
        update::Status::Unknown => return,
        update::Status::Checking => t("ui.update_checking").to_owned(),
        update::Status::Current => t("ui.update_current").to_owned(),
        update::Status::Failed => t("ui.update_failed").to_owned(),
        update::Status::Newer(version) => {
            let (key, _) = LINKS[usize::from(LINK_RELEASES)];
            let id = ID_LINK + LINK_RELEASES;
            let w = p.button_width(t(key));
            p.button(t(key), id, Kind::Link, x, 556, w);
            s.i18n.t_args("ui.update_newer", &[("version", version)])
        }
    };
    let left = x + wide + 16;
    p.label(&text, Kind::Text, (left, 523, width - wide - 16, 20));
}

// ---------------------------------------------------------------- actions

fn statuses(s: &State) -> Vec<String> {
    let none = || vec![s.i18n.t("ui.no_instances").to_owned()];
    let Some(control) = &s.host.control else {
        return none();
    };
    if control.paused() {
        return vec![s.i18n.t("ui.paused").to_owned()];
    }
    let Some(item) = s.selected.and_then(|n| s.items.get(n)) else {
        return Vec::new();
    };
    let wanted = crate::safety::normalize_exe(&item.rule.exe);
    let lines: Vec<String> = control
        .live()
        .into_iter()
        .filter(|l| crate::safety::normalize_exe(&l.exe) == wanted)
        .map(|l| status_line(&s.i18n, &l))
        .collect();
    if lines.is_empty() { none() } else { lines }
}

fn status_line(i18n: &I18n, live: &Live) -> String {
    let status = match &live.state {
        LiveState::Status(outcome) => outcome.status(i18n),
        LiveState::Fighting => i18n.t("status.fighting").to_owned(),
        LiveState::Restored => i18n.t("status.restored").to_owned(),
    };
    i18n.t_args(
        "ui.instance",
        &[("pid", &live.pid.to_string()), ("status", &status)],
    )
}

fn refresh_statuses() {
    with_state(|s| {
        if s.page != Page::Rules {
            return;
        }
        let fresh = statuses(s);
        if fresh == s.statuses {
            return;
        }
        s.statuses = fresh;
        let (Some(look), Some(list)) = (look(), item(s.window, ID_STATUS)) else {
            return;
        };
        let rows = s.statuses.iter().map(|l| Row::line(l)).collect();
        fill_list(&look, list, ID_STATUS, rows);
        invalidate(list);
    });
}

fn add_program(s: &mut State, name: &str, path: Option<&str>) {
    s.page = Page::Rules;
    if let Some(problem) = editor::refused(name, path, &s.windows_dir) {
        let text = s.i18n.t_args(
            "ui.refused",
            &[("exe", name), ("problem", s.i18n.t(problem.key()))],
        );
        s.message = Some((text, true));
        return;
    }
    let all: Vec<u32> = s.topology.cpus.iter().map(|c| c.index).collect();
    s.selected = Some(editor::add(&mut s.items, name, path, &all));
    s.message = None;
    s.statuses = statuses(s);
}

fn save(s: &mut State) {
    let rules = editor::rules(&s.items);
    let processors: Vec<(u32, u32)> = s
        .topology
        .cpus
        .iter()
        .map(|c| (c.index, c.cpu_set_id))
        .collect();
    // The same checks as the watcher's (SECURITY.md 3 and 4).
    let (_, errors) = RuleSet::compile(&rules, &processors, &s.windows_dir);
    if s.windows_dir.is_empty() || !errors.is_empty() {
        let mut lines: Vec<String> = errors
            .iter()
            .map(|e| app::rule_error_line(&s.i18n, e))
            .collect();
        if s.windows_dir.is_empty() {
            lines.push(s.i18n.t_args("error.topology", &[("code", "windir")]));
        }
        s.selected = errors.first().map(|e| e.number - 1).or(s.selected);
        s.message = Some((lines.join("\n"), true));
        return;
    }
    let mut config = s.saved.clone();
    config.rules = rules;
    s.message = Some(match app::save_config(&config) {
        Ok(()) => {
            s.saved = config;
            s.broken = false;
            post(s.host.tray, s.host.reload);
            (s.i18n.t("ui.saved").to_owned(), false)
        }
        Err(detail) => (
            s.i18n.t_args("ui.save_failed", &[("detail", &detail)]),
            true,
        ),
    });
}

/// Language and theme take effect at once; unsaved rules stay unsaved.
fn save_settings(s: &mut State) {
    // A damaged file is only replaced by an explicit "Save".
    if s.broken {
        return;
    }
    match app::save_config(&s.saved) {
        Ok(()) => post(s.host.tray, s.host.reload),
        Err(detail) => {
            let text = s.i18n.t_args("ui.save_failed", &[("detail", &detail)]);
            s.message = Some((text, true));
        }
    }
}

/// `affix --browse <window>`: the Windows file picker in a process of its own,
/// because the shell libraries it loads would stay in the tray's memory.
/// Prints the chosen path. Returns the exit code.
pub fn browse_process(owner: Option<&str>) -> i32 {
    use std::io::Write as _;

    let owner = owner.and_then(|v| v.parse::<isize>().ok()).unwrap_or(0);
    let setting = app::load_config().map_or_else(|_| "auto".into(), |l| l.config.settings.language);
    let i18n = app::language(&setting).0;
    let picked = browse(
        HWND(owner as *mut _),
        i18n.t("ui.browse_title"),
        i18n.t("ui.browse_filter"),
    );
    match picked {
        Some(path) => i32::from(write!(std::io::stdout(), "{path}").is_err()),
        None => 1,
    }
}

/// Runs the picker without blocking this thread (the picker disables our
/// window from the other process); the answer arrives as `WM_BROWSED`.
fn start_browse(window: HWND) -> std::io::Result<()> {
    use std::process::{Command, Stdio};

    // Disabled button or not: never from the administrator copy.
    if app::mode().elevated() {
        return Ok(());
    }
    if BROWSING.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let raw = window.0 as isize;
    let child = std::env::current_exe().and_then(|exe| {
        Command::new(exe)
            .args(["--browse", &raw.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
    });
    let child = child.inspect_err(|_| BROWSING.store(false, Ordering::SeqCst))?;
    // SAFETY: no pointers. Failure only means no focus change.
    let _ = unsafe { AllowSetForegroundWindow(child.id()) };
    std::thread::Builder::new()
        .name("browse".into())
        .spawn(move || {
            let path = child
                .wait_with_output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| String::from_utf8(o.stdout).ok());
            *BROWSED.lock().unwrap_or_else(PoisonError::into_inner) = path;
            BROWSING.store(false, Ordering::SeqCst);
            // Harmless if the window is gone by now.
            post(HWND(raw as *mut _), WM_BROWSED);
        })
        .map(|_| ())
        .inspect_err(|_| BROWSING.store(false, Ordering::SeqCst))
}

/// The Windows file picker; runs its own message loop.
fn browse(window: HWND, title: &str, filter: &str) -> Option<String> {
    let mut file = vec![0u16; 32_768];
    let title = wide(title);
    let filter: Vec<u16> = format!("{filter}\0*.exe\0\0").encode_utf16().collect();
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: window,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_EXPLORER
            | OFN_FILEMUSTEXIST
            | OFN_HIDEREADONLY
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT,
        ..Default::default()
    };
    // SAFETY: every buffer outlives the call and their lengths are right.
    if !unsafe { GetOpenFileNameW(&mut dialog) }.as_bool() {
        return None;
    }
    let len = file.iter().position(|&c| c == 0)?;
    Some(String::from_utf16_lossy(&file[..len]))
}

fn open_link(window: HWND, url: &str) {
    if app::mode().elevated() {
        return;
    }
    let url = wide(url);
    // SAFETY: NUL-terminated strings; opens the default browser.
    unsafe {
        ShellExecuteW(
            Some(window),
            w!("open"),
            PCWSTR(url.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// The "Start with Windows" switch.
fn toggle_autostart(s: &mut State, on: bool) {
    s.message = Some(match autostart::set_run(on) {
        Ok(()) if on => (s.i18n.t("ui.autostart_on").to_owned(), false),
        Ok(()) => (s.i18n.t("ui.autostart_off").to_owned(), false),
        Err(detail) => autostart_error(s, &detail),
    });
    s.autostart = autostart::run_enabled();
}

fn autostart_error(s: &State, detail: &str) -> (String, bool) {
    let text = s.i18n.t_args("ui.autostart_failed", &[("detail", detail)]);
    (text, true)
}

/// The administrator switch: a UAC helper does the work (SECURITY.md 8).
fn toggle_admin(s: &mut State, on: bool) {
    // The administrator copy is already elevated and removes itself directly.
    if app::mode().elevated() {
        s.message = Some(match autostart::remove() {
            Ok(()) => {
                s.admin = false;
                (s.i18n.t("ui.admin_off").to_owned(), false)
            }
            Err(detail) => autostart_error(s, &detail),
        });
        return;
    }
    let parameters = if on {
        let user = autostart::user_name();
        let config = app::config_file().and_then(|f| f.into_os_string().into_string().ok());
        // Windows paths and account names cannot hold a quote.
        let (Some(user), Some(config)) = (user, config) else {
            s.message = Some(autostart_error(s, "GetUserNameExW"));
            return;
        };
        format!("--elevated-install \"{user}\" \"{config}\"")
    } else {
        "--elevated-remove".into()
    };
    let raw = s.window.0 as isize;
    let started = std::thread::Builder::new()
        .name("autostart".into())
        .spawn(move || {
            let result = match autostart::run_elevated(raw, &parameters) {
                Ok(code) if code == elevated::DONE as u32 && on => AUTOSTART_ON,
                Ok(code) if code == elevated::DONE as u32 => AUTOSTART_OFF,
                // Cancelled, or the helper already said what went wrong.
                _ => AUTOSTART_UNCHANGED,
            };
            // SAFETY: a message without pointers; harmless if the window is gone.
            let _ = unsafe {
                PostMessageW(
                    Some(HWND(raw as *mut _)),
                    WM_AUTOSTART,
                    WPARAM(result),
                    LPARAM(0),
                )
            };
        });
    match started {
        Ok(_) => {
            s.waiting = true;
            s.message = Some((s.i18n.t("ui.admin_waiting").to_owned(), false));
        }
        Err(e) => s.message = Some(autostart_error(s, &e.to_string())),
    }
}

fn autostart_finished(s: &mut State, result: usize) {
    s.waiting = false;
    s.admin = autostart::elevated_enabled();
    s.message = None;
    if result == AUTOSTART_ON {
        // The task replaces the ordinary autostart.
        let _ = autostart::set_run(false);
        s.message = Some((s.i18n.t("ui.admin_on").to_owned(), false));
    } else if result == AUTOSTART_OFF {
        s.message = Some((s.i18n.t("ui.admin_off").to_owned(), false));
    }
    s.autostart = autostart::run_enabled();
}

fn command(window: HWND, id: u16, code: u32) {
    let mut destroy = false;
    let rebuild = with_state(|s| {
        // Labels send STN_ and lists LBN_ notifications; only clicks disarm.
        if id != ID_CANCEL && code == BN_CLICKED {
            s.discard_armed = false;
        }
        match (id, code) {
            (ID_RULES, LBN_SELCHANGE) => {
                let n = item(window, ID_RULES).map_or(-1, |l| send(l, LB_GETCURSEL, 0, 0));
                s.selected = usize::try_from(n).ok().filter(|&n| n < s.items.len());
                s.message = None;
                s.statuses = statuses(s);
                true
            }
            (ID_FILTER, EN_CHANGE) => {
                s.filter = item(window, ID_FILTER).map_or_else(String::new, window_text);
                s.shown = filtered(s);
                if let (Some(look), Some(list)) = (look(), item(window, ID_PROGRAMS)) {
                    fill_list(&look, list, ID_PROGRAMS, program_rows(s));
                    send(list, LB_SETCURSEL, 0, 0);
                    invalidate(list);
                }
                false
            }
            (ID_FILTER, EN_SETFOCUS | EN_KILLFOCUS) => {
                invalidate(window);
                false
            }
            (ID_PROGRAMS, LBN_DBLCLK) | (ID_PICK, BN_CLICKED) => pick(s),
            // Enter on the picker.
            (ID_SAVE, BN_CLICKED) if s.page == Page::Picker => pick(s),
            // Enter reaches here even while the button is disabled.
            (ID_SAVE, BN_CLICKED) if s.page == Page::Rules => {
                if !s.dirty() || s.topology.multi_group() {
                    return false;
                }
                save(s);
                true
            }
            (ID_CANCEL, BN_CLICKED) => {
                if s.page != Page::Rules {
                    s.page = Page::Rules;
                    s.programs = Vec::new();
                    true
                } else if editor::rules(&s.items) != s.saved.rules && !s.discard_armed {
                    s.discard_armed = true;
                    s.message = Some((s.i18n.t("ui.unsaved").to_owned(), true));
                    true
                } else {
                    destroy = true;
                    false
                }
            }
            (ID_BROWSE, BN_CLICKED) => match start_browse(window) {
                Ok(()) => false,
                Err(e) => {
                    let detail = e.to_string();
                    let text = s.i18n.t_args("ui.browse_failed", &[("detail", &detail)]);
                    s.message = Some((text, true));
                    true
                }
            },
            (ID_ADD_RUNNING, BN_CLICKED) => {
                s.programs = process::programs(&s.windows_dir);
                s.filter.clear();
                s.page = Page::Picker;
                true
            }
            (ID_AUTOSTART | ID_AUTOSTART_ADMIN, BN_CLICKED) => {
                let on = item(window, id).is_some_and(|c| send(c, BM_GETCHECK, 0, 0) == 1);
                if id == ID_AUTOSTART {
                    toggle_autostart(s, on);
                } else {
                    toggle_admin(s, on);
                }
                true
            }
            (ID_REMOVE, BN_CLICKED) => {
                if let Some(n) = s.selected.filter(|&n| n < s.items.len()) {
                    s.items.remove(n);
                    s.selected = (!s.items.is_empty()).then(|| n.min(s.items.len() - 1));
                    s.message = None;
                    s.statuses = statuses(s);
                }
                true
            }
            (ID_ABOUT, BN_CLICKED) => {
                s.page = Page::About;
                true
            }
            (ID_LANGUAGE, CBN_SELCHANGE) => {
                let n = item(window, ID_LANGUAGE).map_or(0, |c| send(c, CB_GETCURSEL, 0, 0));
                // Row 0 is "Automatic".
                let code = usize::try_from(n - 1)
                    .ok()
                    .and_then(|n| s.i18n.languages().get(n).map(|l| l.0.to_owned()))
                    .unwrap_or_else(|| "auto".into());
                s.i18n = app::language(&code).0;
                s.saved.settings.language = code;
                s.message = None;
                s.statuses = statuses(s);
                save_settings(s);
                true
            }
            (ID_THEME, BN_CLICKED) => {
                let next = (theme_index(&s.saved.settings.theme) + 1) % THEMES.len();
                s.saved.settings.theme = THEMES[next].0.into();
                save_settings(s);
                post(window, WM_RETHEME);
                false
            }
            (ID_AUTO_UPDATE, BN_CLICKED) => {
                s.saved.settings.check_updates =
                    item(window, id).is_some_and(|c| send(c, BM_GETCHECK, 0, 0) == 1);
                save_settings(s);
                true
            }
            (ID_CHECK_UPDATE, BN_CLICKED) => {
                update::check(None);
                s.update = update::status();
                true
            }
            (ID_LINKS, BN_CLICKED) => {
                s.links_open = !s.links_open;
                true
            }
            (id, BN_CLICKED) if (ID_LINK..ID_LINK + LINKS.len() as u16).contains(&id) => {
                open_link(window, LINKS[usize::from(id - ID_LINK)].1);
                false
            }
            (id, BN_CLICKED) => edit(s, window, id),
            _ => false,
        }
    });
    if destroy {
        // SAFETY: our own window; the state is no longer borrowed.
        let _ = unsafe { DestroyWindow(window) };
    } else if rebuild == Some(true) {
        // Not now: the control that sent this would be destroyed.
        post(window, WM_REBUILD);
    }
}

fn pick(s: &mut State) -> bool {
    let n = item(s.window, ID_PROGRAMS).map_or(-1, |l| send(l, LB_GETCURSEL, 0, 0));
    let chosen = usize::try_from(n)
        .ok()
        .and_then(|n| s.shown.get(n))
        .and_then(|&n| s.programs.get(n))
        .cloned();
    let Some((name, path)) = chosen else {
        return false;
    };
    add_program(s, &name, path.as_deref());
    s.programs = Vec::new();
    true
}

/// Controls that change the selected rule.
fn edit(s: &mut State, window: HWND, id: u16) -> bool {
    let checked = item(window, id).is_some_and(|c| send(c, BM_GETCHECK, 0, 0) == 1);
    let presets = s.topology.presets();
    let Some(rule) = s.selected.and_then(|n| s.items.get_mut(n)) else {
        return false;
    };
    match id {
        ID_ENABLED => rule.rule.enabled = checked,
        ID_BIND_PATH => rule.bind_path(checked),
        ID_NO_E => Filter::NoECores.set(&s.topology, &mut rule.rule.cpus, checked),
        ID_NO_SMT => Filter::NoSmt.set(&s.topology, &mut rule.rule.cpus, checked),
        ID_CPU_SETS => rule.rule.mode = Mode::CpuSets,
        ID_AFFINITY => rule.rule.mode = Mode::Affinity,
        id if (ID_PRESET..ID_LP).contains(&id) => match presets.get(usize::from(id - ID_PRESET)) {
            Some(preset) => rule.rule.cpus = preset.cpus.clone(),
            None => return false,
        },
        id if (ID_LP..ID_LP + 64).contains(&id) => rule.toggle(u32::from(id - ID_LP)),
        _ => return false,
    }
    s.message = None;
    true
}

// ---------------------------------------------------------------- drawing

/// `0x00RRGGBB`, as the pixel buffer wants it.
pub(crate) fn pixel(color: COLORREF) -> u32 {
    let v = color.0;
    ((v & 0xFF) << 16) | (v & 0xFF00) | ((v >> 16) & 0xFF)
}

fn area(rect: &RECT) -> Area {
    Area::new(
        rect.left as f32,
        rect.top as f32,
        rect.right as f32,
        rect.bottom as f32,
    )
}

/// Draws `rect` off screen and copies it to `dc` in one step: `shapes` fills
/// the pixels, then `words` writes on them. Both work from (0, 0).
pub(crate) fn buffered(
    dc: HDC,
    rect: &RECT,
    shapes: impl FnOnce(&mut Canvas, Area),
    words: impl FnOnce(HDC, RECT),
) {
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    if w <= 0 || h <= 0 {
        return;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // Negative: the first row is the top one.
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: a complete header; `bits` is writable.
    let Ok(bitmap) =
        (unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) })
    else {
        return;
    };
    let len = w as usize * h as usize;
    if !bits.is_null() {
        // SAFETY: a new 32-bit section holds exactly w × h pixels and lives
        // until `bitmap` is deleted below; GDI has not drawn on it yet.
        let pixels = unsafe { std::slice::from_raw_parts_mut(bits.cast::<u32>(), len) };
        let local = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        if let Some(mut canvas) = Canvas::new(pixels, w as usize, h as usize) {
            shapes(&mut canvas, area(&local));
        }
        // SAFETY: a memory DC created, used and deleted here.
        unsafe {
            let memory = CreateCompatibleDC(Some(dc));
            let old = SelectObject(memory, bitmap.into());
            words(memory, local);
            let _ = BitBlt(dc, rect.left, rect.top, w, h, Some(memory), 0, 0, SRCCOPY);
            SelectObject(memory, old);
            let _ = DeleteDC(memory);
        }
    }
    // SAFETY: no longer selected anywhere.
    let _ = unsafe { DeleteObject(bitmap.into()) };
}

pub(crate) fn text(
    dc: HDC,
    value: &str,
    mut rect: RECT,
    font: HFONT,
    color: COLORREF,
    flags: DRAW_TEXT_FORMAT,
) {
    let mut value: Vec<u16> = value.encode_utf16().collect();
    // SAFETY: a valid DC; the buffer is not modified without DT_MODIFYSTRING.
    unsafe {
        let old = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, color);
        DrawTextW(dc, &mut value, &mut rect, flags | DT_NOPREFIX);
        SelectObject(dc, old);
    }
}

fn draw_button(look: &Look, draw: &NMCUSTOMDRAW) {
    let c = &look.palette;
    let control = draw.hdr.hwndFrom;
    let id = u16::try_from(draw.hdr.idFrom).unwrap_or(0);
    let kind = look
        .kinds
        .borrow()
        .get(&id)
        .copied()
        .unwrap_or(Kind::Button);
    let has = |flag: windows::Win32::UI::Controls::NMCUSTOMDRAW_DRAW_STATE_FLAGS| {
        draw.uItemState.0 & flag.0 != 0
    };
    let (hot, down, off) = (has(CDIS_HOT), has(CDIS_SELECTED), has(CDIS_DISABLED));
    let focus = has(CDIS_FOCUS) && has(CDIS_SHOWKEYBOARDCUES);
    let on = send(control, BM_GETCHECK, 0, 0) == 1;
    let label = window_text(control);
    let behind = look.behind(id);
    let mark = look.marks.borrow().get(&id).cloned().unwrap_or_default();
    let px = |v: i32| look.px(v) as f32;
    let line = look.px(1).max(1) as f32;
    let ring = px(2).max(2.0);

    // The state of a plain, filled button.
    let rest = |idle: COLORREF| match (off, down, hot) {
        (true, ..) => idle,
        (_, true, _) => c.pressed,
        (_, _, true) => c.hover,
        _ => idle,
    };
    let stays = matches!(kind, Kind::Cpu | Kind::Filter(_));
    let accent = !off && (kind == Kind::Primary || (on && stays));
    let (back, fore) = if accent {
        let back = if hot || down {
            c.accent_hover
        } else {
            c.accent
        };
        (back, c.on_accent)
    } else {
        let idle = match kind {
            Kind::Ghost => behind,
            Kind::Icon(_) => c.surface,
            _ => c.control,
        };
        let fore = match (off, kind) {
            (true, _) => c.dim,
            (_, Kind::Link) => c.accent,
            _ => c.text,
        };
        (rest(idle), fore)
    };

    let shapes = |canvas: &mut Canvas, all: Area| {
        canvas.clear(pixel(behind));
        match kind {
            Kind::Check => {
                // A switch: a pill with a knob on the side that says on or off.
                let (width, height) = (px(36), px(20));
                let top = ((all.bottom - height) / 2.0).floor();
                let track = Area::new(0.0, top, width, top + height);
                let knob = height / 2.0 - px(4);
                let middle = top + height / 2.0;
                let radius = height / 2.0;
                if on {
                    let fill = match (off, hot) {
                        (true, _) => c.dim,
                        (_, true) => c.accent_hover,
                        _ => c.accent,
                    };
                    canvas.fill(track, radius, pixel(fill));
                    let at = (width - height / 2.0, middle);
                    canvas.disc(at, knob + px(1), pixel(c.on_accent));
                } else {
                    let fill = if hot && !off { c.hover } else { c.control };
                    canvas.fill(track, radius, pixel(fill));
                    canvas.outline(track, radius, line, pixel(c.dim));
                    canvas.disc((height / 2.0, middle), knob, pixel(c.dim));
                }
                if focus {
                    canvas.outline(track, radius, ring, pixel(c.text));
                }
                return;
            }
            Kind::Segment { first, last } => {
                // One rounded track across all segments.
                let radius = px(10);
                let track = Area::new(
                    if first { 0.0 } else { -radius },
                    0.0,
                    if last { all.right } else { all.right + radius },
                    all.bottom,
                );
                canvas.fill(track, radius, pixel(c.control));
                if c.contrast {
                    canvas.outline(track, radius, line, pixel(c.border));
                }
                let pill = all.inset(px(3));
                if on {
                    let fill = if c.contrast {
                        c.selected
                    } else if c.dark {
                        c.pressed
                    } else {
                        c.surface
                    };
                    canvas.fill(pill, px(8), pixel(fill));
                } else if hot || down {
                    canvas.fill(pill, px(8), pixel(rest(c.control)));
                }
            }
            Kind::Cpu => {
                canvas.fill(all, px(9), pixel(back));
                if c.contrast {
                    canvas.outline(all, px(9), line, pixel(c.border));
                }
            }
            Kind::Filter(icon) => {
                canvas.fill(all, px(9), pixel(back));
                // On is also marked by shape: no border.
                if !accent {
                    canvas.outline(all, px(9), line, pixel(c.border));
                }
                let middle = all.bottom / 2.0;
                let at = Area::new(px(10), middle - px(9), px(28), middle + px(9));
                canvas.icon(icon, at, pixel(fore));
            }
            Kind::Icon(icon) => {
                canvas.fill(all, px(10), pixel(back));
                canvas.outline(all, px(10), line, pixel(c.border));
                canvas.icon(icon, all.inset(px(8)), pixel(fore));
            }
            _ => {
                // Disabled: an empty outline, clearly not something to press.
                let empty = off && kind != Kind::Ghost;
                canvas.fill(all, px(9), pixel(if empty { behind } else { back }));
                if c.contrast || empty {
                    canvas.outline(all, px(9), line, pixel(c.border));
                }
            }
        }
        if focus {
            let (target, color) = (all.inset(px(1)), if accent { c.text } else { c.accent });
            canvas.outline(target, px(8), ring, pixel(color));
        }
    };

    let words = |dc: HDC, all: RECT| {
        let center = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
        match kind {
            Kind::Icon(_) => {}
            Kind::Check => {
                let rect = RECT {
                    left: look.px(46),
                    ..all
                };
                let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE;
                let color = if off { c.dim } else { c.text };
                text(dc, &label, rect, look.fonts.normal, color, flags);
            }
            Kind::Segment { .. } => {
                let (font, color) = match (on, c.contrast) {
                    (true, true) => (look.fonts.bold, c.on_selected),
                    (true, false) => (look.fonts.bold, c.text),
                    _ => (look.fonts.normal, c.dim),
                };
                text(dc, &label, all, font, color, center);
            }
            Kind::Cpu if !mark.is_empty() => {
                let middle = all.bottom * 3 / 5;
                let upper = RECT {
                    top: look.px(2),
                    bottom: middle,
                    ..all
                };
                let lower = RECT {
                    top: middle - look.px(2),
                    bottom: all.bottom - look.px(2),
                    ..all
                };
                let small = if on && !off { fore } else { c.dim };
                text(dc, &label, upper, look.fonts.bold, fore, center);
                text(dc, &mark, lower, look.fonts.small, small, center);
            }
            Kind::Filter(_) => {
                let rect = RECT {
                    left: look.px(34),
                    ..all
                };
                let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE;
                text(dc, &label, rect, look.fonts.normal, fore, flags);
            }
            Kind::Cpu | Kind::Primary => {
                text(dc, &label, all, look.fonts.bold, fore, center);
            }
            _ => text(dc, &label, all, look.fonts.normal, fore, center),
        }
    };
    buffered(draw.hdc, &draw.rc, shapes, words);
}

/// A row of a list box or of the language combo box.
fn draw_row(look: &Look, draw: &DRAWITEMSTRUCT) {
    let c = &look.palette;
    let id = u16::try_from(draw.CtlID).unwrap_or(0);
    let selected = draw.itemState.0 & ODS_SELECTED.0 != 0 && id != ID_STATUS;
    let (dc, rect) = (draw.hDC, draw.rcItem);
    let behind = if id == ID_LANGUAGE {
        c.surface
    } else {
        look.behind(id)
    };
    let lists = look.lists.borrow();
    let row = lists
        .get(&id)
        .and_then(|rows| rows.get(draw.itemID as usize));
    let px = |v: i32| look.px(v) as f32;
    let shapes = |canvas: &mut Canvas, all: Area| {
        canvas.clear(pixel(behind));
        if selected && row.is_some() {
            let pill = Area::new(px(4), px(2), all.right - px(4), all.bottom - px(2));
            canvas.fill(pill, px(9), pixel(c.selected));
            // Marked by shape too, not only by colour.
            let middle = all.bottom / 2.0;
            let bar = Area::new(px(7), middle - px(9), px(10), middle + px(9));
            let color = if c.contrast { c.on_selected } else { c.accent };
            canvas.fill(bar, px(2), pixel(color));
        }
    };
    let words = |dc: HDC, all: RECT| {
        let Some(row) = row else { return };
        let inner = RECT {
            left: look.px(18),
            right: all.right - look.px(10),
            ..all
        };
        let single = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
        let (main, detail) = match (selected && c.contrast, row.dim) {
            (true, _) => (c.on_selected, c.on_selected),
            (false, true) => (c.dim, c.dim),
            (false, false) => (c.text, c.dim),
        };
        if row.detail.is_empty() {
            text(dc, &row.main, inner, look.fonts.normal, main, single);
            return;
        }
        let middle = all.bottom / 2;
        let upper = RECT {
            top: look.px(6),
            bottom: middle + look.px(1),
            ..inner
        };
        let lower = RECT {
            top: middle,
            bottom: all.bottom - look.px(6),
            ..inner
        };
        text(dc, &row.main, upper, look.fonts.bold, main, single);
        let trim = if id == ID_PROGRAMS {
            DT_PATH_ELLIPSIS
        } else {
            DT_END_ELLIPSIS
        };
        let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | trim;
        text(dc, &row.detail, lower, look.fonts.normal, detail, flags);
    };
    buffered(dc, &rect, shapes, words);
}

/// The closed combo box, which Windows cannot draw dark by documented means.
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
        let c = &look.palette;
        let mut paint = PAINTSTRUCT::default();
        // SAFETY: inside WM_PAINT of this window.
        let dc = unsafe { BeginPaint(combo, &mut paint) };
        let mut rect = RECT::default();
        // SAFETY: `rect` is writable.
        let _ = unsafe { GetClientRect(combo, &mut rect) };
        // SAFETY: no pointers.
        let focused = unsafe { GetFocus() } == combo;
        let behind = look.behind(ID_LANGUAGE);
        let fill = if HOVER.with(Cell::get) {
            c.hover
        } else {
            c.control
        };
        let n = send(combo, CB_GETCURSEL, 0, 0);
        let name = look
            .lists
            .borrow()
            .get(&ID_LANGUAGE)
            .and_then(|rows| usize::try_from(n).ok().and_then(|n| rows.get(n)))
            .map_or_else(String::new, |r| r.main.clone());
        // "Automatic" alone would not say what is automatic.
        let caption = with_state(|s| s.i18n.t("ui.language").to_owned()).unwrap_or_default();
        let name = if n == 0 && !caption.is_empty() {
            format!("{caption}: {name}")
        } else {
            name
        };
        let px = |v: i32| look.px(v) as f32;
        let shapes = |canvas: &mut Canvas, all: Area| {
            canvas.clear(pixel(behind));
            canvas.fill(all, px(10), pixel(fill));
            if c.contrast {
                canvas.outline(all, px(10), px(1), pixel(c.border));
            }
            if focused {
                canvas.outline(all, px(10), px(2), pixel(c.accent));
            }
            let (x, y) = (all.right - px(16), all.bottom / 2.0);
            let chevron = [
                (x - px(4), y - px(2)),
                (x, y + px(2)),
                (x + px(4), y - px(2)),
            ];
            canvas.line(&chevron, px(1).max(1.0) * 1.4, pixel(c.dim));
        };
        let words = |dc: HDC, all: RECT| {
            let rect = RECT {
                left: look.px(12),
                right: all.right - look.px(28),
                ..all
            };
            let flags = DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS;
            text(dc, &name, rect, look.fonts.normal, c.text, flags);
        };
        buffered(dc, &rect, shapes, words);
        // SAFETY: matches BeginPaint.
        let _ = unsafe { EndPaint(combo, &paint) };
        return LRESULT(0);
    }
    // SAFETY: the arguments are passed on unchanged.
    unsafe { DefSubclassProc(combo, message, w, l) }
}

fn control_colors(look: &Look, dc: HDC, control: HWND) -> LRESULT {
    let c = &look.palette;
    // SAFETY: a window handle from the message.
    let id = u16::try_from(unsafe { GetDlgCtrlID(control) }).unwrap_or(0);
    let color = match look.kinds.borrow().get(&id) {
        Some(Kind::Dim | Kind::Heading | Kind::Caption) => c.dim,
        Some(Kind::Warning) => c.warning,
        Some(Kind::Error) => c.error,
        _ => c.text,
    };
    // The open language list is a window of its own, without an ID of ours.
    let back = if id == 0 { c.surface } else { look.behind(id) };
    let brush = if back == c.surface {
        look.surface_brush
    } else if back == c.control {
        look.control_brush
    } else {
        look.window_brush
    };
    // SAFETY: the DC of the message.
    unsafe {
        SetTextColor(dc, color);
        SetBkColor(dc, back);
    }
    LRESULT(brush.0 as isize)
}

fn background(look: &Look, window: HWND, dc: HDC) {
    let mut rect = RECT::default();
    // SAFETY: `rect` is writable.
    let _ = unsafe { GetClientRect(window, &mut rect) };
    let c = &look.palette;
    // SAFETY: no pointers.
    let focused = unsafe { GetDlgCtrlID(GetFocus()) };
    let px = |v: i32| look.px(v) as f32;
    let line = px(1).max(1.0);
    let shapes = |canvas: &mut Canvas, _: Area| {
        canvas.clear(pixel(c.window));
        for (frame, tone) in look.frames.borrow().iter() {
            let frame = area(frame);
            match tone {
                Tone::Sidebar => {
                    canvas.fill(frame, 0.0, pixel(c.surface));
                    let edge = Area::new(frame.right - line, 0.0, frame.right, frame.bottom);
                    canvas.fill(edge, 0.0, pixel(c.border));
                }
                Tone::Group => canvas.outline(frame, px(10), line, pixel(c.border)),
                Tone::Card | Tone::Field => {
                    let radius = px(if *tone == Tone::Card { 14 } else { 10 });
                    canvas.fill(frame, radius, pixel(c.surface));
                    if *tone == Tone::Field && focused == i32::from(ID_FILTER) {
                        canvas.outline(frame, radius, px(2), pixel(c.accent));
                    } else {
                        canvas.outline(frame, radius, line, pixel(c.border));
                    }
                }
            }
        }
    };
    let logo = |dc: HDC, _: RECT| {
        let Some((x, y, side)) = look.logo.get() else {
            return;
        };
        // SAFETY: the handle of the running program.
        let Ok(instance) = (unsafe { GetModuleHandleW(None) }) else {
            return;
        };
        // SAFETY: an integer resource ID passed as a pointer. The icon is
        // destroyed after drawing.
        unsafe {
            if let Ok(icon) = LoadImageW(
                Some(instance.into()),
                PCWSTR(ICON_RESOURCE as *const u16),
                IMAGE_ICON,
                side,
                side,
                LR_DEFAULTCOLOR,
            ) {
                let icon = HICON(icon.0);
                let _ = DrawIconEx(dc, x, y, icon, side, side, 0, None, DI_NORMAL);
                let _ = DestroyIcon(icon);
            }
        }
    };
    buffered(dc, &rect, shapes, logo);
}

// ---------------------------------------------------------------- messages

fn closed() {
    WINDOW.with(|w| w.set(0));
    // Owned by the window: already destroyed with it.
    TOOLTIP.with(|t| t.set(0));
    HOVER.with(|h| h.set(false));
    let state = STATE.with(|s| s.try_borrow_mut().ok().and_then(|mut s| s.take()));
    if let Some(control) = state.as_ref().and_then(|s| s.host.control.as_ref()) {
        control.publish(false);
    }
}

fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    match message {
        WM_COMMAND => {
            let id = (w.0 & 0xFFFF) as u16;
            command(window, id, ((w.0 >> 16) & 0xFFFF) as u32);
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
            draw_button(&*look()?, draw);
            return Some(LRESULT(CDRF_SKIPDEFAULT as isize));
        }
        WM_DRAWITEM => {
            // SAFETY: WM_DRAWITEM carries a pointer to this structure.
            let draw = unsafe { &*(l.0 as *const DRAWITEMSTRUCT) };
            draw_row(&*look()?, draw);
            return Some(LRESULT(1));
        }
        WM_ERASEBKGND => {
            background(&*look()?, window, HDC(w.0 as *mut _));
            return Some(LRESULT(1));
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN | WM_CTLCOLORLISTBOX | WM_CTLCOLOREDIT => {
            let control = HWND(l.0 as *mut _);
            let dc = HDC(w.0 as *mut _);
            return Some(control_colors(&*look()?, dc, control));
        }
        WM_TIMER if w.0 == STATUS_TIMER => {
            refresh_statuses();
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
        WM_BROWSED => {
            let path = BROWSED
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(path) = path {
                with_state(|s| {
                    add_program(s, crate::rules::file_name(&path), Some(&path));
                    render(s);
                });
            }
        }
        WM_AUTOSTART => {
            with_state(|s| {
                autostart_finished(s, w.0);
                render(s);
            });
        }
        WM_REBUILD => {
            with_state(render);
        }
        WM_DPICHANGED => {
            // SAFETY: WM_DPICHANGED carries the suggested rectangle.
            let rect = unsafe { *(l.0 as *const RECT) };
            // SAFETY: our own window.
            let _ = unsafe {
                SetWindowPos(
                    window,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
            };
            with_state(|s| {
                restyle(window, &s.saved.settings.theme);
                render(s);
            });
        }
        // The theme was chosen here, or Windows switched light/dark or contrast.
        WM_RETHEME | WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
            with_state(|s| {
                // Rebuilding destroys the focused control; give it back.
                // SAFETY: no pointers.
                let focus = unsafe { GetDlgCtrlID(GetFocus()) };
                let now = theme::palette(&s.saved.settings.theme);
                let old = look().map(|l| (l.palette.window, l.palette.text));
                if old != Some((now.window, now.text)) {
                    restyle(window, &s.saved.settings.theme);
                }
                render(s);
                if let Some(control) = u16::try_from(focus).ok().and_then(|id| item(window, id)) {
                    // SAFETY: a child of our window.
                    let _ = unsafe { SetFocus(Some(control)) };
                }
            });
        }
        WM_CLOSE => command(window, ID_CANCEL, BN_CLICKED),
        WM_DESTROY => closed(),
        // Sent after the children are gone: fonts and brushes can go.
        WM_NCDESTROY => {
            LOOK.with(|l| *l.borrow_mut() = None);
            return None;
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match handle(window, message, w, l) {
        Some(result) => result,
        // SAFETY: the arguments are passed on unchanged.
        None => unsafe { DefWindowProcW(window, message, w, l) },
    }
}
