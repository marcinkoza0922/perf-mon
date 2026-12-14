//! User preferences, persisted as JSON in the platform config directory
//! (`~/.config/perf-mon/settings.json` on Linux).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::process::SortKey;
use crate::themes::{Appearance, DEFAULT_FAMILY};

/// Refresh intervals offered in the UI, in milliseconds.
pub const INTERVALS_MS: [u64; 6] = [250, 500, 1000, 2000, 5000, 10_000];
/// Chart time windows offered in the UI, in seconds.
pub const WINDOWS_SECS: [u64; 5] = [30, 60, 120, 300, 600];

/// How charts move when a new sample arrives.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartMotion {
    /// Scroll continuously; redraws the charts every frame.
    Smooth,
    /// Glide to the new sample over a short ease-out, then rest.
    #[default]
    Eased,
    /// Jump straight to the new sample.
    Off,
}

impl ChartMotion {
    pub const ALL: [ChartMotion; 3] = [ChartMotion::Smooth, ChartMotion::Eased, ChartMotion::Off];

    pub fn label(self) -> &'static str {
        match self {
            ChartMotion::Smooth => "Smooth scroll",
            ChartMotion::Eased => "Ease on update",
            ChartMotion::Off => "No animation",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: String,
    pub appearance: Appearance,
    pub interval_ms: u64,
    pub window_secs: u64,
    pub motion: ChartMotion,
    pub tree_view: bool,
    pub show_kernel_threads: bool,
    /// true: 100% = one core (like `top`); false: 100% = the whole machine.
    pub cpu_per_core: bool,
    pub sort: SortKey,
    pub sort_descending: bool,
    pub show_details: bool,
    pub confirm_signals: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: DEFAULT_FAMILY.into(),
            appearance: Appearance::System,
            interval_ms: 1000,
            window_secs: 120,
            motion: ChartMotion::Eased,
            tree_view: false,
            show_kernel_threads: false,
            cpu_per_core: true,
            sort: SortKey::Cpu,
            sort_descending: true,
            show_details: true,
            confirm_signals: true,
        }
    }
}

impl Settings {
    pub fn default_path() -> Option<PathBuf> {
        dirs::config_dir().map(|d| d.join("perf-mon").join("settings.json"))
    }

    /// Loads settings, falling back to defaults for a missing or unreadable file.
    pub fn load(path: Option<&Path>) -> Self {
        let Some(path) = path else {
            return Self::default();
        };
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str::<Settings>(&text)
                .map(Settings::sanitized)
                .unwrap_or_else(|err| {
                    eprintln!("perf-mon: ignoring invalid settings {}: {err}", path.display());
                    Self::default()
                }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self, path: Option<&Path>) -> std::io::Result<()> {
        let Some(path) = path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        // Write then rename so a crash never leaves a truncated file.
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, path)
    }

    /// Clamps values a hand-edited file might get wrong.
    pub fn sanitized(mut self) -> Self {
        self.interval_ms = self.interval_ms.clamp(crate::sampler::MIN_INTERVAL_MS, 60_000);
        self.window_secs = self.window_secs.clamp(10, 3600);
        if !crate::themes::families().iter().any(|f| f.id == self.theme) {
            self.theme = DEFAULT_FAMILY.into();
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("perf-mon-test-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("nested").join("settings.json")
    }

    #[test]
    fn round_trips_through_disk() {
        let path = temp_path("roundtrip");
        let settings = Settings {
            theme: "gruvbox".into(),
            appearance: Appearance::Dark,
            interval_ms: 500,
            tree_view: true,
            sort: SortKey::Mem,
            motion: ChartMotion::Smooth,
            ..Default::default()
        };
        settings.save(Some(&path)).unwrap();
        assert_eq!(Settings::load(Some(&path)), settings);
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn missing_or_corrupt_files_fall_back_to_defaults() {
        let path = temp_path("corrupt");
        assert_eq!(Settings::load(Some(&path)), Settings::default());
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(Settings::load(Some(&path)), Settings::default());
        assert_eq!(Settings::load(None), Settings::default());
        let _ = std::fs::remove_dir_all(path.parent().unwrap().parent().unwrap());
    }

    #[test]
    fn partial_files_keep_defaults_for_missing_fields() {
        let s: Settings = serde_json::from_str(r#"{"theme":"nord"}"#).unwrap();
        assert_eq!(s.theme, "nord");
        assert_eq!(s.interval_ms, 1000);
    }

    #[test]
    fn sanitize_clamps_out_of_range_values() {
        let s = Settings {
            interval_ms: 1,
            window_secs: 1_000_000,
            theme: "no-such-theme".into(),
            ..Default::default()
        }
        .sanitized();
        assert_eq!(s.interval_ms, crate::sampler::MIN_INTERVAL_MS);
        assert_eq!(s.window_secs, 3600);
        assert_eq!(s.theme, DEFAULT_FAMILY);
    }

    #[test]
    fn offered_options_are_sane() {
        assert!(INTERVALS_MS.iter().all(|&ms| ms >= crate::sampler::MIN_INTERVAL_MS));
        assert!(INTERVALS_MS.windows(2).all(|w| w[0] < w[1]));
        assert!(WINDOWS_SECS.windows(2).all(|w| w[0] < w[1]));
        assert!(INTERVALS_MS.contains(&Settings::default().interval_ms));
        assert!(WINDOWS_SECS.contains(&Settings::default().window_secs));
    }
}
