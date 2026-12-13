// SPDX-License-Identifier: GPL-3.0-only
//! What the settings window edits. Pure logic without WinAPI.

use std::collections::BTreeSet;

use crate::config::{Mode, Rule};
use crate::rules::{Problem, file_name};
use crate::safety;
use crate::topology::{CoreType, Topology};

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

/// A click on a core: all of its threads go on, or all off when all were on.
pub fn toggle_core(cpus: &mut Vec<u32>, lps: &[u32]) {
    let whole = lps.iter().all(|lp| cpus.contains(lp));
    cpus.retain(|c| !lps.contains(c));
    if !whole {
        cpus.extend_from_slice(lps);
        cpus.sort_unstable();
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

// The two switches of a rule, "without E cores" and "without HT/SMT", are not
// stored: they describe the selection. A switch is on when the selection holds
// none of those processors, so clicks in the grid and presets move it too.
// Turning one on or off edits the selection and keeps the other one as it was.

// Sets of processors are masks: bit N = logical processor N (group 0).

fn mask(lps: impl Iterator<Item = u32>) -> u64 {
    lps.filter(|&lp| lp < 64).fold(0, |mask, lp| mask | 1 << lp)
}

/// Every thread of the cores that have a processor in `of`.
fn whole_cores(topology: &Topology, of: u64) -> u64 {
    let cpus = &topology.cpus;
    mask(
        cpus.iter()
            .filter(|c| {
                cpus.iter().any(|s| {
                    s.core_index == c.core_index && s.index < 64 && of & (1 << s.index) != 0
                })
            })
            .map(|c| c.index),
    )
}

/// Logical processors that are not the first thread of their core.
fn second_threads(topology: &Topology) -> u64 {
    let cpus = topology.cpus.iter().enumerate();
    mask(
        cpus.filter(|(n, c)| {
            topology.cpus[..*n]
                .iter()
                .any(|earlier| earlier.core_index == c.core_index)
        })
        .map(|(_, c)| c.index),
    )
}

/// E and LP-E processors; none on a processor with one kind of cores.
fn efficiency(topology: &Topology) -> u64 {
    mask(
        topology
            .cpus
            .iter()
            .filter(|c| {
                topology
                    .core_type(c)
                    .is_some_and(|kind| kind != CoreType::Performance)
            })
            .map(|c| c.index),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    NoECores,
    NoSmt,
}

impl Filter {
    fn excluded(self, topology: &Topology) -> u64 {
        match self {
            Self::NoECores => efficiency(topology),
            Self::NoSmt => second_threads(topology),
        }
    }

    /// This processor has what the switch leaves out.
    pub fn offered(self, topology: &Topology) -> bool {
        self.excluded(topology) != 0
    }

    pub fn is_on(self, topology: &Topology, cpus: &[u32]) -> bool {
        !cpus.is_empty() && mask(cpus.iter().copied()) & self.excluded(topology) == 0
    }

    /// Whether flipping the switch would change anything: "without HT/SMT"
    /// has nothing to do when no selected core has a second thread.
    pub fn usable(self, topology: &Topology, cpus: &[u32]) -> bool {
        let mut flipped = cpus.to_vec();
        self.set(topology, &mut flipped, !self.is_on(topology, cpus));
        flipped != cpus
    }

    pub fn set(self, topology: &Topology, cpus: &mut Vec<u32>, on: bool) {
        let selected = mask(cpus.iter().copied());
        let second = second_threads(topology);
        let result = match (self, on) {
            // The same cores, one thread each.
            (Self::NoSmt, true) => whole_cores(topology, selected) & !second,
            // The same cores, every thread.
            (Self::NoSmt, false) => selected | whole_cores(topology, selected),
            (Self::NoECores, _) => {
                let e = efficiency(topology);
                // What the other switch allows.
                let allowed = if Self::NoSmt.is_on(topology, cpus) {
                    !second
                } else {
                    u64::MAX
                };
                match (on, selected & !e) {
                    // Only E cores were selected: take all the others.
                    (true, 0) => mask(topology.cpus.iter().map(|c| c.index)) & !e & allowed,
                    (true, rest) => rest,
                    (false, _) => selected | (e & allowed),
                }
            }
        };
        *cpus = crate::topology::bits(result);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Core {
    /// Numbered from 0 in the order they appear.
    pub number: usize,
    /// None on a processor with one kind of cores.
    pub kind: Option<CoreType>,
    /// Logical processors; every one after the first is an SMT sibling.
    pub lps: Vec<u32>,
}

/// Cores that share one L3 cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheGroup {
    /// Position in `Topology::l3`; None for cores no cache was reported for.
    pub l3: Option<usize>,
    pub size_mb: u64,
    pub vcache: bool,
    pub cores: Vec<Core>,
}

pub fn grid(topology: &Topology) -> Vec<CacheGroup> {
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
                vcache: l3.is_some_and(|n| topology.is_vcache(n)),
                cores: Vec::new(),
            });
            groups.len() - 1
        });
        let kind = topology.core_type(cpu);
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
    fn a_core_goes_on_and_off_as_a_whole() {
        let mut cpus = vec![0, 4];
        toggle_core(&mut cpus, &[2, 3]);
        assert_eq!(cpus, [0, 2, 3, 4]);
        toggle_core(&mut cpus, &[2, 3]);
        assert_eq!(cpus, [0, 4]);
        // Half a core becomes a whole one first.
        toggle_core(&mut cpus, &[4, 5]);
        assert_eq!(cpus, [0, 4, 5]);
    }

    #[test]
    fn grid_groups_by_cache_and_core() {
        let grid = grid(&hybrid());
        assert_eq!(grid.len(), 2);
        assert_eq!(grid[0].cores[1].lps, [2, 3]);
        assert_eq!(grid[0].cores[0].kind, Some(CoreType::Performance));
        assert_eq!(grid[1].cores[1].kind, Some(CoreType::Efficiency));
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

    use crate::topology::samples;

    fn all(t: &Topology) -> Vec<u32> {
        t.cpus.iter().map(|c| c.index).collect()
    }

    #[test]
    fn switches_are_offered_only_where_they_mean_something() {
        let offered = |t: Topology| (Filter::NoECores.offered(&t), Filter::NoSmt.offered(&t));
        assert_eq!(offered(samples::ryzen_7950x3d()), (false, true));
        assert_eq!(offered(samples::core_12400()), (false, true));
        assert_eq!(offered(samples::core_14700k()), (true, true));
        assert_eq!(offered(samples::core_ultra_285k()), (true, false));
        assert_eq!(offered(samples::core_ultra_155h()), (true, true));
    }

    #[test]
    fn switches_combine_and_undo() {
        let t = samples::core_ultra_155h();
        let mut cpus = all(&t);
        let state = |cpus: &[u32]| {
            (
                Filter::NoECores.is_on(&t, cpus),
                Filter::NoSmt.is_on(&t, cpus),
            )
        };
        assert_eq!(state(&cpus), (false, false));
        Filter::NoECores.set(&t, &mut cpus, true);
        assert_eq!(cpus, (0..12).collect::<Vec<_>>());
        Filter::NoSmt.set(&t, &mut cpus, true);
        assert_eq!(cpus, [0, 2, 4, 6, 8, 10]);
        assert_eq!(state(&cpus), (true, true));
        // Switching one off keeps the other.
        Filter::NoECores.set(&t, &mut cpus, false);
        assert_eq!(state(&cpus), (false, true));
        assert_eq!(cpus.len(), 16);
        Filter::NoSmt.set(&t, &mut cpus, false);
        assert_eq!(cpus, all(&t));
        assert_eq!(state(&[]), (false, false));
    }

    #[test]
    fn switches_follow_manual_choices() {
        let t = samples::core_14700k();
        // Second threads of two cores: the cores stay, with their first one.
        let mut cpus = vec![1, 3];
        Filter::NoSmt.set(&t, &mut cpus, true);
        assert_eq!(cpus, [0, 2]);
        Filter::NoSmt.set(&t, &mut cpus, false);
        assert_eq!(cpus, [0, 1, 2, 3]);
        // Only E cores selected: leaving them out takes the P cores instead.
        let mut cpus = vec![16, 17];
        assert!(!Filter::NoSmt.usable(&t, &cpus));
        Filter::NoECores.set(&t, &mut cpus, true);
        assert_eq!(cpus, [0, 2, 4, 6, 8, 10, 12, 14]);
    }

    #[test]
    fn cores_without_l3_are_shown() {
        let grid = grid(&samples::core_ultra_155h());
        assert_eq!(grid.len(), 2);
        assert_eq!(grid[1].l3, None);
        assert_eq!(grid[1].cores.len(), 2);
        assert_eq!(grid[1].cores[0].kind, Some(CoreType::LowPower));
    }
}
