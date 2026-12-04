// SPDX-License-Identifier: GPL-3.0-only
//! What the settings window edits. Pure logic without WinAPI.

use std::collections::BTreeSet;

use crate::config::{Mode, Rule};
use crate::rules::{Problem, file_name};
use crate::safety;
use crate::topology::Topology;

/// One rule being edited. `path` is the last known full path; `rule.path` is
/// set only while the rule is bound to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub rule: Rule,
    pub path: Option<String>,
}

impl Item {
    pub fn bind_path(&mut self, bound: bool) {
        self.rule.path = if bound { self.path.clone() } else { None };
    }

    pub fn toggle(&mut self, lp: u32) {
        match self.rule.cpus.iter().position(|&c| c == lp) {
            Some(at) => {
                self.rule.cpus.remove(at);
            }
            None => {
                self.rule.cpus.push(lp);
                self.rule.cpus.sort_unstable();
            }
        }
    }
}

pub fn items(rules: &[Rule]) -> Vec<Item> {
    rules
        .iter()
        .map(|rule| Item {
            path: rule.path.clone(),
            rule: rule.clone(),
        })
        .collect()
}

pub fn rules(items: &[Item]) -> Vec<Rule> {
    items.iter().map(|i| i.rule.clone()).collect()
}

/// Why a program cannot get a rule at all (SECURITY.md 3).
pub fn refused(name: &str, path: Option<&str>, windows_dir: &str) -> Option<Problem> {
    if safety::is_protected_name(name) {
        Some(Problem::Protected)
    } else if path.is_some_and(|p| safety::is_under_windows_dir(p, windows_dir)) {
        Some(Problem::WindowsDir)
    } else {
        None
    }
}

/// Adds a rule (CPU Sets, every processor, not bound to the path) and returns
/// its position. A program that already has a matching rule is not doubled.
pub fn add(items: &mut Vec<Item>, name: &str, path: Option<&str>, cpus: &[u32]) -> usize {
    let name = if name.is_empty() {
        path.map_or("", file_name)
    } else {
        name
    };
    let wanted = safety::normalize_exe(name);
    let same = |i: &Item| {
        safety::normalize_exe(&i.rule.exe) == wanted
            && i.rule
                .path
                .as_deref()
                .is_none_or(|p| path.is_some_and(|q| p.eq_ignore_ascii_case(q)))
    };
    if let Some(at) = items.iter().position(same) {
        return at;
    }
    items.push(Item {
        rule: Rule {
            exe: name.to_owned(),
            path: None,
            mode: Mode::CpuSets,
            cpus: cpus.to_vec(),
            enabled: true,
        },
        path: path.map(str::to_owned),
    });
    items.len() - 1
}

/// How many physical cores the selection touches.
pub fn physical_cores(topology: &Topology, cpus: &[u32]) -> usize {
    topology
        .cpus
        .iter()
        .filter(|c| cpus.contains(&c.index))
        .map(|c| (c.group, c.core_index))
        .collect::<BTreeSet<_>>()
        .len()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreKind {
    Performance,
    Efficiency,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Core {
    /// Numbered from 0 in the order they appear.
    pub number: usize,
    /// None on a processor with one kind of cores.
    pub kind: Option<CoreKind>,
    /// Logical processors; every one after the first is an SMT sibling.
    pub lps: Vec<u32>,
}

/// Cores that share one L3 cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheGroup {
    /// Position in `Topology::l3`; None when no cache was reported.
    pub l3: Option<usize>,
    pub size_mb: u64,
    pub cores: Vec<Core>,
}

pub fn grid(topology: &Topology) -> Vec<CacheGroup> {
    let top = topology.cpus.iter().map(|c| c.efficiency_class).max();
    let hybrid = topology
        .cpus
        .iter()
        .any(|c| Some(c.efficiency_class) != top);
    let mut groups: Vec<CacheGroup> = Vec::new();
    // (core index, group position, position in the group)
    let mut seen: Vec<(u32, usize, usize)> = Vec::new();
    for cpu in &topology.cpus {
        if let Some(&(_, g, c)) = seen.iter().find(|s| s.0 == cpu.core_index) {
            groups[g].cores[c].lps.push(cpu.index);
            continue;
        }
        let l3 = topology.l3_of(cpu);
        let g = groups.iter().position(|g| g.l3 == l3).unwrap_or_else(|| {
            groups.push(CacheGroup {
                l3,
                size_mb: l3.map_or(0, |n| topology.l3[n].size_bytes / (1024 * 1024)),
                cores: Vec::new(),
            });
            groups.len() - 1
        });
        let kind = hybrid.then_some(if Some(cpu.efficiency_class) == top {
            CoreKind::Performance
        } else {
            CoreKind::Efficiency
        });
        seen.push((cpu.core_index, g, groups[g].cores.len()));
        groups[g].cores.push(Core {
            number: seen.len() - 1,
            kind,
            lps: vec![cpu.index],
        });
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::{L3Cache, LogicalCpu};

    /// 2 P-cores with SMT and 2 E-cores, on two L3 caches.
    fn hybrid() -> Topology {
        let cpu = |index, core_index, class| LogicalCpu {
            index,
            cpu_set_id: 256 + index,
            core_index,
            llc_index: 0,
            efficiency_class: class,
            group: 0,
        };
        let l3 = |mask| L3Cache {
            size_bytes: 32 * 1024 * 1024,
            group: 0,
            mask,
        };
        Topology::new(
            vec![
                cpu(0, 0, 1),
                cpu(1, 0, 1),
                cpu(2, 2, 1),
                cpu(3, 2, 1),
                cpu(4, 4, 0),
                cpu(5, 5, 0),
            ],
            vec![l3(0b00_1111), l3(0b11_0000)],
        )
    }

    #[test]
    fn grid_groups_by_cache_and_core() {
        let grid = grid(&hybrid());
        assert_eq!(grid.len(), 2);
        assert_eq!(grid[0].cores[1].lps, [2, 3]);
        assert_eq!(grid[0].cores[0].kind, Some(CoreKind::Performance));
        assert_eq!(grid[1].cores[1].kind, Some(CoreKind::Efficiency));
        assert_eq!(grid[1].cores[1].number, 3);
    }

    #[test]
    fn counts_physical_cores_not_threads() {
        assert_eq!(physical_cores(&hybrid(), &[0, 1]), 1);
        assert_eq!(physical_cores(&hybrid(), &[0, 2, 4]), 3);
        assert_eq!(physical_cores(&hybrid(), &[]), 0);
    }

    #[test]
    fn adding_does_not_double_and_defaults_to_cpu_sets() {
        let mut list = Vec::new();
        let first = add(&mut list, "Game.exe", Some(r"D:\g\Game.exe"), &[0]);
        assert_eq!(add(&mut list, "game.exe", None, &[1]), first);
        assert_eq!(list[0].rule.mode, Mode::CpuSets);
        assert_eq!(list[0].rule.path, None);
        list[0].bind_path(true);
        // Bound to one path: another copy gets its own rule.
        assert_eq!(add(&mut list, "game.exe", Some(r"E:\Game.exe"), &[0]), 1);
        list[0].bind_path(false);
        assert_eq!(list[0].path.as_deref(), Some(r"D:\g\Game.exe"));
    }

    #[test]
    fn toggling_keeps_order() {
        let mut list = Vec::new();
        add(&mut list, "a.exe", None, &[2]);
        list[0].toggle(0);
        list[0].toggle(2);
        list[0].toggle(5);
        assert_eq!(rules(&list)[0].cpus, [0, 5]);
    }

    #[test]
    fn system_programs_are_refused() {
        let win = r"C:\Windows";
        assert_eq!(refused("dwm.exe", None, win), Some(Problem::Protected));
        assert_eq!(
            refused("x.exe", Some(r"C:\Windows\x.exe"), win),
            Some(Problem::WindowsDir)
        );
        assert_eq!(refused("x.exe", Some(r"D:\x.exe"), win), None);
    }
}
