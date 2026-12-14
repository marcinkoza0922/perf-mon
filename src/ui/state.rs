//! The application model shared by every view.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::history::History;
use crate::sampler::{SamplerHandle, Snapshot, SystemInfo};
use crate::settings::{ChartMotion, Settings};

/// How long the "eased" chart motion takes at most.
const EASE_DURATION: Duration = Duration::from_millis(450);
/// How long the update indicator pulses after each sample.
pub const PULSE_DURATION: Duration = Duration::from_millis(600);

pub struct MonitorState {
    pub settings: Settings,
    settings_path: Option<PathBuf>,
    pub history: History,
    pub latest: Option<Snapshot>,
    /// When the latest snapshot arrived, for animation.
    pub received_at: Instant,
    pub info: SystemInfo,
    pub error: Option<String>,
    sampler: Option<SamplerHandle>,
    _receive: Option<Task<()>>,
}

impl MonitorState {
    /// Starts sampling the real system.
    pub fn new(settings: Settings, settings_path: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let sampler = SamplerHandle::spawn(settings.interval_ms);
        let snapshots = sampler.snapshots.clone();
        let receive = cx.spawn(async move |this, cx| {
            while let Ok(snap) = snapshots.recv_async().await {
                if this.update(cx, |this, cx| this.ingest(snap, cx)).is_err() {
                    break;
                }
            }
        });
        let mut state = Self::detached(settings, settings_path);
        state.info = sampler.info.clone();
        state.error = sampler.error.clone();
        state.sampler = Some(sampler);
        state._receive = Some(receive);
        state
    }

    /// A state with no sampler; snapshots are fed in with [`Self::ingest`].
    /// Used by tests and previews.
    pub fn detached(settings: Settings, settings_path: Option<PathBuf>) -> Self {
        Self {
            settings,
            settings_path,
            history: History::default(),
            latest: None,
            received_at: Instant::now(),
            info: SystemInfo {
                logical_cores: 1,
                ..Default::default()
            },
            error: None,
            sampler: None,
            _receive: None,
        }
    }

    pub fn set_info(&mut self, info: SystemInfo) {
        self.info = info;
    }

    /// Accepts a new sample.
    pub fn ingest(&mut self, snap: Snapshot, cx: &mut Context<Self>) {
        // Keep a little more than the visible window so changing it is instant.
        let keep = self.settings.window_secs as f64 * 1.1 + 5.0;
        self.history.record(&snap, keep);
        if self.info.logical_cores <= 1 && snap.cpu_cores.len() > 1 {
            self.info.logical_cores = snap.cpu_cores.len();
        }
        self.latest = Some(snap);
        self.received_at = Instant::now();
        cx.notify();
    }

    pub fn is_paused(&self) -> bool {
        self.sampler.as_ref().is_some_and(|s| s.is_paused())
    }

    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        if let Some(sampler) = &self.sampler {
            sampler.set_paused(paused);
        }
        cx.notify();
    }

    pub fn refresh_now(&self) {
        if let Some(sampler) = &self.sampler {
            sampler.refresh_now();
        }
    }

    /// Multiplier from per-core CPU % to the CPU % shown to the user.
    pub fn cpu_scale(&self) -> f32 {
        if self.settings.cpu_per_core {
            1.0
        } else {
            1.0 / self.info.logical_cores.max(1) as f32
        }
    }

    /// Changes settings, applies side effects and saves them.
    pub fn update_settings(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Settings)) {
        let before = self.settings.clone();
        edit(&mut self.settings);
        self.settings = self.settings.clone().sanitized();
        if before == self.settings {
            return;
        }
        if before.interval_ms != self.settings.interval_ms
            && let Some(sampler) = &self.sampler
        {
            sampler.set_interval(self.settings.interval_ms);
        }
        if let Err(err) = self.settings.save(self.settings_path.as_deref()) {
            eprintln!("perf-mon: could not save settings: {err}");
        }
        cx.notify();
    }

    /// The time at the right edge of the charts, in history seconds.
    ///
    /// Charts interpolate from the previous sample to the latest one: linearly
    /// over the whole interval ("smooth"), with a short ease-out ("eased"), or
    /// not at all.
    pub fn display_now(&self, now: Instant) -> f64 {
        let (prev, latest) = (self.history.previous, self.history.latest);
        let span = latest - prev;
        if span <= 0.0 || self.settings.motion == ChartMotion::Off {
            return latest;
        }
        let elapsed = now.saturating_duration_since(self.received_at).as_secs_f64();
        let progress = match self.settings.motion {
            ChartMotion::Smooth => elapsed / span,
            ChartMotion::Eased => {
                let duration = self.ease_duration().as_secs_f64();
                let t = (elapsed / duration).clamp(0.0, 1.0);
                1.0 - (1.0 - t).powi(3)
            }
            ChartMotion::Off => 1.0,
        };
        prev + span * progress.clamp(0.0, 1.0)
    }

    fn ease_duration(&self) -> Duration {
        let interval = Duration::from_millis(self.settings.interval_ms);
        EASE_DURATION.min(interval.mul_f32(0.8))
    }

    /// Whether the charts still need frames to finish their motion.
    pub fn is_animating(&self, now: Instant) -> bool {
        if self.latest.is_none() {
            return false;
        }
        let elapsed = now.saturating_duration_since(self.received_at);
        match self.settings.motion {
            ChartMotion::Off => false,
            ChartMotion::Eased => elapsed < self.ease_duration(),
            ChartMotion::Smooth => {
                !self.is_paused()
                    && elapsed.as_secs_f64() < (self.history.latest - self.history.previous)
            }
        }
    }

    /// 1.0 right after a sample, fading to 0.0: drives the update indicator.
    pub fn pulse(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.received_at);
        if self.latest.is_none() || elapsed >= PULSE_DURATION {
            0.0
        } else {
            1.0 - elapsed.as_secs_f32() / PULSE_DURATION.as_secs_f32()
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the gpui glob would shadow the built-in `#[test]`.
    use super::{ChartMotion, MonitorState, PULSE_DURATION, Settings, Snapshot};
    use std::time::Duration;

    fn state(motion: ChartMotion) -> MonitorState {
        let mut s = MonitorState::detached(
            Settings {
                motion,
                interval_ms: 1000,
                ..Default::default()
            },
            None,
        );
        s.history.previous = 10.0;
        s.history.latest = 11.0;
        s.latest = Some(Snapshot::default());
        s
    }

    #[test]
    fn display_now_interpolates_per_motion_mode() {
        let s = state(ChartMotion::Off);
        assert_eq!(s.display_now(s.received_at), 11.0);
        assert!(!s.is_animating(s.received_at));

        let s = state(ChartMotion::Smooth);
        let half = s.received_at + Duration::from_millis(500);
        assert!((s.display_now(half) - 10.5).abs() < 1e-6);
        assert!(s.is_animating(half));
        assert_eq!(s.display_now(s.received_at + Duration::from_secs(5)), 11.0);

        let s = state(ChartMotion::Eased);
        assert_eq!(s.display_now(s.received_at), 10.0);
        let mid = s.display_now(s.received_at + Duration::from_millis(200));
        assert!(mid > 10.5 && mid < 11.0, "ease-out is ahead of linear: {mid}");
        assert_eq!(s.display_now(s.received_at + Duration::from_secs(1)), 11.0);
        assert!(!s.is_animating(s.received_at + Duration::from_secs(1)));
    }

    #[test]
    fn pulse_fades_out() {
        let s = state(ChartMotion::Eased);
        assert_eq!(s.pulse(s.received_at), 1.0);
        assert_eq!(s.pulse(s.received_at + PULSE_DURATION), 0.0);
    }

    #[test]
    fn cpu_scale_follows_setting() {
        let mut s = state(ChartMotion::Off);
        s.info.logical_cores = 8;
        assert_eq!(s.cpu_scale(), 1.0);
        s.settings.cpu_per_core = false;
        assert_eq!(s.cpu_scale(), 0.125);
    }
}
