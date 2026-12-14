//! Background sampling of system and process metrics.
//!
//! A dedicated thread owns the `sysinfo` state, refreshes it on the configured
//! interval and sends immutable [`Snapshot`]s to the UI. The UI never touches
//! `sysinfo` directly, so a slow `/proc` walk can never stall a frame.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::gpu::{GpuMonitor, GpuSample, estimate_missing_util};

use sysinfo::{
    CpuRefreshKind, MemoryRefreshKind, Networks, Pid, ProcessRefreshKind, ProcessStatus,
    ProcessesToUpdate, RefreshKind, System, ThreadKind, UpdateKind, Users,
};

/// Shortest interval the sampler accepts. `sysinfo` needs at least ~200 ms
/// between refreshes for CPU usage to be meaningful.
pub const MIN_INTERVAL_MS: u64 = 250;

/// A coarse, platform-neutral process state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProcState {
    Running,
    Sleeping,
    Idle,
    DiskWait,
    Stopped,
    Zombie,
    Other,
}

impl ProcState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Running => "Running",
            Self::Sleeping => "Sleeping",
            Self::Idle => "Idle",
            Self::DiskWait => "Disk wait",
            Self::Stopped => "Stopped",
            Self::Zombie => "Zombie",
            Self::Other => "Other",
        }
    }

    fn from_sysinfo(status: ProcessStatus) -> Self {
        match status {
            ProcessStatus::Run => Self::Running,
            ProcessStatus::Sleep => Self::Sleeping,
            ProcessStatus::Idle => Self::Idle,
            ProcessStatus::UninterruptibleDiskSleep => Self::DiskWait,
            ProcessStatus::Stop | ProcessStatus::Tracing => Self::Stopped,
            ProcessStatus::Zombie | ProcessStatus::Dead => Self::Zombie,
            _ => Self::Other,
        }
    }
}

/// One process at one point in time.
#[derive(Clone, Debug)]
pub struct ProcInfo {
    pub pid: u32,
    /// Parent process id. On Linux this is the process that forked it, unless
    /// that parent exited and the process was re-parented to init or a
    /// subreaper.
    pub ppid: Option<u32>,
    pub name: Arc<str>,
    /// Full command line, space separated. Empty for kernel threads.
    pub cmd: Arc<str>,
    pub exe: Option<Arc<str>>,
    pub user: Arc<str>,
    /// CPU usage in percent of one core (can exceed 100 on multi-core).
    pub cpu: f32,
    /// Resident memory, bytes.
    pub mem: u64,
    /// Virtual memory, bytes.
    pub virt: u64,
    pub state: ProcState,
    /// Number of threads, when the platform reports it.
    pub threads: u32,
    /// Seconds since the Unix epoch.
    pub start_time: u64,
    /// Seconds the process has been running.
    pub run_time: u64,
    /// Disk read / write since the previous sample, bytes per second.
    pub disk_read: u64,
    pub disk_write: u64,
    /// GPU busy %, summed over GPUs (DRM fdinfo + NVML). 0 when unused.
    pub gpu: f32,
    /// GPU memory, bytes (VRAM on discrete GPUs). 0 when unused or unknown.
    pub gpu_mem: u64,
    pub kernel_thread: bool,
}

/// Facts that do not change while the monitor runs.
#[derive(Clone, Debug, Default)]
pub struct SystemInfo {
    pub host_name: String,
    pub os: String,
    pub kernel: String,
    pub cpu_brand: String,
    pub logical_cores: usize,
    pub physical_cores: Option<usize>,
}

/// Everything the UI needs from one refresh.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub seq: u64,
    /// Seconds since the sampler started; the x axis of every chart.
    pub t: f64,
    /// Wall time actually elapsed since the previous sample.
    pub elapsed: Duration,
    /// Time the refresh itself took.
    pub cost: Duration,
    pub cpu_total: f32,
    pub cpu_cores: Vec<f32>,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_available: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub net_rx: u64,
    pub net_tx: u64,
    pub disk_read: u64,
    pub disk_write: u64,
    pub load_avg: [f64; 3],
    pub uptime: u64,
    pub thread_count: usize,
    /// One entry per GPU, in a stable order.
    pub gpus: Vec<GpuSample>,
    pub processes: Arc<Vec<ProcInfo>>,
}

/// Messages from the UI to the sampler thread.
#[derive(Debug)]
enum Command {
    /// Sample now instead of waiting for the next tick.
    RefreshNow,
    Shutdown,
}

/// The UI's handle to the sampler thread. Dropping it stops the thread.
pub struct SamplerHandle {
    interval_ms: Arc<AtomicU64>,
    paused: Arc<AtomicBool>,
    commands: flume::Sender<Command>,
    pub snapshots: flume::Receiver<Snapshot>,
    pub info: SystemInfo,
    /// Set when the platform could not be sampled at all.
    pub error: Option<String>,
}

impl SamplerHandle {
    /// Starts sampling every `interval_ms` on a background thread.
    pub fn spawn(interval_ms: u64) -> Self {
        let interval = Arc::new(AtomicU64::new(interval_ms.max(MIN_INTERVAL_MS)));
        let paused = Arc::new(AtomicBool::new(false));
        let (cmd_tx, cmd_rx) = flume::unbounded();
        // A short queue: if the UI falls behind, stale samples are dropped
        // rather than piling up.
        let (snap_tx, snap_rx) = flume::bounded(2);
        let (info_tx, info_rx) = flume::bounded(1);

        let thread_interval = interval.clone();
        let thread_paused = paused.clone();
        std::thread::Builder::new()
            .name("perf-mon-sampler".into())
            .spawn(move || match Sampler::new() {
                Ok(mut sampler) => {
                    let _ = info_tx.send(Ok(sampler.system_info()));
                    sampler.run(&thread_interval, &thread_paused, &cmd_rx, &snap_tx);
                }
                Err(err) => {
                    let _ = info_tx.send(Err(err));
                }
            })
            .expect("failed to spawn sampler thread");

        let (info, error) = match info_rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok(info)) => (info, None),
            Ok(Err(err)) => (SystemInfo::default(), Some(err)),
            Err(_) => (
                SystemInfo::default(),
                Some("The sampler did not start in time".to_string()),
            ),
        };

        Self {
            interval_ms: interval,
            paused,
            commands: cmd_tx,
            snapshots: snap_rx,
            info,
            error,
        }
    }

    pub fn set_interval(&self, ms: u64) {
        self.interval_ms
            .store(ms.max(MIN_INTERVAL_MS), Ordering::Relaxed);
        let _ = self.commands.send(Command::RefreshNow);
    }

    pub fn interval_ms(&self) -> u64 {
        self.interval_ms.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Relaxed);
        if !paused {
            let _ = self.commands.send(Command::RefreshNow);
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn refresh_now(&self) {
        let _ = self.commands.send(Command::RefreshNow);
    }
}

impl Drop for SamplerHandle {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
    }
}

/// Strings that rarely change, cached per process so a refresh does not
/// re-allocate the command line of every process every second.
struct CachedStrings {
    start_time: u64,
    name: Arc<str>,
    cmd: Arc<str>,
    exe: Option<Arc<str>>,
}

struct Sampler {
    system: System,
    networks: Option<Networks>,
    users: Option<Users>,
    user_names: HashMap<sysinfo::Uid, Arc<str>>,
    strings: HashMap<u32, CachedStrings>,
    started: Instant,
    last: Instant,
    seq: u64,
    unknown_user: Arc<str>,
    gpu: GpuMonitor,
}

impl Sampler {
    fn new() -> Result<Self, String> {
        let mut system = System::new_with_specifics(
            RefreshKind::nothing()
                .with_cpu(CpuRefreshKind::nothing().with_usage())
                .with_memory(MemoryRefreshKind::everything()),
        )
        .map_err(|err| format!("Cannot read system information: {err}"))?;
        // Prime CPU and process counters so the first real sample has a baseline.
        system.refresh_cpu_usage();
        system.refresh_processes_specifics(ProcessesToUpdate::All, true, Self::process_kind());
        let now = Instant::now();
        let mut sampler = Self {
            system,
            networks: Networks::new_with_refreshed_list().ok(),
            users: Users::new_with_refreshed_list().ok(),
            user_names: HashMap::new(),
            strings: HashMap::new(),
            started: now,
            last: now,
            seq: 0,
            unknown_user: Arc::from("?"),
            gpu: GpuMonitor::new(),
        };
        sampler.rebuild_user_names();
        Ok(sampler)
    }

    fn process_kind() -> ProcessRefreshKind {
        ProcessRefreshKind::nothing()
            .with_cpu()
            .with_memory()
            .with_disk_usage()
            .with_tasks()
            .with_user(UpdateKind::OnlyIfNotSet)
            .with_cmd(UpdateKind::OnlyIfNotSet)
            .with_exe(UpdateKind::OnlyIfNotSet)
            .with_gpu_usage()
            .with_gpu_memory()
    }

    fn system_info(&self) -> SystemInfo {
        SystemInfo {
            host_name: System::host_name().unwrap_or_default(),
            os: System::long_os_version().unwrap_or_default(),
            kernel: System::kernel_version().unwrap_or_default(),
            cpu_brand: self
                .system
                .cpus()
                .first()
                .map(|c| c.brand().trim().to_string())
                .unwrap_or_default(),
            logical_cores: self.system.cpus().len(),
            physical_cores: System::physical_core_count().ok(),
        }
    }

    fn rebuild_user_names(&mut self) {
        let Some(users) = &self.users else { return };
        self.user_names = users
            .iter()
            .map(|u| (u.id().clone(), Arc::from(u.name())))
            .collect();
    }

    fn run(
        &mut self,
        interval: &AtomicU64,
        paused: &AtomicBool,
        commands: &flume::Receiver<Command>,
        out: &flume::Sender<Snapshot>,
    ) {
        let mut next = Instant::now();
        loop {
            let wait = next.saturating_duration_since(Instant::now());
            match commands.recv_timeout(wait) {
                Ok(Command::Shutdown) | Err(flume::RecvTimeoutError::Disconnected) => return,
                Ok(Command::RefreshNow) => {
                    // Never sample faster than sysinfo can measure CPU usage.
                    let earliest = self.last + Duration::from_millis(MIN_INTERVAL_MS);
                    if Instant::now() < earliest {
                        next = earliest;
                        continue;
                    }
                }
                Err(flume::RecvTimeoutError::Timeout) => {}
            }
            let period = Duration::from_millis(interval.load(Ordering::Relaxed));
            next = Instant::now() + period;
            if paused.load(Ordering::Relaxed) {
                continue;
            }
            let snapshot = self.sample();
            match out.try_send(snapshot) {
                Ok(()) | Err(flume::TrySendError::Full(_)) => {}
                Err(flume::TrySendError::Disconnected(_)) => return,
            }
        }
    }

    fn sample(&mut self) -> Snapshot {
        let begin = Instant::now();
        let elapsed = begin.duration_since(self.last);
        self.last = begin;
        self.seq += 1;
        let secs = elapsed.as_secs_f64().max(0.001);

        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.system
            .refresh_processes_specifics(ProcessesToUpdate::All, true, Self::process_kind());
        if let Some(networks) = &mut self.networks {
            networks.refresh(true);
        }
        if self.seq.is_multiple_of(30) {
            if let Some(users) = &mut self.users {
                users.refresh();
            }
            self.rebuild_user_names();
        }

        let (net_rx, net_tx) = self
            .networks
            .iter()
            .flat_map(|networks| networks.iter())
            .filter(|(name, _)| name.as_os_str() != "lo")
            .fold((0u64, 0u64), |(rx, tx), (_, data)| {
                (rx + data.received(), tx + data.transmitted())
            });

        let (mut gpus, nvml_procs) = self.gpu.sample();
        let mut fdinfo_gpu_total = 0.0f32;

        let mut processes = Vec::with_capacity(self.system.processes().len());
        let mut disk_read = 0u64;
        let mut disk_write = 0u64;
        let mut thread_count = 0usize;
        for (pid, proc_) in self.system.processes() {
            // Threads are listed as processes of their own; fold them into their owner.
            if proc_.thread_kind() == Some(ThreadKind::Userland) {
                continue;
            }
            let pid_u = pid.as_u32();
            let start_time = proc_.start_time();
            let cached = self.strings.entry(pid_u).or_insert_with(|| CachedStrings {
                start_time: u64::MAX,
                name: Arc::from(""),
                cmd: Arc::from(""),
                exe: None,
            });
            // A recycled pid or a process that exec'd: refresh its strings.
            let name = proc_.name().to_string_lossy();
            if cached.start_time != start_time || *cached.name != *name {
                cached.start_time = start_time;
                cached.name = Arc::from(name.as_ref());
                cached.cmd = Arc::from(join_cmd(proc_.cmd()).as_str());
                cached.exe = proc_
                    .exe()
                    .map(|p| Arc::from(p.to_string_lossy().as_ref()));
            }
            let user = proc_
                .user_id()
                .and_then(|uid| self.user_names.get(uid).cloned())
                .unwrap_or_else(|| self.unknown_user.clone());
            let disk = proc_.disk_usage();
            let read = (disk.read_bytes as f64 / secs) as u64;
            let write = (disk.written_bytes as f64 / secs) as u64;
            disk_read += read;
            disk_write += write;
            let threads = proc_.tasks().map(|t| t.len() as u32).unwrap_or(1).max(1);
            thread_count += threads as usize;
            // DRM fdinfo (AMD/Intel) via sysinfo, plus NVML (NVIDIA).
            let fd_gpu = proc_.gpu_usage().unwrap_or(0.0);
            fdinfo_gpu_total += fd_gpu;
            let nv = nvml_procs.get(&pid_u).copied().unwrap_or_default();
            processes.push(ProcInfo {
                pid: pid_u,
                ppid: proc_.parent().map(Pid::as_u32),
                name: cached.name.clone(),
                cmd: cached.cmd.clone(),
                exe: cached.exe.clone(),
                user,
                cpu: proc_.cpu_usage(),
                mem: proc_.memory(),
                virt: proc_.virtual_memory(),
                state: ProcState::from_sysinfo(proc_.status()),
                threads,
                start_time,
                run_time: proc_.run_time(),
                disk_read: read,
                disk_write: write,
                gpu: fd_gpu + nv.util,
                gpu_mem: proc_.gpu_memory().unwrap_or(0) + nv.mem,
                kernel_thread: proc_.thread_kind() == Some(ThreadKind::Kernel),
            });
        }
        if self.strings.len() > processes.len() * 2 {
            let alive: std::collections::HashSet<u32> = processes.iter().map(|p| p.pid).collect();
            self.strings.retain(|pid, _| alive.contains(pid));
        }

        estimate_missing_util(&mut gpus, fdinfo_gpu_total);

        let load = System::load_average().unwrap_or(sysinfo::LoadAvg { one: 0.0, five: 0.0, fifteen: 0.0 });
        Snapshot {
            seq: self.seq,
            t: begin.duration_since(self.started).as_secs_f64(),
            elapsed,
            cost: begin.elapsed(),
            cpu_total: self.system.global_cpu_usage(),
            cpu_cores: self.system.cpus().iter().map(|c| c.usage()).collect(),
            mem_total: self.system.total_memory(),
            mem_used: self.system.used_memory(),
            mem_available: self.system.available_memory(),
            swap_total: self.system.total_swap(),
            swap_used: self.system.used_swap(),
            net_rx: (net_rx as f64 / secs) as u64,
            net_tx: (net_tx as f64 / secs) as u64,
            disk_read,
            disk_write,
            load_avg: [load.one, load.five, load.fifteen],
            uptime: System::uptime().unwrap_or(0),
            thread_count,
            gpus,
            processes: Arc::new(processes),
        }
    }
}

fn join_cmd(parts: &[std::ffi::OsString]) -> String {
    let mut out = String::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        out.push_str(&part.to_string_lossy());
    }
    out
}

/// Signals the UI can send to a process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Signal {
    /// Ask the process to exit (SIGTERM). Well-behaved programs clean up first.
    Term,
    /// Kill immediately (SIGKILL). Cannot be caught or ignored.
    Kill,
    /// Hang up (SIGHUP). Many daemons reload their configuration on it.
    Hup,
    /// Interrupt (SIGINT), the same as pressing Ctrl+C in a terminal.
    Int,
    /// Pause execution (SIGSTOP). Cannot be caught.
    Stop,
    /// Resume a stopped process (SIGCONT).
    Cont,
    /// User-defined signal 1 (SIGUSR1).
    Usr1,
    /// User-defined signal 2 (SIGUSR2).
    Usr2,
}

impl Signal {
    pub const ALL: [Signal; 8] = [
        Signal::Term,
        Signal::Kill,
        Signal::Hup,
        Signal::Int,
        Signal::Stop,
        Signal::Cont,
        Signal::Usr1,
        Signal::Usr2,
    ];

    /// The signals this platform can deliver, in menu order.
    pub fn available() -> &'static [Signal] {
        if cfg!(unix) {
            &Self::ALL
        } else {
            &[Signal::Term, Signal::Kill]
        }
    }

    /// The conventional name, e.g. `SIGKILL`.
    pub fn name(self) -> &'static str {
        match self {
            Signal::Term => "SIGTERM",
            Signal::Kill => "SIGKILL",
            Signal::Hup => "SIGHUP",
            Signal::Int => "SIGINT",
            Signal::Stop => "SIGSTOP",
            Signal::Cont => "SIGCONT",
            Signal::Usr1 => "SIGUSR1",
            Signal::Usr2 => "SIGUSR2",
        }
    }

    /// A short verb for buttons and menus.
    pub fn action(self) -> &'static str {
        match self {
            Signal::Term => "End process",
            Signal::Kill => "Kill process",
            Signal::Hup => "Hang up / reload",
            Signal::Int => "Interrupt",
            Signal::Stop => "Pause",
            Signal::Cont => "Resume",
            Signal::Usr1 => "User signal 1",
            Signal::Usr2 => "User signal 2",
        }
    }

    /// Whether the signal usually ends the process; such signals ask for confirmation.
    pub fn is_destructive(self) -> bool {
        matches!(self, Signal::Term | Signal::Kill | Signal::Int | Signal::Hup)
    }

    #[cfg(unix)]
    fn raw(self) -> libc::c_int {
        match self {
            Signal::Term => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
            Signal::Hup => libc::SIGHUP,
            Signal::Int => libc::SIGINT,
            Signal::Stop => libc::SIGSTOP,
            Signal::Cont => libc::SIGCONT,
            Signal::Usr1 => libc::SIGUSR1,
            Signal::Usr2 => libc::SIGUSR2,
        }
    }
}

/// Sends `signal` to one process. Returns a user-facing message on failure.
#[cfg(unix)]
pub fn send_signal(pid: u32, signal: Signal) -> Result<(), String> {
    let Ok(pid) = i32::try_from(pid) else {
        return Err("Invalid process id".into());
    };
    // 0 and negative pids address process groups; never do that from a click.
    if pid <= 0 {
        return Err("Refusing to signal a process group".into());
    }
    // SAFETY: `kill` has no memory-safety preconditions; a positive pid
    // targets exactly one process.
    let rc = unsafe { libc::kill(pid, signal.raw()) };
    if rc == 0 {
        Ok(())
    } else {
        let err = std::io::Error::last_os_error();
        Err(match err.raw_os_error() {
            Some(libc::EPERM) => {
                "Permission denied: the process belongs to another user (run as root to signal it)"
                    .into()
            }
            Some(libc::ESRCH) => "The process has already exited".into(),
            _ => err.to_string(),
        })
    }
}

/// Windows has no signals. "End" and "Kill" both terminate the process
/// (`TerminateProcess`); the other signals are not offered there.
#[cfg(not(unix))]
pub fn send_signal(pid: u32, signal: Signal) -> Result<(), String> {
    if !matches!(signal, Signal::Term | Signal::Kill) {
        return Err(format!("{} is not available on this platform", signal.name()));
    }
    let target = Pid::from_u32(pid);
    let mut system = System::new().map_err(|err| err.to_string())?;
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[target]),
        true,
        ProcessRefreshKind::nothing(),
    );
    let Some(process) = system.process(target) else {
        return Err("The process has already exited".into());
    };
    if process.kill() {
        Ok(())
    } else {
        Err("Could not end the process (access denied? try running as administrator)".into())
    }
}

/// Builders for tests elsewhere in the crate and in UI tests.
#[doc(hidden)]
pub mod test_support {
    use super::*;

    pub fn proc_info(pid: u32, ppid: Option<u32>, name: &str) -> ProcInfo {
        ProcInfo {
            pid,
            ppid,
            name: Arc::from(name),
            cmd: Arc::from(format!("/usr/bin/{name} --flag").as_str()),
            exe: Some(Arc::from(format!("/usr/bin/{name}").as_str())),
            user: Arc::from("tester"),
            cpu: 0.0,
            mem: 1024 * 1024,
            virt: 4 * 1024 * 1024,
            state: ProcState::Sleeping,
            threads: 1,
            start_time: 1_700_000_000,
            run_time: 60,
            disk_read: 0,
            disk_write: 0,
            gpu: 0.0,
            gpu_mem: 0,
            kernel_thread: false,
        }
    }

    pub fn snapshot(t: f64, processes: Vec<ProcInfo>) -> Snapshot {
        Snapshot {
            seq: t as u64,
            t,
            elapsed: Duration::from_secs(1),
            cost: Duration::from_millis(3),
            cpu_total: 12.5,
            cpu_cores: vec![10.0, 15.0, 5.0, 20.0],
            mem_total: 16 * 1024 * 1024 * 1024,
            mem_used: 6 * 1024 * 1024 * 1024,
            mem_available: 10 * 1024 * 1024 * 1024,
            swap_total: 2 * 1024 * 1024 * 1024,
            swap_used: 0,
            net_rx: 1500,
            net_tx: 300,
            disk_read: 0,
            disk_write: 4096,
            load_avg: [0.5, 0.4, 0.3],
            uptime: 3600,
            thread_count: processes.len(),
            gpus: Vec::new(),
            processes: Arc::new(processes),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cmd_join_preserves_order() {
        let parts = vec!["ls".into(), "-la".into(), "/tmp".into()];
        assert_eq!(join_cmd(&parts), "ls -la /tmp");
        assert_eq!(join_cmd(&[]), "");
    }

    #[test]
    fn proc_state_labels_are_distinct() {
        use std::collections::HashSet;
        let all = [
            ProcState::Running,
            ProcState::Sleeping,
            ProcState::Idle,
            ProcState::DiskWait,
            ProcState::Stopped,
            ProcState::Zombie,
            ProcState::Other,
        ];
        let labels: HashSet<_> = all.iter().map(|s| s.label()).collect();
        assert_eq!(labels.len(), all.len());
    }

    /// Exercises the real sampler against this machine: it must see itself.
    #[test]
    fn live_sample_includes_current_process() {
        let mut sampler = Sampler::new().expect("sampler");
        std::thread::sleep(Duration::from_millis(MIN_INTERVAL_MS));
        let snap = sampler.sample();
        let me = std::process::id();
        assert!(snap.processes.iter().any(|p| p.pid == me));
        assert!(snap.mem_total > 0);
        assert!(!snap.cpu_cores.is_empty());
        assert!((0.0..=100.0).contains(&snap.cpu_total));
    }

    #[test]
    fn handle_delivers_snapshots_and_honours_pause() {
        let handle = SamplerHandle::spawn(MIN_INTERVAL_MS);
        let first = handle
            .snapshots
            .recv_timeout(Duration::from_secs(5))
            .expect("sampler should produce a snapshot");
        assert!(first.seq >= 1);
        assert!(handle.info.logical_cores > 0);
        handle.set_interval(10);
        assert_eq!(handle.interval_ms(), MIN_INTERVAL_MS, "interval is clamped");
        handle.set_paused(true);
        assert!(handle.is_paused());
    }

    #[cfg(unix)]
    #[test]
    fn signalling_a_missing_process_reports_an_error() {
        // PIDs near the top of the range are essentially never in use.
        let err = send_signal(i32::MAX as u32 - 1, Signal::Term).unwrap_err();
        assert!(!err.is_empty());
        assert!(send_signal(0, Signal::Kill).is_err());
    }

    /// Spawns a real child, pauses, resumes and kills it with our signals.
    #[cfg(unix)]
    #[test]
    fn signals_reach_a_real_child_process() {
        use std::os::unix::process::ExitStatusExt;
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();
        send_signal(pid, Signal::Stop).expect("SIGSTOP");
        send_signal(pid, Signal::Cont).expect("SIGCONT");
        send_signal(pid, Signal::Kill).expect("SIGKILL");
        let status = child.wait().expect("wait");
        assert_eq!(status.signal(), Some(libc::SIGKILL));
    }

    #[test]
    fn signal_names_are_unique() {
        use std::collections::HashSet;
        let names: HashSet<_> = Signal::ALL.iter().map(|s| s.name()).collect();
        assert_eq!(names.len(), Signal::ALL.len());
        assert!(Signal::Kill.is_destructive());
        assert!(!Signal::Cont.is_destructive());
    }
}
