//! Prints what perf-mon sees of this machine's GPUs, and the processes using
//! them. Handy for checking driver support: `cargo run --example gpu_probe`.

use std::time::Duration;

use perf_mon::format;
use perf_mon::sampler::SamplerHandle;

fn main() {
    let handle = SamplerHandle::spawn(1000);
    if let Some(err) = &handle.error {
        eprintln!("sampler error: {err}");
        return;
    }
    // The first sample primes counters; the second has real rates.
    let mut snap = None;
    for _ in 0..6 {
        handle.refresh_now();
        snap = handle.snapshots.recv_timeout(Duration::from_secs(5)).ok().or(snap);
        if let Some(s) = &snap {
            eprintln!("sample cost {:?}", s.cost);
        }
    }
    let Some(snap) = snap else {
        eprintln!("no sample received");
        return;
    };
    println!("sample took {:?}", snap.cost);
    if snap.gpus.is_empty() {
        println!("no GPUs found");
    }
    for g in &snap.gpus {
        println!(
            "{} [{}] {}: util {:?}{} mem {:?}/{:?} temp {:?} power {:?}/{:?} W clock {:?}/{:?} MHz fan {:?} enc {:?} dec {:?}",
            g.id,
            g.vendor.label(),
            g.name,
            g.util,
            if g.util_estimated { " (est.)" } else { "" },
            g.mem_used.map(format::bytes),
            g.mem_total.map(format::bytes),
            g.temp_c,
            g.power_w,
            g.power_limit_w,
            g.clock_mhz,
            g.clock_max_mhz,
            g.fan_pct,
            g.encoder,
            g.decoder,
        );
    }
    let mut users: Vec<_> = snap
        .processes
        .iter()
        .filter(|p| p.gpu > 0.0 || p.gpu_mem > 0)
        .collect();
    users.sort_by_key(|p| std::cmp::Reverse(p.gpu_mem));
    println!("{} processes use a GPU", users.len());
    for p in users.iter().take(15) {
        println!(
            "  {:>7} {:<20} gpu {:>6} mem {:>10}",
            p.pid,
            p.name,
            format::percent(p.gpu),
            format::bytes(p.gpu_mem)
        );
    }
}
