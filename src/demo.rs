//! Deterministic synthetic data, for screenshots, UI tests and previews.
//!
//! Produces a plausible process tree (init → session → terminal → shell →
//! build tools, a browser with helper processes, kernel threads) and smoothly
//! varying system metrics, without touching the real system.

use std::sync::Arc;
use std::time::Duration;

use crate::gpu::{GpuSample, GpuVendor};
use crate::sampler::{ProcInfo, ProcState, Snapshot, SystemInfo};

pub fn system_info() -> SystemInfo {
    SystemInfo {
        host_name: "demo-host".into(),
        os: "Linux (demo)".into(),
        kernel: "6.12.0".into(),
        cpu_brand: "Demo CPU 8-Core @ 4.2 GHz".into(),
        logical_cores: 8,
        physical_cores: Some(4),
    }
}

/// A smooth pseudo-random wave in 0..1 for series `k` at time `t`.
fn wave(t: f64, k: f64) -> f32 {
    let v = 0.5
        + 0.25 * (t * 0.21 + k * 1.7).sin()
        + 0.15 * (t * 0.57 + k * 0.9).sin()
        + 0.10 * (t * 1.31 + k * 2.3).sin();
    v.clamp(0.0, 1.0) as f32
}

struct Spec {
    pid: u32,
    ppid: Option<u32>,
    name: &'static str,
    cmd: &'static str,
    user: &'static str,
    cpu: f32,
    mem_mib: u64,
    threads: u32,
    kernel: bool,
}

#[allow(clippy::too_many_arguments)]
const fn spec(
    pid: u32,
    ppid: u32,
    name: &'static str,
    cmd: &'static str,
    user: &'static str,
    cpu: f32,
    mem_mib: u64,
    threads: u32,
) -> Spec {
    Spec {
        pid,
        ppid: if ppid == 0 { None } else { Some(ppid) },
        name,
        cmd,
        user,
        cpu,
        mem_mib,
        threads,
        kernel: false,
    }
}

const PROCS: &[Spec] = &[
    spec(1, 0, "systemd", "/usr/lib/systemd/systemd --switched-root --system", "root", 0.1, 14, 1),
    spec(612, 1, "systemd-journald", "/usr/lib/systemd/systemd-journald", "root", 0.2, 38, 1),
    spec(702, 1, "NetworkManager", "/usr/sbin/NetworkManager --no-daemon", "root", 0.1, 22, 4),
    spec(845, 1, "sddm", "/usr/bin/sddm", "root", 0.0, 12, 3),
    spec(1201, 845, "kwin_wayland", "/usr/bin/kwin_wayland --wayland-fd 7", "demo", 6.5, 310, 18),
    spec(1288, 1201, "plasmashell", "/usr/bin/plasmashell --no-respawn", "demo", 2.1, 520, 32),
    spec(1440, 1201, "konsole", "/usr/bin/konsole", "demo", 0.8, 96, 6),
    spec(1452, 1440, "fish", "/usr/bin/fish", "demo", 0.0, 9, 1),
    spec(2210, 1452, "cargo", "cargo build --release", "demo", 3.0, 180, 12),
    spec(2231, 2210, "rustc", "rustc --crate-name gpui --edition 2024 src/lib.rs", "demo", 96.0, 1450, 9),
    spec(2232, 2210, "rustc", "rustc --crate-name perf_mon --edition 2024 src/main.rs", "demo", 88.0, 980, 9),
    spec(2240, 2231, "cc", "cc -O3 -c vendor/zstd.c", "demo", 41.0, 64, 1),
    spec(1460, 1440, "fish", "/usr/bin/fish", "demo", 0.0, 8, 1),
    spec(1475, 1460, "nvim", "nvim src/process.rs", "demo", 1.2, 72, 4),
    spec(1490, 1475, "rust-analyzer", "/home/demo/.cargo/bin/rust-analyzer", "demo", 12.0, 2100, 24),
    spec(3001, 1288, "firefox", "/usr/lib64/firefox/firefox", "demo", 8.5, 1650, 96),
    spec(3011, 3001, "Isolated Web Co", "/usr/lib64/firefox/firefox -contentproc -isForBrowser", "demo", 22.0, 820, 31),
    spec(3012, 3001, "Isolated Web Co", "/usr/lib64/firefox/firefox -contentproc -isForBrowser", "demo", 3.4, 410, 27),
    spec(3013, 3001, "WebExtensions", "/usr/lib64/firefox/firefox -contentproc webext", "demo", 0.4, 260, 22),
    spec(3020, 3001, "RDD Process", "/usr/lib64/firefox/firefox -contentproc rdd", "demo", 1.0, 120, 8),
    spec(3500, 1288, "spotify", "/usr/share/spotify/spotify", "demo", 2.8, 640, 40),
    spec(4100, 1, "postgres", "/usr/bin/postgres -D /var/lib/pgsql/data", "postgres", 0.6, 210, 1),
    spec(4101, 4100, "postgres", "postgres: checkpointer", "postgres", 0.0, 24, 1),
    spec(4102, 4100, "postgres", "postgres: walwriter", "postgres", 0.1, 18, 1),
    spec(4103, 4100, "postgres", "postgres: demo app [local] SELECT", "postgres", 14.0, 96, 1),
    spec(5200, 1, "dockerd", "/usr/bin/dockerd -H fd://", "root", 0.3, 88, 21),
    spec(5230, 5200, "containerd", "containerd --config /var/run/docker/containerd.toml", "root", 0.2, 46, 14),
];

fn kernel_threads() -> Vec<Spec> {
    let mut v = vec![Spec {
        pid: 2,
        ppid: None,
        name: "kthreadd",
        cmd: "",
        user: "root",
        cpu: 0.0,
        mem_mib: 0,
        threads: 1,
        kernel: true,
    }];
    for (i, name) in ["kworker/0:1", "kworker/1:2", "ksoftirqd/0", "rcu_preempt"]
        .into_iter()
        .enumerate()
    {
        v.push(Spec {
            pid: 10 + i as u32,
            ppid: Some(2),
            name,
            cmd: "",
            user: "root",
            cpu: 0.1 * i as f32,
            mem_mib: 0,
            threads: 1,
            kernel: true,
        });
    }
    v
}

/// GPU use of demo processes: (pid, busy %, VRAM MiB).
const GPU_PROCS: &[(u32, f32, u64)] = &[
    (1201, 9.0, 180),
    (1288, 4.0, 330),
    (3001, 6.0, 420),
    (3020, 3.0, 96),
    (1490, 0.0, 0),
    (6100, 58.0, 5200),
];

/// The game/ML-ish workload that keeps the demo GPU busy.
const EXTRA: &[Spec] = &[spec(
    6100,
    1288,
    "blender",
    "/usr/bin/blender --render scene.blend",
    "demo",
    18.0,
    2400,
    48,
)];

fn demo_gpus(t: f64) -> Vec<GpuSample> {
    let mut discrete = GpuSample::new("0000:04:00.0", "Demo Graphics 6000", GpuVendor::Nvidia);
    let busy = 40.0 + 45.0 * wave(t, 11.0);
    discrete.util = Some(busy);
    discrete.mem_total = Some(8 * 1024 * 1024 * 1024);
    discrete.mem_used = Some(((5.8 + 0.6 * wave(t, 12.0) as f64) * 1024.0 * 1024.0 * 1024.0) as u64);
    discrete.temp_c = Some(52.0 + 18.0 * wave(t, 13.0));
    discrete.power_w = Some(60.0 + 120.0 * busy / 100.0);
    discrete.power_limit_w = Some(200.0);
    discrete.clock_mhz = Some((1400.0 + 500.0 * wave(t, 14.0)) as u32);
    discrete.clock_max_mhz = Some(2100);
    discrete.fan_pct = Some(30.0 + 30.0 * wave(t, 15.0));
    discrete.encoder = Some(0.0);
    discrete.decoder = Some(6.0 * wave(t, 16.0));

    let mut integrated = GpuSample::new("0000:00:02.0", "Demo Integrated Graphics", GpuVendor::Intel);
    integrated.util = Some(8.0 * wave(t, 17.0));
    integrated.util_estimated = true;
    integrated.clock_mhz = Some(350);
    integrated.clock_max_mhz = Some(1550);
    vec![discrete, integrated]
}

/// The `i`-th of a series of snapshots taken `interval` seconds apart.
pub fn snapshot(i: u64, interval: f64) -> Snapshot {
    let t = i as f64 * interval;
    let mut processes = Vec::new();
    let kernel = kernel_threads();
    for (k, s) in PROCS.iter().chain(EXTRA).chain(kernel.iter()).enumerate() {
        let (gpu, gpu_mem) = GPU_PROCS
            .iter()
            .find(|g| g.0 == s.pid)
            .map(|&(_, util, mib)| (util * (0.6 + 0.8 * wave(t, k as f64 + 2.0)), mib << 20))
            .unwrap_or((0.0, 0));
        let jitter = 0.6 + 0.8 * wave(t, k as f64);
        let state = if s.cpu > 30.0 {
            ProcState::Running
        } else if s.name == "cc" {
            ProcState::DiskWait
        } else {
            ProcState::Sleeping
        };
        processes.push(ProcInfo {
            pid: s.pid,
            ppid: s.ppid,
            name: Arc::from(s.name),
            cmd: Arc::from(s.cmd),
            exe: (!s.kernel).then(|| Arc::from(s.cmd.split(' ').next().unwrap_or(""))),
            user: Arc::from(s.user),
            cpu: s.cpu * jitter,
            mem: s.mem_mib * 1024 * 1024 + (wave(t, k as f64 + 0.5) * 8.0 * 1024.0 * 1024.0) as u64,
            virt: s.mem_mib * 4 * 1024 * 1024 + 64 * 1024 * 1024,
            state,
            threads: s.threads,
            start_time: 1_765_000_000 + s.pid as u64 * 7,
            run_time: 3600 + s.pid as u64,
            disk_read: if s.name == "postgres" { (wave(t, 3.0) * 4.0e6) as u64 } else { 0 },
            disk_write: if s.name == "rustc" { (wave(t, 5.0) * 2.0e7) as u64 } else { 0 },
            gpu,
            gpu_mem,
            kernel_thread: s.kernel,
        });
    }

    let cores: Vec<f32> = (0..8)
        .map(|c| {
            let busy = if c < 2 { 0.75 } else { 0.35 };
            (busy * 100.0 * (0.5 + wave(t, c as f64 * 1.3))).min(100.0)
        })
        .collect();
    let cpu_total = cores.iter().sum::<f32>() / cores.len() as f32;
    let mem_total = 32 * 1024 * 1024 * 1024u64;
    let mem_used = (mem_total as f64 * (0.38 + 0.08 * wave(t, 9.0) as f64)) as u64;
    let thread_count = processes.iter().map(|p| p.threads as usize).sum();
    Snapshot {
        seq: i + 1,
        t,
        elapsed: Duration::from_secs_f64(interval),
        cost: Duration::from_millis(4),
        cpu_total,
        cpu_cores: cores,
        mem_total,
        mem_used,
        mem_available: mem_total - mem_used,
        swap_total: 8 * 1024 * 1024 * 1024,
        swap_used: (512.0 * 1024.0 * 1024.0 * (1.0 + wave(t, 4.0))) as u64,
        net_rx: (wave(t, 2.0).powi(3) * 6.0e6) as u64,
        net_tx: (wave(t, 7.0).powi(3) * 9.0e5) as u64,
        disk_read: (wave(t, 3.0).powi(2) * 4.0e6) as u64,
        disk_write: (wave(t, 5.0).powi(2) * 3.0e7) as u64,
        load_avg: [3.42, 2.87, 2.11],
        uptime: 3 * 86_400 + 4 * 3600 + 120,
        thread_count,
        gpus: demo_gpus(t),
        processes: Arc::new(processes),
    }
}

/// `count` consecutive snapshots.
pub fn snapshots(count: u64, interval: f64) -> Vec<Snapshot> {
    (0..count).map(|i| snapshot(i, interval)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demo_data_is_deterministic_and_consistent() {
        let a = snapshot(5, 1.0);
        let b = snapshot(5, 1.0);
        assert_eq!(a.cpu_total, b.cpu_total);
        assert_eq!(a.processes.len(), b.processes.len());
        // Every parent referenced exists, so the tree is complete.
        let pids: std::collections::HashSet<u32> = a.processes.iter().map(|p| p.pid).collect();
        assert!(a.processes.iter().all(|p| p.ppid.is_none_or(|pp| pids.contains(&pp))));
        assert_eq!(pids.len(), a.processes.len(), "pids are unique");
        assert!((0.0..=100.0).contains(&a.cpu_total));
        assert!(a.mem_used < a.mem_total);
    }
}
