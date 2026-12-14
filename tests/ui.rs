//! UI integration tests: the real views in headless GPUI windows, driven by
//! deterministic demo data (no real system sampling), plus end-to-end signal
//! delivery to a real child process.

use gpui_kit::component::{Theme, WindowExt as _, try_parse_color};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, TestAppContext, VisualTestContext, Window,
    WindowHandle, base::Root,
};
use perf_mon::demo;
use perf_mon::sampler::Signal;
use perf_mon::settings::{ChartMotion, Settings};
use perf_mon::themes::{self, Appearance};
use perf_mon::ui::app::{Page, PerfMonApp, Section};
use perf_mon::ui::state::MonitorState;

struct Fixture {
    window: WindowHandle<Root>,
    app: Entity<PerfMonApp>,
    state: Entity<MonitorState>,
}

fn test_settings() -> Settings {
    Settings {
        motion: ChartMotion::Off,
        appearance: Appearance::Dark,
        ..Default::default()
    }
}

fn open(cx: &mut TestAppContext, settings: Settings) -> Fixture {
    cx.update(perf_mon::ui::init);
    let state = cx.new(|cx| {
        let mut state = MonitorState::detached(settings, None);
        state.set_info(demo::system_info());
        for snap in demo::snapshots(20, 1.0) {
            state.ingest(snap, cx);
        }
        state
    });
    let mut app = None;
    let window = cx.add_window(|window: &mut Window, cx: &mut Context<Root>| {
        let view = cx.new(|cx| PerfMonApp::new(state.clone(), window, cx));
        app = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    Fixture {
        window,
        app: app.expect("window built its view"),
        state,
    }
}

fn visual<'a>(cx: &'a mut TestAppContext, f: &Fixture) -> &'a mut VisualTestContext {
    VisualTestContext::from_window(f.window.into(), cx).into_mut()
}

fn panel_pids(f: &Fixture, cx: &App) -> Vec<u32> {
    let panel = f.app.read(cx).processes.read(cx);
    let model = panel.model(cx);
    (0..model.rows.len())
        .filter_map(|i| model.proc_at_row(i).map(|p| p.pid))
        .collect()
}

#[gpui_kit::test]
fn shows_demo_processes_sorted_by_cpu(cx: &mut TestAppContext) {
    let f = open(cx, test_settings());
    cx.update(|cx| {
        let pids = panel_pids(&f, cx);
        assert!(!pids.is_empty());
        // The two busy rustc processes lead the CPU-sorted list.
        assert!(pids[..2].contains(&2231) && pids[..2].contains(&2232), "{pids:?}");
        // Kernel threads are hidden by default.
        assert!(!pids.contains(&2));
    });
}

#[gpui_kit::test]
fn filter_input_narrows_the_table(cx: &mut TestAppContext) {
    let f = open(cx, test_settings());
    let vcx = visual(cx, &f);
    vcx.update(|window, cx| {
        f.app.update(cx, |app, cx| {
            app.processes
                .update(cx, |p, cx| p.set_filter_text("user:postgres", window, cx))
        });
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let pids = panel_pids(&f, cx);
        let mut sorted = pids.clone();
        sorted.sort();
        assert_eq!(sorted, vec![4100, 4101, 4102, 4103]);
    });

    // An invalid term is reported but does not hide everything.
    vcx.update(|window, cx| {
        f.app.update(cx, |app, cx| {
            app.processes
                .update(cx, |p, cx| p.set_filter_text("cpu>abc", window, cx))
        });
    });
    vcx.update(|_, cx| {
        let panel = f.app.read(cx).processes.read(cx);
        assert_eq!(panel.model(cx).filter().errors.len(), 1);
        assert!(panel_pids(&f, cx).len() > 20);
    });
}

#[gpui_kit::test]
fn ctrl_t_toggles_the_fork_tree_and_persists_the_choice(cx: &mut TestAppContext) {
    let f = open(cx, test_settings());
    let vcx = visual(cx, &f);
    vcx.update(|window, cx| {
        let focus = f.app.read(cx).processes.read(cx).table.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    });
    vcx.simulate_keystrokes("ctrl-t");
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        assert!(f.state.read(cx).settings.tree_view);
        let panel = f.app.read(cx).processes.read(cx);
        let model = panel.model(cx);
        assert!(model.tree);
        // In tree mode the first row is a root and children follow their parent.
        let rows = &model.rows;
        assert_eq!(rows[0].depth, 0);
        let pids = panel_pids(&f, cx);
        let cargo = pids.iter().position(|&p| p == 2210).unwrap();
        let rustc = pids.iter().position(|&p| p == 2231).unwrap();
        assert!(cargo < rustc, "rustc is listed under the cargo that forked it");
        assert_eq!(rows[rustc].depth, rows[cargo].depth + 1);
    });
}

#[gpui_kit::test]
fn selection_follows_the_process_and_shows_its_lineage(cx: &mut TestAppContext) {
    let f = open(cx, Settings { tree_view: true, ..test_settings() });
    let vcx = visual(cx, &f);
    vcx.update(|_, cx| {
        f.app
            .update(cx, |app, cx| app.processes.update(cx, |p, cx| p.select(2240, cx)))
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let panel = f.app.read(cx).processes.read(cx);
        let model = panel.model(cx);
        let lineage: Vec<u32> = model.ancestors(2240).iter().map(|p| p.pid).collect();
        assert_eq!(lineage, vec![1, 845, 1201, 1440, 1452, 2210, 2231]);
        let selected_row = panel.table.read(cx).selected_row();
        assert_eq!(selected_row, model.row_of(2240));
    });

    // New samples reorder rows; the selection stays on the same pid.
    vcx.update(|_, cx| {
        f.state.update(cx, |s, cx| {
            for i in 20..25 {
                s.ingest(demo::snapshot(i, 1.0), cx);
            }
        })
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let panel = f.app.read(cx).processes.read(cx);
        assert_eq!(panel.selected, Some(2240));
        assert_eq!(panel.table.read(cx).selected_row(), panel.model(cx).row_of(2240));
    });
}

#[gpui_kit::test]
fn theme_and_appearance_changes_apply_palette_colors(cx: &mut TestAppContext) {
    let f = open(cx, test_settings());
    for (id, appearance, dark) in [
        ("dracula", Appearance::Dark, true),
        ("solarized", Appearance::Light, false),
        ("gruvbox", Appearance::Dark, true),
    ] {
        cx.update(|cx| {
            f.state.update(cx, |s, cx| {
                s.update_settings(cx, |s| {
                    s.theme = id.into();
                    s.appearance = appearance;
                })
            });
            let settings = f.state.read(cx).settings.clone();
            perf_mon::ui::theme::apply(&settings, gpui_kit::WindowAppearance::Light, cx);
            let palette = themes::family(id).palette(dark).unwrap();
            let theme = Theme::global(cx);
            assert_eq!(theme.is_dark(), dark, "{id}");
            assert_eq!(theme.background, try_parse_color(palette.bg).unwrap(), "{id}");
            assert_eq!(theme.foreground, try_parse_color(palette.fg).unwrap(), "{id}");
        });
    }
}

#[gpui_kit::test]
fn system_appearance_follows_the_window(cx: &mut TestAppContext) {
    use perf_mon::ui::theme::wants_dark;
    use gpui_kit::WindowAppearance as W;
    let _ = cx;
    assert!(wants_dark(Appearance::System, W::Dark));
    assert!(!wants_dark(Appearance::System, W::Light));
    assert!(wants_dark(Appearance::Dark, W::Light));
    assert!(!wants_dark(Appearance::Light, W::Dark));
}

#[gpui_kit::test]
fn page_actions_switch_tabs(cx: &mut TestAppContext) {
    let f = open(cx, test_settings());
    let vcx = visual(cx, &f);
    vcx.update(|window, cx| f.app.read(cx).focus_handle(cx).focus(window, cx));
    vcx.simulate_keystrokes("ctrl-2");
    vcx.update(|_, cx| assert_eq!(f.app.read(cx).page, Page::Performance));
    vcx.simulate_keystrokes("ctrl-1");
    vcx.update(|_, cx| assert_eq!(f.app.read(cx).page, Page::Processes));
}

#[gpui_kit::test]
fn gpu_metrics_reach_history_and_the_gpu_section(cx: &mut TestAppContext) {
    let f = open(cx, test_settings());
    cx.update(|cx| {
        let state = f.state.read(cx);
        assert_eq!(state.history.gpus.len(), 2, "demo has a discrete and an integrated GPU");
        assert_eq!(state.history.gpus[0].util.len(), 20);
        let blender = state.latest.as_ref().unwrap().processes.iter().find(|p| p.pid == 6100).unwrap();
        assert!(blender.gpu > 0.0 && blender.gpu_mem > 1 << 30);
    });
    f.app.update(cx, |app, cx| app.show_section(Section::Gpu(1), cx));
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(f.app.read(cx).page, Page::Performance));
}

#[gpui_kit::test]
fn processes_filter_and_sort_by_gpu(cx: &mut TestAppContext) {
    let f = open(cx, test_settings());
    let vcx = visual(cx, &f);
    vcx.update(|window, cx| {
        f.app.update(cx, |app, cx| {
            app.processes.update(cx, |p, cx| p.set_filter_text("vram>1g", window, cx))
        })
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let pids = panel_pids(&f, cx);
        // Tree mode keeps blender's ancestors as context; the match itself is there.
        assert!(pids.contains(&6100), "{pids:?}");
        assert!(!pids.contains(&2231), "{pids:?}");
    });
    vcx.update(|window, cx| {
        f.app.update(cx, |app, cx| {
            app.processes.update(cx, |p, cx| p.set_filter_text("gpu>1", window, cx))
        })
    });
    vcx.run_until_parked();
    vcx.update(|_, cx| {
        let pids = panel_pids(&f, cx);
        for gpu_user in [6100, 1201, 3001] {
            assert!(pids.contains(&gpu_user), "{gpu_user} missing from {pids:?}");
        }
        assert!(!pids.contains(&2232), "{pids:?}");
    });
}

#[gpui_kit::test]
fn ending_a_process_asks_for_confirmation_first(cx: &mut TestAppContext) {
    let f = open(cx, test_settings());
    let vcx = visual(cx, &f);
    vcx.update(|window, cx| {
        f.app.update(cx, |app, cx| {
            app.processes
                .update(cx, |p, cx| p.request_signal(2231, Signal::Kill, window, cx))
        });
    });
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        assert!(window.has_active_dialog(cx), "SIGKILL must be confirmed");
        window.close_all_dialogs(cx);
    });
}

/// Spawns `sleep`, puts it in the process list, and drives the panel's signal
/// path end to end: pause and resume need no confirmation, kill does unless
/// confirmation is turned off.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
fn signals_reach_a_real_process(cx: &mut TestAppContext) {
    use std::os::unix::process::ExitStatusExt;

    let mut child = std::process::Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("spawn sleep");
    let pid = child.id();
    let f = open(
        cx,
        Settings {
            confirm_signals: false,
            ..test_settings()
        },
    );
    let vcx = visual(cx, &f);
    vcx.update(|_, cx| {
        f.state.update(cx, |s, cx| {
            let mut snap = demo::snapshot(30, 1.0);
            let mut procs = (*snap.processes).clone();
            procs.push(perf_mon::sampler::test_support::proc_info(pid, Some(1), "sleep"));
            snap.processes = std::sync::Arc::new(procs);
            s.ingest(snap, cx);
        })
    });
    vcx.run_until_parked();

    let state_of = |pid: u32| -> char {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        // The state follows the parenthesised command name.
        stat.rsplit(')').next().unwrap().trim().chars().next().unwrap()
    };
    let signal = |vcx: &mut VisualTestContext, sig: Signal| {
        vcx.update(|window, cx| {
            f.app.update(cx, |app, cx| {
                app.processes
                    .update(cx, |p, cx| p.request_signal(pid, sig, window, cx))
            });
        });
        vcx.run_until_parked();
    };
    let wait_for_state = |want: char| {
        for _ in 0..100 {
            if state_of(pid) == want {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("process {pid} never reached state {want}, is {}", state_of(pid));
    };

    signal(vcx, Signal::Stop);
    wait_for_state('T');
    signal(vcx, Signal::Cont);
    wait_for_state('S');
    signal(vcx, Signal::Kill);
    vcx.update(|window, cx| assert!(!window.has_active_dialog(cx)));
    let status = child.wait().expect("wait for child");
    assert_eq!(status.signal(), Some(libc::SIGKILL));
}
