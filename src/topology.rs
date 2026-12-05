// SPDX-License-Identifier: GPL-3.0-only
//! CPU topology: GetSystemCpuSetInformation (set IDs, core index, LLC index,
//! efficiency class, group) + GetLogicalProcessorInformationEx(RelationCache)
//! for L3 sizes and masks.
//!
//! Everything outside the `win` submodule is pure logic without WinAPI.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::i18n::I18n;

/// One logical processor as Windows sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalCpu {
    /// LogicalProcessorIndex, relative to its processor group.
    pub index: u32,
    /// ID for SetProcessDefaultCpuSets.
    pub cpu_set_id: u32,
    /// Same value (within a group) = SMT siblings of one physical core.
    pub core_index: u32,
    /// LastLevelCacheIndex as reported by the CPU Sets API.
    pub llc_index: u32,
    /// Higher = faster core (P-core).
    pub efficiency_class: u8,
    pub group: u16,
}

/// One L3 cache and the logical processors that share it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct L3Cache {
    pub size_bytes: u64,
    pub group: u16,
    /// Bit N = logical processor N of `group`.
    pub mask: u64,
}

impl L3Cache {
    fn contains(&self, cpu: &LogicalCpu) -> bool {
        cpu.group == self.group && cpu.index < 64 && self.mask & (1 << cpu.index) != 0
    }
}

/// Kind of a core on a processor with more than one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoreType {
    Performance,
    Efficiency,
    /// An efficiency core outside every L3 cache (Intel LP-E).
    LowPower,
}

impl CoreType {
    /// Short mark, the same in every language.
    pub fn mark(self) -> &'static str {
        match self {
            Self::Performance => "P",
            Self::Efficiency => "E",
            Self::LowPower => "LP-E",
        }
    }
}

/// Smallest L3 that includes stacked 3D V-Cache (96 MB per die today).
const VCACHE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetId {
    All,
    NoSmt,
    PCores,
    ECores,
    /// Position in `Topology::l3`.
    Llc(usize),
    LargestL3,
}

impl PresetId {
    /// Stable identifier, independent of the UI language.
    pub fn id(self) -> String {
        match self {
            Self::All => "all".into(),
            Self::NoSmt => "no_smt".into(),
            Self::PCores => "p_cores".into(),
            Self::ECores => "e_cores".into(),
            Self::Llc(n) => format!("llc_{n}"),
            Self::LargestL3 => "largest_l3".into(),
        }
    }

    /// Translated name shown to the user.
    /// `smt`: the vendor's word for it, see `Topology::smt_key`.
    pub fn label(self, i18n: &I18n, smt: &str) -> String {
        let key = match self {
            Self::All => "preset.all",
            Self::NoSmt => return i18n.t_args("preset.no_smt", &[("smt", smt)]),
            Self::PCores => "preset.p_cores",
            Self::ECores => "preset.e_cores",
            Self::Llc(n) => return i18n.t_args("preset.llc", &[("index", &n.to_string())]),
            Self::LargestL3 => "preset.largest_l3",
        };
        i18n.t(key).to_owned()
    }
}

/// Ready-made selections shown in the UI, only when they make sense on this CPU.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preset {
    pub id: PresetId,
    /// Logical processor indexes (group 0), ascending.
    pub cpus: Vec<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Topology {
    /// Processor name from CPUID; empty when unknown.
    pub brand: String,
    /// Sorted by (group, index).
    pub cpus: Vec<LogicalCpu>,
    /// Sorted by (group, first logical processor).
    pub l3: Vec<L3Cache>,
}

impl Topology {
    pub fn new(mut cpus: Vec<LogicalCpu>, mut l3: Vec<L3Cache>) -> Self {
        cpus.sort_by_key(|c| (c.group, c.index));
        l3.retain(|c| c.mask != 0);
        l3.sort_by_key(|c| (c.group, c.mask.trailing_zeros()));
        Self {
            brand: String::new(),
            cpus,
            l3,
        }
    }

    /// What the vendor calls two threads on a core: Intel "HT", AMD and
    /// anything else "SMT". The key of the word in the locales.
    pub fn smt_key(&self) -> &'static str {
        if self.brand.contains("Intel") {
            "ui.term_ht"
        } else {
            "ui.term_smt"
        }
    }

    /// More than one processor group (> 64 LP): v1 is read-only there.
    pub fn multi_group(&self) -> bool {
        self.cpus
            .iter()
            .map(|c| c.group)
            .collect::<BTreeSet<_>>()
            .len()
            > 1
    }

    pub fn core_count(&self) -> usize {
        self.cpus
            .iter()
            .map(|c| (c.group, c.core_index))
            .collect::<BTreeSet<_>>()
            .len()
    }

    /// Position in `l3` of the cache this processor uses.
    pub fn l3_of(&self, cpu: &LogicalCpu) -> Option<usize> {
        self.l3.iter().position(|c| c.contains(cpu))
    }

    /// None on a processor with one kind of cores. `p`/`e` come from the
    /// efficiency class; an E core that no L3 cache serves, on a processor
    /// that has L3, is a low-power one.
    pub fn core_type(&self, cpu: &LogicalCpu) -> Option<CoreType> {
        let top = self.cpus.iter().map(|c| c.efficiency_class).max()?;
        if self.cpus.iter().all(|c| c.efficiency_class == top) {
            None
        } else if cpu.efficiency_class == top {
            Some(CoreType::Performance)
        } else if !self.l3.is_empty() && self.l3_of(cpu).is_none() {
            Some(CoreType::LowPower)
        } else {
            Some(CoreType::Efficiency)
        }
    }

    /// Whether `l3[n]` carries 3D V-Cache. Claimed only when all of these
    /// hold: an AMD processor whose name says "X3D", and this cache is the
    /// largest one and at least 64 MB. Several caches can qualify.
    pub fn is_vcache(&self, n: usize) -> bool {
        let largest = self.l3.iter().map(|c| c.size_bytes).max();
        self.brand.starts_with("AMD ")
            && self.brand.contains("X3D")
            && self
                .l3
                .get(n)
                .is_some_and(|c| c.size_bytes >= VCACHE_BYTES && Some(c.size_bytes) == largest)
    }

    fn select(&self, keep: impl Fn(&LogicalCpu) -> bool) -> Vec<u32> {
        self.cpus
            .iter()
            .filter(|c| keep(c))
            .map(|c| c.index)
            .collect()
    }

    /// Presets that make sense on this CPU. None with several processor
    /// groups, because nothing can be applied there.
    pub fn presets(&self) -> Vec<Preset> {
        if self.cpus.is_empty() || self.multi_group() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut add = |id, cpus: Vec<u32>| {
            if !cpus.is_empty() {
                out.push(Preset { id, cpus });
            }
        };

        add(PresetId::All, self.select(|_| true));

        if self.core_count() < self.cpus.len() {
            let mut seen = BTreeSet::new();
            let first_of_core = self
                .cpus
                .iter()
                .filter(|c| seen.insert(c.core_index))
                .map(|c| c.index)
                .collect();
            add(PresetId::NoSmt, first_of_core);
        }

        let classes: BTreeSet<u8> = self.cpus.iter().map(|c| c.efficiency_class).collect();
        if classes.len() > 1
            && let Some(&top) = classes.last()
        {
            add(PresetId::PCores, self.select(|c| c.efficiency_class == top));
            add(PresetId::ECores, self.select(|c| c.efficiency_class != top));
        }

        if self.l3.len() > 1 {
            for (n, cache) in self.l3.iter().enumerate() {
                add(PresetId::Llc(n), self.select(|c| cache.contains(c)));
            }
        }

        let sizes: BTreeSet<u64> = self.l3.iter().map(|c| c.size_bytes).collect();
        if sizes.len() > 1
            && let Some(&largest) = sizes.last()
        {
            let cpus = self.select(|c| {
                self.l3
                    .iter()
                    .any(|l| l.size_bytes == largest && l.contains(c))
            });
            add(PresetId::LargestL3, cpus);
        }
        out
    }

    /// Text printed by `affix --topology`.
    pub fn report(&self, i18n: &I18n) -> String {
        // Writing into a String cannot fail, so the results are ignored.
        let mut out = String::new();
        let name = if self.brand.is_empty() {
            i18n.t("inspect.unknown")
        } else {
            &self.brand
        };
        let _ = writeln!(out, "Affix {}", crate::VERSION);
        let _ = writeln!(out, "{}", i18n.t_args("topology.cpu", &[("name", name)]));
        let count = |key: &str, n: usize| i18n.t_args(key, &[("count", &n.to_string())]);
        let _ = writeln!(out, "{}", count("topology.logical", self.cpus.len()));
        let _ = writeln!(out, "{}", count("topology.cores", self.core_count()));
        let groups: BTreeSet<u16> = self.cpus.iter().map(|c| c.group).collect();
        let _ = writeln!(out, "{}", count("topology.groups", groups.len()));

        let headers = [
            "topology.col_group",
            "topology.col_lp",
            "topology.col_core",
            "topology.col_set_id",
            "topology.col_l3",
            "topology.col_llc",
            "topology.col_class",
            "topology.col_type",
        ]
        .map(|key| i18n.t(key));
        let _ = writeln!(out, "\n{}", headers.join("  "));
        // Cores are numbered from 0 in the order they appear.
        let mut cores: Vec<(u16, u32)> = Vec::new();
        for cpu in &self.cpus {
            let key = (cpu.group, cpu.core_index);
            let core = cores.iter().position(|&k| k == key).unwrap_or_else(|| {
                cores.push(key);
                cores.len() - 1
            });
            let values = [
                cpu.group.to_string(),
                cpu.index.to_string(),
                core.to_string(),
                cpu.cpu_set_id.to_string(),
                self.l3_of(cpu).map_or("-".into(), |n| n.to_string()),
                cpu.llc_index.to_string(),
                cpu.efficiency_class.to_string(),
                self.core_type(cpu).map_or("-", CoreType::mark).to_owned(),
            ];
            let row: Vec<String> = values
                .iter()
                .zip(headers)
                .map(|(value, header)| format!("{value:>w$}", w = header.chars().count()))
                .collect();
            let _ = writeln!(out, "{}", row.join("  "));
        }

        let _ = writeln!(out, "\n{}", i18n.t("topology.l3_title"));
        if self.l3.is_empty() {
            let _ = writeln!(out, "  {}", i18n.t("topology.none"));
        }
        for (n, cache) in self.l3.iter().enumerate() {
            let line = i18n.t_args(
                "topology.l3_line",
                &[
                    ("index", &n.to_string()),
                    ("size", &(cache.size_bytes / (1024 * 1024)).to_string()),
                    ("group", &cache.group.to_string()),
                    ("cpus", &ranges(&bits(cache.mask))),
                ],
            );
            let vcache = if self.is_vcache(n) {
                ", 3D V-Cache"
            } else {
                ""
            };
            let _ = writeln!(out, "  {line}{vcache}");
        }

        let _ = writeln!(out, "\n{}", i18n.t("topology.classes_title"));
        let classes: BTreeSet<(u8, u16)> = self
            .cpus
            .iter()
            .map(|c| (c.efficiency_class, c.group))
            .collect();
        for (class, group) in classes {
            let cpus = self.select(|c| c.efficiency_class == class && c.group == group);
            let line = i18n.t_args(
                "topology.class_line",
                &[
                    ("class", &class.to_string()),
                    ("group", &group.to_string()),
                    ("cpus", &ranges(&cpus)),
                ],
            );
            let _ = writeln!(out, "  {line}");
        }

        let _ = writeln!(out, "\n{}", i18n.t("topology.presets_title"));
        if self.multi_group() {
            let _ = writeln!(out, "  {}", i18n.t("topology.multi_group"));
        }
        for preset in self.presets() {
            let _ = writeln!(
                out,
                "  {} [{}] ({}): {}",
                preset.id.label(i18n, i18n.t(self.smt_key())),
                preset.id.id(),
                preset.cpus.len(),
                ranges(&preset.cpus)
            );
        }
        out
    }
}

pub fn bits(mask: u64) -> Vec<u32> {
    (0..64).filter(|&n| mask & (1 << n) != 0).collect()
}

/// Compact form of an ascending list: [0, 1, 2, 5] -> "0-2, 5".
pub fn ranges(cpus: &[u32]) -> String {
    cpus.chunk_by(|a, b| a + 1 == *b)
        .map(|run| match run {
            [one] => one.to_string(),
            [first, .., last] => format!("{first}-{last}"),
            [] => String::new(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(windows)]
pub use win::read;

#[cfg(windows)]
mod win {
    use std::mem::{offset_of, size_of};

    use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_DATA};
    use windows::Win32::System::SystemInformation::{
        CACHE_RELATIONSHIP, CpuSetInformation, GROUP_AFFINITY, GetLogicalProcessorInformationEx,
        GetSystemCpuSetInformation, RelationCache, SYSTEM_CPU_SET_INFORMATION,
        SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
    };
    use windows::core::{Error, Result};

    use super::{L3Cache, LogicalCpu, Topology};

    /// Reads the topology of this machine. Opens no process.
    pub fn read() -> Result<Topology> {
        let cpus = parse_cpu_sets(&cpu_set_buffer()?).ok_or_else(invalid_data)?;
        let l3 = parse_l3(&cache_buffer()?).ok_or_else(invalid_data)?;
        if cpus.is_empty() {
            return Err(invalid_data());
        }
        let mut topology = Topology::new(cpus, l3);
        topology.brand = brand();
        Ok(topology)
    }

    /// The processor name (CPUID leaves 0x8000_0002 to 4); empty without them.
    fn brand() -> String {
        use std::arch::x86_64::__cpuid;
        if __cpuid(0x8000_0000).eax < 0x8000_0004 {
            return String::new();
        }
        let bytes: Vec<u8> = (0x8000_0002u32..=0x8000_0004)
            .flat_map(|leaf| {
                let r = __cpuid(leaf);
                [r.eax, r.ebx, r.ecx, r.edx]
            })
            .flat_map(u32::to_le_bytes)
            .take_while(|&b| b != 0)
            .collect();
        String::from_utf8_lossy(&bytes).trim().to_owned()
    }

    fn invalid_data() -> Error {
        Error::from_hresult(ERROR_INVALID_DATA.to_hresult())
    }

    fn cpu_set_buffer() -> Result<Vec<u8>> {
        let mut len = 0u32;
        // SAFETY: a null buffer of length 0 only asks for the needed size;
        // `len` is a valid, writable u32.
        let ok = unsafe { GetSystemCpuSetInformation(None, 0, &mut len, None, None) };
        if !ok.as_bool() {
            let error = Error::from_thread();
            if error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult() {
                return Err(error);
            }
        }
        // u64 storage gives the alignment the structure requires.
        let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
        let mut written = 0u32;
        // SAFETY: `buffer` is writable, aligned and at least `len` bytes long.
        let ok = unsafe {
            GetSystemCpuSetInformation(
                Some(buffer.as_mut_ptr().cast()),
                len,
                &mut written,
                None,
                None,
            )
        };
        if !ok.as_bool() {
            return Err(Error::from_thread());
        }
        Ok(to_bytes(&buffer, written.min(len)))
    }

    fn cache_buffer() -> Result<Vec<u8>> {
        let mut len = 0u32;
        // SAFETY: a null buffer with length 0 only asks for the needed size.
        let sized = unsafe { GetLogicalProcessorInformationEx(RelationCache, None, &mut len) };
        if let Err(error) = sized
            && error.code() != ERROR_INSUFFICIENT_BUFFER.to_hresult()
        {
            return Err(error);
        }
        let mut buffer = vec![0u64; (len as usize).div_ceil(8)];
        let mut written = len;
        // SAFETY: `buffer` is writable, aligned and at least `written` bytes long.
        unsafe {
            GetLogicalProcessorInformationEx(
                RelationCache,
                Some(buffer.as_mut_ptr().cast()),
                &mut written,
            )?;
        }
        Ok(to_bytes(&buffer, written.min(len)))
    }

    fn to_bytes(words: &[u64], len: u32) -> Vec<u8> {
        words
            .iter()
            .flat_map(|w| w.to_ne_bytes())
            .take(len as usize)
            .collect()
    }

    /// Copies a plain-data WinAPI structure out of `bytes`; None if too short.
    ///
    /// # Safety
    /// Every bit pattern must be a valid `T`.
    unsafe fn read_at<T: Copy>(bytes: &[u8], offset: usize) -> Option<T> {
        let part = bytes.get(offset..offset.checked_add(size_of::<T>())?)?;
        // SAFETY: `part` is exactly size_of::<T>() readable bytes, the read is
        // unaligned, and the caller guarantees any bit pattern is valid.
        Some(unsafe { part.as_ptr().cast::<T>().read_unaligned() })
    }

    /// Splits a buffer of variable-sized records using their Size field.
    /// None when a Size is impossible (the buffer cannot be trusted then).
    fn records(mut bytes: &[u8], size_offset: usize) -> Option<Vec<&[u8]>> {
        let mut out = Vec::new();
        while !bytes.is_empty() {
            // SAFETY: any bit pattern is a valid u32.
            let size = unsafe { read_at::<u32>(bytes, size_offset) }? as usize;
            if size < size_offset + size_of::<u32>() || size > bytes.len() {
                return None;
            }
            let (record, rest) = bytes.split_at(size);
            out.push(record);
            bytes = rest;
        }
        Some(out)
    }

    pub(super) fn parse_cpu_sets(bytes: &[u8]) -> Option<Vec<LogicalCpu>> {
        let mut cpus = Vec::new();
        for record in records(bytes, offset_of!(SYSTEM_CPU_SET_INFORMATION, Size))? {
            // SAFETY: integers and unions of integers only. A record shorter
            // than the structure yields None.
            let info = unsafe { read_at::<SYSTEM_CPU_SET_INFORMATION>(record, 0) }?;
            if info.Type != CpuSetInformation {
                continue;
            }
            // SAFETY: Type says the union holds CpuSet.
            let set = unsafe { info.Anonymous.CpuSet };
            cpus.push(LogicalCpu {
                index: set.LogicalProcessorIndex.into(),
                cpu_set_id: set.Id,
                core_index: set.CoreIndex.into(),
                llc_index: set.LastLevelCacheIndex.into(),
                efficiency_class: set.EfficiencyClass,
                group: set.Group,
            });
        }
        Some(cpus)
    }

    pub(super) fn parse_l3(bytes: &[u8]) -> Option<Vec<L3Cache>> {
        let body = offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Anonymous);
        let masks = body + offset_of!(CACHE_RELATIONSHIP, Anonymous);
        let mut out = Vec::new();
        for record in records(
            bytes,
            offset_of!(SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX, Size),
        )? {
            // SAFETY: any bit pattern is a valid i32.
            let relationship = unsafe { read_at::<i32>(record, 0) }?;
            if relationship != RelationCache.0 {
                continue;
            }
            // SAFETY: CACHE_RELATIONSHIP holds integers and integer newtypes only.
            let cache = unsafe { read_at::<CACHE_RELATIONSHIP>(record, body) }?;
            if cache.Level != 3 {
                continue;
            }
            // Older Windows leaves GroupCount at 0 and reports one mask.
            for n in 0..usize::from(cache.GroupCount.max(1)) {
                // SAFETY: GROUP_AFFINITY holds integers only.
                let affinity = unsafe {
                    read_at::<GROUP_AFFINITY>(record, masks + n * size_of::<GROUP_AFFINITY>())
                }?;
                out.push(L3Cache {
                    size_bytes: cache.CacheSize.into(),
                    group: affinity.Group,
                    mask: affinity.Mask as u64,
                });
            }
        }
        Some(out)
    }
}

/// Representative processors shared by the tests. Only the 7800X3D was
/// compared with real hardware (`affix --topology`, owner's PC). Everything
/// else is SYNTHETIC, built from published specifications: LP numbering,
/// efficiency classes and brand strings on a real machine may differ.
#[cfg(test)]
pub(crate) mod samples {
    use super::*;

    const MB: u64 = 1024 * 1024;

    /// `cores` = (threads, efficiency class), numbered in order.
    pub fn cpus(cores: &[(u32, u8)]) -> Vec<LogicalCpu> {
        let mut out = Vec::new();
        for &(threads, class) in cores {
            let first = out.len() as u32;
            for index in first..first + threads {
                out.push(LogicalCpu {
                    index,
                    cpu_set_id: 256 + index,
                    core_index: first,
                    llc_index: 0,
                    efficiency_class: class,
                    group: 0,
                });
            }
        }
        out
    }

    pub fn l3(size_mb: u64, mask: u64) -> L3Cache {
        L3Cache {
            size_bytes: size_mb * MB,
            group: 0,
            mask,
        }
    }

    fn machine(brand: &str, cores: &[(u32, u8)], l3: Vec<L3Cache>) -> Topology {
        let mut t = Topology::new(cpus(cores), l3);
        t.brand = brand.to_owned();
        t
    }

    pub fn ryzen_7700x() -> Topology {
        let name = "AMD Ryzen 7 7700X 8-Core Processor";
        machine(name, &[(2, 0); 8], vec![l3(32, 0xFFFF)])
    }

    /// Real layout.
    pub fn ryzen_7800x3d() -> Topology {
        let name = "AMD Ryzen 7 7800X3D 8-Core Processor";
        machine(name, &[(2, 0); 8], vec![l3(96, 0xFFFF)])
    }

    fn two_ccds(name: &str, first_mb: u64, second_mb: u64) -> Topology {
        // Deliberately unordered: Topology::new sorts the caches.
        let caches = vec![l3(second_mb, 0xFFFF_0000), l3(first_mb, 0x0000_FFFF)];
        machine(name, &[(2, 0); 16], caches)
    }

    pub fn ryzen_7950x3d() -> Topology {
        two_ccds("AMD Ryzen 9 7950X3D 16-Core Processor", 96, 32)
    }

    pub fn ryzen_9950x3d() -> Topology {
        two_ccds("AMD Ryzen 9 9950X3D 16-Core Processor", 96, 32)
    }

    /// 16 cores with V-Cache on both dies.
    pub fn ryzen_dual_vcache() -> Topology {
        two_ccds("AMD Ryzen 9 9950X3D2 16-Core Processor", 96, 96)
    }

    pub fn core_12400() -> Topology {
        let name = "12th Gen Intel(R) Core(TM) i5-12400";
        machine(name, &[(2, 0); 6], vec![l3(18, 0x0FFF)])
    }

    pub fn core_14700k() -> Topology {
        let mut cores = vec![(2, 1); 8];
        cores.extend([(1, 0); 12]);
        let name = "Intel(R) Core(TM) i7-14700K";
        machine(name, &cores, vec![l3(33, 0x0FFF_FFFF)])
    }

    /// 8 P + 16 E without HT; the kinds alternate in the numbering.
    pub fn core_ultra_285k() -> Topology {
        let mut cores = Vec::new();
        for (p, e) in [(2, 8), (4, 8), (2, 0)] {
            cores.extend(std::iter::repeat_n((1, 1), p));
            cores.extend(std::iter::repeat_n((1, 0), e));
        }
        let name = "Intel(R) Core(TM) Ultra 9 285K";
        machine(name, &cores, vec![l3(36, 0x00FF_FFFF)])
    }

    /// Meteor Lake-H: 6 P (HT) + 8 E share the L3, 2 LP-E have none.
    pub fn core_ultra_155h() -> Topology {
        let mut cores = vec![(2, 1); 6];
        cores.extend([(1, 0); 10]);
        let name = "Intel(R) Core(TM) Ultra 7 155H";
        machine(name, &cores, vec![l3(24, 0x000F_FFFF)])
    }
}

#[cfg(test)]
mod tests {
    use super::samples::*;
    use super::*;

    fn ids(t: &Topology) -> Vec<String> {
        t.presets().iter().map(|p| p.id.id()).collect()
    }

    fn preset(t: &Topology, id: PresetId) -> Vec<u32> {
        t.presets()
            .into_iter()
            .find(|p| p.id == id)
            .map(|p| p.cpus)
            .unwrap_or_default()
    }

    #[test]
    fn presets_7800x3d() {
        let t = ryzen_7800x3d();
        assert_eq!((t.cpus.len(), t.core_count()), (16, 8));
        assert_eq!(ids(&t), ["all", "no_smt"]);
        assert_eq!(preset(&t, PresetId::All), (0..16).collect::<Vec<_>>());
        assert_eq!(preset(&t, PresetId::NoSmt), [0, 2, 4, 6, 8, 10, 12, 14]);
    }

    #[test]
    fn presets_7950x3d() {
        let t = ryzen_7950x3d();
        assert_eq!((t.cpus.len(), t.core_count()), (32, 16));
        assert_eq!(ids(&t), ["all", "no_smt", "llc_0", "llc_1", "largest_l3"]);
        let vcache: Vec<u32> = (0..16).collect();
        assert_eq!(preset(&t, PresetId::Llc(0)), vcache);
        assert_eq!(preset(&t, PresetId::Llc(1)), (16..32).collect::<Vec<_>>());
        assert_eq!(preset(&t, PresetId::LargestL3), vcache);
    }

    #[test]
    fn presets_14700k() {
        let t = core_14700k();
        assert_eq!((t.cpus.len(), t.core_count()), (28, 20));
        assert_eq!(ids(&t), ["all", "no_smt", "p_cores", "e_cores"]);
        assert_eq!(preset(&t, PresetId::PCores), (0..16).collect::<Vec<_>>());
        assert_eq!(preset(&t, PresetId::ECores), (16..28).collect::<Vec<_>>());
        let mut no_smt = vec![0, 2, 4, 6, 8, 10, 12, 14];
        no_smt.extend(16..28);
        assert_eq!(preset(&t, PresetId::NoSmt), no_smt);
    }

    fn types(t: &Topology, kind: Option<CoreType>) -> Vec<u32> {
        t.select(|c| t.core_type(c) == kind)
    }

    fn vcache(t: &Topology) -> Vec<bool> {
        (0..t.l3.len()).map(|n| t.is_vcache(n)).collect()
    }

    #[test]
    fn vcache_only_when_name_and_size_agree() {
        assert_eq!(vcache(&ryzen_7700x()), [false]);
        assert_eq!(vcache(&ryzen_7800x3d()), [true]);
        assert_eq!(vcache(&ryzen_7950x3d()), [true, false]);
        assert_eq!(vcache(&ryzen_9950x3d()), [true, false]);
        assert_eq!(vcache(&ryzen_dual_vcache()), [true, true]);
        assert_eq!(vcache(&core_14700k()), [false]);
        // A big cache alone, or the name alone, is not enough.
        let mut t = ryzen_7800x3d();
        t.brand = "AMD EPYC 9684X 96-Core Processor".into();
        assert_eq!(vcache(&t), [false]);
        t.brand.clear();
        assert_eq!(vcache(&t), [false]);
        let mut t = ryzen_7700x();
        t.brand = "AMD Ryzen 7 7800X3D 8-Core Processor".into();
        assert_eq!(vcache(&t), [false]);
    }

    #[test]
    fn core_types() {
        let t = core_ultra_155h();
        assert_eq!((t.cpus.len(), t.core_count()), (22, 16));
        assert_eq!(
            types(&t, Some(CoreType::Efficiency)),
            (12..20).collect::<Vec<_>>()
        );
        assert_eq!(types(&t, Some(CoreType::LowPower)), [20, 21]);
        assert_eq!(preset(&t, PresetId::ECores), (12..22).collect::<Vec<_>>());
        let t = core_ultra_285k();
        assert_eq!((t.cpus.len(), t.core_count()), (24, 24));
        assert_eq!(ids(&t), ["all", "p_cores", "e_cores"]);
        assert_eq!(preset(&t, PresetId::PCores), [0, 1, 10, 11, 12, 13, 22, 23]);
        assert!(types(&t, Some(CoreType::LowPower)).is_empty());
        for t in [ryzen_7950x3d(), core_12400()] {
            assert_eq!(types(&t, None).len(), t.cpus.len());
        }
        assert_eq!(ids(&core_12400()), ["all", "no_smt"]);
        // Without any L3 information nothing is called low-power.
        let mut t = core_ultra_155h();
        t.l3.clear();
        assert!(types(&t, Some(CoreType::LowPower)).is_empty());
    }

    #[test]
    fn report_names_the_processor_and_kinds() {
        let (i18n, _) = I18n::load(&[]);
        let text = core_ultra_155h().report(&i18n);
        assert!(text.contains("Ultra 7 155H") && text.contains("LP-E"));
        assert!(ryzen_7950x3d().report(&i18n).contains("3D V-Cache"));
    }

    #[test]
    fn equal_l3_sizes_have_no_largest_preset() {
        let t = Topology::new(cpus(&[(1, 0); 4]), vec![l3(32, 0b0011), l3(32, 0b1100)]);
        assert_eq!(ids(&t), ["all", "llc_0", "llc_1"]);
    }

    #[test]
    fn several_processor_groups_give_no_presets() {
        let mut list = cpus(&[(2, 0); 2]);
        list[2].group = 1;
        list[3].group = 1;
        let t = Topology::new(list, Vec::new());
        assert!(t.multi_group());
        assert!(t.presets().is_empty());
        let (i18n, _) = I18n::load(&[]);
        assert!(t.report(&i18n).contains(i18n.t("topology.multi_group")));
    }

    #[test]
    fn thread_word_follows_the_vendor() {
        assert_eq!(core_14700k().smt_key(), "ui.term_ht");
        assert_eq!(ryzen_7950x3d().smt_key(), "ui.term_smt");
        assert_eq!(Topology::default().smt_key(), "ui.term_smt");
    }

    #[test]
    fn report_is_translated() {
        let (mut i18n, _) = I18n::load(&[]);
        for lang in ["en", "pl"] {
            i18n.select(lang, "");
            let text = ryzen_7950x3d().report(&i18n);
            assert!(text.contains(&PresetId::LargestL3.label(&i18n, "SMT")));
            assert!(text.contains(&PresetId::Llc(1).label(&i18n, "SMT")));
            assert!(text.contains("96 MB"));
            // No untranslated key and no unfilled placeholder.
            assert!(!text.contains("preset.") && !text.contains("topology."));
            assert!(!text.contains('{'));
        }
    }

    #[test]
    fn compact_ranges() {
        assert_eq!(ranges(&[]), "");
        assert_eq!(ranges(&[0, 1, 2, 5, 7, 8]), "0-2, 5, 7-8");
    }

    #[cfg(windows)]
    #[test]
    fn broken_size_field_is_rejected() {
        // Size = 0 would loop forever; Size past the end would over-read.
        for size in [0u32, 4096] {
            let mut bytes = [0u8; 32];
            bytes[..4].copy_from_slice(&size.to_ne_bytes());
            assert!(win::parse_cpu_sets(&bytes).is_none());
        }
        assert!(win::parse_cpu_sets(&[0u8; 3]).is_none());
        assert!(win::parse_l3(&[0u8; 7]).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn this_machine_is_readable() {
        let t = read().expect("topology of the test machine");
        assert!(!t.cpus.is_empty() && t.core_count() <= t.cpus.len());
    }
}
