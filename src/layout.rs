// SPDX-License-Identifier: GPL-3.0-only
//! Where the processors go: the core map of the rule editor and the small
//! map of each rule in the list. Pure code, logical (96 DPI) pixels.

use crate::editor::{CacheGroup, Core};
use crate::topology::CoreType;

/// Height of a block heading and the space under it.
pub const HEADING: i32 = 16;
pub const HEADING_GAP: i32 = 5;
/// Between two threads of one core, and between the cells and the core name.
pub const THREAD_GAP: i32 = 2;
/// Between two lines of blocks.
pub const LINE_GAP: i32 = 8;
/// Between two blocks on one line.
const BLOCK_GAP: i32 = 14;

/// What the heading of a block says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Title {
    /// Position in `Topology::l3`.
    pub l3: Option<usize>,
    pub size_mb: u64,
    pub vcache: bool,
    /// None on a processor with one kind of cores.
    pub kind: Option<CoreType>,
    /// The block has cores with a second thread.
    pub smt: bool,
    /// There is more than one L3 cache.
    pub numbered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub x: i32,
    pub w: i32,
    /// None on the continuation of a wrapped block.
    pub title: Option<Title>,
    pub cores: Vec<Core>,
    /// Left edge of each core, from the left of the map.
    pub lefts: Vec<i32>,
    pub cell_w: i32,
    pub cell_h: i32,
    pub label_h: i32,
}

/// Blocks side by side; the unit of scrolling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub blocks: Vec<Block>,
}

impl Block {
    fn threads(&self) -> i32 {
        self.cores.iter().map(|c| c.lps.len()).max().unwrap_or(1) as i32
    }

    /// Top of the cells, from the top of the line.
    pub fn cells_top(&self) -> i32 {
        if self.title.is_some() {
            HEADING + HEADING_GAP
        } else {
            0
        }
    }

    /// Top of the core names, from the top of the line.
    pub fn labels_top(&self) -> i32 {
        self.cells_top() + self.threads() * (self.cell_h + THREAD_GAP)
    }

    pub fn height(&self) -> i32 {
        self.labels_top() + self.label_h
    }
}

impl Line {
    pub fn height(&self) -> i32 {
        self.blocks.iter().map(Block::height).max().unwrap_or(0)
    }
}

/// Height of the whole map.
pub fn height(lines: &[Line]) -> i32 {
    let all: i32 = lines.iter().map(|l| l.height() + LINE_GAP).sum();
    (all - LINE_GAP).max(0)
}

/// Cores of one cache and one kind.
fn split(groups: &[CacheGroup]) -> Vec<(Title, Vec<Core>)> {
    let numbered = groups.iter().filter(|g| g.l3.is_some()).count() > 1;
    let mut out = Vec::new();
    for kind in [
        Some(CoreType::Performance),
        Some(CoreType::Efficiency),
        Some(CoreType::LowPower),
        None,
    ] {
        for group in groups {
            let cores: Vec<Core> = group
                .cores
                .iter()
                .filter(|c| c.kind == kind)
                .cloned()
                .collect();
            if cores.is_empty() {
                continue;
            }
            let title = Title {
                l3: group.l3,
                size_mb: group.size_mb,
                vcache: group.vcache,
                kind,
                smt: cores.iter().any(|c| c.lps.len() > 1),
                numbered,
            };
            out.push((title, cores));
        }
    }
    out
}

fn row_width(count: i32, cell: i32, gap: i32) -> i32 {
    count * (cell + gap) - gap
}

/// The widest cell (and its gap) with which `count` cores fit `width`.
fn cell_width(count: i32, width: i32) -> (i32, i32) {
    [(54, 6), (36, 4)]
        .into_iter()
        .find(|&(cell, gap)| row_width(count, cell, gap) <= width)
        .unwrap_or((26, 3))
}

fn cell_height(blocks: usize, title: &Title) -> i32 {
    match blocks {
        1 => 34,
        2 if !title.smt => 26,
        2 if title.kind.is_some() => 28,
        2 => 24,
        _ => 22,
    }
}

/// The map of `groups` in a column `width` wide. `compact` = the screen is low.
pub fn core_map(groups: &[CacheGroup], width: i32, compact: bool) -> Vec<Line> {
    let parts = split(groups);
    let count = parts.len();
    // Three blocks and more: two on a line while they fit.
    let half = (width - BLOCK_GAP) / 2;
    let paired = count >= 3
        && parts
            .iter()
            .all(|(_, cores)| row_width(cores.len() as i32, 26, 3) <= half);
    let mut lines: Vec<Line> = Vec::new();
    for (n, (title, cores)) in parts.into_iter().enumerate() {
        let (cell_w, gap) = if paired {
            (26, 3)
        } else {
            cell_width(cores.len() as i32, width)
        };
        let per_line = (((width + gap) / (cell_w + gap)).max(1)) as usize;
        let cell_h = cell_height(count, &title) - if compact { 4 } else { 0 };
        let label_h = match count {
            1 => 16,
            2 => 14,
            _ => 13,
        };
        let right = paired && n % 2 == 1;
        let x = if right { half + BLOCK_GAP } else { 0 };
        let w = if paired { half } else { width };
        for (row, chunk) in cores.chunks(per_line).enumerate() {
            let block = Block {
                x,
                w,
                title: (row == 0).then(|| title.clone()),
                lefts: (0..chunk.len() as i32)
                    .map(|i| x + i * (cell_w + gap))
                    .collect(),
                cores: chunk.to_vec(),
                cell_w,
                cell_h,
                label_h,
            };
            match lines.last_mut() {
                Some(line) if right => line.blocks.push(block),
                _ => lines.push(Line {
                    blocks: vec![block],
                }),
            }
        }
    }
    lines
}

/// One square of the small map: a thread, or the used share of a cache.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dot {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    /// 0 = not selected, 1 = selected; in between only for cache bars.
    pub fill: f32,
}

/// The small map of a rule. Up to 20 cores one column each; above that one bar
/// per cache, so it still fits a list row.
pub fn mini_map(groups: &[CacheGroup], selected: &[u32]) -> Vec<Dot> {
    let cores: Vec<&Core> = groups.iter().flat_map(|g| &g.cores).collect();
    let on = |lp: &u32| selected.contains(lp);
    if cores.len() > 20 {
        let n = groups.len() as i32;
        let w = ((128 - 4 * (n - 1)) / n.max(1)).clamp(4, 22);
        return groups
            .iter()
            .zip(0..)
            .map(|(group, i)| {
                let lps = || group.cores.iter().flat_map(|c| &c.lps);
                let used = lps().filter(|lp| on(lp)).count();
                Dot {
                    x: i * (w + 4),
                    y: 1,
                    w,
                    h: 7,
                    fill: used as f32 / lps().count().max(1) as f32,
                }
            })
            .collect();
    }
    let (w, gap) = match cores.len() {
        0..=8 => (6, 2),
        9..=12 => (5, 1),
        _ => (4, 1),
    };
    cores
        .iter()
        .zip(0..)
        .flat_map(|(core, i)| {
            let h = if core.lps.len() == 1 { 9 } else { 4 };
            core.lps.iter().zip(0..).map(move |(lp, thread)| Dot {
                x: i * (w + gap),
                y: thread * 5,
                w,
                h,
                fill: if on(lp) { 1.0 } else { 0.0 },
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::editor::grid;
    use crate::topology::Topology;
    use crate::topology::samples::*;

    const WIDTH: i32 = 483;

    fn map(t: &Topology) -> Vec<Line> {
        core_map(&grid(t), WIDTH, false)
    }

    /// Every logical processor exactly once, nothing outside the column.
    fn check(t: &Topology, lines: &[Line]) {
        let mut lps: Vec<u32> = lines
            .iter()
            .flat_map(|l| &l.blocks)
            .flat_map(|b| {
                for &left in &b.lefts {
                    assert!(left >= 0 && left + b.cell_w <= WIDTH, "{left}");
                }
                b.cores.iter().flat_map(|c| c.lps.clone())
            })
            .collect();
        lps.sort_unstable();
        let all: Vec<u32> = t.cpus.iter().map(|c| c.index).collect();
        assert_eq!(lps, all);
    }

    #[test]
    fn one_cache_is_one_tall_row() {
        let t = ryzen_7800x3d();
        let lines = map(&t);
        check(&t, &lines);
        let block = &lines[0].blocks[0];
        assert_eq!((lines.len(), block.cell_w, block.cell_h), (1, 54, 34));
        assert_eq!(height(&lines), 16 + 5 + 2 * 36 + 16);
        assert!(
            block
                .title
                .as_ref()
                .is_some_and(|t| t.vcache && !t.numbered)
        );
    }

    #[test]
    fn two_ccds_are_two_rows_and_compact_is_lower() {
        let t = ryzen_7950x3d();
        let lines = map(&t);
        check(&t, &lines);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].blocks[0].cell_h, 24);
        let compact = core_map(&grid(&t), WIDTH, true);
        assert_eq!(height(&lines) - height(&compact), 2 * 2 * 4);
    }

    #[test]
    fn hybrid_splits_by_kind_and_narrows_the_e_cores() {
        let t = core_14700k();
        let lines = map(&t);
        check(&t, &lines);
        let kinds: Vec<_> = lines
            .iter()
            .map(|l| (l.blocks[0].title.as_ref().unwrap().kind, l.blocks[0].cell_w))
            .collect();
        assert_eq!(
            kinds,
            [
                (Some(CoreType::Performance), 54),
                (Some(CoreType::Efficiency), 36)
            ]
        );
        for t in [core_ultra_285k(), core_ultra_155h()] {
            check(&t, &map(&t));
        }
    }

    #[test]
    fn four_caches_pair_up_and_64_threads_fit() {
        let caches = (0..4).map(|n| l3(32, 0xFFFF << (16 * n))).collect();
        let t = Topology::new(cpus(&[(2, 0); 32]), caches);
        let lines = map(&t);
        check(&t, &lines);
        assert_eq!((lines.len(), lines[0].blocks.len()), (2, 2));
        assert!(height(&lines) <= 180);
    }

    #[test]
    fn many_cores_wrap_and_only_the_first_row_is_titled() {
        let t = Topology::new(cpus(&[(1, 0); 64]), Vec::new());
        let lines = map(&t);
        check(&t, &lines);
        assert_eq!(lines.len(), 4);
        assert!(lines[1].blocks[0].title.is_none());
        assert!(map(&Topology::default()).is_empty());
        assert_eq!(height(&[]), 0);
    }

    #[test]
    fn mini_map_marks_selected_threads() {
        let t = ryzen_7800x3d();
        let dots = mini_map(&grid(&t), &[0, 2]);
        assert_eq!(dots.len(), 16);
        assert_eq!(dots.iter().filter(|d| d.fill == 1.0).count(), 2);
        assert_eq!(dots[14].x, 7 * 8);
    }

    #[test]
    fn mini_map_of_a_big_processor_is_one_bar_per_cache() {
        let caches = (0..4).map(|n| l3(32, 0xFFFF << (16 * n))).collect();
        let t = Topology::new(cpus(&[(2, 0); 32]), caches);
        let dots = mini_map(&grid(&t), &(0..16).collect::<Vec<_>>());
        assert_eq!(dots.len(), 4);
        assert_eq!((dots[0].fill, dots[1].fill), (1.0, 0.0));
        assert!(dots.last().is_some_and(|d| d.x + d.w <= 128));
    }
}
