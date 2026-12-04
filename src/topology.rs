// SPDX-License-Identifier: GPL-3.0-only
//! CPU topology: GetSystemCpuSetInformation (set IDs, core index, LLC index,
//! efficiency class, group) + GetLogicalProcessorInformationEx(RelationCache)
//! for L3 sizes. Stage 1.
#![allow(dead_code)]

/// One logical processor as Windows sees it.
#[derive(Debug, Clone)]
pub struct LogicalCpu {
    pub index: u32,           // LogicalProcessorIndex (group 0)
    pub cpu_set_id: u32,      // ID for SetProcessDefaultCpuSets
    pub core_index: u32,      // same physical core = SMT siblings
    pub llc_index: u32,       // shared L3 = same CCD / cluster
    pub efficiency_class: u8, // higher = faster core (P-core)
    pub group: u16,
}

/// Ready-made selections shown in the UI, only when they make sense on this CPU.
#[derive(Debug, Clone)]
pub struct Preset {
    pub id: &'static str, // "all", "p_cores", "e_cores", "no_smt", "llc_0", "largest_l3"
    pub cpus: Vec<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Topology {
    pub cpus: Vec<LogicalCpu>,
    /// More than one processor group (> 64 LP): v1 is read-only there.
    pub multi_group: bool,
}
