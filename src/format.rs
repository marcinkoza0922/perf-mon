//! Human-readable formatting for sizes, rates, percentages and durations.

const UNITS: [&str; 6] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];

/// Formats a byte count with binary (IEC) units: `512 B`, `1.5 KiB`, `12.3 GiB`.
pub fn bytes(value: u64) -> String {
    if value < 1024 {
        return format!("{value} B");
    }
    let mut v = value as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if v >= 100.0 {
        format!("{v:.0} {}", UNITS[unit])
    } else if v >= 10.0 {
        format!("{v:.1} {}", UNITS[unit])
    } else {
        format!("{v:.2} {}", UNITS[unit])
    }
}

/// Formats a byte rate, e.g. `1.20 MiB/s`. Zero renders as `0 B/s`.
pub fn rate(bytes_per_sec: u64) -> String {
    format!("{}/s", bytes(bytes_per_sec))
}

/// Formats a byte rate for a table cell: blank for zero so busy rows stand out.
pub fn rate_cell(bytes_per_sec: u64) -> String {
    if bytes_per_sec == 0 {
        String::new()
    } else {
        rate(bytes_per_sec)
    }
}

/// Formats a percentage with one decimal below 100 and none above it.
pub fn percent(value: f32) -> String {
    if !value.is_finite() {
        return "–".into();
    }
    if value >= 100.0 {
        format!("{value:.0}%")
    } else {
        format!("{value:.1}%")
    }
}

/// Formats an elapsed duration in seconds compactly: `42s`, `5m 03s`, `3h 12m`, `4d 7h`.
pub fn duration(secs: u64) -> String {
    let days = secs / 86_400;
    let hours = (secs % 86_400) / 3_600;
    let mins = (secs % 3_600) / 60;
    let s = secs % 60;
    if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {mins:02}m")
    } else if mins > 0 {
        format!("{mins}m {s:02}s")
    } else {
        format!("{s}s")
    }
}

/// Formats an interval in milliseconds the way the UI labels it: `250 ms`, `1 s`, `2.5 s`.
pub fn interval(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms} ms")
    } else if ms.is_multiple_of(1000) {
        format!("{} s", ms / 1000)
    } else {
        format!("{:.1} s", ms as f64 / 1000.0)
    }
}

/// Formats a chart window in seconds: `30 s`, `1 min`, `10 min`.
pub fn window(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} s")
    } else if secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else {
        format!("{:.1} min", secs as f64 / 60.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_scale_through_units() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1023), "1023 B");
        assert_eq!(bytes(1024), "1.00 KiB");
        assert_eq!(bytes(1536), "1.50 KiB");
        assert_eq!(bytes(15 * 1024 * 1024), "15.0 MiB");
        assert_eq!(bytes(512 * 1024 * 1024 * 1024), "512 GiB");
    }

    #[test]
    fn rates_blank_when_idle() {
        assert_eq!(rate(2048), "2.00 KiB/s");
        assert_eq!(rate_cell(0), "");
        assert_eq!(rate_cell(10), "10 B/s");
    }

    #[test]
    fn percent_precision() {
        assert_eq!(percent(12.34), "12.3%");
        assert_eq!(percent(250.4), "250%");
        assert_eq!(percent(f32::NAN), "–");
    }

    #[test]
    fn durations_are_compact() {
        assert_eq!(duration(42), "42s");
        assert_eq!(duration(303), "5m 03s");
        assert_eq!(duration(3 * 3600 + 12 * 60), "3h 12m");
        assert_eq!(duration(4 * 86_400 + 7 * 3600 + 5), "4d 7h");
    }

    #[test]
    fn intervals_and_windows() {
        assert_eq!(interval(250), "250 ms");
        assert_eq!(interval(1000), "1 s");
        assert_eq!(interval(2500), "2.5 s");
        assert_eq!(window(30), "30 s");
        assert_eq!(window(120), "2 min");
    }
}
