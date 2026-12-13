// SPDX-License-Identifier: GPL-3.0-only
//! What the settings window says about a rule. Pure code. The states come from
//! the watcher; nothing here looks at a process.

use crate::config::Rule;
use crate::process::Outcome;
use crate::safety::normalize_exe;
use crate::watcher::{Live, LiveState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Only in the window: there is nothing to watch yet.
    NotSaved,
    /// Switched off in the saved configuration.
    Off,
    Paused,
    /// Saved and on, no instance running.
    Waiting,
    Instance(LiveState),
}

/// How a state looks: by shape as well as by colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Quiet,
    Off,
    Warning,
    Danger,
}

impl State {
    pub fn tone(&self) -> Tone {
        match self {
            Self::NotSaved | Self::Waiting | Self::Paused => Tone::Quiet,
            Self::Off => Tone::Off,
            Self::Instance(live) => match live {
                LiveState::Status(Outcome::Applied) | LiveState::Restored => Tone::Good,
                LiveState::Status(
                    Outcome::Partial(_) | Outcome::NeedsAdmin | Outcome::SkippedProtected,
                ) => Tone::Warning,
                LiveState::Status(Outcome::IdentityMismatch) => Tone::Quiet,
                LiveState::Status(Outcome::AccessDenied | Outcome::Failed(_))
                | LiveState::Fighting => Tone::Danger,
            },
        }
    }

    /// The bigger, the more the user should hear about it.
    fn weight(live: &LiveState) -> u8 {
        match live {
            LiveState::Status(Outcome::AccessDenied) => 8,
            LiveState::Fighting => 7,
            LiveState::Status(Outcome::NeedsAdmin) => 6,
            LiveState::Status(Outcome::Failed(_)) => 5,
            LiveState::Status(Outcome::Partial(_)) => 4,
            LiveState::Status(Outcome::SkippedProtected) => 3,
            LiveState::Status(Outcome::IdentityMismatch) => 2,
            LiveState::Status(Outcome::Applied) => 1,
            LiveState::Restored => 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleStatus {
    /// The worst of the instances, or why there are none.
    pub state: State,
    /// Running instances the watcher reported, by PID.
    pub instances: Vec<(u32, LiveState)>,
}

/// `saved` = the rules on disk, which the watcher uses; `exe` = the program of
/// the rule on screen.
pub fn of(saved: &[Rule], exe: &str, paused: bool, live: &[Live]) -> RuleStatus {
    let wanted = normalize_exe(exe);
    let none = |state| RuleStatus {
        state,
        instances: Vec::new(),
    };
    let Some(rule) = saved.iter().find(|r| normalize_exe(&r.exe) == wanted) else {
        return none(State::NotSaved);
    };
    if !rule.enabled {
        return none(State::Off);
    }
    if paused {
        return none(State::Paused);
    }
    let instances: Vec<(u32, LiveState)> = live
        .iter()
        .filter(|l| normalize_exe(&l.exe) == wanted)
        .map(|l| (l.pid, l.state.clone()))
        .collect();
    let state = instances
        .iter()
        .max_by_key(|(_, s)| State::weight(s))
        .map_or(State::Waiting, |(_, s)| State::Instance(s.clone()));
    RuleStatus { state, instances }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Mode;

    fn rule(exe: &str, enabled: bool) -> Rule {
        Rule {
            exe: exe.into(),
            path: None,
            mode: Mode::CpuSets,
            cpus: vec![0],
            enabled,
        }
    }

    fn live(pid: u32, exe: &str, outcome: Outcome) -> Live {
        Live {
            pid,
            exe: exe.into(),
            state: LiveState::Status(outcome),
        }
    }

    #[test]
    fn a_rule_that_is_not_on_disk_says_so() {
        let status = of(&[rule("a.exe", true)], "b.exe", false, &[]);
        assert_eq!(status.state, State::NotSaved);
    }

    #[test]
    fn off_and_paused_come_before_instances() {
        let running = [live(1, "a.exe", Outcome::Applied)];
        assert_eq!(
            of(&[rule("a.exe", false)], "a.exe", true, &running).state,
            State::Off
        );
        assert_eq!(
            of(&[rule("a.exe", true)], "a.exe", true, &running).state,
            State::Paused
        );
    }

    #[test]
    fn the_worst_instance_speaks_for_the_rule() {
        let running = [
            live(1, "A.EXE", Outcome::Applied),
            live(2, "a.exe", Outcome::AccessDenied),
            live(3, "other.exe", Outcome::Failed(5)),
        ];
        let status = of(&[rule("a.exe", true)], "a.exe", false, &running);
        assert_eq!(status.instances.len(), 2);
        assert_eq!(
            status.state,
            State::Instance(LiveState::Status(Outcome::AccessDenied))
        );
        assert_eq!(status.state.tone(), Tone::Danger);
    }

    #[test]
    fn nothing_running_is_waiting() {
        let status = of(&[rule("a.exe", true)], "a.exe", false, &[]);
        assert_eq!(status.state, State::Waiting);
    }
}
