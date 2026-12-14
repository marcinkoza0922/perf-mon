//! Time-stamped metric history used by the charts.
//!
//! Samples are stored with the time they were taken, so charts map *time* to
//! the x axis rather than sample index. Changing the refresh interval therefore
//! never stretches or squashes what is already on screen, and the charts can
//! scroll smoothly between samples.

use std::collections::{HashMap, VecDeque};

use crate::sampler::Snapshot;

/// A single point: seconds since the monitor started, and the value.
pub type Point = (f64, f32);

/// A bounded series of time-stamped values, pruned by age.
#[derive(Clone, Debug, Default)]
pub struct Series {
    points: VecDeque<Point>,
}

impl Series {
    pub fn push(&mut self, t: f64, value: f32) {
        // Keep the series monotonic: a sample older than the newest is dropped.
        if self.points.back().is_some_and(|&(last, _)| t < last) {
            return;
        }
        self.points.push_back((t, value));
    }

    /// Drops points older than `cutoff`, but keeps the last one before it so a
    /// line can still be drawn in from the left edge of the chart.
    pub fn prune_before(&mut self, cutoff: f64) {
        while self.points.len() >= 2 && self.points[1].0 < cutoff {
            self.points.pop_front();
        }
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    pub fn last(&self) -> Option<f32> {
        self.points.back().map(|&(_, v)| v)
    }

    pub fn points(&self) -> impl ExactSizeIterator<Item = Point> + '_ {
        self.points.iter().copied()
    }

    /// The largest value at or after `since`.
    pub fn max_since(&self, since: f64) -> f32 {
        self.points
            .iter()
            .filter(|(t, _)| *t >= since)
            .map(|&(_, v)| v)
            .fold(0.0, f32::max)
    }

    pub fn to_vec(&self) -> Vec<Point> {
        self.points.iter().copied().collect()
    }
}

/// History for one process, kept while it is alive.
#[derive(Clone, Debug, Default)]
pub struct ProcHistory {
    pub cpu: Series,
    pub mem: Series,
    pub gpu: Series,
}

/// History for one GPU.
#[derive(Clone, Debug, Default)]
pub struct GpuHistory {
    pub id: std::sync::Arc<str>,
    /// Busy, 0..=100.
    pub util: Series,
    /// Memory used, bytes.
    pub mem: Series,
    /// Temperature, °C.
    pub temp: Series,
    /// Power draw, W.
    pub power: Series,
}

/// The system-wide histories plus per-process ones.
#[derive(Clone, Debug, Default)]
pub struct History {
    /// Total CPU busy, 0..=100.
    pub cpu: Series,
    /// Per logical core busy, 0..=100.
    pub cores: Vec<Series>,
    /// Memory used, bytes.
    pub mem: Series,
    /// Swap used, bytes.
    pub swap: Series,
    /// Network receive / transmit, bytes per second.
    pub net_rx: Series,
    pub net_tx: Series,
    /// Disk read / write, bytes per second.
    pub disk_read: Series,
    pub disk_write: Series,
    /// One per GPU, in the snapshot's order.
    pub gpus: Vec<GpuHistory>,
    pub procs: HashMap<u32, ProcHistory>,
    /// Time of the most recent sample, seconds since start.
    pub latest: f64,
    /// Time of the sample before it; charts animate between the two.
    pub previous: f64,
}

impl History {
    /// Appends a snapshot and prunes everything older than `keep_secs`.
    pub fn record(&mut self, snap: &Snapshot, keep_secs: f64) {
        let t = snap.t;
        self.previous = if self.cpu.is_empty() { t } else { self.latest };
        self.latest = t;

        self.cpu.push(t, snap.cpu_total);
        if self.cores.len() != snap.cpu_cores.len() {
            self.cores = vec![Series::default(); snap.cpu_cores.len()];
        }
        for (series, &v) in self.cores.iter_mut().zip(&snap.cpu_cores) {
            series.push(t, v);
        }
        self.mem.push(t, snap.mem_used as f32);
        self.swap.push(t, snap.swap_used as f32);
        self.net_rx.push(t, snap.net_rx as f32);
        self.net_tx.push(t, snap.net_tx as f32);
        self.disk_read.push(t, snap.disk_read as f32);
        self.disk_write.push(t, snap.disk_write as f32);

        // GPUs keep their history by id, even if the set changes order.
        if self.gpus.len() != snap.gpus.len()
            || self.gpus.iter().zip(&snap.gpus).any(|(h, g)| h.id != g.id)
        {
            let mut old = std::mem::take(&mut self.gpus);
            self.gpus = snap
                .gpus
                .iter()
                .map(|g| match old.iter().position(|h| h.id == g.id) {
                    Some(i) => old.swap_remove(i),
                    None => GpuHistory {
                        id: g.id.clone(),
                        ..Default::default()
                    },
                })
                .collect();
        }
        for (h, g) in self.gpus.iter_mut().zip(&snap.gpus) {
            if let Some(u) = g.util {
                h.util.push(t, u);
            }
            if let Some(m) = g.mem_used {
                h.mem.push(t, m as f32);
            }
            if let Some(c) = g.temp_c {
                h.temp.push(t, c);
            }
            if let Some(w) = g.power_w {
                h.power.push(t, w);
            }
        }

        for p in snap.processes.iter() {
            let h = self.procs.entry(p.pid).or_default();
            h.cpu.push(t, p.cpu);
            h.mem.push(t, p.mem as f32);
            h.gpu.push(t, p.gpu);
        }
        // Forget processes that have exited.
        if self.procs.len() > snap.processes.len() {
            let alive: std::collections::HashSet<u32> =
                snap.processes.iter().map(|p| p.pid).collect();
            self.procs.retain(|pid, _| alive.contains(pid));
        }

        let cutoff = t - keep_secs;
        for s in self.all_series_mut() {
            s.prune_before(cutoff);
        }
        for h in self.procs.values_mut() {
            h.cpu.prune_before(cutoff);
            h.mem.prune_before(cutoff);
            h.gpu.prune_before(cutoff);
        }
    }

    fn all_series_mut(&mut self) -> impl Iterator<Item = &mut Series> {
        [
            &mut self.cpu,
            &mut self.mem,
            &mut self.swap,
            &mut self.net_rx,
            &mut self.net_tx,
            &mut self.disk_read,
            &mut self.disk_write,
        ]
        .into_iter()
        .chain(self.cores.iter_mut())
        .chain(
            self.gpus
                .iter_mut()
                .flat_map(|g| [&mut g.util, &mut g.mem, &mut g.temp, &mut g.power]),
        )
    }

    pub fn clear(&mut self) {
        *self = History::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_prunes_by_age_but_keeps_left_anchor() {
        let mut s = Series::default();
        for i in 0..10 {
            s.push(i as f64, i as f32);
        }
        s.prune_before(5.5);
        let pts = s.to_vec();
        // 5.0 is kept as the anchor that crosses the left edge.
        assert_eq!(pts.first().unwrap().0, 5.0);
        assert_eq!(pts.len(), 5);
        assert_eq!(s.last(), Some(9.0));
    }

    #[test]
    fn series_rejects_out_of_order_points() {
        let mut s = Series::default();
        s.push(2.0, 1.0);
        s.push(1.0, 5.0);
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn max_since_ignores_older_points() {
        let mut s = Series::default();
        s.push(0.0, 100.0);
        s.push(1.0, 3.0);
        s.push(2.0, 7.0);
        assert_eq!(s.max_since(0.5), 7.0);
        assert_eq!(s.max_since(5.0), 0.0);
    }

    #[test]
    fn history_tracks_and_forgets_processes() {
        use crate::sampler::test_support::{proc_info, snapshot};
        let mut h = History::default();
        let snap1 = snapshot(1.0, vec![proc_info(1, None, "init"), proc_info(2, Some(1), "a")]);
        h.record(&snap1, 60.0);
        assert_eq!(h.procs.len(), 2);
        assert_eq!(h.previous, 1.0);
        let snap2 = snapshot(2.0, vec![proc_info(1, None, "init")]);
        h.record(&snap2, 60.0);
        assert_eq!(h.procs.len(), 1);
        assert_eq!(h.previous, 1.0);
        assert_eq!(h.latest, 2.0);
        assert_eq!(h.cpu.len(), 2);
        assert_eq!(h.cores.len(), snap2.cpu_cores.len());
    }

    #[test]
    fn gpu_history_follows_gpus_by_id() {
        use crate::gpu::{GpuSample, GpuVendor};
        use crate::sampler::test_support::snapshot;
        let gpu = |id: &str, util: f32| {
            let mut g = GpuSample::new(id, id, GpuVendor::Amd);
            g.util = Some(util);
            g
        };
        let mut h = History::default();
        let mut s = snapshot(1.0, vec![]);
        s.gpus = vec![gpu("a", 10.0), gpu("b", 20.0)];
        h.record(&s, 60.0);
        let mut s = snapshot(2.0, vec![]);
        s.gpus = vec![gpu("b", 30.0), gpu("a", 40.0)];
        h.record(&s, 60.0);
        assert_eq!(&*h.gpus[0].id, "b");
        assert_eq!(h.gpus[0].util.to_vec(), vec![(1.0, 20.0), (2.0, 30.0)]);
        assert_eq!(h.gpus[1].util.to_vec(), vec![(1.0, 10.0), (2.0, 40.0)]);
        let mut s = snapshot(3.0, vec![]);
        s.gpus = vec![gpu("a", 50.0)];
        h.record(&s, 60.0);
        assert_eq!(h.gpus.len(), 1);
        assert_eq!(h.gpus[0].util.len(), 3);
    }
}
