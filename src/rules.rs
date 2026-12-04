// SPDX-License-Identifier: GPL-3.0-only
//! Rule validation and matching. Pure logic without WinAPI.
//!
//! A path-bound rule beats a name-only rule and never matches another path.
//! Two rules for the same target (two name-only rules for one exe, or the same
//! exe and path twice) are a validation error: neither of them is used.

use std::collections::HashMap;

use crate::config::{Mode, Rule};
use crate::safety;

/// One valid, enabled rule, ready to be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledRule {
    pub mode: Mode,
    /// Affinity mask of the selected logical processors (group 0).
    pub mask: u64,
    /// CPU Set IDs of the selected logical processors, ascending.
    pub cpu_set_ids: Vec<u32>,
    /// Normalized full path; None for a name-only rule.
    path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    BadName,
    Protected,
    WindowsDir,
    /// The path does not end with the rule's file name.
    PathMismatch,
    /// Empty processor list or a processor this computer does not have.
    Cpus,
    Duplicate,
}

impl Problem {
    pub fn key(self) -> &'static str {
        match self {
            Self::BadName => "rule_error.bad_name",
            Self::Protected => "rule_error.protected",
            Self::WindowsDir => "rule_error.windows_dir",
            Self::PathMismatch => "rule_error.path_mismatch",
            Self::Cpus => "rule_error.cpus",
            Self::Duplicate => "rule_error.duplicate",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleError {
    /// Position in the configuration, starting at 1.
    pub number: usize,
    pub exe: String,
    pub problem: Problem,
}

fn normalize_path(path: &str) -> String {
    path.trim().replace('/', "\\").to_lowercase()
}

/// File name part of a Windows path.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

#[derive(Debug, Clone, Default)]
pub struct RuleSet {
    /// Keyed by normalized exe name.
    by_name: HashMap<String, Vec<CompiledRule>>,
}

impl RuleSet {
    /// `processors` = (logical processor index, CPU Set ID) of group 0.
    /// Invalid rules are reported and left out; disabled rules are checked too.
    pub fn compile(
        rules: &[Rule],
        processors: &[(u32, u32)],
        windows_dir: &str,
    ) -> (Self, Vec<RuleError>) {
        let known = processors
            .iter()
            .filter(|(index, _)| *index < 64)
            .fold(0u64, |mask, (index, _)| mask | (1 << index));
        let target = |rule: &Rule| {
            (
                safety::normalize_exe(&rule.exe),
                rule.path.as_deref().map(normalize_path),
            )
        };
        let mut seen: HashMap<_, usize> = HashMap::new();
        for rule in rules {
            *seen.entry(target(rule)).or_default() += 1;
        }

        let mut set = Self::default();
        let mut errors = Vec::new();
        for (position, rule) in rules.iter().enumerate() {
            let (name, path) = target(rule);
            let mask = safety::mask_from_cpus(&rule.cpus, known);
            let problem = if name.is_empty() || name.contains(['\\', '/']) {
                Some(Problem::BadName)
            } else if safety::is_protected_name(&name) {
                Some(Problem::Protected)
            } else if path
                .as_deref()
                .is_some_and(|p| safety::is_under_windows_dir(p, windows_dir))
            {
                Some(Problem::WindowsDir)
            } else if path
                .as_deref()
                .is_some_and(|p| safety::normalize_exe(file_name(p)) != name)
            {
                Some(Problem::PathMismatch)
            } else if mask.is_none() {
                Some(Problem::Cpus)
            } else if seen.get(&(name.clone(), path.clone())) > Some(&1) {
                Some(Problem::Duplicate)
            } else {
                None
            };
            if let Some(problem) = problem {
                errors.push(RuleError {
                    number: position + 1,
                    exe: rule.exe.clone(),
                    problem,
                });
                continue;
            }
            let Some(mask) = mask else { continue };
            if !rule.enabled {
                continue;
            }
            let mut cpu_set_ids: Vec<u32> = processors
                .iter()
                .filter(|(index, _)| *index < 64 && mask & (1 << index) != 0)
                .map(|&(_, id)| id)
                .collect();
            cpu_set_ids.sort_unstable();
            set.by_name.entry(name).or_default().push(CompiledRule {
                mode: rule.mode,
                mask,
                cpu_set_ids,
                path,
            });
        }
        (set, errors)
    }

    pub fn len(&self) -> usize {
        self.by_name.values().map(Vec::len).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }

    /// Cheap first filter: is there any rule for this file name?
    pub fn has_name(&self, exe: &str) -> bool {
        self.by_name.contains_key(&safety::normalize_exe(exe))
    }

    /// The rule for a process. `path` is None when it cannot be read; then no
    /// path-bound rule matches.
    pub fn select(&self, exe: &str, path: Option<&str>) -> Option<&CompiledRule> {
        let rules = self.by_name.get(&safety::normalize_exe(exe))?;
        let path = path.map(normalize_path);
        rules
            .iter()
            .find(|r| r.path.is_some() && r.path == path)
            .or_else(|| rules.iter().find(|r| r.path.is_none()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDIR: &str = r"C:\Windows";

    fn rule(exe: &str, path: Option<&str>, cpus: &[u32]) -> Rule {
        Rule {
            exe: exe.into(),
            path: path.map(Into::into),
            mode: Mode::Affinity,
            cpus: cpus.to_vec(),
            enabled: true,
        }
    }

    fn compile(rules: &[Rule]) -> (RuleSet, Vec<Problem>) {
        let processors: Vec<(u32, u32)> = (0..8).map(|i| (i, 256 + i)).collect();
        let (set, errors) = RuleSet::compile(rules, &processors, WINDIR);
        (set, errors.iter().map(|e| e.problem).collect())
    }

    #[test]
    fn path_beats_name() {
        let (set, problems) = compile(&[
            rule("game.exe", None, &[0]),
            rule("Game.exe", Some(r"D:\Games\game.exe"), &[1]),
        ]);
        assert!(problems.is_empty());
        let mask = |path| set.select("GAME.EXE", path).map(|r| r.mask);
        assert_eq!(mask(Some(r"d:/games/GAME.exe")), Some(0b10));
        assert_eq!(mask(Some(r"E:\Other\game.exe")), Some(0b01));
        assert_eq!(mask(None), Some(0b01));
    }

    #[test]
    fn path_rule_never_matches_another_path() {
        let (set, _) = compile(&[rule("game.exe", Some(r"D:\Games\game.exe"), &[0])]);
        assert!(set.has_name("game.exe"));
        assert!(set.select("game.exe", Some(r"E:\Copy\game.exe")).is_none());
        assert!(set.select("game.exe", None).is_none());
        assert!(!set.has_name("other.exe"));
    }

    #[test]
    fn two_name_rules_for_one_exe_are_an_error() {
        let (set, problems) = compile(&[
            rule("game.exe", None, &[0]),
            rule("GAME", None, &[1]),
            rule("other.exe", None, &[1]),
        ]);
        assert_eq!(problems, [Problem::Duplicate, Problem::Duplicate]);
        assert!(!set.has_name("game.exe"));
        assert_eq!(set.len(), 1);
    }

    #[test]
    fn unsafe_and_invalid_rules_are_rejected() {
        let (set, problems) = compile(&[
            rule("explorer.exe", None, &[0]),
            rule("tool.exe", Some(r"C:\Windows\System32\tool.exe"), &[0]),
            rule(r"D:\x\tool.exe", None, &[0]),
            rule("tool.exe", Some(r"D:\x\other.exe"), &[0]),
            rule("a.exe", None, &[]),
            rule("b.exe", None, &[8]),
        ]);
        assert_eq!(
            problems,
            [
                Problem::Protected,
                Problem::WindowsDir,
                Problem::BadName,
                Problem::PathMismatch,
                Problem::Cpus,
                Problem::Cpus,
            ]
        );
        assert!(set.is_empty());
    }

    #[test]
    fn disabled_rules_are_not_used() {
        let mut off = rule("game.exe", None, &[0]);
        off.enabled = false;
        let (set, problems) = compile(&[off]);
        assert!(problems.is_empty() && set.is_empty());
    }

    #[test]
    fn compiles_cpu_set_ids() {
        let (set, _) = compile(&[rule("a.exe", None, &[2, 0])]);
        let rule = set.select("a.exe", None).unwrap();
        assert_eq!((rule.mask, &rule.cpu_set_ids[..]), (0b101, &[256, 258][..]));
    }

    #[test]
    fn every_problem_has_a_translation() {
        let (i18n, _) = crate::i18n::I18n::load(&[]);
        for p in [
            Problem::BadName,
            Problem::Protected,
            Problem::WindowsDir,
            Problem::PathMismatch,
            Problem::Cpus,
            Problem::Duplicate,
        ] {
            assert_ne!(i18n.t(p.key()), p.key());
        }
    }
}
