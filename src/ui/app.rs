//! The main window: toolbar, live sidebar, Processes and Performance tabs,
//! and the status bar.

use std::time::Instant;

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{DropdownMenu as _, PopupMenuItem},
    v_flex,
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::format;
use crate::gpu::GpuSample;
use crate::history::Series;
use crate::settings::{ChartMotion, INTERVALS_MS, WINDOWS_SECS};
use crate::themes::{self, Appearance};
use crate::ui::actions::*;
use crate::ui::chart::{ChartSpec, Line, nice_max};
use crate::ui::processes::ProcessPanel;
use crate::ui::state::MonitorState;
use crate::ui::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Processes,
    Performance,
}

/// A section of the Performance page, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Cpu,
    Memory,
    Gpu(usize),
    /// Network and disk, side by side.
    Io,
}

pub struct PerfMonApp {
    pub state: Entity<MonitorState>,
    pub processes: Entity<ProcessPanel>,
    pub page: Page,
    perf_scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl PerfMonApp {
    pub fn new(state: Entity<MonitorState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let processes = cx.new(|cx| ProcessPanel::new(state.clone(), window, cx));
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.observe_window_appearance(window, |this, window, cx| {
                let settings = this.state.read(cx).settings.clone();
                theme::apply(&settings, window.appearance(), cx);
            }),
        ];
        let settings = state.read(cx).settings.clone();
        theme::apply(&settings, window.appearance(), cx);
        Self {
            state,
            processes,
            page: Page::Processes,
            perf_scroll: ScrollHandle::new(),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    pub fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    /// Opens the Performance page scrolled to `section`.
    pub fn show_section(&mut self, section: Section, cx: &mut Context<Self>) {
        let gpus = self.state.read(cx).latest.as_ref().map_or(0, |s| s.gpus.len());
        let ix = match section {
            Section::Cpu => 0,
            Section::Memory => 1,
            Section::Gpu(i) => 2 + i.min(gpus.saturating_sub(1)),
            Section::Io => 2 + gpus,
        };
        self.page = Page::Performance;
        self.perf_scroll.scroll_to_top_of_item(ix);
        cx.notify();
    }

    fn update_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut crate::settings::Settings),
    ) {
        self.state.update(cx, |s, cx| s.update_settings(cx, edit));
        let settings = self.state.read(cx).settings.clone();
        theme::apply(&settings, window.appearance(), cx);
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let settings = state.settings.clone();
        let paused = state.is_paused();
        let pulse = state.pulse(Instant::now());
        let host = state.info.host_name.clone();
        let theme = cx.theme();
        let weak = cx.entity().downgrade();

        let page_ix = match self.page {
            Page::Processes => 0,
            Page::Performance => 1,
        };

        let interval_menu = {
            let weak = weak.clone();
            let settings = settings.clone();
            move |mut menu: gpui_kit::component::menu::PopupMenu, _: &mut Window, _: &mut Context<_>| {
                menu = menu.label("Sample every");
                for ms in INTERVALS_MS {
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format::interval(ms))
                            .checked(settings.interval_ms == ms)
                            .on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.update_settings(window, cx, |s| s.interval_ms = ms)
                                });
                            }),
                    );
                }
                menu = menu.separator().label("Chart motion");
                for motion in ChartMotion::ALL {
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(motion.label())
                            .checked(settings.motion == motion)
                            .on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.update_settings(window, cx, |s| s.motion = motion)
                                });
                            }),
                    );
                }
                menu
            }
        };

        let window_menu = {
            let weak = weak.clone();
            let current = settings.window_secs;
            move |mut menu: gpui_kit::component::menu::PopupMenu, _: &mut Window, _: &mut Context<_>| {
                menu = menu.label("Chart history");
                for secs in WINDOWS_SECS {
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("Last {}", format::window(secs)))
                            .checked(current == secs)
                            .on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.update_settings(window, cx, |s| s.window_secs = secs)
                                });
                            }),
                    );
                }
                menu
            }
        };

        let theme_menu = {
            let weak = weak.clone();
            let current = settings.theme.clone();
            move |mut menu: gpui_kit::component::menu::PopupMenu, _: &mut Window, _: &mut Context<_>| {
                menu = menu.label("Theme");
                for family in themes::families() {
                    let weak = weak.clone();
                    let id = family.id;
                    menu = menu.item(
                        PopupMenuItem::new(family.name)
                            .checked(current == id)
                            .on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.update_settings(window, cx, |s| s.theme = id.to_string())
                                });
                            }),
                    );
                }
                menu
            }
        };

        let appearance_menu = {
            let weak = weak.clone();
            let current = settings.appearance;
            move |mut menu: gpui_kit::component::menu::PopupMenu, _: &mut Window, _: &mut Context<_>| {
                for (appearance, icon) in [
                    (Appearance::Light, IconName::Sun),
                    (Appearance::Dark, IconName::Moon),
                    (Appearance::System, IconName::Settings2),
                ] {
                    let weak = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(appearance.label())
                            .icon(icon)
                            .checked(current == appearance)
                            .on_click(move |_, window, cx| {
                                let _ = weak.update(cx, |this, cx| {
                                    this.update_settings(window, cx, |s| s.appearance = appearance)
                                });
                            }),
                    );
                }
                menu
            }
        };

        let options_menu = {
            let weak = weak.clone();
            let settings = settings.clone();
            move |menu: gpui_kit::component::menu::PopupMenu, _: &mut Window, _: &mut Context<_>| {
                let w1 = weak.clone();
                let w2 = weak.clone();
                let w3 = weak.clone();
                menu.label("CPU percentages")
                    .item(
                        PopupMenuItem::new("100% = one core (like top)")
                            .checked(settings.cpu_per_core)
                            .on_click(move |_, window, cx| {
                                let _ = w1.update(cx, |this, cx| {
                                    this.update_settings(window, cx, |s| s.cpu_per_core = true)
                                });
                            }),
                    )
                    .item(
                        PopupMenuItem::new("100% = whole machine")
                            .checked(!settings.cpu_per_core)
                            .on_click(move |_, window, cx| {
                                let _ = w2.update(cx, |this, cx| {
                                    this.update_settings(window, cx, |s| s.cpu_per_core = false)
                                });
                            }),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new("Confirm before ending processes")
                            .checked(settings.confirm_signals)
                            .on_click(move |_, window, cx| {
                                let _ = w3.update(cx, |this, cx| {
                                    this.update_settings(window, cx, |s| {
                                        s.confirm_signals = !s.confirm_signals
                                    })
                                });
                            }),
                    )
            }
        };

        let appearance_icon = match settings.appearance {
            Appearance::Light => IconName::Sun,
            Appearance::Dark => IconName::Moon,
            Appearance::System => {
                if theme.is_dark() {
                    IconName::Moon
                } else {
                    IconName::Sun
                }
            }
        };

        let dot_color = if paused { theme.muted_foreground } else { theme.green };
        h_flex()
            .flex_shrink_0()
            .h(px(46.))
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(theme.title_bar_border)
            .bg(theme.title_bar)
            .child(logo())
            .child(
                h_flex()
                    .gap_2()
                    .items_baseline()
                    .child(div().font_semibold().child("perf-mon"))
                    .child(div().text_xs().text_color(theme.muted_foreground).child(host)),
            )
            .child(div().w(px(12.)))
            .child(
                h_flex()
                    .id("pages")
                    .gap_1()
                    .p_0p5()
                    .rounded_lg()
                    .bg(theme.secondary.opacity(0.6))
                    .border_1()
                    .border_color(theme.border)
                    .child(page_tab(
                        "tab-processes",
                        Lucide::ListTree,
                        "Processes",
                        shortcut("Ctrl+1"),
                        page_ix == 0,
                        theme,
                        cx.listener(|this, _, _, cx| this.set_page(Page::Processes, cx)),
                    ))
                    .child(page_tab(
                        "tab-performance",
                        Lucide::ChartArea,
                        "Performance",
                        shortcut("Ctrl+2"),
                        page_ix == 1,
                        theme,
                        cx.listener(|this, _, _, cx| this.set_page(Page::Performance, cx)),
                    )),
            )
            .child(div().flex_1())
            .child(
                // The update indicator: flashes on every sample.
                div()
                    .size(px(8.))
                    .rounded_full()
                    .bg(dot_color.opacity(if paused { 0.6 } else { 0.35 + 0.65 * pulse }))
                    .when(pulse > 0.0 && !paused, |d| {
                        d.shadow(vec![BoxShadow {
                            color: dot_color.opacity(0.6 * pulse),
                            offset: point(px(0.), px(0.)),
                            blur_radius: px(6.),
                            spread_radius: px(1. * pulse),
                            inset: false,
                        }])
                    }),
            )
            .child(
                Button::new("interval")
                    .ghost()
                    .small()
                    .label(if paused {
                        "Paused".to_string()
                    } else {
                        format!("Every {}", format::interval(settings.interval_ms))
                    })
                    .tooltip("How often metrics are sampled and charts update")
                    .dropdown_caret(true)
                    .dropdown_menu(interval_menu),
            )
            .child(
                Button::new("window")
                    .ghost()
                    .small()
                    .label(format::window(settings.window_secs))
                    .tooltip("How much history the charts show")
                    .dropdown_caret(true)
                    .dropdown_menu(window_menu),
            )
            .child(
                Button::new("pause")
                    .ghost()
                    .small()
                    .icon(if paused { IconName::Play } else { IconName::Pause })
                    .tooltip(format!(
                        "{} ({})",
                        if paused { "Resume" } else { "Pause" },
                        shortcut("Ctrl+P")
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.update(cx, |s, cx| s.set_paused(!paused, cx))
                    })),
            )
            .child(div().w(px(1.)).h(px(20.)).bg(theme.border))
            .child(
                Button::new("theme")
                    .ghost()
                    .small()
                    .icon(IconName::Palette)
                    .label(themes::family(&settings.theme).name)
                    .tooltip("Color theme")
                    .dropdown_caret(true)
                    .dropdown_menu(theme_menu),
            )
            .child(
                Button::new("appearance")
                    .ghost()
                    .small()
                    .icon(appearance_icon)
                    .tooltip(format!("Light / dark / system ({})", shortcut("Ctrl+Shift+L")))
                    .dropdown_menu_with_anchor(Anchor::TopRight, appearance_menu),
            )
            .child(
                Button::new("options")
                    .ghost()
                    .small()
                    .icon(IconName::Settings)
                    .tooltip("Options")
                    .dropdown_menu_with_anchor(Anchor::TopRight, options_menu),
            )
    }

    fn render_sidebar(&self, now: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let theme = cx.theme().clone();
        let h = &state.history;
        let win = state.settings.window_secs as f64;
        let snap = state.latest.clone().unwrap_or_default();
        let info = state.info.clone();
        let grid = theme.chart_grid;

        let mem_total = snap.mem_total.max(1) as f32;
        let net_max = nice_max(
            h.net_rx.max_since(now - win).max(h.net_tx.max_since(now - win)),
            true,
        );
        let disk_max = nice_max(
            h.disk_read.max_since(now - win).max(h.disk_write.max_since(now - win)),
            true,
        );

        let mut cards = v_flex().gap_2().p_3();
        let go = |section: Section| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                this.show_section(section, cx)
            })
        };
        cards = cards.child(metric_card(
            "cpu",
            IconName::Cpu,
            "CPU",
            format::percent(snap.cpu_total),
            format!("{} cores · load {:.2}", info.logical_cores, snap.load_avg[0]),
            ChartSpec::new(now, win, 100.0, grid).line(Line::new(&h.cpu, theme.blue)),
            go(Section::Cpu),
            &theme,
        ));
        cards = cards.child(metric_card(
            "mem",
            IconName::MemoryStick,
            "Memory",
            format::percent(snap.mem_used as f32 * 100.0 / mem_total),
            format!("{} of {}", format::bytes(snap.mem_used), format::bytes(snap.mem_total)),
            ChartSpec::new(now, win, mem_total, grid).line(Line::new(&h.mem, theme.magenta)),
            go(Section::Memory),
            &theme,
        ));
        if snap.swap_total > 0 {
            cards = cards.child(metric_card(
                "swap",
                IconName::HardDrive,
                "Swap",
                format::percent(snap.swap_used as f32 * 100.0 / snap.swap_total as f32),
                format!("{} of {}", format::bytes(snap.swap_used), format::bytes(snap.swap_total)),
                ChartSpec::new(now, win, snap.swap_total as f32, grid)
                    .line(Line::new(&h.swap, theme.chart_4)),
                go(Section::Memory),
            &theme,
            ));
        }
        cards = cards.child(metric_card(
            "net",
            IconName::Network,
            "Network",
            format!("↓ {}", format::rate(snap.net_rx)),
            format!("↑ {}", format::rate(snap.net_tx)),
            ChartSpec::new(now, win, net_max, grid)
                .line(Line::new(&h.net_rx, theme.green))
                .line(Line::new(&h.net_tx, theme.cyan).stroke_only()),
            go(Section::Io),
            &theme,
        ));
        cards = cards.child(metric_card(
            "disk",
            IconName::HardDrive,
            "Disk",
            format!("R {}", format::rate(snap.disk_read)),
            format!("W {}", format::rate(snap.disk_write)),
            ChartSpec::new(now, win, disk_max, grid)
                .line(Line::new(&h.disk_read, theme.yellow))
                .line(Line::new(&h.disk_write, theme.red).stroke_only()),
            go(Section::Io),
            &theme,
        ));

        let multi_gpu = snap.gpus.len() > 1;
        for (i, (g, gh)) in snap.gpus.iter().zip(&h.gpus).enumerate() {
            let title: SharedString = if multi_gpu {
                format!("GPU {i}").into()
            } else {
                "GPU".into()
            };
            let mut detail = Vec::new();
            match (g.mem_used, g.mem_total) {
                (Some(used), Some(total)) => {
                    detail.push(format!("{} of {}", format::bytes(used), format::bytes(total)))
                }
                _ => detail.push(short_gpu_name(&g.name)),
            }
            if let Some(t) = g.temp_c {
                detail.push(format!("{t:.0} °C"));
            }
            cards = cards.child(metric_card(
                SharedString::from(format!("gpu-{i}")),
                Lucide::Gpu,
                title,
                gpu_util_label(g),
                detail.join(" · "),
                ChartSpec::new(now, win, 100.0, grid).line(Line::new(&gh.util, theme.green)),
                go(Section::Gpu(i)),
            &theme,
            ));
        }

        let fact = |label: &'static str, value: String| {
            h_flex()
                .gap_2()
                .text_xs()
                .child(div().w(px(56.)).flex_shrink_0().text_color(theme.muted_foreground).child(label))
                .child(div().truncate().child(value))
        };

        v_flex()
            .id("sidebar")
            .flex_shrink_0()
            .w(px(248.))
            .h_full()
            .overflow_y_scroll()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(cards)
            .child(
                v_flex()
                    .gap_1()
                    .px_4()
                    .pb_4()
                    .pt_1()
                    .child(fact("OS", info.os.clone()))
                    .child(fact("Kernel", info.kernel.clone()))
                    .child(fact("CPU", info.cpu_brand.clone()))
                    .child(fact(
                        "Cores",
                        match info.physical_cores {
                            Some(p) => format!("{} logical · {p} physical", info.logical_cores),
                            None => format!("{} logical", info.logical_cores),
                        },
                    ))
                    .child(fact("Uptime", format::duration(snap.uptime))),
            )
    }

    fn render_performance(&self, now: f64, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let theme = cx.theme().clone();
        let h = &state.history;
        let win = state.settings.window_secs as f64;
        let snap = state.latest.clone().unwrap_or_default();
        let grid = theme.chart_grid;
        let caption = format!(
            "updates every {} · last {}",
            format::interval(state.settings.interval_ms),
            format::window(state.settings.window_secs)
        );

        let net_max = nice_max(
            h.net_rx.max_since(now - win).max(h.net_tx.max_since(now - win)),
            true,
        );
        let disk_max = nice_max(
            h.disk_read.max_since(now - win).max(h.disk_write.max_since(now - win)),
            true,
        );

        // Per-core mini charts.
        let mut cores = div().flex().flex_wrap().gap_2();
        for (i, series) in h.cores.iter().enumerate() {
            let value = series.last().unwrap_or(0.0);
            cores = cores.child(core_tile(i, value, series, now, win, &theme));
        }

        let cpu = section(
            "CPU",
            &caption,
            vec![(theme.blue, "Total".into(), format::percent(snap.cpu_total))],
            v_flex()
                .gap_3()
                .child(chart_frame(
                    px(160.),
                    ChartSpec::new(now, win, 100.0, grid).line(Line::new(&h.cpu, theme.blue)),
                    "100%",
                    &theme,
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!(
                            "Per core · load average {:.2} / {:.2} / {:.2}",
                            snap.load_avg[0], snap.load_avg[1], snap.load_avg[2]
                        )),
                )
                .child(cores),
            &theme,
        );

        let mem_total = snap.mem_total.max(1) as f32;
        let memory = section(
            "Memory",
            &caption,
            vec![
                (
                    theme.magenta,
                    "Used".into(),
                    format!("{} / {}", format::bytes(snap.mem_used), format::bytes(snap.mem_total)),
                ),
                (
                    theme.chart_4,
                    "Swap".into(),
                    format!("{} / {}", format::bytes(snap.swap_used), format::bytes(snap.swap_total)),
                ),
            ],
            h_flex()
                .gap_3()
                .child(div().flex_1().child(chart_frame(
                    px(130.),
                    ChartSpec::new(now, win, mem_total, grid).line(Line::new(&h.mem, theme.magenta)),
                    &format::bytes(snap.mem_total),
                    &theme,
                )))
                .when(snap.swap_total > 0, |d| {
                    d.child(div().w(relative(0.33)).child(chart_frame(
                        px(130.),
                        ChartSpec::new(now, win, snap.swap_total as f32, grid)
                            .line(Line::new(&h.swap, theme.chart_4)),
                        &format::bytes(snap.swap_total),
                        &theme,
                    )))
                }),
            &theme,
        );

        let net_label = format::rate(net_max as u64);
        let disk_label = format::rate(disk_max as u64);
        let network = section(
            "Network",
            "",
            vec![
                (theme.green, "Receive".into(), format::rate(snap.net_rx)),
                (theme.cyan, "Send".into(), format::rate(snap.net_tx)),
            ],
            chart_frame(
                px(130.),
                ChartSpec::new(now, win, net_max, grid)
                    .line(Line::new(&h.net_rx, theme.green))
                    .line(Line::new(&h.net_tx, theme.cyan)),
                &net_label,
                &theme,
            ),
            &theme,
        );

        let disk = section(
            "Disk",
            "",
            vec![
                (theme.yellow, "Read".into(), format::rate(snap.disk_read)),
                (theme.red, "Write".into(), format::rate(snap.disk_write)),
            ],
            chart_frame(
                px(130.),
                ChartSpec::new(now, win, disk_max, grid)
                    .line(Line::new(&h.disk_read, theme.yellow))
                    .line(Line::new(&h.disk_write, theme.red)),
                &disk_label,
                &theme,
            ),
            &theme,
        );

        let gpus: Vec<AnyElement> = snap
            .gpus
            .iter()
            .zip(&h.gpus)
            .enumerate()
            .map(|(i, (g, gh))| {
                let top = top_gpu_processes(&snap, 6);
                gpu_section(i, snap.gpus.len(), g, gh, &top, now, win, &caption, &theme, &self.processes)
            })
            .collect();

        v_flex()
            .id("performance")
            .track_scroll(&self.perf_scroll)
            .size_full()
            .overflow_y_scroll()
            .p_4()
            .gap_4()
            .child(cpu)
            .child(memory)
            .children(gpus)
            .child(
                h_flex()
                    .gap_4()
                    .items_start()
                    .child(div().flex_1().min_w_0().child(network))
                    .child(div().flex_1().min_w_0().child(disk)),
            )
    }

    fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.state.read(cx);
        let theme = cx.theme();
        let model = self.processes.read(cx).model(cx);
        let snap = state.latest.as_ref();
        let mut parts: Vec<String> = Vec::new();
        if let Some(s) = snap {
            parts.push(format!("{} processes", model.total()));
            parts.push(format!("{} threads", s.thread_count));
            parts.push(format!("up {}", format::duration(s.uptime)));
            parts.push(format!(
                "load {:.2} {:.2} {:.2}",
                s.load_avg[0], s.load_avg[1], s.load_avg[2]
            ));
        } else {
            parts.push("Collecting the first sample…".into());
        }
        let timing = match snap {
            Some(_) if state.is_paused() => "Sampling paused".to_string(),
            Some(s) => format!(
                "Sampled every {} · last sample took {} ms",
                format::interval(state.settings.interval_ms),
                s.cost.as_millis()
            ),
            None => String::new(),
        };
        h_flex()
            .flex_shrink_0()
            .h(px(26.))
            .px_3()
            .gap_4()
            .text_xs()
            .text_color(theme.muted_foreground)
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .children(parts)
            .child(div().flex_1())
            .when_some(state.error.clone(), |d, err| d.child(div().text_color(theme.red).child(err)))
            .child(timing)
    }
}

impl Focusable for PerfMonApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PerfMonApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let instant = Instant::now();
        let (now, animating, pulsing) = {
            let s = self.state.read(cx);
            (s.display_now(instant), s.is_animating(instant), s.pulse(instant) > 0.0)
        };
        if (animating || pulsing) && !cx.reduce_motion() {
            window.request_animation_frame();
        }

        let main = match self.page {
            // The process table is its own cached view: animation frames for
            // the charts never re-render it.
            Page::Processes => AnyView::from(self.processes.clone())
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
            Page::Performance => self.render_performance(now, cx).into_any_element(),
        };

        v_flex()
            .id("perf-mon")
            .key_context("PerfMon")
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .on_action(cx.listener(|this, _: &ShowProcesses, _, cx| this.set_page(Page::Processes, cx)))
            .on_action(cx.listener(|this, _: &ShowPerformance, _, cx| this.set_page(Page::Performance, cx)))
            .on_action(cx.listener(|this, _: &TogglePause, _, cx| {
                this.state.update(cx, |s, cx| {
                    let paused = s.is_paused();
                    s.set_paused(!paused, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &RefreshNow, _, cx| this.state.read(cx).refresh_now()))
            .on_action(cx.listener(|this, _: &CycleAppearance, window, cx| {
                this.update_settings(window, cx, |s| {
                    s.appearance = match s.appearance {
                        Appearance::Light => Appearance::Dark,
                        Appearance::Dark => Appearance::System,
                        Appearance::System => Appearance::Light,
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &FocusFilter, window, cx| {
                this.set_page(Page::Processes, cx);
                this.processes.update(cx, |p, cx| p.focus_filter(window, cx));
            }))
            .on_action(cx.listener(|this, _: &ToggleTree, _, cx| {
                this.state.update(cx, |s, cx| s.update_settings(cx, |s| s.tree_view = !s.tree_view))
            }))
            .child(self.render_toolbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.render_sidebar(now, cx))
                    .child(div().flex_1().h_full().min_w_0().child(main)),
            )
            .child(self.render_status(cx))
    }
}

/// The app icon, as shown in the toolbar.
pub fn logo() -> impl IntoElement {
    static ICON: std::sync::OnceLock<std::sync::Arc<Image>> = std::sync::OnceLock::new();
    let image = ICON
        .get_or_init(|| {
            std::sync::Arc::new(Image::from_bytes(
                ImageFormat::Png,
                crate::ui::ICON_64_PNG.to_vec(),
            ))
        })
        .clone();
    img(image).size(px(26.)).flex_shrink_0()
}

#[allow(clippy::too_many_arguments)]
fn metric_card(
    id: impl Into<ElementId>,
    icon: impl Into<Icon>,
    title: impl Into<SharedString>,
    value: String,
    detail: String,
    chart: ChartSpec,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    theme: &gpui_kit::component::Theme,
) -> impl IntoElement {
    v_flex()
        .id(id)
        .on_click(on_click)
        .gap_1()
        .p_2()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .cursor_pointer()
        .hover(|s| s.border_color(theme.ring.opacity(0.6)))
        .child(
            h_flex()
                .gap_1p5()
                .child(Icon::new(icon).small().text_color(theme.muted_foreground))
                .child(div().text_xs().text_color(theme.muted_foreground).child(title.into()))
                .child(div().flex_1())
                .child(div().text_sm().font_semibold().child(value)),
        )
        .child(div().text_xs().text_color(theme.muted_foreground).truncate().child(detail))
        .child(div().h(px(40.)).child(chart.grid_rows(2).stroke_width(px(1.25)).into_element()))
}

fn section(
    title: impl Into<SharedString>,
    caption: &str,
    legend: Vec<(Hsla, SharedString, String)>,
    body: impl IntoElement,
    theme: &gpui_kit::component::Theme,
) -> impl IntoElement {
    v_flex()
        .gap_2()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .gap_4()
                .child(div().text_base().font_semibold().child(title.into()))
                .children(legend.into_iter().map(|(color, label, value)| {
                    h_flex()
                        .gap_1p5()
                        .text_sm()
                        .child(div().size(px(8.)).rounded_full().bg(color))
                        .child(div().text_color(theme.muted_foreground).child(label))
                        .child(div().font_semibold().child(value))
                }))
                .child(div().flex_1())
                .when(!caption.is_empty(), |d| {
                    d.child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(caption.to_string()),
                    )
                }),
        )
        .child(body)
}

fn chart_frame(
    height: Pixels,
    chart: ChartSpec,
    max_label: &str,
    theme: &gpui_kit::component::Theme,
) -> impl IntoElement + use<> {
    div()
        .relative()
        .h(height)
        .w_full()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .overflow_hidden()
        .child(chart.into_element())
        .child(
            div()
                .absolute()
                .top_1()
                .left_2()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(max_label.to_string()),
        )
}

fn core_tile(
    index: usize,
    value: f32,
    series: &Series,
    now: f64,
    window: f64,
    theme: &gpui_kit::component::Theme,
) -> impl IntoElement {
    // Tint busy cores toward red so hot spots stand out in the grid.
    let color = if value > 85.0 {
        theme.red
    } else if value > 60.0 {
        theme.chart_4
    } else {
        theme.blue
    };
    v_flex()
        .w(px(132.))
        .gap_0p5()
        .p_1p5()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .child(
            h_flex()
                .justify_between()
                .text_xs()
                .child(div().text_color(theme.muted_foreground).child(format!("CPU {index}")))
                .child(div().font_medium().child(format::percent(value))),
        )
        .child(
            div().h(px(34.)).child(
                ChartSpec::new(now, window, 100.0, theme.chart_grid)
                    .grid_rows(0)
                    .stroke_width(px(1.))
                    .line(Line::new(series, color))
                    .into_element(),
            ),
        )
}

/// One page switch in the toolbar. The selected page is filled with the
/// theme's primary color so it reads at a glance, in every theme.
fn page_tab(
    id: &'static str,
    icon: Lucide,
    label: &'static str,
    shortcut: String,
    selected: bool,
    theme: &gpui_kit::component::Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let (bg, fg) = if selected {
        (theme.primary, theme.primary_foreground)
    } else {
        (gpui_kit::transparent_black(), theme.foreground)
    };
    let hover = theme.secondary_hover;
    h_flex()
        .id(id)
        .h(px(28.))
        .px_3()
        .gap_1p5()
        .rounded_md()
        .bg(bg)
        .text_color(fg)
        .text_sm()
        .map(|d| if selected { d.font_semibold() } else { d.font_medium() })
        .cursor_pointer()
        .when(!selected, |d| d.hover(move |s| s.bg(hover)))
        .tooltip(move |window, cx| {
            gpui_kit::component::tooltip::Tooltip::new(format!("{label} ({shortcut})"))
                .build(window, cx)
        })
        .on_click(on_click)
        .child(Icon::new(icon).small())
        .child(label)
}

/// "45%", or "~3%" when estimated, or "–" when the driver reports nothing.
fn gpu_util_label(g: &GpuSample) -> String {
    match g.util {
        Some(u) if g.util_estimated => format!("~{}", format::percent(u)),
        Some(u) => format::percent(u),
        None => "–".into(),
    }
}

/// Drops vendor noise: "NVIDIA GeForce RTX 3060 Ti" → "GeForce RTX 3060 Ti",
/// "Alder Lake-S GT1 [UHD Graphics 770]" → "UHD Graphics 770".
pub fn short_gpu_name(name: &str) -> String {
    if let (Some(a), Some(b)) = (name.find('['), name.rfind(']'))
        && a < b
    {
        return name[a + 1..b].trim().to_string();
    }
    let trimmed = name
        .trim_start_matches("NVIDIA ")
        .trim_start_matches("AMD ")
        .trim_start_matches("Intel ");
    trimmed.to_string()
}

/// Processes using the most GPU, by utilization then memory.
fn top_gpu_processes(snap: &crate::sampler::Snapshot, n: usize) -> Vec<crate::sampler::ProcInfo> {
    let mut v: Vec<_> = snap
        .processes
        .iter()
        .filter(|p| p.gpu > 0.0 || p.gpu_mem > 0)
        .cloned()
        .collect();
    v.sort_by(|a, b| {
        b.gpu
            .total_cmp(&a.gpu)
            .then(b.gpu_mem.cmp(&a.gpu_mem))
    });
    v.truncate(n);
    v
}

#[allow(clippy::too_many_arguments)]
fn gpu_section(
    index: usize,
    count: usize,
    g: &GpuSample,
    h: &crate::history::GpuHistory,
    top: &[crate::sampler::ProcInfo],
    now: f64,
    win: f64,
    caption: &str,
    theme: &gpui_kit::component::Theme,
    panel: &Entity<ProcessPanel>,
) -> AnyElement {
    let grid = theme.chart_grid;
    let title = if count > 1 { format!("GPU {index}") } else { "GPU".into() };
    let mut legend = vec![(theme.green, "Busy".into(), gpu_util_label(g))];
    if let (Some(used), Some(total)) = (g.mem_used, g.mem_total) {
        legend.push((
            theme.cyan,
            "Memory".into(),
            format!("{} / {}", format::bytes(used), format::bytes(total)),
        ));
    }

    // Facts as compact tiles: only what this driver reports.
    // (label, value, optional bar: fill fraction and color)
    type Stat = (&'static str, String, Option<(f32, Hsla)>);
    let mut stats: Vec<Stat> = Vec::new();
    if let Some(t) = g.temp_c {
        let color = if t >= 85.0 { theme.red } else if t >= 70.0 { theme.chart_4 } else { theme.green };
        stats.push(("Temperature", format!("{t:.0} °C"), Some(((t / 100.0).clamp(0.0, 1.0), color))));
    }
    if let Some(w) = g.power_w {
        let frac = g.power_limit_w.filter(|l| *l > 0.0).map(|l| ((w / l).clamp(0.0, 1.0), theme.yellow));
        let text = match g.power_limit_w {
            Some(l) => format!("{w:.0} W of {l:.0} W"),
            None => format!("{w:.0} W"),
        };
        stats.push(("Power", text, frac));
    }
    if let Some(c) = g.clock_mhz {
        let frac = g.clock_max_mhz.filter(|m| *m > 0).map(|m| ((c as f32 / m as f32).clamp(0.0, 1.0), theme.blue));
        let text = match g.clock_max_mhz {
            Some(m) => format!("{c} of {m} MHz"),
            None => format!("{c} MHz"),
        };
        stats.push(("Clock", text, frac));
    }
    if let Some(f) = g.fan_pct {
        stats.push(("Fan", format::percent(f), Some(((f / 100.0).clamp(0.0, 1.0), theme.cyan))));
    }
    if let (Some(e), Some(d)) = (g.encoder, g.decoder) {
        stats.push(("Video enc / dec", format!("{} / {}", format::percent(e), format::percent(d)), None));
    }

    let stat_tiles = div().flex().flex_wrap().gap_2().children(stats.into_iter().map(|(label, value, bar)| {
        v_flex()
            .min_w(px(150.))
            .gap_1()
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .child(div().text_xs().text_color(theme.muted_foreground).child(label))
            .child(div().font_semibold().child(value))
            .when_some(bar, |d, (frac, color)| {
                d.child(
                    div()
                        .h(px(3.))
                        .w_full()
                        .rounded_full()
                        .bg(theme.secondary)
                        .child(div().h_full().rounded_full().bg(color).w(relative(frac))),
                )
            })
    }));

    let mem_chart = g.mem_total.map(|total| {
        chart_frame(
            px(150.),
            ChartSpec::new(now, win, total as f32, grid).line(Line::new(&h.mem, theme.cyan)),
            &format::bytes(total),
            theme,
        )
    });

    // Top GPU processes (attributed across all GPUs); shown under the first GPU only.
    let procs = (index == 0 && !top.is_empty()).then(|| {
        v_flex()
            .gap_0p5()
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .pb_1()
                    .child("Processes using the GPU · click to show in the process list"),
            )
            .children(top.iter().map(|p| {
                let pid = p.pid;
                let panel = panel.clone();
                h_flex()
                    .id(("gpu-proc", pid as usize))
                    .gap_3()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(theme.secondary))
                    .on_click(move |_, window, cx| {
                        panel.update(cx, |panel, cx| panel.select(pid, cx));
                        window.dispatch_action(Box::new(ShowProcesses), cx);
                    })
                    .child(div().w(px(180.)).truncate().font_medium().child(SharedString::from(p.name.clone())))
                    .child(div().w(px(64.)).text_color(theme.muted_foreground).child(p.pid.to_string()))
                    .child(div().w(px(110.)).child(meter(p.gpu / 100.0, format::percent(p.gpu), theme.green, theme)))
                    .child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child(if p.gpu_mem > 0 { format::bytes(p.gpu_mem) } else { String::new() }),
                    )
            }))
    });

    section(
        title,
        caption,
        legend,
        v_flex()
            .gap_3()
            .child(div().text_sm().text_color(theme.muted_foreground).child(SharedString::from(g.name.clone())))
            .child(
                h_flex()
                    .gap_3()
                    .child(div().flex_1().child(chart_frame(
                        px(150.),
                        ChartSpec::new(now, win, 100.0, grid).line(Line::new(&h.util, theme.green)),
                        if g.util_estimated { "100% (estimated)" } else { "100%" },
                        theme,
                    )))
                    .when_some(mem_chart, |d, chart| d.child(div().w(relative(0.33)).child(chart))),
            )
            .child(stat_tiles)
            .when_some(procs, |d, p| d.child(p)),
        theme,
    )
    .into_any_element()
}

/// A small horizontal bar with a value to its right.
fn meter(frac: f32, label: String, color: Hsla, theme: &gpui_kit::component::Theme) -> impl IntoElement {
    h_flex()
        .gap_2()
        .child(
            div()
                .w(px(48.))
                .h(px(5.))
                .rounded_full()
                .bg(theme.secondary)
                .child(div().h_full().rounded_full().bg(color).w(relative(frac.clamp(0.0, 1.0)))),
        )
        .child(div().text_xs().child(label))
}
