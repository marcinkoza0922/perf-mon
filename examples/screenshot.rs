//! Renders the UI headlessly with deterministic demo data and saves PNGs.
//!
//! Useful for checking visual changes without a display (and for agents that
//! cannot see the screen):
//!
//! ```sh
//! cargo run --example screenshot -- [OUT_DIR] [--theme ID] [--light|--dark]
//!                                   [--page processes|performance] [--flat]
//!                                   [--section cpu|memory|gpu|io]
//! ```
//!
//! With no theme/page options it writes a small gallery covering several
//! themes, both modes and both pages.

use std::sync::Arc;

use gpui_kit::test::TestWindowExt as _;

use gpui_kit::{AppContext as _, Bounds, HeadlessAppContext, WindowBounds, WindowOptions, px, size};
use perf_mon::settings::Settings;
use perf_mon::themes::Appearance;
use perf_mon::ui::app::{Page, PerfMonApp, Section};
use perf_mon::ui::state::MonitorState;

struct Shot {
    theme: String,
    dark: bool,
    page: Page,
    tree: bool,
    section: Option<Section>,
}

fn ready<T: 'static>(task: gpui_kit::Task<T>) -> T {
    use std::future::Future as _;
    let mut task = std::pin::pin!(task);
    match task
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(output) => output,
        std::task::Poll::Pending => panic!("window did not open"),
    }
}

fn render(cx: &mut HeadlessAppContext, shot: &Shot, out: &std::path::Path) -> anyhow::Result<()> {
    let settings = Settings {
        theme: shot.theme.clone(),
        appearance: if shot.dark { Appearance::Dark } else { Appearance::Light },
        tree_view: shot.tree,
        motion: perf_mon::settings::ChartMotion::Off,
        ..Default::default()
    };
    let state = cx.update(|cx| {
        cx.new(|cx| {
            let mut state = MonitorState::detached(settings, None);
            state.set_info(perf_mon::demo::system_info());
            for snap in perf_mon::demo::snapshots(150, 1.0) {
                state.ingest(snap, cx);
            }
            state
        })
    });
    let opening = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Default::default(),
                    size: size(px(1320.), px(840.)),
                })),
                focus: false,
                show: false,
                ..Default::default()
            },
            cx,
            {
                let state = state.clone();
                move |window, cx| cx.new(|cx| PerfMonApp::new(state, window, cx))
            },
        )
    });
    cx.run_until_parked();
    let (handle, view) = ready(opening)?;
    let page = shot.page;
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |app, cx| {
            app.set_page(page, cx);
            if let Some(section) = shot.section {
                app.show_section(section, cx);
            }
            // Select the busiest build process to show the details pane and lineage.
            app.processes.update(cx, |p, cx| p.select(2231, cx));
        });
        window.refresh();
    })?;
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))?;
    cx.run_until_parked();
    let image = cx.capture_screenshot(handle)?;
    let name = format!(
        "{}-{}-{}{}.png",
        shot.theme,
        if shot.dark { "dark" } else { "light" },
        match shot.page {
            Page::Processes => "processes",
            Page::Performance => "performance",
        },
        if shot.tree { "-tree" } else { "" }
    );
    let name = match shot.section {
        Some(section) => name.replace(".png", &format!("-{}.png", section_name(section))),
        None => name,
    };
    let path = out.join(name);
    image.save(&path)?;
    println!("{}", path.display());
    cx.update_window(handle, |_, window, _| window.remove_window())?;
    cx.run_until_parked();
    Ok(())
}

fn section_name(section: Section) -> &'static str {
    match section {
        Section::Cpu => "cpu",
        Section::Memory => "memory",
        Section::Gpu(_) => "gpu",
        Section::Io => "io",
    }
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut out = std::path::PathBuf::from("screenshots");
    let mut theme = None;
    let mut dark = None;
    let mut page = None;
    let mut tree = true;
    let mut section = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--theme" => theme = args.next(),
            "--dark" => dark = Some(true),
            "--light" => dark = Some(false),
            "--flat" => tree = false,
            "--section" => {
                section = Some(match args.next().as_deref() {
                    Some("memory") => Section::Memory,
                    Some("gpu") => Section::Gpu(0),
                    Some("io") => Section::Io,
                    _ => Section::Cpu,
                });
                page = Some(Page::Performance);
            }
            "--page" => {
                page = Some(match args.next().as_deref() {
                    Some("performance") => Page::Performance,
                    _ => Page::Processes,
                })
            }
            other => out = other.into(),
        }
    }
    std::fs::create_dir_all(&out)?;

    let shots: Vec<Shot> = if theme.is_some() || dark.is_some() || page.is_some() {
        vec![Shot {
            theme: theme.unwrap_or_else(|| "default".into()),
            dark: dark.unwrap_or(true),
            page: page.unwrap_or(Page::Processes),
            tree,
            section,
        }]
    } else {
        let mut v = Vec::new();
        for (theme, dark) in [
            ("default", true),
            ("default", false),
            ("dracula", true),
            ("solarized", false),
            ("gruvbox", true),
            ("catppuccin", false),
            ("nord", true),
        ] {
            v.push(Shot { theme: theme.into(), dark, page: Page::Processes, tree, section: None });
        }
        for (theme, dark) in [("tokyo-night", true), ("one", false)] {
            v.push(Shot { theme: theme.into(), dark, page: Page::Performance, tree, section: None });
        }
        v
    };

    let mut cx = HeadlessAppContext::with_platform(
        gpui_kit::platform::current_platform(true).text_system(),
        Arc::new(perf_mon::ui::AppAssets),
        gpui_kit::platform::current_headless_renderer,
    );
    cx.update(perf_mon::ui::init);
    for shot in &shots {
        render(&mut cx, shot, &out)?;
    }
    Ok(())
}
