// SPDX-License-Identifier: GPL-3.0-only
//! The rules pane: the list with a small core map per rule, whether Affix is
//! watching, and the way to Settings and About.

use std::collections::HashMap;

use crate::draw::Icon;
use crate::editor::{self, Item};
use crate::i18n::I18n;
use crate::process::Outcome;
use crate::safety::normalize_exe;
use crate::status::{self, RuleStatus};
use crate::topology;
use crate::watcher::{Live, LiveState};
use crate::{config::Mode, layout};

use super::build::Builder;
use super::look::{Ink, Kind, Mark, Row, Tone};
use super::{ID_ABOUT, ID_ADD, ID_PAUSE, ID_RULES, ID_SETTINGS, Page, SIDEBAR, State, Watch};

/// Height of a rule row.
const ROW: i32 = 48;

/// The icon, the strong words and the quiet ones for what a rule is doing.
pub(super) struct Told {
    pub(super) icon: Icon,
    pub(super) ink: Ink,
    pub(super) strong: String,
    pub(super) rest: String,
}

impl Told {
    pub(super) fn spoken(&self) -> String {
        if self.rest.is_empty() {
            self.strong.clone()
        } else {
            format!("{} · {}", self.strong, self.rest)
        }
    }
}

fn icon_of(state: &status::State) -> Icon {
    use status::State as S;
    match state {
        S::NotSaved | S::Waiting | S::Paused => Icon::DashedCircle,
        S::Off => Icon::SlashCircle,
        S::Instance(LiveState::Status(Outcome::NeedsAdmin | Outcome::SkippedProtected)) => {
            Icon::Shield
        }
        S::Instance(LiveState::Status(Outcome::Partial(_))) => Icon::Triangle,
        S::Instance(LiveState::Status(Outcome::AccessDenied | Outcome::Failed(_)))
        | S::Instance(LiveState::Fighting) => Icon::AlertCircle,
        S::Instance(LiveState::Status(Outcome::IdentityMismatch)) => Icon::DashedCircle,
        S::Instance(LiveState::Status(Outcome::Applied) | LiveState::Restored) => Icon::CheckCircle,
    }
}

/// The words for a state and the note that explains it.
fn words(i18n: &I18n, state: &status::State) -> (String, Option<String>) {
    use status::State as S;
    let t = |key| i18n.t(key).to_owned();
    match state {
        S::NotSaved => (t("state.not_saved"), Some(t("state.not_saved_note"))),
        S::Off => (t("ui.off"), None),
        S::Paused => (t("ui.state_paused"), Some(t("state.paused_note"))),
        S::Waiting => (t("state.waiting"), Some(t("state.waiting_note"))),
        S::Instance(LiveState::Fighting) => (t("state.fighting"), Some(t("state.fighting_note"))),
        S::Instance(LiveState::Restored) => (t("status.restored"), None),
        S::Instance(LiveState::Status(outcome)) => {
            let note = (*outcome == Outcome::NeedsAdmin).then(|| t("state.admin_note"));
            (outcome.status(i18n), note)
        }
    }
}

pub(super) fn told(i18n: &I18n, status: &RuleStatus) -> Told {
    let (strong, note) = words(i18n, &status.state);
    let rest = match status.instances.as_slice() {
        [] => note.unwrap_or_default(),
        [(pid, _)] => note.unwrap_or_else(|| format!("PID {pid}")),
        many => i18n.t_args("ui.copies", &[("count", &many.len().to_string())]),
    };
    Told {
        icon: icon_of(&status.state),
        ink: Ink::of(status.state.tone()),
        strong,
        rest,
    }
}

/// The status of one rule, as the watcher last reported it.
pub(super) fn status_of(s: &State, item: &Item, live: &[Live]) -> RuleStatus {
    status::of(
        &s.saved.rules,
        &item.rule.exe,
        s.watch == Watch::Paused,
        live,
    )
}

/// Where the program of a rule is, for its icon.
pub(super) fn program_path(item: &Item, seen: &HashMap<String, String>) -> Option<String> {
    item.path
        .clone()
        .or_else(|| seen.get(&normalize_exe(&item.rule.exe)).cloned())
}

pub(super) fn rows(s: &State, live: &[Live]) -> Vec<Row> {
    let groups = editor::grid(&s.topology);
    s.items
        .iter()
        .map(|item| {
            let told = told(&s.i18n, &status_of(s, item, live));
            let mode = s.i18n.t(match item.rule.mode {
                Mode::Affinity => "ui.mode_affinity",
                Mode::CpuSets => "ui.mode_cpu_sets",
            });
            let lps = topology::ranges(&item.rule.cpus);
            let off = if item.rule.enabled {
                String::new()
            } else {
                format!("{}, ", s.i18n.t("ui.off"))
            };
            Row {
                main: item.rule.exe.clone(),
                detail: String::new(),
                dim: !item.rule.enabled,
                icon: Some(program_path(item, &s.paths)),
                map: layout::mini_map(&groups, &item.rule.cpus),
                spoken: format!("{off}{mode}, LP {lps}, {}", told.strong),
                state: Some((told.icon, told.ink)),
            }
        })
        .collect()
}

/// The words of the watcher line and of its pause button.
pub(super) fn watching(s: &State) -> (String, Mark, String, Mark) {
    let paused = s.watch == Watch::Paused;
    let (word, tip, icon) = if paused {
        ("ui.state_paused", "ui.resume_tip", Icon::Play)
    } else {
        ("ui.watching", "ui.pause_tip", Icon::Pause)
    };
    let line = Mark {
        dot: Some(!paused),
        ink: if paused { Ink::Warn } else { Ink::Success },
        ..Mark::default()
    };
    let button = Mark {
        icon: Some(icon),
        ..Mark::default()
    };
    (
        s.i18n.t(word).to_owned(),
        line,
        s.i18n.t(tip).to_owned(),
        button,
    )
}

pub(super) fn build(s: &mut State, b: &mut Builder, height: i32, live: &[Live]) {
    b.frame((0, 0, SIDEBAR, height), Tone::Side);
    b.frame((SIDEBAR, 0, 1, height), Tone::Line);
    b.label(s.i18n.t("ui.rules"), Kind::Heading, (16, 13, 80, 20));
    let add = s.i18n.t("ui.add");
    let w = b.width(add, b.look.fonts.normal) + 52;
    let mark = Mark {
        icon: Some(Icon::Plus),
        tail: Some(Icon::ChevronDown),
        ..Mark::default()
    };
    b.marked(add, ID_ADD, Kind::Button, mark, (SIDEBAR - 8 - w, 8, w, 28));

    if !s.items.is_empty() {
        s.rows = rows(s, live);
        let place = (8, 44, SIDEBAR - 16, height - 129);
        let list = b.list(
            ID_RULES,
            s.rows.clone(),
            ROW,
            super::WS_TABSTOP_STYLE,
            place,
        );
        let chosen = s.selected.filter(|_| s.page == Page::Rules);
        super::send(
            list,
            super::LB_SETCURSEL_MESSAGE,
            chosen.unwrap_or(usize::MAX),
            0,
        );
    }

    let (word, line, tip, button) = watching(s);
    s.watch_line = b.labels + 1;
    b.drawn(&word, Kind::Rich, line, (16, height - 77, 148, 22));
    let place = (SIDEBAR - 36, height - 80, 28, 28);
    b.marked(&tip, ID_PAUSE, Kind::IconButton, button, place);
    b.tooltip(ID_PAUSE, &tip);
    b.enable(ID_PAUSE, s.watch != Watch::Off);

    b.frame((8, height - 47, SIDEBAR - 16, 1), Tone::Line);
    let settings = Mark {
        icon: Some(Icon::Gear),
        ..Mark::default()
    };
    let active = s.page == Page::Settings;
    b.marked(
        s.i18n.t("ui.settings"),
        ID_SETTINGS,
        Kind::Nav(active),
        settings,
        (8, height - 40, SIDEBAR - 52, 32),
    );
    let about = Mark {
        icon: Some(Icon::Info),
        ..Mark::default()
    };
    let name = s.i18n.t("ui.about");
    let place = (SIDEBAR - 40, height - 40, 32, 32);
    b.marked(name, ID_ABOUT, Kind::IconButton, about, place);
    b.tooltip(ID_ABOUT, name);
}
