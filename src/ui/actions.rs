// SPDX-License-Identifier: GPL-3.0-only
//! What the commands of the window do. Editing changes only the window's own
//! list; processes are touched by the watcher, after "Save".

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
    OFN_NOCHANGEDIR, OPENFILENAMEW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VK_CONTROL, VK_DELETE, VK_SHIFT, VK_SPACE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, BM_GETCHECK, BN_CLICKED, CB_GETCURSEL, CBN_SELCHANGE, DestroyWindow,
    EN_CHANGE, EN_KILLFOCUS, EN_SETFOCUS, GetWindowRect, LB_GETCURSEL, LB_SETCURSEL, LBN_DBLCLK,
    LBN_SELCHANGE, PostMessageW, SW_SHOWNORMAL,
};
use windows::core::{PCWSTR, PWSTR, w};

use crate::config::Mode;
use crate::draw::Icon;
use crate::editor::{self, Filter};
use crate::rules::RuleSet;
use crate::{autostart, elevated, menu, process, theme, update};

use super::build::fill_list;
use super::{
    ID_ABOUT, ID_ADD, ID_ADD_RUNNING, ID_AFFINITY, ID_AUTO_UPDATE, ID_AUTOSTART,
    ID_AUTOSTART_ADMIN, ID_BIND_PATH, ID_BROWSE, ID_CANCEL, ID_CHECK_UPDATE, ID_CORE, ID_CPU_SETS,
    ID_DISCARD, ID_ENABLED, ID_FILTER, ID_INSTANCE, ID_LANGUAGE, ID_LINK, ID_LP, ID_MATCH_NAME,
    ID_MATCH_PATH, ID_NO_E, ID_NO_SMT, ID_PAUSE, ID_PICK, ID_PRESET, ID_PROGRAMS, ID_REMOVE,
    ID_RULES, ID_SAVE, ID_SETTINGS, ID_STATUS, ID_THEME, LINKS, Page, State, WM_AUTOSTART,
    WM_BROWSED, WM_POPUP, WM_REBUILD, WM_RETHEME, app, item, look, panes, post, send, sidebar,
    wide, window_text, with_state,
};

const AUTOSTART_ON: usize = 1;
const AUTOSTART_OFF: usize = 2;
const AUTOSTART_UNCHANGED: usize = 3;

pub(super) static BROWSED: Mutex<Option<String>> = Mutex::new(None);
static BROWSING: AtomicBool = AtomicBool::new(false);

/// What is left to do once the state is free again.
enum Then {
    Nothing,
    /// Not at once: the control that sent the command would be destroyed.
    Rebuild,
    Close,
    /// A list dropped under the control `0`.
    Menu(u16, Vec<menu::Item>),
    TogglePause(HWND, u32),
}

impl From<bool> for Then {
    fn from(rebuild: bool) -> Self {
        if rebuild {
            Self::Rebuild
        } else {
            Self::Nothing
        }
    }
}

pub(super) fn command(window: HWND, id: u16, code: u32) {
    let then = with_state(|s| {
        // Labels send STN_ and lists LBN_ notifications; only clicks disarm.
        if id != ID_CANCEL && code == BN_CLICKED {
            s.discard_armed = false;
        }
        dispatch(s, window, id, code)
    });
    match then.unwrap_or(Then::Nothing) {
        Then::Nothing => {}
        Then::Rebuild => post(window, WM_REBUILD),
        // The state is no longer borrowed.
        // The state is no longer borrowed.
        Then::Close => {
            // SAFETY: our own window.
            let _ = unsafe { DestroyWindow(window) };
        }
        Then::Menu(anchor, items) => drop_menu(window, anchor, items),
        Then::TogglePause(tray, message) => {
            send(tray, message, 1, 0);
            super::refresh();
        }
    }
}

fn dispatch(s: &mut State, window: HWND, id: u16, code: u32) -> Then {
    match (id, code) {
        (ID_RULES, LBN_SELCHANGE) => select(s, window),
        (ID_FILTER, EN_CHANGE) => filter(s, window),
        // The ring around the search box follows the focus.
        (ID_FILTER, EN_SETFOCUS | EN_KILLFOCUS) => {
            super::invalidate(window);
            Then::Nothing
        }
        (ID_PROGRAMS, LBN_DBLCLK) => pick(s).into(),
        (ID_LANGUAGE, CBN_SELCHANGE) => language(s, window),
        (id, BN_CLICKED) => click(s, window, id),
        _ => Then::Nothing,
    }
}

fn click(s: &mut State, window: HWND, id: u16) -> Then {
    let checked = || item(window, id).is_some_and(|c| send(c, BM_GETCHECK, 0, 0) == 1);
    match id {
        ID_PICK => pick(s).into(),
        // Enter reaches here even while the button is disabled.
        ID_SAVE => match s.page {
            Page::Picker => pick(s).into(),
            Page::Rules if s.dirty() && !s.topology.multi_group() => {
                save(s);
                Then::Rebuild
            }
            _ => Then::Nothing,
        },
        ID_CANCEL => cancel(s),
        ID_DISCARD => {
            discard(s);
            Then::Rebuild
        }
        ID_ADD => Then::Menu(ID_ADD, add_menu(s)),
        ID_ADD_RUNNING => {
            s.programs = process::programs(&s.windows_dir);
            s.filter.clear();
            s.page = Page::Picker;
            Then::Rebuild
        }
        ID_BROWSE => browse_for(s, window),
        ID_REMOVE => remove(s),
        ID_SETTINGS | ID_ABOUT => {
            s.page = if id == ID_SETTINGS {
                Page::Settings
            } else {
                Page::About
            };
            s.message = None;
            Then::Rebuild
        }
        ID_PAUSE => Then::TogglePause(s.host.tray, s.host.pause),
        ID_STATUS => Then::Menu(ID_STATUS, instance_menu(s)),
        ID_BIND_PATH => Then::Menu(ID_BIND_PATH, match_menu(s)),
        ID_MATCH_NAME | ID_MATCH_PATH => edit(s, |_, item| {
            item.bind_path(id == ID_MATCH_PATH);
        }),
        ID_AUTOSTART | ID_AUTOSTART_ADMIN | ID_AUTO_UPDATE | ID_CHECK_UPDATE => {
            setting(s, id, checked());
            Then::Rebuild
        }
        id if (ID_THEME + 1..=ID_THEME + panes::THEMES.len() as u16).contains(&id) => {
            s.saved.settings.theme = panes::THEMES[usize::from(id - ID_THEME - 1)].0.into();
            save_settings(s);
            post(window, WM_RETHEME);
            Then::Nothing
        }
        id if (ID_LINK..ID_LINK + LINKS.len() as u16).contains(&id) => {
            open_link(window, LINKS[usize::from(id - ID_LINK)].1);
            Then::Nothing
        }
        id => processors(s, id, checked()),
    }
}

/// The switches and the button of the Settings and About panes.
fn setting(s: &mut State, id: u16, on: bool) {
    match id {
        ID_AUTOSTART => toggle_autostart(s, on),
        ID_AUTOSTART_ADMIN => toggle_admin(s, on),
        ID_AUTO_UPDATE => {
            s.saved.settings.check_updates = on;
            save_settings(s);
        }
        _ => {
            update::check(None);
            s.update = update::status();
        }
    }
}

/// Controls that change the processors or the mode of the selected rule.
fn processors(s: &mut State, id: u16, checked: bool) -> Then {
    let presets = s.topology.presets();
    edit(s, |topology, item| match id {
        ID_ENABLED => item.rule.enabled = checked,
        ID_NO_E => Filter::NoECores.set(topology, &mut item.rule.cpus, checked),
        ID_NO_SMT => Filter::NoSmt.set(topology, &mut item.rule.cpus, checked),
        ID_CPU_SETS => item.rule.mode = Mode::CpuSets,
        ID_AFFINITY => item.rule.mode = Mode::Affinity,
        id if (ID_PRESET..ID_LP).contains(&id) => {
            if let Some(preset) = presets.get(usize::from(id - ID_PRESET)) {
                item.rule.cpus = preset.cpus.clone();
            }
        }
        id if (ID_LP..ID_LP + 64).contains(&id) => item.toggle(u32::from(id - ID_LP)),
        id if (ID_CORE..ID_CORE + 64).contains(&id) => toggle_core(topology, item, id - ID_CORE),
        _ => {}
    })
}

/// All threads of one core.
fn toggle_core(topology: &crate::topology::Topology, item: &mut editor::Item, number: u16) {
    let core = editor::grid(topology)
        .into_iter()
        .flat_map(|g| g.cores)
        .find(|c| c.number == usize::from(number));
    if let Some(core) = core {
        editor::toggle_core(&mut item.rule.cpus, &core.lps);
    }
}

/// Changes the selected rule and shows it, if there was anything to change.
fn edit(s: &mut State, change: impl FnOnce(&crate::topology::Topology, &mut editor::Item)) -> Then {
    let Some(rule) = s.selected.and_then(|n| s.items.get_mut(n)) else {
        return Then::Nothing;
    };
    let before = rule.clone();
    change(&s.topology, rule);
    let changed = *rule != before;
    if changed {
        s.message = None;
    }
    changed.into()
}

fn select(s: &mut State, window: HWND) -> Then {
    let n = item(window, ID_RULES).map_or(-1, |l| send(l, LB_GETCURSEL, 0, 0));
    s.selected = usize::try_from(n).ok().filter(|&n| n < s.items.len());
    s.page = Page::Rules;
    s.programs = Vec::new();
    s.message = None;
    Then::Rebuild
}

fn filter(s: &mut State, window: HWND) -> Then {
    s.filter = item(window, ID_FILTER).map_or_else(String::new, window_text);
    s.shown = panes::filtered(s);
    if let (Some(look), Some(list)) = (look(), item(window, ID_PROGRAMS)) {
        fill_list(&look, list, ID_PROGRAMS, panes::program_rows(s));
        send(list, LB_SETCURSEL, 0, 0);
        super::invalidate(list);
    }
    Then::Nothing
}

fn cancel(s: &mut State) -> Then {
    if s.page != Page::Rules {
        s.page = Page::Rules;
        s.programs = Vec::new();
        s.message = None;
        return Then::Rebuild;
    }
    if editor::rules(&s.items) != s.saved.rules && !s.discard_armed {
        s.discard_armed = true;
        s.message = Some((s.i18n.t("ui.unsaved").to_owned(), true));
        return Then::Rebuild;
    }
    Then::Close
}

/// Back to what is on disk.
fn discard(s: &mut State) {
    s.items = editor::items(&s.saved.rules);
    let last = s.items.len().checked_sub(1);
    s.selected = last.map(|last| s.selected.unwrap_or(0).min(last));
    s.message = None;
}

fn remove(s: &mut State) -> Then {
    let Some(n) = s.selected.filter(|&n| n < s.items.len()) else {
        return Then::Nothing;
    };
    if s.page != Page::Rules {
        return Then::Nothing;
    }
    s.items.remove(n);
    s.selected = (!s.items.is_empty()).then(|| n.min(s.items.len() - 1));
    s.message = None;
    Then::Rebuild
}

pub(super) fn add_program(s: &mut State, name: &str, path: Option<&str>) {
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
    s.message = None;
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

fn language(s: &mut State, window: HWND) -> Then {
    let n = item(window, ID_LANGUAGE).map_or(0, |c| send(c, CB_GETCURSEL, 0, 0));
    // Row 0 is "Automatic".
    let code = usize::try_from(n - 1)
        .ok()
        .and_then(|n| s.i18n.languages().get(n).map(|l| l.0.to_owned()))
        .unwrap_or_else(|| "auto".into());
    s.i18n = app::language(&code).0;
    s.saved.settings.language = code;
    save_settings(s);
    Then::Rebuild
}

// ---------------------------------------------------------------- menus

fn entry(id: u16, text: String, icon: Option<Icon>, enabled: bool) -> menu::Item {
    menu::Item {
        id,
        text,
        icon,
        enabled,
        separated: false,
    }
}

fn add_menu(s: &State) -> Vec<menu::Item> {
    let t = |key| s.i18n.t(key).to_owned();
    vec![
        entry(
            ID_ADD_RUNNING,
            t("ui.add_running"),
            Some(Icon::Window),
            true,
        ),
        // Never from the administrator copy (SECURITY.md 8).
        entry(
            ID_BROWSE,
            t("ui.browse"),
            Some(Icon::Folder),
            !app::mode().elevated(),
        ),
    ]
}

fn match_menu(s: &State) -> Vec<menu::Item> {
    let Some(rule) = s.selected.and_then(|n| s.items.get(n)) else {
        return Vec::new();
    };
    let bound = rule.rule.path.is_some();
    let t = |key| s.i18n.t(key).to_owned();
    let tick = |on: bool| on.then_some(Icon::Check);
    vec![
        entry(ID_MATCH_NAME, t("ui.match_name"), tick(!bound), true),
        entry(
            ID_MATCH_PATH,
            t("ui.match_path"),
            tick(bound),
            rule.path.is_some(),
        ),
    ]
}

/// Longer lists end with "and n more".
const COPIES: usize = 12;

fn instance_menu(s: &State) -> Vec<menu::Item> {
    let Some(rule) = s.selected.and_then(|n| s.items.get(n)) else {
        return Vec::new();
    };
    let live = s.host.control.as_ref().map_or_else(Vec::new, |c| c.live());
    let status = sidebar::status_of(s, rule, &live);
    let mut items = vec![entry(
        ID_INSTANCE,
        s.i18n.t("ui.copies_title").to_owned(),
        None,
        false,
    )];
    for (n, (pid, state)) in status.instances.iter().take(COPIES).enumerate() {
        let one = crate::status::RuleStatus {
            state: crate::status::State::Instance(state.clone()),
            instances: vec![(*pid, state.clone())],
        };
        let told = sidebar::told(&s.i18n, &one);
        let text = s.i18n.t_args(
            "ui.instance",
            &[("pid", &pid.to_string()), ("status", &told.strong)],
        );
        let id = ID_INSTANCE + 1 + n as u16;
        items.push(entry(id, text, Some(told.icon), true));
    }
    if status.instances.len() > COPIES {
        let count = (status.instances.len() - COPIES).to_string();
        let text = s.i18n.t_args("ui.copies_more", &[("count", &count)]);
        items.push(entry(ID_INSTANCE, text, None, false));
    }
    items
}

fn drop_menu(window: HWND, anchor: u16, items: Vec<menu::Item>) {
    let (Some(control), Some(look)) = (item(window, anchor), look()) else {
        return;
    };
    if items.is_empty() {
        return;
    }
    let mut rect = RECT::default();
    // SAFETY: our own control; `rect` is writable.
    let _ = unsafe { GetWindowRect(control, &mut rect) };
    let at = POINT {
        x: rect.left,
        y: rect.bottom + look.px(2),
    };
    super::remember_anchor(anchor);
    let palette =
        theme::palette(&with_state(|s| s.saved.settings.theme.clone()).unwrap_or_default());
    // Failure only means no menu; the window stays usable.
    let _ = menu::open(
        window,
        WM_POPUP,
        (at, menu::Placement::Below),
        palette,
        items,
    );
}

// ---------------------------------------------------------------- outside

fn browse_for(s: &mut State, window: HWND) -> Then {
    match start_browse(window) {
        Ok(()) => Then::Nothing,
        Err(e) => {
            let detail = e.to_string();
            let text = s.i18n.t_args("ui.browse_failed", &[("detail", &detail)]);
            s.message = Some((text, true));
            Then::Rebuild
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
        remove_admin(s);
        return;
    }
    match helper_parameters(on).and_then(|p| start_helper(s.window, p, on)) {
        Ok(()) => {
            s.waiting = true;
            s.message = Some((s.i18n.t("ui.admin_waiting").to_owned(), false));
        }
        Err(detail) => s.message = Some(autostart_error(s, &detail)),
    }
}

fn remove_admin(s: &mut State) {
    s.message = Some(match autostart::remove() {
        Ok(()) => {
            s.admin = false;
            (s.i18n.t("ui.admin_off").to_owned(), false)
        }
        Err(detail) => autostart_error(s, &detail),
    });
}

/// The command line of the helper; Err = what Windows did not tell.
fn helper_parameters(on: bool) -> Result<String, String> {
    if !on {
        return Ok("--elevated-remove".into());
    }
    let user = autostart::user_name();
    let config = app::config_file().and_then(|f| f.into_os_string().into_string().ok());
    // Windows paths and account names cannot hold a quote.
    let (Some(user), Some(config)) = (user, config) else {
        return Err("GetUserNameExW".into());
    };
    Ok(format!("--elevated-install \"{user}\" \"{config}\""))
}

/// Waits for the helper on its own thread; the window gets `WM_AUTOSTART`.
fn start_helper(window: HWND, parameters: String, on: bool) -> Result<(), String> {
    let raw = window.0 as isize;
    std::thread::Builder::new()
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
        })
        .map(drop)
        .map_err(|e| e.to_string())
}

pub(super) fn autostart_finished(s: &mut State, result: usize) {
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

// ---------------------------------------------------------------- keyboard

fn held(key: u16) -> bool {
    // SAFETY: no pointers.
    (unsafe { GetKeyState(i32::from(key)) }) < 0
}

/// Shortcuts beyond what dialog navigation gives. True = the key is used up.
pub(super) fn shortcut(window: HWND, focused: u16, key: u16) -> bool {
    let Some(id) = shortcut_target(focused, key) else {
        return false;
    };
    command(window, id, BN_CLICKED);
    true
}

/// The control a shortcut stands for.
fn shortcut_target(focused: u16, key: u16) -> Option<u16> {
    let save = key == u16::from(b'S') && held(VK_CONTROL.0);
    let remove = key == VK_DELETE.0 && focused == ID_RULES;
    let whole = key == VK_SPACE.0 && held(VK_SHIFT.0);
    if save {
        Some(ID_SAVE)
    } else if remove {
        Some(ID_REMOVE)
    } else if whole && (ID_LP..ID_LP + 64).contains(&focused) {
        core_of(u32::from(focused - ID_LP))
    } else {
        None
    }
}

/// The core button of the thread `lp`.
fn core_of(lp: u32) -> Option<u16> {
    let core = with_state(|s| {
        editor::grid(&s.topology)
            .into_iter()
            .flat_map(|g| g.cores)
            .find(|c| c.lps.contains(&lp))
            .map(|c| c.number as u16)
    });
    core.flatten().map(|n| ID_CORE + n)
}
