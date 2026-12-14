//! Desktop integration on Linux: the window and taskbar icon.
//!
//! Wayland has no request for a client to hand the compositor an icon image
//! (the `xdg-toplevel-icon` protocol is new and GPUI does not speak it).
//! Compositors find the icon by matching the window's app id (`perf-mon`)
//! with a `perf-mon.desktop` entry. Without one, KDE shows the generic Wayland
//! logo. So on startup perf-mon makes sure the entry and icons exist under
//! `~/.local/share`.
//!
//! It never touches an entry it did not write: a packaged or hand-installed
//! `perf-mon.desktop` is left alone. Set `PERF_MON_NO_DESKTOP_ENTRY=1` to skip
//! this entirely.

use std::io;
use std::path::{Path, PathBuf};

/// Must equal the window's app id.
pub const APP_ID: &str = "perf-mon";

/// Marks entries perf-mon wrote itself, and may therefore update.
const MARKER: &str = "X-PerfMon-Managed=true";

const ICONS: &[(&str, &[u8])] = &[
    ("32x32", include_bytes!("../assets/icons/perf-mon-32.png")),
    ("64x64", include_bytes!("../assets/icons/perf-mon-64.png")),
    ("128x128", include_bytes!("../assets/icons/perf-mon-128.png")),
    ("256x256", include_bytes!("../assets/icons/perf-mon-256.png")),
    ("512x512", include_bytes!("../assets/icons/perf-mon-512.png")),
];
const SVG: &[u8] = include_bytes!("../assets/icons/perf-mon.svg");

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Entry written or refreshed.
    Installed(PathBuf),
    /// Already up to date.
    Current,
    /// Another entry with our name exists (packaged or hand-made); not touched.
    Foreign(PathBuf),
}

/// Ensures the desktop entry and icons exist for the running executable.
pub fn ensure_installed() -> io::Result<Outcome> {
    if std::env::var_os("PERF_MON_NO_DESKTOP_ENTRY").is_some_and(|v| v != "0") {
        return Ok(Outcome::Current);
    }
    let data_home = dirs::data_dir().ok_or_else(|| io::Error::other("no XDG data directory"))?;
    let exe = std::env::current_exe()?;
    let system_dirs: Vec<PathBuf> = std::env::var("XDG_DATA_DIRS")
        .unwrap_or_else(|_| "/usr/local/share:/usr/share".into())
        .split(':')
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
    install(&data_home, &system_dirs, &exe)
}

/// The testable core: `data_home` is `~/.local/share`.
pub fn install(data_home: &Path, system_dirs: &[PathBuf], exe: &Path) -> io::Result<Outcome> {
    let file_name = format!("{APP_ID}.desktop");
    // A system-wide entry (distribution package) wins; don't shadow it.
    for dir in system_dirs {
        let candidate = dir.join("applications").join(&file_name);
        if candidate.is_file() {
            return Ok(Outcome::Foreign(candidate));
        }
    }
    let entry_path = data_home.join("applications").join(&file_name);
    let existing = std::fs::read_to_string(&entry_path).ok();
    if let Some(text) = &existing
        && !text.contains(MARKER)
    {
        return Ok(Outcome::Foreign(entry_path));
    }

    let icon_root = data_home.join("icons/hicolor");
    let mut changed = false;
    for (size, bytes) in ICONS {
        changed |= write_if_different(&icon_root.join(size).join("apps").join(format!("{APP_ID}.png")), bytes)?;
    }
    changed |= write_if_different(&icon_root.join("scalable/apps").join(format!("{APP_ID}.svg")), SVG)?;

    // An absolute icon path works before the icon theme cache notices the new files.
    let icon = icon_root.join("256x256/apps").join(format!("{APP_ID}.png"));
    let content = entry(exe, &icon);
    if existing.as_deref() != Some(content.as_str()) {
        write_atomic(&entry_path, content.as_bytes())?;
        changed = true;
    }
    Ok(if changed { Outcome::Installed(entry_path) } else { Outcome::Current })
}

/// The `.desktop` file text.
pub fn entry(exe: &Path, icon: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=perf-mon\n\
         GenericName=System Monitor\n\
         Comment=Process viewer and resource monitor\n\
         Exec={exec}\n\
         Icon={icon}\n\
         Terminal=false\n\
         Categories=System;Monitor;\n\
         Keywords=process;task;cpu;gpu;memory;kill;monitor;\n\
         StartupWMClass={APP_ID}\n\
         {MARKER}\n",
        exec = quote_exec(&exe.to_string_lossy()),
        icon = icon.display(),
    )
}

/// Quotes a path for the `Exec` key (Desktop Entry spec, "The Exec key").
fn quote_exec(path: &str) -> String {
    let needs_quotes = path
        .chars()
        .any(|c| c.is_whitespace() || "\"'\\><~|&;$*?#()`".contains(c));
    let escaped = path.replace('%', "%%");
    if !needs_quotes {
        return escaped;
    }
    let mut out = String::from("\"");
    for c in escaped.chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn write_if_different(path: &Path, bytes: &[u8]) -> io::Result<bool> {
    if std::fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(false);
    }
    write_atomic(path, bytes)?;
    Ok(true)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("perf-mon-desktop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn installs_then_stays_current_then_follows_the_binary() {
        let root = temp_root("install");
        let home = root.join("share");
        let exe = Path::new("/opt/perf mon/perf-mon");
        let out = install(&home, &[], exe).unwrap();
        let entry_path = home.join("applications/perf-mon.desktop");
        assert_eq!(out, Outcome::Installed(entry_path.clone()));
        let text = std::fs::read_to_string(&entry_path).unwrap();
        assert!(text.contains("Exec=\"/opt/perf mon/perf-mon\"\n"), "{text}");
        assert!(text.contains("StartupWMClass=perf-mon"));
        assert!(text.contains(&format!("Icon={}", home.join("icons/hicolor/256x256/apps/perf-mon.png").display())));
        assert!(home.join("icons/hicolor/scalable/apps/perf-mon.svg").is_file());

        assert_eq!(install(&home, &[], exe).unwrap(), Outcome::Current);

        let moved = Path::new("/usr/local/bin/perf-mon");
        assert_eq!(install(&home, &[], moved).unwrap(), Outcome::Installed(entry_path.clone()));
        assert!(std::fs::read_to_string(&entry_path).unwrap().contains("Exec=/usr/local/bin/perf-mon\n"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn leaves_foreign_entries_alone() {
        let root = temp_root("foreign");
        let home = root.join("share");
        let mine = home.join("applications/perf-mon.desktop");
        std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
        std::fs::write(&mine, "[Desktop Entry]\nName=custom\n").unwrap();
        let exe = Path::new("/bin/perf-mon");
        assert_eq!(install(&home, &[], exe).unwrap(), Outcome::Foreign(mine.clone()));
        assert_eq!(std::fs::read_to_string(&mine).unwrap(), "[Desktop Entry]\nName=custom\n");

        let system = root.join("usr-share");
        let packaged = system.join("applications/perf-mon.desktop");
        std::fs::create_dir_all(packaged.parent().unwrap()).unwrap();
        std::fs::write(&packaged, "x").unwrap();
        std::fs::remove_file(&mine).unwrap();
        assert_eq!(install(&home, &[system], exe).unwrap(), Outcome::Foreign(packaged));
        assert!(!mine.exists(), "does not shadow a packaged entry");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn exec_quoting_follows_the_spec() {
        assert_eq!(quote_exec("/usr/bin/perf-mon"), "/usr/bin/perf-mon");
        assert_eq!(quote_exec("/a b/c"), "\"/a b/c\"");
        assert_eq!(quote_exec("/a$b"), "\"/a\\$b\"");
        assert_eq!(quote_exec("/100%"), "/100%%");
    }
}
