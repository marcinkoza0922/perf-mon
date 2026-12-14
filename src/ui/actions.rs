//! Keyboard actions and their default bindings.

use gpui_kit::{App, KeyBinding, actions};

actions!(
    perf_mon,
    [
        /// Focus the process filter box.
        FocusFilter,
        /// Toggle between the flat list and the fork tree.
        ToggleTree,
        /// Send SIGTERM to the selected process.
        EndSelected,
        /// Send SIGKILL to the selected process.
        KillSelected,
        /// Collapse the selected branch of the tree.
        CollapseRow,
        /// Expand the selected branch of the tree.
        ExpandRow,
        /// Pause or resume sampling.
        TogglePause,
        /// Take a sample immediately.
        RefreshNow,
        ShowProcesses,
        ShowPerformance,
        /// Cycle light / dark / system appearance.
        CycleAppearance,
        Quit,
    ]
);

pub fn bind_keys(cx: &mut App) {
    // Cmd on macOS, Ctrl elsewhere.
    macro_rules! m {
        ($keys:literal) => {
            if cfg!(target_os = "macos") {
                concat!("cmd-", $keys)
            } else {
                concat!("ctrl-", $keys)
            }
        };
    }
    cx.bind_keys([
        KeyBinding::new(m!("f"), FocusFilter, Some("PerfMon")),
        KeyBinding::new(m!("t"), ToggleTree, Some("PerfMon")),
        KeyBinding::new(m!("1"), ShowProcesses, Some("PerfMon")),
        KeyBinding::new(m!("2"), ShowPerformance, Some("PerfMon")),
        KeyBinding::new(m!("p"), TogglePause, Some("PerfMon")),
        KeyBinding::new("f5", RefreshNow, Some("PerfMon")),
        KeyBinding::new(m!("r"), RefreshNow, Some("PerfMon")),
        KeyBinding::new(m!("shift-l"), CycleAppearance, Some("PerfMon")),
        KeyBinding::new(m!("q"), Quit, None),
        // Mac keyboards label Backspace "delete".
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-backspace", EndSelected, Some("ProcessPanel > DataTable")),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-alt-backspace", KillSelected, Some("ProcessPanel > DataTable")),
        // Only while the table has focus, so editing the filter is unaffected.
        KeyBinding::new("delete", EndSelected, Some("ProcessPanel > DataTable")),
        KeyBinding::new("shift-delete", KillSelected, Some("ProcessPanel > DataTable")),
        KeyBinding::new("left", CollapseRow, Some("ProcessPanel > DataTable")),
        KeyBinding::new("right", ExpandRow, Some("ProcessPanel > DataTable")),
    ]);
}

/// A shortcut as this platform writes it: `Ctrl+T` becomes `⌘T` on macOS.
pub fn shortcut(keys: &str) -> String {
    if cfg!(target_os = "macos") {
        keys.replace("Shift+Delete", "⌘⌥⌫")
            .replace("Delete", "⌘⌫")
            .replace("Ctrl+", "⌘")
            .replace("Shift+", "⇧")
    } else {
        keys.to_string()
    }
}
