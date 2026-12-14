//! The GPUI Kit user interface.

pub mod actions;
pub mod app;
pub mod chart;
pub mod processes;
pub mod state;
pub mod theme;

use std::sync::Arc;

use gpui_kit::*;

use crate::settings::Settings;
use app::PerfMonApp;
use state::MonitorState;

/// The window's app id; Wayland compositors match it to `perf-mon.desktop`.
pub const APP_ID: &str = "perf-mon";

/// The app icon, embedded so the binary is self-contained.
pub const ICON_64_PNG: &[u8] = include_bytes!("../../assets/icons/perf-mon-64.png");
pub const ICON_256_PNG: &[u8] = include_bytes!("../../assets/icons/perf-mon-256.png");

/// The window icon as raw RGBA, for platforms that take it from the window.
pub fn window_icon() -> Option<Arc<image::RgbaImage>> {
    image::load_from_memory_with_format(ICON_256_PNG, image::ImageFormat::Png)
        .ok()
        .map(|img| Arc::new(img.to_rgba8()))
}

gpui_kit::assets::icon_assets!(ExtraIcons, [Gpu, ListTree, ChartArea]);

/// The component library's default icons plus the Lucide icons perf-mon adds.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut all = ExtraIcons.list(path)?;
        all.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(all)
    }
}

/// Initializes the component library, key bindings and global actions.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    actions::bind_keys(cx);
    cx.on_action(|_: &actions::Quit, cx| cx.quit());
}

/// Runs the application until its window closes.
pub fn run() {
    let settings_path = Settings::default_path();
    let settings = Settings::load(settings_path.as_deref());

    // Wayland compositors take the window icon from a matching .desktop entry.
    #[cfg(target_os = "linux")]
    match crate::desktop::ensure_installed() {
        Ok(crate::desktop::Outcome::Installed(path)) => {
            eprintln!("perf-mon: installed desktop entry {}", path.display())
        }
        Ok(_) => {}
        Err(err) => eprintln!("perf-mon: could not install the desktop entry: {err}"),
    }

    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            init(cx);
            let state = cx.new(|cx| MonitorState::new(settings, settings_path, cx));
            let bounds = Bounds::centered(None, size(px(1320.), px(840.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(900.), px(560.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("perf-mon".into()),
                    ..Default::default()
                }),
                app_id: Some(APP_ID.into()),
                icon: window_icon(),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| PerfMonApp::new(state, window, cx))
            })
            .detach_and_log_err(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
        });
}

#[cfg(test)]
mod tests {
    use super::AppAssets;
    use gpui_kit::AssetSource as _;
    use gpui_kit::assets::IconName as Lucide;

    #[test]
    fn every_extra_icon_used_by_the_ui_is_embedded() {
        for icon in [Lucide::Gpu, Lucide::ListTree, Lucide::ChartArea] {
            let path = icon.path();
            assert!(
                AppAssets.load(&path).unwrap().is_some(),
                "{path} is not embedded; add it to icon_assets!"
            );
        }
        // The component library's own icons still resolve.
        assert!(AppAssets.load("icons/search.svg").unwrap().is_some());
    }
}
