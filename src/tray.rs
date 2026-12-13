// SPDX-License-Identifier: GPL-3.0-only
//! Default mode: one instance per session, a tray icon with its menu
//! (Settings, Pause, Restore all, Quit) and the watcher thread. All text
//! through i18n; log messages are English.
//!
//! The window is a hidden top-level one, not a message-only one: only a
//! top-level window hears "TaskbarCreated" after Explorer restarts.

use std::cell::{Cell, OnceCell, RefCell};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE,
    HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemTimeAsFileTime};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_LARGE_ICON, NIIF_USER, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS, NIM_SETVERSION, NIN_SELECT, NOTIFY_ICON_DATA_FLAGS,
    NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ChangeWindowMessageFilterEx, CreateIconIndirect, CreateWindowExW,
    DefWindowProcW, DestroyIcon, DestroyWindow, DispatchMessageW, FindWindowW, GetMessageW,
    GetSystemMetrics, GetWindowThreadProcessId, HICON, ICONINFO, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTCOLOR, LoadIconW, LoadImageW, MSG, MSGFLT_ALLOW, PostMessageW, PostQuitMessage,
    RegisterClassW, RegisterWindowMessageW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    SYSTEM_METRICS_INDEX, TranslateMessage, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU, WM_DESTROY,
    WM_LBUTTONDBLCLK, WM_SETTINGCHANGE, WNDCLASSW, WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

use crate::config::{Config, Rule};
use crate::dok::{self, TrayState};
use crate::draw::Icon;
use crate::i18n::I18n;
use crate::log::Log;
use crate::process::WindowsBackend;
use crate::watcher::{self, Command, Control, Engine, Event};
use crate::{VERSION, app, menu, theme, ui, update};

const MUTEX_NAME: PCWSTR = w!("Local\\9Erza.Affix");
const CLASS_NAME: PCWSTR = w!("9Erza.Affix.Tray");
/// A second start asks the first instance for its settings with this message.
const SHOW_SETTINGS: PCWSTR = w!("9Erza.Affix.ShowSettings");

/// The settings window saved the configuration.
const WM_RELOAD: u32 = WM_APP + 2;
/// The automatic update check ended.
const WM_UPDATE: u32 = WM_APP + 3;
/// A command chosen in the tray menu.
const WM_MENU: u32 = WM_APP + 4;
/// The settings window asks about, or toggles, the pause.
const WM_PAUSE: u32 = WM_APP + 5;
/// Callback message of the tray icon.
const WM_TRAY: u32 = WM_APP + 1;
const ICON_ID: u32 = 1;
/// Resource ID of the program icon.
const ICON_RESOURCE: usize = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;

const CMD_SETTINGS: usize = 1;
const CMD_PAUSE: usize = 2;
const CMD_RESTORE: usize = 3;
const CMD_QUIT: usize = 4;

/// What the configuration says now.
struct Active {
    i18n: I18n,
    /// `settings.theme`, for the menu.
    theme: String,
    /// Rules in use.
    rules: usize,
    /// The configuration could not be used.
    broken: bool,
    /// As in the file, with the interval: a change reloads the watcher.
    source: (Vec<Rule>, Duration),
}

struct Tray {
    log: Arc<Log>,
    icon: Cell<HICON>,
    /// What `icon` shows; None = still the program icon.
    shown: Cell<Option<(TrayState, bool)>>,
    /// The same, large: for notifications.
    large_icon: HICON,
    /// None when Windows refused the events: no watching at all.
    control: Option<Arc<Control>>,
    /// Started with the first usable rule; taken to join it on "Quit".
    thread: Cell<Option<JoinHandle<()>>>,
    watching: Cell<bool>,
    /// Never borrowed across a call that can send a message.
    active: RefCell<Active>,
    paused: Cell<bool>,
    show_settings: u32,
    taskbar_created: u32,
}

thread_local! {
    // Set once before the window gets any message that needs it; never
    // mutably borrowed, so a call that sends messages may re-enter freely.
    static TRAY: OnceCell<Tray> = const { OnceCell::new() };
}

/// Copies as much as fits, keeping the final NUL and whole characters.
fn fill(target: &mut [u16], text: &str) {
    let mut at = 0;
    for c in text.chars() {
        let mut units = [0u16; 2];
        let units = c.encode_utf16(&mut units);
        if at + units.len() >= target.len() {
            break;
        }
        target[at..at + units.len()].copy_from_slice(units);
        at += units.len();
    }
    target[at..].fill(0);
}

fn stamp() -> String {
    // SAFETY: GetLocalTime takes no pointers from the caller.
    let t = unsafe { GetLocalTime() };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

fn open_log() -> Log {
    // The administrator copy never writes outside its own folder.
    let file = app::mode()
        .log_file()
        .unwrap_or_else(|| std::env::temp_dir().join("Affix").join("affix.log"));
    let profile = std::env::var("USERPROFILE").ok();
    Log::new(file, profile)
}

/// Milliseconds since this process was created.
fn since_process_start() -> Option<u64> {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: the pseudo handle is always valid and the pointers are writable.
    unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) }.ok()?;
    // SAFETY: no pointers from the caller.
    let now = unsafe { GetSystemTimeAsFileTime() };
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Some(ticks(now).saturating_sub(ticks(times[0])) / 10_000)
}

/// Owns the single-instance mutex.
struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: the handle is owned by this value and closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// None when another instance already runs in this session.
fn single_instance() -> windows::core::Result<Option<Instance>> {
    // SAFETY: the name is a constant NUL-terminated string.
    match unsafe { CreateMutexW(None, false, MUTEX_NAME) } {
        Ok(handle) => {
            let instance = Instance(handle);
            // SAFETY: reads the calling thread's last error, set just above.
            let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
            Ok((!existed).then_some(instance))
        }
        // The mutex of an elevated instance cannot be opened.
        Err(e) if e.code() == ERROR_ACCESS_DENIED.to_hresult() => Ok(None),
        Err(e) => Err(e),
    }
}

/// Asks the running instance to show its settings.
fn ask_first_instance() -> bool {
    // The first instance may still be creating its window.
    for _ in 0..20 {
        // SAFETY: constant strings.
        if let Ok(window) = unsafe { FindWindowW(CLASS_NAME, None) } {
            let mut pid = 0;
            // SAFETY: `pid` is writable.
            unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
            // SAFETY: no pointers. Failure only means no focus change.
            let _ = unsafe { AllowSetForegroundWindow(pid) };
            // SAFETY: constant string.
            let message = unsafe { RegisterWindowMessageW(SHOW_SETTINGS) };
            // SAFETY: the message carries no pointers.
            return unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) }.is_ok();
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

/// The program icon in the size of the two system metrics.
fn load_icon(
    instance: HINSTANCE,
    width: SYSTEM_METRICS_INDEX,
    height: SYSTEM_METRICS_INDEX,
) -> HICON {
    // SAFETY: no pointers.
    let (x, y) = unsafe { (GetSystemMetrics(width), GetSystemMetrics(height)) };
    // SAFETY: an integer resource ID passed as a pointer, as Windows expects.
    let own = unsafe {
        LoadImageW(
            Some(instance),
            PCWSTR(ICON_RESOURCE as *const u16),
            IMAGE_ICON,
            x,
            y,
            LR_DEFAULTCOLOR,
        )
    };
    match own {
        Ok(handle) => HICON(handle.0),
        // SAFETY: a stock icon.
        Err(_) => unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default(),
    }
}

/// An icon from `size` x `size` pixels of `0xAARRGGBB`, top row first.
fn icon_from(size: u32, pixels: &[u32]) -> Option<HICON> {
    let side = size as i32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: a complete header; `bits` is writable.
    let color =
        unsafe { CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    if bits.is_null() || pixels.len() != (size * size) as usize {
        // SAFETY: never selected anywhere.
        let _ = unsafe { DeleteObject(color.into()) };
        return None;
    }
    // SAFETY: the new section holds exactly size x size pixels.
    unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len()) };
    // The alpha channel rules; the mask stays empty. Rows are word aligned.
    let empty = vec![0u8; (size.div_ceil(16) * 2 * size) as usize];
    // SAFETY: the buffer holds a whole 1-bit bitmap of this size.
    let mask = unsafe { CreateBitmap(side, side, 1, 1, Some(empty.as_ptr().cast())) };
    let icon = ICONINFO {
        fIcon: true.into(),
        hbmMask: mask,
        hbmColor: color,
        ..Default::default()
    };
    // SAFETY: both bitmaps are valid; the icon gets copies.
    let made = unsafe { CreateIconIndirect(&icon) }.ok();
    // SAFETY: created above and never selected.
    unsafe {
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
    }
    made
}

impl Tray {
    fn data(&self, window: HWND, flags: NOTIFY_ICON_DATA_FLAGS) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: ICON_ID,
            uFlags: flags,
            ..Default::default()
        }
    }

    fn text(&self, key: &str) -> String {
        self.active.borrow().i18n.t(key).to_owned()
    }

    fn tooltip(&self) -> String {
        let active = self.active.borrow();
        if active.broken {
            active.i18n.t("tray.tooltip_error").to_owned()
        } else if self.paused.get() {
            active.i18n.t("tray.tooltip_paused").to_owned()
        } else {
            let count = active.rules.to_string();
            active.i18n.t_args("tray.tooltip", &[("count", &count)])
        }
    }

    fn icon_data(&self, window: HWND) -> NOTIFYICONDATAW {
        let mut data = self.data(window, NIF_MESSAGE | NIF_ICON | NIF_TIP);
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = self.state_icon();
        // The tooltip would cover the open menu: none while it is open.
        if !menu::is_open() {
            data.uFlags |= NIF_SHOWTIP;
            fill(&mut data.szTip, &self.tooltip());
        }
        data
    }

    /// The mark for the current state, drawn again only when the state or
    /// the colour of the taskbar changes.
    fn state_icon(&self) -> HICON {
        let state = if self.active.borrow().broken {
            TrayState::Error
        } else if self.paused.get() {
            TrayState::Paused
        } else {
            TrayState::Active
        };
        let wanted = (state, theme::taskbar_light());
        if self.shown.get() != Some(wanted) {
            // SAFETY: no pointers.
            let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16) as u32;
            if let Some(made) = icon_from(size, &dok::render(size, wanted.0, wanted.1)) {
                let old = self.icon.replace(made);
                // SAFETY: the taskbar copied it; a stock icon just stays.
                let _ = unsafe { DestroyIcon(old) };
                self.shown.set(Some(wanted));
            }
        }
        self.icon.get()
    }

    /// False while there is no taskbar (e.g. right at logon).
    fn add_icon(&self, window: HWND) -> bool {
        let mut data = self.icon_data(window);
        // SAFETY: `data` is a complete structure with its size set.
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            return false;
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // SAFETY: as above.
        let _ = unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) };
        true
    }

    fn refresh_icon(&self, window: HWND) {
        // SAFETY: a complete structure with its size set.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.icon_data(window)) };
    }

    fn remove_icon(&self, window: HWND) {
        let data = self.data(window, NOTIFY_ICON_DATA_FLAGS(0));
        // SAFETY: as above.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
    }

    /// A notification next to the icon; it needs no answer.
    fn notify(&self, window: HWND, text: &str) {
        let mut data = self.data(window, NIF_INFO);
        // The program's own icon instead of the stock "information" one.
        data.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
        data.hBalloonIcon = self.large_icon;
        fill(&mut data.szInfoTitle, &self.text("app.name"));
        fill(&mut data.szInfo, text);
        // SAFETY: as above.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) };
    }

    fn settings(&self, window: HWND) {
        let host = ui::Host {
            tray: window,
            reload: WM_RELOAD,
            pause: WM_PAUSE,
            control: self.control.clone(),
        };
        if let Err(code) = ui::open(host) {
            self.log
                .write(&stamp(), &format!("settings window not opened: {code}"));
            let text = self
                .active
                .borrow()
                .i18n
                .t_args("ui.error_ui", &[("code", &code)]);
            self.notify(window, &text);
        }
    }

    /// Hands the rules to the watcher, starting its thread when first needed.
    fn watch(&self, compiled: app::Compiled, interval: Duration) -> Result<(), String> {
        if self.watching.get() {
            if let Some(control) = &self.control {
                control.send(Command::Reload(compiled.rules, interval));
            }
            return Ok(());
        }
        // No usable rule: no thread, no background work at all.
        if compiled.rules.is_empty() {
            return Ok(());
        }
        let control = self.control.as_ref().ok_or("CreateEventW")?;
        let log = Arc::clone(&self.log);
        let thread = watcher::spawn(
            Engine::new(compiled.rules, interval),
            WindowsBackend::new(compiled.windows_dir),
            Arc::clone(control),
            move |event| watch_event(&log, event),
        )
        .map_err(|e| e.to_string())?;
        self.thread.set(Some(thread));
        self.watching.set(true);
        Ok(())
    }

    /// Reads the configuration and puts it to use. Returns what the user
    /// should be told, if anything.
    fn load(&self, window: HWND) -> Option<String> {
        let mut recovered = None;
        let config = app::load_config().map(|loaded| {
            recovered = loaded.recovered_from;
            loaded.config
        });
        let setting = config
            .as_ref()
            .map_or("auto", |c| c.settings.language.as_str());
        let (i18n, locale_problems) = app::language(setting);
        for problem in locale_problems {
            // The detail may quote the file: the first line is enough.
            let first = problem.lines().next().unwrap_or_default();
            self.log
                .write(&stamp(), &format!("user locale skipped: {first}"));
        }
        self.active.borrow_mut().i18n = i18n.clone();
        let recovered = recovered.map(|broken| {
            self.log.write(
                &stamp(),
                &format!(
                    "config was damaged: backup loaded, damaged file kept as {}",
                    broken.display()
                ),
            );
            app::recovered_message(&i18n, &broken)
        });
        let config = match config {
            Ok(config) => config,
            // A first start: nothing to watch yet.
            Err(app::LoadError::Missing(_)) => Config::default(),
            Err(e) => {
                // English, and not `{e:?}`: its doubled backslashes would hide
                // the profile folder from the log's shortening.
                let english = I18n::load(&[]).0;
                self.log.write(
                    &stamp(),
                    &format!("config not loaded: {}", e.message(&english)),
                );
                self.active.borrow_mut().broken = true;
                return Some(e.notice(&i18n));
            }
        };
        self.active
            .borrow_mut()
            .theme
            .clone_from(&config.settings.theme);
        // Nothing unless the user switched it on.
        update::automatic(config.settings.check_updates, (window, WM_UPDATE));
        let interval = Duration::from_millis(config.settings.scan_interval_ms.into());
        let source = (config.rules.clone(), interval);
        {
            let active = self.active.borrow();
            // Only the language or theme changed: leave the instances alone.
            if !active.broken && active.source == source {
                return recovered;
            }
        }
        let compiled = match app::compile(&config) {
            Ok(compiled) => compiled,
            Err(e) => {
                self.log.write(&stamp(), &format!("not watching: {e:?}"));
                self.active.borrow_mut().broken = true;
                return Some(e.message(&i18n));
            }
        };
        for error in &compiled.errors {
            self.log.write(
                &stamp(),
                &format!(
                    "rule {} ({}) rejected: {}",
                    error.number,
                    error.exe,
                    error.problem.key()
                ),
            );
        }
        let rejected = (!compiled.errors.is_empty()).then(|| {
            let count = compiled.errors.len().to_string();
            i18n.t_args("error.rules_rejected", &[("count", &count)])
        });
        let rules = compiled.rules.len();
        let started = self.watch(compiled, interval);
        {
            let mut active = self.active.borrow_mut();
            active.rules = rules;
            active.broken = started.is_err();
            active.source = source;
        }
        match started {
            // One notification: the recovery matters more.
            Ok(()) => recovered.or(rejected),
            Err(detail) => {
                self.log
                    .write(&stamp(), &format!("watcher not started: {detail}"));
                Some(i18n.t_args("error.start", &[("detail", &detail)]))
            }
        }
    }

    fn menu(&self, window: HWND, at: POINT) {
        let watching = self.watching.get();
        let (pause, pause_icon) = if self.paused.get() {
            ("tray.resume", Icon::Play)
        } else {
            ("tray.pause", Icon::Pause)
        };
        let items = [
            (CMD_SETTINGS, "tray.settings", Icon::Sliders, true),
            (CMD_PAUSE, pause, pause_icon, watching),
            (CMD_RESTORE, "tray.restore_all", Icon::Restore, watching),
            (CMD_QUIT, "tray.quit", Icon::Power, true),
        ]
        .map(|(id, key, icon, enabled)| menu::Item {
            id: id as u16,
            text: self.text(key),
            icon: Some(icon),
            enabled,
            separated: id == CMD_QUIT,
        });
        let palette = theme::palette(&self.active.borrow().theme);
        if let Err(e) = menu::open(
            window,
            WM_MENU,
            (at, menu::Placement::Tray),
            palette,
            items.into(),
        ) {
            self.log
                .write(&stamp(), &format!("tray menu not opened: {e}"));
        }
        self.refresh_icon(window);
    }

    /// What was chosen in the menu; 0 = dismissed with Esc.
    fn chosen(&self, window: HWND, id: usize) {
        if id == 0 {
            menu::close();
            // The keyboard goes back to the notification area.
            let data = self.data(window, NOTIFY_ICON_DATA_FLAGS(0));
            // SAFETY: a complete structure with its size set.
            let _ = unsafe { Shell_NotifyIconW(NIM_SETFOCUS, &data) };
        } else {
            // While the menu is still in front: the settings window can then
            // take the foreground over from it.
            self.command(window, id);
            menu::close();
        }
    }

    fn command(&self, window: HWND, id: usize) {
        match id {
            CMD_SETTINGS => self.settings(window),
            CMD_PAUSE => {
                if let Some(control) = self.control.as_ref().filter(|_| self.watching.get()) {
                    let paused = !self.paused.get();
                    self.paused.set(paused);
                    let (command, text) = if paused {
                        (Command::Pause, "paused")
                    } else {
                        (Command::Resume, "resumed")
                    };
                    self.log.write(&stamp(), text);
                    control.send(command);
                    self.refresh_icon(window);
                }
            }
            CMD_RESTORE => {
                if let Some(control) = self.control.as_ref().filter(|_| self.watching.get()) {
                    self.log.write(&stamp(), "restore all");
                    control.send(Command::RestoreAll);
                }
            }
            CMD_QUIT => {
                // SAFETY: our own window.
                let _ = unsafe { DestroyWindow(window) };
            }
            _ => {}
        }
    }
}

/// Something happened to the tray icon.
fn icon_event(tray: &Tray, window: HWND, w: WPARAM, l: LPARAM) {
    // Version 4: the event is in LOWORD(lParam), the point in wParam.
    match (l.0 as u32) & 0xFFFF {
        WM_CONTEXTMENU => {
            let point = POINT {
                x: i32::from(w.0 as u16 as i16),
                y: i32::from((w.0 >> 16) as u16 as i16),
            };
            tray.menu(window, point);
        }
        WM_LBUTTONDBLCLK | NIN_KEYSELECT => tray.settings(window),
        _ => {}
    }
}

/// What the settings window asks: pause or resume first when `toggle`. The
/// answer: 0 not watching, 1 watching, 2 paused.
fn pause_state(tray: &Tray, window: HWND, toggle: bool) -> isize {
    if toggle {
        tray.command(window, CMD_PAUSE);
    }
    match (tray.watching.get(), tray.paused.get()) {
        (false, _) => 0,
        (true, false) => 1,
        (true, true) => 2,
    }
}

/// Handles one message; None = not ours.
fn handle(tray: &Tray, window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    match message {
        WM_TRAY => icon_event(tray, window, w, l),
        // The tooltip comes back; a menu opened again meanwhile keeps it off.
        WM_PAUSE => return Some(LRESULT(pause_state(tray, window, w.0 == 1))),
        WM_MENU if w.0 == menu::CLOSED => tray.refresh_icon(window),
        WM_MENU => tray.chosen(window, w.0),
        WM_RELOAD => {
            let problem = tray.load(window);
            tray.refresh_icon(window);
            if let Some(problem) = problem {
                tray.notify(window, &problem);
            }
        }
        // Only a newer version is worth a word; failures stay silent.
        WM_UPDATE => {
            if let update::Status::Newer(version) = update::status() {
                let text = tray
                    .active
                    .borrow()
                    .i18n
                    .t_args("ui.update_tray", &[("version", &version)]);
                tray.notify(window, &text);
            }
        }
        // Windows switched the colour of the taskbar.
        WM_SETTINGCHANGE => {
            tray.refresh_icon(window);
            return None;
        }
        WM_DESTROY => {
            menu::close();
            ui::close();
            tray.remove_icon(window);
            // SAFETY: no pointers.
            unsafe { PostQuitMessage(0) };
        }
        m if m == tray.show_settings => tray.settings(window),
        m if m == tray.taskbar_created => {
            tray.add_icon(window);
        }
        _ => return None,
    }
    Some(LRESULT(0))
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let handled = TRAY.with(|cell| {
        cell.get()
            .and_then(|tray| handle(tray, window, message, w, l))
    });
    match handled {
        Some(result) => result,
        // SAFETY: the arguments are passed on unchanged. This includes
        // WM_CLOSE, which destroys the window and so quits cleanly.
        None => unsafe { DefWindowProcW(window, message, w, l) },
    }
}

fn create_window() -> windows::core::Result<(HWND, HINSTANCE)> {
    // SAFETY: the handle of the running program.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    // SAFETY: the class structure is complete and its strings are constants.
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(windows::core::Error::from_thread());
    }
    // SAFETY: a registered class; the window is never shown.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS_NAME,
            None,
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }?;
    Ok((window, instance))
}

fn watch_event(log: &Log, event: Result<Event, u32>) {
    let line = match event {
        Ok(e) => format!("{} (PID {}): {:?}", e.exe, e.pid, e.kind),
        Err(code) => format!("process list failed, error {code}"),
    };
    log.write(&stamp(), &line);
}

/// The default mode. Returns the exit code.
pub fn run() -> i32 {
    let log = Arc::new(open_log());
    let _instance = match single_instance() {
        Ok(Some(instance)) => instance,
        Ok(None) => return i32::from(!ask_first_instance()),
        Err(e) => {
            log.write(&stamp(), &format!("single-instance check failed: {e}"));
            return 1;
        }
    };
    let (window, instance) = match create_window() {
        Ok(created) => created,
        Err(e) => {
            log.write(&stamp(), &format!("window not created: {e}"));
            return 1;
        }
    };
    let control = match Control::new() {
        Ok(control) => Some(Arc::new(control)),
        Err(e) => {
            log.write(&stamp(), &format!("watcher events not created: {e}"));
            None
        }
    };
    if app::mode().elevated() {
        // A normal second start may ask for the settings; nothing else.
        // SAFETY: constant string.
        let message = unsafe { RegisterWindowMessageW(SHOW_SETTINGS) };
        // SAFETY: our own window, no output structure.
        if let Err(e) = unsafe { ChangeWindowMessageFilterEx(window, message, MSGFLT_ALLOW, None) }
        {
            log.write(&stamp(), &format!("message filter not set: {e}"));
        }
    }
    let tray = Tray {
        log: Arc::clone(&log),
        icon: Cell::new(load_icon(instance, SM_CXSMICON, SM_CYSMICON)),
        shown: Cell::new(None),
        large_icon: load_icon(instance, SM_CXICON, SM_CYICON),
        control,
        thread: Cell::new(None),
        watching: Cell::new(false),
        active: RefCell::new(Active {
            i18n: I18n::load(&[]).0,
            theme: String::new(),
            rules: 0,
            broken: false,
            source: (Vec::new(), Duration::ZERO),
        }),
        paused: Cell::new(false),
        // SAFETY: constant string.
        show_settings: unsafe { RegisterWindowMessageW(SHOW_SETTINGS) },
        // SAFETY: constant string.
        taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
    };
    let problem = tray.load(window);
    TRAY.with(|cell| {
        let tray = cell.get_or_init(|| tray);
        let added = tray.add_icon(window);
        let after = since_process_start().map_or_else(|| "?".into(), |ms| ms.to_string());
        let icon = if added {
            "tray icon ready"
        } else {
            "tray icon waits for the taskbar"
        };
        log.write(
            &stamp(),
            &format!(
                "Affix {VERSION}: {icon} after {after} ms, rules in use: {}",
                tray.active.borrow().rules
            ),
        );
        if let Some(problem) = &problem {
            tray.notify(window, problem);
        }
    });

    let mut message = MSG::default();
    // SAFETY: `message` is writable. 0 = WM_QUIT, -1 = error: both end the loop.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        // Keys of the tray menu; Tab, Enter and Esc in the settings window.
        if menu::handle_message(&message) || ui::dialog_message(&message) {
            continue;
        }
        // SAFETY: a message just received.
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    // Applied settings stay until each program ends. Joining lets a restore
    // asked for just before "Quit" finish.
    let thread = TRAY.with(|cell| {
        let tray = cell.get()?;
        tray.control.as_ref()?.stop();
        tray.thread.take()
    });
    if let Some(thread) = thread {
        let _ = thread.join();
    }
    log.write(&stamp(), "quit");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_truncates_whole_characters_and_terminates() {
        let mut buffer = [7u16; 4];
        fill(&mut buffer, "ab😀");
        assert_eq!(buffer, [97, 98, 0, 0]);
        fill(&mut buffer, "abcd");
        assert_eq!(buffer, [97, 98, 99, 0]);
    }
}
