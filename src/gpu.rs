//! GPU monitoring.
//!
//! - **NVIDIA**: NVML (`libnvidia-ml.so`, loaded at runtime; absent → skipped):
//!   utilization, VRAM, temperature, power, clocks, fan, encoder/decoder, and
//!   per-process utilization and VRAM. The proprietary driver does not expose
//!   DRM fdinfo, so NVML is the only per-process source for it.
//! - **AMD** (`amdgpu`) and **Intel** (`i915`, `xe`) on Linux: sysfs (busy %,
//!   VRAM, hwmon temperature/power/fan, clocks). Per-process usage for these
//!   comes from DRM fdinfo, read by `sysinfo` alongside the process data.
//! - **Windows and macOS**, any vendor NVML does not cover: `sysinfo::Gpus`
//!   (utilization and memory where the OS reports them).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GpuVendor {
    Nvidia,
    Amd,
    Intel,
    Other,
}

impl GpuVendor {
    pub fn from_pci_id(id: u32) -> Self {
        match id {
            0x10de => Self::Nvidia,
            0x1002 | 0x1022 => Self::Amd,
            0x8086 => Self::Intel,
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Nvidia => "NVIDIA",
            Self::Amd => "AMD",
            Self::Intel => "Intel",
            Self::Other => "GPU",
        }
    }
}

/// One GPU at one point in time. Every metric is optional: drivers differ in
/// what they report, and the UI hides what is missing.
#[derive(Clone, Debug)]
pub struct GpuSample {
    /// Stable identity across samples (PCI address).
    pub id: Arc<str>,
    pub name: Arc<str>,
    pub vendor: GpuVendor,
    /// Busy %, 0..=100.
    pub util: Option<f32>,
    /// True when `util` is estimated from per-process usage rather than
    /// reported by the driver (Intel without a busy counter).
    pub util_estimated: bool,
    pub mem_used: Option<u64>,
    pub mem_total: Option<u64>,
    pub temp_c: Option<f32>,
    pub power_w: Option<f32>,
    pub power_limit_w: Option<f32>,
    pub clock_mhz: Option<u32>,
    pub clock_max_mhz: Option<u32>,
    pub fan_pct: Option<f32>,
    pub encoder: Option<f32>,
    pub decoder: Option<f32>,
}

impl GpuSample {
    pub fn new(id: &str, name: &str, vendor: GpuVendor) -> Self {
        Self {
            id: Arc::from(id),
            name: Arc::from(name),
            vendor,
            util: None,
            util_estimated: false,
            mem_used: None,
            mem_total: None,
            temp_c: None,
            power_w: None,
            power_limit_w: None,
            clock_mhz: None,
            clock_max_mhz: None,
            fan_pct: None,
            encoder: None,
            decoder: None,
        }
    }

    pub fn mem_fraction(&self) -> Option<f32> {
        match (self.mem_used, self.mem_total) {
            (Some(used), Some(total)) if total > 0 => Some(used as f32 / total as f32),
            _ => None,
        }
    }
}

/// GPU use of one process, summed over devices.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ProcGpu {
    /// Busy %, may exceed 100 when a process uses several GPUs.
    pub util: f32,
    pub mem: u64,
}

pub struct GpuMonitor {
    nvml: Option<nvml_wrapper::Nvml>,
    /// Per NVML device index: timestamp of the newest process sample seen.
    nvml_last_seen: HashMap<u32, u64>,
    /// Per NVML device index: facts that do not change, queried once.
    nvml_static: HashMap<u32, NvmlStatic>,
    cards: Vec<DrmCard>,
    names: HashMap<String, String>,
    /// Off Linux: the OS's own GPU list, for GPUs NVML does not cover.
    #[cfg(not(target_os = "linux"))]
    generic: Option<sysinfo::Gpus>,
}

#[derive(Clone)]
struct NvmlStatic {
    id: String,
    name: String,
    power_limit_w: Option<f32>,
    clock_max_mhz: Option<u32>,
    has_fan: bool,
}

/// A non-NVML GPU found under `/sys/class/drm`.
struct DrmCard {
    /// `/sys/class/drm/cardN`
    path: PathBuf,
    pci: String,
    vendor: GpuVendor,
    driver: String,
}

impl GpuMonitor {
    pub fn new() -> Self {
        let nvml = nvml_wrapper::Nvml::init().ok();
        let names = sysinfo::Gpus::new_with_refreshed_list()
            .map(|gpus| {
                gpus.iter()
                    .filter_map(|g| {
                        let model = g.model()?.to_string();
                        Some((g.pci().to_string().to_lowercase(), model))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let cards = if cfg!(target_os = "linux") {
            discover_cards(Path::new("/sys/class/drm"), nvml.is_some())
        } else {
            Vec::new()
        };
        Self {
            nvml,
            nvml_last_seen: HashMap::new(),
            nvml_static: HashMap::new(),
            cards,
            names,
            #[cfg(not(target_os = "linux"))]
            generic: sysinfo::Gpus::new_with_refreshed_list().ok(),
        }
    }


    /// Samples every GPU and NVML's per-process usage.
    pub fn sample(&mut self) -> (Vec<GpuSample>, HashMap<u32, ProcGpu>) {
        let mut gpus = Vec::new();
        let mut procs: HashMap<u32, ProcGpu> = HashMap::new();
        if let Some(nvml) = &self.nvml {
            sample_nvml(
                nvml,
                &mut self.nvml_static,
                &mut self.nvml_last_seen,
                &mut gpus,
                &mut procs,
            );
        }
        for card in &self.cards {
            let name = self
                .names
                .get(&card.pci)
                .cloned()
                .unwrap_or_else(|| format!("{} GPU ({})", card.vendor.label(), card.driver));
            gpus.push(sample_sysfs(card, &name));
        }
        #[cfg(not(target_os = "linux"))]
        if let Some(generic) = &mut self.generic {
            generic.refresh(false);
            let nvml_present = self.nvml.is_some();
            for g in generic.iter() {
                let vendor_text = g.vendor().unwrap_or("").to_lowercase();
                let vendor = if vendor_text.contains("nvidia") {
                    GpuVendor::Nvidia
                } else if vendor_text.contains("amd") || vendor_text.contains("advanced micro") {
                    GpuVendor::Amd
                } else if vendor_text.contains("intel") {
                    GpuVendor::Intel
                } else {
                    GpuVendor::Other
                };
                if vendor == GpuVendor::Nvidia && nvml_present {
                    continue;
                }
                let name = g.model().unwrap_or(vendor.label());
                let mut sample = GpuSample::new(&g.pci().to_string(), name, vendor);
                sample.util = g.usage();
                sample.mem_used = g.used_memory();
                sample.mem_total = g.total_memory();
                gpus.push(sample);
            }
        }
        (gpus, procs)
    }
}

impl Default for GpuMonitor {
    fn default() -> Self {
        Self::new()
    }
}

fn sample_nvml(
    nvml: &nvml_wrapper::Nvml,
    statics: &mut HashMap<u32, NvmlStatic>,
    last_seen: &mut HashMap<u32, u64>,
    gpus: &mut Vec<GpuSample>,
    procs: &mut HashMap<u32, ProcGpu>,
) {
    use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
    use nvml_wrapper::enums::device::UsedGpuMemory;

    let count = nvml.device_count().unwrap_or(0);
    for index in 0..count {
        let Ok(device) = nvml.device_by_index(index) else {
            continue;
        };
        let fixed = statics
            .entry(index)
            .or_insert_with(|| NvmlStatic {
                id: device
                    .pci_info()
                    .map(|p| p.bus_id.to_lowercase())
                    .unwrap_or_else(|_| format!("nvidia{index}")),
                name: device.name().unwrap_or_else(|_| "NVIDIA GPU".into()),
                power_limit_w: device
                    .enforced_power_limit()
                    .ok()
                    .map(|mw| mw as f32 / 1000.0),
                clock_max_mhz: device.max_clock_info(Clock::Graphics).ok(),
                has_fan: device.num_fans().is_ok_and(|n| n > 0),
            })
            .clone();
        let mut g = GpuSample::new(&fixed.id, &fixed.name, GpuVendor::Nvidia);
        g.power_limit_w = fixed.power_limit_w;
        g.clock_max_mhz = fixed.clock_max_mhz;
        if let Ok(u) = device.utilization_rates() {
            g.util = Some(u.gpu as f32);
        }
        if let Ok(m) = device.memory_info() {
            g.mem_used = Some(m.used);
            g.mem_total = Some(m.total);
        }
        g.temp_c = device.temperature(TemperatureSensor::Gpu).ok().map(|t| t as f32);
        g.power_w = device.power_usage().ok().map(|mw| mw as f32 / 1000.0);
        g.clock_mhz = device.clock_info(Clock::Graphics).ok();
        if fixed.has_fan {
            g.fan_pct = device.fan_speed(0).ok().map(|f| f as f32);
        }
        g.encoder = device.encoder_utilization().ok().map(|u| u.utilization as f32);
        g.decoder = device.decoder_utilization().ok().map(|u| u.utilization as f32);
        gpus.push(g);

        // VRAM per process; a process can be both graphics and compute.
        let mut mem: HashMap<u32, u64> = HashMap::new();
        for list in [device.running_graphics_processes(), device.running_compute_processes()] {
            for p in list.unwrap_or_default() {
                if let UsedGpuMemory::Used(bytes) = p.used_gpu_memory {
                    let entry = mem.entry(p.pid).or_default();
                    *entry = (*entry).max(bytes);
                }
            }
        }
        for (pid, bytes) in mem {
            procs.entry(pid).or_default().mem += bytes;
        }

        // Utilization per process since the previous sample. The driver keeps
        // a short ring of samples; take each process's peak SM use.
        let since = last_seen.get(&index).copied();
        if let Ok(samples) = device.process_utilization_stats(since) {
            let mut util: HashMap<u32, u32> = HashMap::new();
            let mut newest = since.unwrap_or(0);
            for s in samples {
                newest = newest.max(s.timestamp);
                let e = util.entry(s.pid).or_default();
                *e = (*e).max(s.sm_util.max(s.enc_util).max(s.dec_util));
            }
            last_seen.insert(index, newest);
            for (pid, u) in util {
                procs.entry(pid).or_default().util += u as f32;
            }
        }
    }
}

fn discover_cards(drm: &Path, nvml_present: bool) -> Vec<DrmCard> {
    let Ok(entries) = std::fs::read_dir(drm) else {
        return Vec::new();
    };
    let mut cards: Vec<DrmCard> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            // `card0`, not connectors like `card0-DP-1`.
            let is_card = name
                .strip_prefix("card")
                .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            if !is_card {
                return None;
            }
            let path = e.path();
            let device = path.join("device");
            let vendor_id = read_trimmed(&device.join("vendor"))
                .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok())?;
            let vendor = GpuVendor::from_pci_id(vendor_id);
            if vendor == GpuVendor::Nvidia && nvml_present {
                return None;
            }
            let driver = std::fs::read_link(device.join("driver"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
                .unwrap_or_default();
            let pci = std::fs::canonicalize(&device)
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()))
                .unwrap_or_else(|| name.clone());
            Some(DrmCard {
                path,
                pci,
                vendor,
                driver,
            })
        })
        .collect();
    cards.sort_by(|a, b| a.pci.cmp(&b.pci));
    cards.dedup_by(|a, b| a.pci == b.pci);
    cards
}

fn sample_sysfs(card: &DrmCard, name: &str) -> GpuSample {
    let device = card.path.join("device");
    let mut g = GpuSample::new(&card.pci, name, card.vendor);
    // amdgpu
    g.util = read_num(&device.join("gpu_busy_percent")).map(|v| v as f32);
    g.mem_used = read_num(&device.join("mem_info_vram_used"));
    g.mem_total = read_num(&device.join("mem_info_vram_total"));
    if let Some((cur, max)) = amd_sclk(&device.join("pp_dpm_sclk")) {
        g.clock_mhz = Some(cur);
        g.clock_max_mhz = Some(max);
    }
    // i915 / xe
    if g.clock_mhz.is_none() {
        let gt = &card.path;
        let xe = device.join("tile0/gt0/freq0");
        g.clock_mhz = read_num(&gt.join("gt_act_freq_mhz"))
            .or_else(|| read_num(&xe.join("act_freq")))
            .map(|v| v as u32);
        g.clock_max_mhz = read_num(&gt.join("gt_RP0_freq_mhz"))
            .or_else(|| read_num(&xe.join("max_freq")))
            .map(|v| v as u32);
    }
    // hwmon: temperature (m°C), power (µW), fan (pwm 0..255)
    if let Some(hwmon) = first_dir(&device.join("hwmon")) {
        g.temp_c = read_num(&hwmon.join("temp1_input")).map(|v| v as f32 / 1000.0);
        g.power_w = read_num(&hwmon.join("power1_average"))
            .or_else(|| read_num(&hwmon.join("power1_input")))
            .map(|v| v as f32 / 1_000_000.0);
        g.power_limit_w = read_num(&hwmon.join("power1_cap")).map(|v| v as f32 / 1_000_000.0);
        if let (Some(pwm), Some(max)) = (
            read_num(&hwmon.join("pwm1")),
            read_num(&hwmon.join("pwm1_max")).or(Some(255)),
        ) && max > 0
        {
            g.fan_pct = Some(pwm as f32 * 100.0 / max as f32);
        }
    }
    g
}

/// Parses `pp_dpm_sclk` (`0: 500Mhz\n1: 2100Mhz *`) into (current, max) MHz.
fn amd_sclk(path: &Path) -> Option<(u32, u32)> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_dpm_levels(&text)
}

pub(crate) fn parse_dpm_levels(text: &str) -> Option<(u32, u32)> {
    let mut current = None;
    let mut max = 0;
    for line in text.lines() {
        let Some((_, rest)) = line.split_once(':') else {
            continue;
        };
        let mhz: u32 = rest
            .trim()
            .trim_end_matches('*')
            .trim()
            .trim_end_matches(|c: char| c.is_ascii_alphabetic())
            .parse()
            .ok()?;
        max = max.max(mhz);
        if line.trim_end().ends_with('*') {
            current = Some(mhz);
        }
    }
    current.map(|c| (c, max))
}

fn read_trimmed(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn read_num(path: &Path) -> Option<u64> {
    read_trimmed(path)?.parse().ok()
}

fn first_dir(path: &Path) -> Option<PathBuf> {
    std::fs::read_dir(path)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_dir())
}

/// Fills in `util` for GPUs whose driver reports no busy counter (Intel),
/// from the per-process fdinfo usage, when that attribution is unambiguous:
/// exactly one such GPU and no other fdinfo-capable GPU.
pub fn estimate_missing_util(gpus: &mut [GpuSample], fdinfo_total: f32) {
    let fdinfo_capable = gpus.iter().filter(|g| g.vendor != GpuVendor::Nvidia).count();
    let missing: Vec<usize> = gpus
        .iter()
        .enumerate()
        .filter(|(_, g)| g.util.is_none())
        .map(|(i, _)| i)
        .collect();
    if missing.len() == 1 && fdinfo_capable == 1 && gpus[missing[0]].vendor != GpuVendor::Nvidia {
        let g = &mut gpus[missing[0]];
        g.util = Some(fdinfo_total.clamp(0.0, 100.0));
        g.util_estimated = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendors_from_pci_ids() {
        assert_eq!(GpuVendor::from_pci_id(0x10de), GpuVendor::Nvidia);
        assert_eq!(GpuVendor::from_pci_id(0x1002), GpuVendor::Amd);
        assert_eq!(GpuVendor::from_pci_id(0x8086), GpuVendor::Intel);
        assert_eq!(GpuVendor::from_pci_id(0x1234), GpuVendor::Other);
    }

    #[test]
    fn amd_dpm_levels_parse_current_and_max() {
        let text = "0: 500Mhz\n1: 1200Mhz *\n2: 2100Mhz\n";
        assert_eq!(parse_dpm_levels(text), Some((1200, 2100)));
        assert_eq!(parse_dpm_levels("0: 500Mhz\n"), None, "no current level");
        assert_eq!(parse_dpm_levels("garbage"), None);
    }

    #[test]
    fn mem_fraction_needs_both_values() {
        let mut g = GpuSample::new("x", "x", GpuVendor::Amd);
        assert_eq!(g.mem_fraction(), None);
        g.mem_used = Some(2);
        g.mem_total = Some(8);
        assert_eq!(g.mem_fraction(), Some(0.25));
    }

    #[test]
    fn util_is_estimated_only_when_unambiguous() {
        let nvidia = || {
            let mut g = GpuSample::new("n", "n", GpuVendor::Nvidia);
            g.util = Some(10.0);
            g
        };
        let intel = || GpuSample::new("i", "i", GpuVendor::Intel);

        let mut gpus = vec![nvidia(), intel()];
        estimate_missing_util(&mut gpus, 42.0);
        assert_eq!(gpus[1].util, Some(42.0));
        assert!(gpus[1].util_estimated);
        assert_eq!(gpus[0].util, Some(10.0));

        let mut two_intel = vec![intel(), intel()];
        estimate_missing_util(&mut two_intel, 42.0);
        assert!(two_intel.iter().all(|g| g.util.is_none()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn discovers_cards_from_a_fake_sysfs() {
        let root = std::env::temp_dir().join(format!("perf-mon-drm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let pci = root.join("devices/0000:03:00.0");
        std::fs::create_dir_all(pci.join("hwmon/hwmon4")).unwrap();
        std::fs::write(pci.join("vendor"), "0x1002\n").unwrap();
        std::fs::write(pci.join("gpu_busy_percent"), "37\n").unwrap();
        std::fs::write(pci.join("mem_info_vram_used"), "1073741824\n").unwrap();
        std::fs::write(pci.join("mem_info_vram_total"), "8589934592\n").unwrap();
        std::fs::write(pci.join("pp_dpm_sclk"), "0: 500Mhz\n1: 2400Mhz *\n").unwrap();
        std::fs::write(pci.join("hwmon/hwmon4/temp1_input"), "61000\n").unwrap();
        std::fs::write(pci.join("hwmon/hwmon4/power1_average"), "95000000\n").unwrap();
        let drm = root.join("drm");
        std::fs::create_dir_all(drm.join("card0")).unwrap();
        std::fs::create_dir_all(drm.join("card0-DP-1")).unwrap();
        std::os::unix::fs::symlink(&pci, drm.join("card0/device")).unwrap();

        let cards = discover_cards(&drm, false);
        assert_eq!(cards.len(), 1, "connectors are not cards");
        assert_eq!(cards[0].vendor, GpuVendor::Amd);
        assert_eq!(cards[0].pci, "0000:03:00.0");
        let g = sample_sysfs(&cards[0], "Test Radeon");
        assert_eq!(g.util, Some(37.0));
        assert_eq!(g.mem_fraction(), Some(0.125));
        assert_eq!(g.clock_mhz, Some(2400));
        assert_eq!(g.temp_c, Some(61.0));
        assert_eq!(g.power_w, Some(95.0));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Runs against the real machine: must not panic, whatever GPUs exist.
    #[test]
    fn live_gpu_sample_does_not_panic() {
        let mut monitor = GpuMonitor::new();
        let (gpus, _procs) = monitor.sample();
        for g in &gpus {
            assert!(!g.name.is_empty());
            if let Some(u) = g.util {
                assert!((0.0..=100.0).contains(&u), "{}: {u}", g.name);
            }
        }
    }
}
