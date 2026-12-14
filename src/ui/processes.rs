//! The process list: filter bar, sortable/virtualized table with an optional
//! fork tree, and a details pane with lineage, history and signal actions.

use std::sync::Arc;

use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenu, PopupMenuItem},
    notification::Notification,
    switch::Switch,
    table::{Column, ColumnSort, DataTable, TableDelegate, TableEvent, TableState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::format;
use crate::process::{ProcessTable, Row, SortKey};
use crate::sampler::{ProcInfo, ProcState, Signal, send_signal};
use crate::ui::actions::*;
use crate::ui::chart::{ChartSpec, Line, nice_max};
use crate::ui::state::MonitorState;

/// Width of one level of tree indentation.
const INDENT: f32 = 14.0;

const COLUMNS: [(SortKey, &str, &str, f32); 12] = [
    (SortKey::Name, "name", "Name", 250.),
    (SortKey::Pid, "pid", "PID", 72.),
    (SortKey::User, "user", "User", 96.),
    (SortKey::Cpu, "cpu", "CPU", 96.),
    (SortKey::Mem, "mem", "Memory", 104.),
    (SortKey::Gpu, "gpu", "GPU", 88.),
    (SortKey::GpuMem, "vram", "GPU mem", 92.),
    (SortKey::Threads, "threads", "Threads", 74.),
    (SortKey::Read, "read", "Disk read", 92.),
    (SortKey::Write, "write", "Disk write", 92.),
    (SortKey::State, "state", "State", 96.),
    (SortKey::Command, "cmd", "Command", 520.),
];

/// Table data source. Owns the process model so sorting and tree toggles
/// happen without copying rows around.
pub struct ProcDelegate {
    pub model: ProcessTable,
    state: Entity<MonitorState>,
    panel: WeakEntity<ProcessPanel>,
    mem_total: u64,
}

impl ProcDelegate {
    fn cell_text(&self, row: usize, col: usize) -> Option<String> {
        let p = self.model.proc_at_row(row)?;
        let scale = self.model.cpu_scale;
        Some(match COLUMNS.get(col)?.0 {
            SortKey::Name => p.name.to_string(),
            SortKey::Pid => p.pid.to_string(),
            SortKey::User => p.user.to_string(),
            SortKey::Cpu => format::percent(p.cpu * scale),
            SortKey::Mem => format::bytes(p.mem),
            SortKey::Threads => p.threads.to_string(),
            SortKey::Read => format::rate_cell(p.disk_read),
            SortKey::Write => format::rate_cell(p.disk_write),
            SortKey::Gpu => gpu_percent_cell(p.gpu),
            SortKey::GpuMem => bytes_cell(p.gpu_mem),
            SortKey::State => p.state.label().to_string(),
            SortKey::Started => p.start_time.to_string(),
            SortKey::Command => p.cmd.to_string(),
        })
    }
}

impl TableDelegate for ProcDelegate {
    fn columns_count(&self, _: &App) -> usize {
        COLUMNS.len()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.model.rows.len()
    }

    fn column(&self, col: usize, _: &App) -> Column {
        let (key, id, name, width) = COLUMNS[col];
        let mut column = Column::new(id, name).width(px(width)).min_width(px(48.));
        column = if key == self.model.sort {
            column.sort(if self.model.descending {
                ColumnSort::Descending
            } else {
                ColumnSort::Ascending
            })
        } else {
            column.sortable()
        };
        match key {
            SortKey::Name => column.p_0(),
            SortKey::Pid
            | SortKey::Threads
            | SortKey::Read
            | SortKey::Write
            | SortKey::GpuMem => {
                column.text_right()
            }
            _ => column,
        }
    }

    fn perform_sort(
        &mut self,
        col: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let (key, descending) = match sort {
            ColumnSort::Default => (SortKey::Cpu, true),
            ColumnSort::Ascending => (COLUMNS[col].0, false),
            ColumnSort::Descending => (COLUMNS[col].0, true),
        };
        self.model.set_sort(key, descending);
        self.state.update(cx, |state, cx| {
            state.update_settings(cx, |s| {
                s.sort = key;
                s.sort_descending = descending;
            })
        });
        if let Some(panel) = self.panel.upgrade() {
            cx.defer(move |cx| panel.update(cx, |panel, cx| panel.sync_selection(cx)));
        }
        cx.notify();
    }

    fn render_tr(
        &mut self,
        row: usize,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        match self.model.proc_at_row(row) {
            Some(p) => div().id(("proc", p.pid as usize)),
            None => div().id(("row", row)),
        }
    }

    fn cell_label(&self, row: usize, col: usize, _: &App) -> Option<SharedString> {
        self.cell_text(row, col).map(Into::into)
    }

    fn cell_text(&self, row: usize, col: usize, _: &App) -> String {
        ProcDelegate::cell_text(self, row, col).unwrap_or_default()
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let Some(&row) = self.model.rows.get(row_ix) else {
            return div().into_any_element();
        };
        let p = &self.model.procs()[row.idx];
        let theme = cx.theme();
        let text_color = if row.context_only {
            theme.muted_foreground.opacity(0.7)
        } else {
            theme.foreground
        };
        match COLUMNS[col].0 {
            SortKey::Name => self.render_name(row, p, cx).into_any_element(),
            SortKey::Cpu => {
                let value = p.cpu * self.model.cpu_scale;
                let frac = (value / 100.0).clamp(0.0, 1.0);
                meter_cell(frac, format::percent(value), theme.blue, text_color).into_any_element()
            }
            SortKey::Mem => {
                let frac = if self.mem_total > 0 {
                    (p.mem as f64 / self.mem_total as f64) as f32
                } else {
                    0.0
                };
                meter_cell(frac, format::bytes(p.mem), theme.magenta, text_color).into_any_element()
            }
            SortKey::Gpu if p.gpu > 0.0 => {
                let frac = (p.gpu / 100.0).clamp(0.0, 1.0);
                meter_cell(frac, gpu_percent_cell(p.gpu), theme.green, text_color)
                    .into_any_element()
            }
            SortKey::State => {
                let color = state_color(p.state, cx);
                h_flex()
                    .gap_1p5()
                    .text_color(text_color)
                    .child(div().size(px(7.)).rounded_full().bg(color))
                    .child(p.state.label())
                    .into_any_element()
            }
            SortKey::Command => div()
                .truncate()
                .text_color(if row.context_only {
                    text_color
                } else {
                    theme.muted_foreground
                })
                .child(SharedString::from(Arc::clone(&p.cmd)))
                .into_any_element(),
            _ => div()
                .truncate()
                .text_color(text_color)
                .children(ProcDelegate::cell_text(self, row_ix, col))
                .into_any_element(),
        }
    }

    fn context_menu(
        &mut self,
        row_ix: usize,
        menu: PopupMenu,
        _: &mut Window,
        _: &mut Context<TableState<Self>>,
    ) -> PopupMenu {
        let Some(p) = self.model.proc_at_row(row_ix) else {
            return menu;
        };
        process_menu(menu, p, self.panel.clone())
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let message = if self.model.total() == 0 {
            "Waiting for the first sample…"
        } else {
            "No processes match the filter."
        };
        h_flex()
            .size_full()
            .justify_center()
            .text_color(cx.theme().muted_foreground)
            .child(message)
    }
}

impl ProcDelegate {
    fn render_name(&self, row: Row, p: &ProcInfo, cx: &mut Context<TableState<Self>>) -> Div {
        let theme = cx.theme();
        let tree = self.model.tree;
        let guide = theme.border;
        let pid = p.pid;
        let text_color = if row.context_only {
            theme.muted_foreground.opacity(0.7)
        } else {
            theme.foreground
        };
        let toggle = if row.has_children {
            div()
                .id(("toggle", pid as usize))
                .flex_shrink_0()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .hover(|s| s.bg(theme.secondary))
                .child(
                    Icon::new(if row.collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .xsmall()
                    .text_color(theme.muted_foreground),
                )
                .on_click(cx.listener(move |table, _, _, cx| {
                    cx.stop_propagation();
                    table.delegate_mut().model.toggle_collapsed(pid);
                    if let Some(panel) = table.delegate().panel.upgrade() {
                        cx.defer(move |cx| panel.update(cx, |panel, cx| panel.sync_selection(cx)));
                    }
                    cx.notify();
                }))
                .into_any_element()
        } else {
            div()
                .flex_shrink_0()
                .size(px(16.))
                .flex()
                .items_center()
                .justify_center()
                .when(tree, |d| {
                    d.child(div().size(px(4.)).rounded_full().bg(guide))
                })
                .into_any_element()
        };

        h_flex()
            .h_full()
            .w_full()
            .pl_2()
            .pr_2()
            .gap_1()
            .overflow_hidden()
            .when(tree && row.depth > 0, |d| d.child(tree_guides(row, guide)))
            .when(tree, |d| d.child(toggle))
            .child(
                div()
                    .truncate()
                    .text_color(text_color)
                    .when(!row.context_only, |d| d.font_medium())
                    .child(SharedString::from(Arc::clone(&p.name))),
            )
            .when(row.collapsed && row.hidden_descendants > 0, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .px_1()
                        .rounded_sm()
                        .text_xs()
                        .bg(theme.secondary)
                        .text_color(theme.muted_foreground)
                        .child(format!("+{}", row.hidden_descendants)),
                )
            })
    }
}

/// GPU % for a table cell: blank when the process does not use the GPU.
fn gpu_percent_cell(value: f32) -> String {
    if value > 0.0 {
        format::percent(value)
    } else {
        String::new()
    }
}

/// Bytes for a table cell: blank for zero.
fn bytes_cell(value: u64) -> String {
    if value > 0 {
        format::bytes(value)
    } else {
        String::new()
    }
}

/// The indentation for a tree row, drawing the connecting lines of the fork tree.
fn tree_guides(row: Row, color: Hsla) -> impl IntoElement {
    let depth = row.depth as usize;
    let width = INDENT * depth as f32;
    let mut el = div().relative().flex_shrink_0().h_full().w(px(width));
    for k in 0..depth.saturating_sub(1) {
        if k < 64 && row.guides & (1u64 << k) != 0 {
            el = el.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(INDENT * k as f32 + INDENT / 2.0))
                    .w(px(1.))
                    .bg(color),
            );
        }
    }
    let x = INDENT * (depth - 1) as f32 + INDENT / 2.0;
    el.child(
        // The vertical part of the connector: full height when siblings follow.
        div()
            .absolute()
            .top_0()
            .left(px(x))
            .w(px(1.))
            .when(row.last_child, |d| d.h(relative(0.5)))
            .when(!row.last_child, |d| d.bottom_0())
            .bg(color),
    )
    .child(
        // The horizontal elbow into this row.
        div()
            .absolute()
            .top(relative(0.5))
            .left(px(x))
            .w(px(INDENT / 2.0 + 2.0))
            .h(px(1.))
            .bg(color),
    )
}

/// A cell with a proportional background bar behind right-aligned text.
fn meter_cell(frac: f32, label: String, color: Hsla, text: Hsla) -> impl IntoElement {
    let frac = frac.clamp(0.0, 1.0);
    div()
        .relative()
        .size_full()
        .flex()
        .items_center()
        .justify_end()
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(3.))
                .bottom(px(3.))
                .w(relative(frac))
                .rounded_sm()
                .bg(color.opacity(0.10 + 0.25 * frac)),
        )
        .child(div().relative().text_color(text).child(label))
}

fn state_color(state: ProcState, cx: &App) -> Hsla {
    let t = cx.theme();
    match state {
        ProcState::Running => t.green,
        ProcState::DiskWait => t.yellow,
        ProcState::Stopped => t.chart_4,
        ProcState::Zombie => t.red,
        ProcState::Sleeping | ProcState::Idle | ProcState::Other => t.muted_foreground.opacity(0.6),
    }
}

/// The per-process actions, shared by the row context menu and the details pane.
fn process_menu(menu: PopupMenu, p: &ProcInfo, panel: WeakEntity<ProcessPanel>) -> PopupMenu {
    let pid = p.pid;
    let mut menu = menu.label(format!("{} — PID {}", p.name, pid));
    for &signal in Signal::available() {
        let panel = panel.clone();
        let mut item = PopupMenuItem::new(if cfg!(unix) {
            format!("{}  ({})", signal.action(), signal.name())
        } else {
            signal.action().to_string()
        })
            .on_click(move |_, window, cx| {
                let _ = panel.update(cx, |panel, cx| panel.request_signal(pid, signal, window, cx));
            });
        if signal == Signal::Kill {
            item = item.danger();
        }
        menu = menu.item(item);
        if signal == Signal::Kill {
            menu = menu.separator();
        }
    }
    let cmd = p.cmd.to_string();
    menu.separator()
        .item(PopupMenuItem::new("Show only this process tree").on_click({
            let panel = panel.clone();
            move |_, window, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    panel.set_filter_text(&format!("under:{pid}"), window, cx)
                });
            }
        }))
        .item(PopupMenuItem::new("Reveal in tree view").on_click({
            let panel = panel.clone();
            move |_, _, cx| {
                let _ = panel.update(cx, |panel, cx| panel.reveal(pid, cx));
            }
        }))
        .separator()
        .item(
            PopupMenuItem::new("Copy PID").on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(pid.to_string()))
            }),
        )
        .item(PopupMenuItem::new("Copy command line").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(cmd.clone()))
        }))
}

pub struct ProcessPanel {
    state: Entity<MonitorState>,
    pub filter_input: Entity<InputState>,
    pub table: Entity<TableState<ProcDelegate>>,
    pub selected: Option<u32>,
    last_seq: Option<u64>,
    applied: (bool, bool, f32),
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ProcessPanel {
    pub fn new(state: Entity<MonitorState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = state.read(cx).settings.clone();
        let cpu_scale = state.read(cx).cpu_scale();
        let mut model = ProcessTable::default();
        model.tree = settings.tree_view;
        model.show_kernel_threads = settings.show_kernel_threads;
        model.cpu_scale = cpu_scale;
        model.set_sort(settings.sort, settings.sort_descending);

        let delegate = ProcDelegate {
            model,
            state: state.clone(),
            panel: cx.entity().downgrade(),
            mem_total: 0,
        };
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .col_movable(false)
                .row_selectable(true)
        });
        let filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Filter: name, pid, user:root, cpu>5, mem>500m, under:1234, -name:kworker")
        });

        let subscriptions = vec![
            cx.subscribe(&filter_input, |this, input, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let query = input.read(cx).value().to_string();
                    this.apply_filter(&query, cx);
                }
            }),
            cx.subscribe(&table, |this, table, event, cx| match event {
                TableEvent::SelectRow(row) => {
                    let pid = table.read(cx).delegate().model.proc_at_row(*row).map(|p| p.pid);
                    if pid.is_some() && pid != this.selected {
                        this.selected = pid;
                        cx.notify();
                    }
                }
                TableEvent::DoubleClickedRow(row) => {
                    // Double-click toggles a branch in tree mode.
                    let pid = table.read(cx).delegate().model.proc_at_row(*row).map(|p| p.pid);
                    if let Some(pid) = pid {
                        this.table.update(cx, |t, cx| {
                            t.delegate_mut().model.toggle_collapsed(pid);
                            cx.notify();
                        });
                        this.sync_selection(cx);
                    }
                }
                _ => {}
            }),
            cx.observe(&state, |this, _, cx| this.sync_from_state(cx)),
        ];

        let mut panel = Self {
            state,
            filter_input,
            table,
            selected: None,
            last_seq: None,
            applied: (settings.tree_view, settings.show_kernel_threads, cpu_scale),
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        panel.sync_from_state(cx);
        panel
    }

    pub fn model<'a>(&self, cx: &'a App) -> &'a ProcessTable {
        &self.table.read(cx).delegate().model
    }

    /// Pulls new samples and changed settings from the shared state.
    fn sync_from_state(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let settings = &state.settings;
        let wanted = (settings.tree_view, settings.show_kernel_threads, state.cpu_scale());
        let latest = state
            .latest
            .as_ref()
            .map(|s| (s.seq, s.processes.clone(), s.mem_total));
        let mut changed = false;

        if wanted != self.applied {
            self.applied = wanted;
            self.table.update(cx, |t, _| {
                let m = &mut t.delegate_mut().model;
                m.tree = wanted.0;
                m.show_kernel_threads = wanted.1;
                m.set_cpu_scale(wanted.2);
            });
            changed = true;
        }
        if let Some((seq, procs, mem_total)) = latest
            && self.last_seq != Some(seq)
        {
            self.last_seq = Some(seq);
            self.table.update(cx, |t, _| {
                let d = t.delegate_mut();
                d.mem_total = mem_total;
                d.model.set_processes(procs);
            });
            changed = true;
        }
        if changed {
            self.sync_selection(cx);
            cx.notify();
        }
    }

    /// Keeps the selected process highlighted as rows move between samples.
    pub fn sync_selection(&mut self, cx: &mut Context<Self>) {
        let selected = self.selected;
        self.table.update(cx, |t, cx| {
            let row = selected.and_then(|pid| t.delegate().model.row_of(pid));
            match row {
                Some(row) if t.selected_row() != Some(row) => t.set_selected_row(row, cx),
                Some(_) => {}
                None if t.selected_row().is_some() => t.clear_selection(cx),
                None => {}
            }
            cx.notify();
        });
    }

    fn apply_filter(&mut self, query: &str, cx: &mut Context<Self>) {
        self.table.update(cx, |t, cx| {
            t.delegate_mut().model.set_filter(query);
            cx.notify();
        });
        self.sync_selection(cx);
        cx.notify();
    }

    pub fn set_filter_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_input
            .update(cx, |input, cx| input.set_value(text.to_string(), window, cx));
        self.apply_filter(text, cx);
    }

    pub fn focus_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.filter_input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn select(&mut self, pid: u32, cx: &mut Context<Self>) {
        self.selected = Some(pid);
        let tree = self.model(cx).tree;
        self.table.update(cx, |t, _| {
            if tree {
                t.delegate_mut().model.reveal(pid);
            }
        });
        self.sync_selection(cx);
        if let Some(row) = self.model(cx).row_of(pid) {
            self.table.update(cx, |t, cx| t.scroll_to_row(row, cx));
        }
        cx.notify();
    }

    /// Switches to tree view and expands the ancestors of `pid`.
    pub fn reveal(&mut self, pid: u32, cx: &mut Context<Self>) {
        if !self.model(cx).tree {
            self.state
                .update(cx, |s, cx| s.update_settings(cx, |s| s.tree_view = true));
            self.sync_from_state(cx);
        }
        self.select(pid, cx);
    }

    fn set_tree(&mut self, tree: bool, cx: &mut Context<Self>) {
        self.state
            .update(cx, |s, cx| s.update_settings(cx, |s| s.tree_view = tree));
    }

    fn set_collapsed_selected(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let Some(pid) = self.selected else { return };
        self.table.update(cx, |t, cx| {
            t.delegate_mut().model.set_collapsed(pid, collapsed);
            cx.notify();
        });
        self.sync_selection(cx);
    }

    /// Asks for confirmation (for signals that end a process) and sends a signal.
    pub fn request_signal(
        &mut self,
        pid: u32,
        signal: Signal,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = self
            .model(cx)
            .get(pid)
            .map(|p| p.name.to_string())
            .unwrap_or_else(|| "process".into());
        let confirm = self.state.read(cx).settings.confirm_signals;
        if !(confirm && signal.is_destructive()) {
            self.send(pid, signal, &name, window, cx);
            return;
        }
        let this = cx.entity().downgrade();
        let force = signal == Signal::Kill;
        window.open_alert_dialog(cx, move |alert, _, _| {
            let this = this.clone();
            let name = name.clone();
            let description = if force {
                format!(
                    "SIGKILL stops “{name}” (PID {pid}) immediately. It cannot save its work or clean up."
                )
            } else {
                format!(
                    "Sends {} to “{name}” (PID {pid}). Most programs exit cleanly when they receive it.",
                    signal.name()
                )
            };
            alert
                .title(format!("{} “{}”?", signal.action(), name))
                .description(description)
                .show_cancel(true)
                .ok_text(signal.action())
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let name = name.clone();
                    let _ = this.update(cx, |this, cx| this.send(pid, signal, &name, window, cx));
                    true
                })
        });
    }

    fn send(&mut self, pid: u32, signal: Signal, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        match send_signal(pid, signal) {
            Ok(()) => {
                window.push_notification(
                    Notification::success(format!("Sent {} to {name} (PID {pid})", signal.name())),
                    cx,
                );
                // Show the result without waiting for the next tick.
                self.state.read(cx).refresh_now();
            }
            Err(err) => window.push_notification(
                Notification::error(err).title(format!("Could not signal {name} (PID {pid})")),
                cx,
            ),
        }
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let model = self.model(cx);
        let theme = cx.theme();
        let tree = model.tree;
        let kernel = model.show_kernel_threads;
        let errors = model.filter().errors.join(" · ");
        let count = if model.filter().is_empty() {
            format!("{} processes", model.matched)
        } else {
            format!("{} of {}", model.matched, model.total())
        };
        v_flex()
            .gap_1()
            .px_3()
            .pt_3()
            .pb_2()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div().flex_1().min_w(px(200.)).child(
                            Input::new(&self.filter_input)
                                .small()
                                .cleanable(true)
                                .prefix(Icon::new(IconName::Search).small().text_color(theme.muted_foreground))
                                .aria_label("Filter processes"),
                        ),
                    )
                    .child(
                        Switch::new("tree-view")
                            .checked(tree)
                            .label("Tree")
                            .tooltip(format!(
                                "Show which process forked which ({})",
                                crate::ui::actions::shortcut("Ctrl+T")
                            ))
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                this.set_tree(*checked, cx)
                            })),
                    )
                    .child(
                        Switch::new("kernel-threads")
                            .checked(kernel)
                            .label("Kernel threads")
                            .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                let show = *checked;
                                this.state.update(cx, |s, cx| {
                                    s.update_settings(cx, |s| s.show_kernel_threads = show)
                                });
                            })),
                    )
                    .when(tree, |d| {
                        d.child(
                            Button::new("expand-all")
                                .ghost()
                                .small()
                                .label("Expand all")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.table.update(cx, |t, cx| {
                                        t.delegate_mut().model.expand_all();
                                        cx.notify();
                                    });
                                    this.sync_selection(cx);
                                })),
                        )
                        .child(
                            Button::new("collapse-all")
                                .ghost()
                                .small()
                                .label("Collapse all")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.table.update(cx, |t, cx| {
                                        t.delegate_mut().model.collapse_all();
                                        cx.notify();
                                    });
                                    this.sync_selection(cx);
                                })),
                        )
                    })
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(count),
                    ),
            )
            .when(!errors.is_empty(), |d| {
                d.child(div().text_xs().text_color(theme.red).child(errors))
            })
    }

    fn render_details(&self, pid: u32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let model = self.model(cx);
        let Some(p) = model.get(pid).cloned() else {
            return div().into_any_element();
        };
        let state = self.state.read(cx);
        let scale = state.cpu_scale();
        let now = state.display_now(std::time::Instant::now());
        let window_secs = state.settings.window_secs as f64;
        let history = state.history.procs.get(&pid).cloned().unwrap_or_default();
        let mem_total = state.latest.as_ref().map(|s| s.mem_total).unwrap_or(0);
        let ancestors: Vec<(u32, Arc<str>)> =
            model.ancestors(pid).iter().map(|a| (a.pid, a.name.clone())).collect();
        let children: Vec<(u32, Arc<str>)> = model
            .children_of(pid)
            .iter()
            .take(12)
            .map(|c| (c.pid, c.name.clone()))
            .collect();
        let child_count = model.children_of(pid).len();
        let totals = model.subtree_totals(pid);
        let theme = cx.theme().clone();
        let panel = cx.entity().downgrade();
        let _ = window;

        let cpu_max = nice_max(history.cpu.max_since(now - window_secs).max(5.0), false);
        let cpu_chart = ChartSpec::new(now, window_secs, cpu_max / scale.max(1e-6), theme.chart_grid)
            .grid_rows(2)
            .line(Line::new(&history.cpu, theme.blue));
        let mem_max = nice_max(history.mem.max_since(now - window_secs).max(1.0), true);
        let mem_chart = ChartSpec::new(now, window_secs, mem_max, theme.chart_grid)
            .grid_rows(2)
            .line(Line::new(&history.mem, theme.magenta));
        // Only processes that touch a GPU get a GPU chart.
        let uses_gpu = p.gpu > 0.0 || p.gpu_mem > 0 || history.gpu.max_since(now - window_secs) > 0.0;
        let gpu_chart = uses_gpu.then(|| {
            let gpu_max = nice_max(history.gpu.max_since(now - window_secs).max(5.0), false);
            ChartSpec::new(now, window_secs, gpu_max, theme.chart_grid)
                .grid_rows(2)
                .line(Line::new(&history.gpu, theme.green))
        });
        let gpu_value = if p.gpu_mem > 0 {
            format!("{} · {}", format::percent(p.gpu), format::bytes(p.gpu_mem))
        } else {
            format::percent(p.gpu)
        };

        let link = |id: (&'static str, usize), label: String, target: u32, cx: &mut Context<Self>| {
            div()
                .id(id)
                .px_1()
                .rounded_sm()
                .cursor_pointer()
                .text_color(theme.link)
                .hover(|s| s.bg(theme.secondary))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.select(target, cx)))
        };

        let mut lineage = h_flex()
            .flex_wrap()
            .gap_0p5()
            .text_sm()
            .child(div().text_color(theme.muted_foreground).mr_1().child("Forked from"));
        if ancestors.is_empty() {
            lineage = lineage.child(
                div()
                    .text_color(theme.muted_foreground)
                    .child("— no parent (root of its tree)"),
            );
        }
        for (i, (apid, aname)) in ancestors.iter().enumerate() {
            lineage = lineage
                .child(link(("ancestor", i), format!("{aname} ({apid})"), *apid, cx))
                .child(div().text_color(theme.muted_foreground).child("›"));
        }
        if !ancestors.is_empty() {
            lineage = lineage.child(div().font_semibold().child(format!("{} ({})", p.name, p.pid)));
        }

        let mut kids = h_flex().flex_wrap().gap_0p5().text_sm().child(
            div()
                .text_color(theme.muted_foreground)
                .mr_1()
                .child(if child_count == 0 {
                    "No child processes".to_string()
                } else {
                    format!(
                        "Forked {child_count} {} · {} {} using {} CPU, {}",
                        if child_count == 1 { "child" } else { "children" },
                        totals.descendants,
                        if totals.descendants == 1 { "descendant" } else { "descendants" },
                        format::percent(totals.cpu * scale),
                        format::bytes(totals.mem)
                    )
                }),
        );
        for (i, (cpid, cname)) in children.iter().enumerate() {
            kids = kids.child(link(("child", i), format!("{cname} ({cpid})"), *cpid, cx));
        }
        if child_count > children.len() {
            kids = kids.child(
                div()
                    .text_color(theme.muted_foreground)
                    .child(format!("+{} more", child_count - children.len())),
            );
        }

        let fact = |label: &'static str, value: String| {
            h_flex()
                .gap_2()
                .text_sm()
                .child(div().w(px(84.)).flex_shrink_0().text_color(theme.muted_foreground).child(label))
                .child(div().truncate().child(value))
        };
        let started = {
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            format!("{} ago", format::duration(now_secs.saturating_sub(p.start_time)))
        };

        let chart_box = |title: &'static str, value: String, color: Hsla, chart: ChartSpec| {
            v_flex()
                .flex_1()
                .min_w(px(160.))
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .text_xs()
                        .child(div().text_color(theme.muted_foreground).child(title))
                        .child(div().text_color(color).font_semibold().child(value)),
                )
                .child(
                    div()
                        .h(px(56.))
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .overflow_hidden()
                        .child(chart.into_element()),
                )
        };

        let menu_panel = panel.clone();
        let menu_proc = p.clone();
        v_flex()
            .id("process-details")
            .flex_shrink_0()
            .h(px(262.))
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.sidebar)
            .px_4()
            .py_3()
            .gap_2()
            .overflow_y_scroll()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().text_lg().font_semibold().child(SharedString::from(p.name.clone())))
                    .child(div().text_sm().text_color(theme.muted_foreground).child(format!(
                        "PID {} · {} · {} · {} {}",
                        p.pid,
                        p.user,
                        p.state.label(),
                        p.threads,
                        if p.threads == 1 { "thread" } else { "threads" }
                    )))
                    .child(div().flex_1())
                    .child(
                        Button::new("signal-term")
                            .small()
                            .label("End process")
                            .tooltip(format!(
                                "{} ({})",
                                if cfg!(unix) { "Send SIGTERM" } else { "End the process" },
                                crate::ui::actions::shortcut("Delete")
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_signal(pid, Signal::Term, window, cx)
                            })),
                    )
                    .child(
                        Button::new("signal-kill")
                            .small()
                            .danger()
                            .label("Kill")
                            .tooltip(format!(
                                "{} ({})",
                                if cfg!(unix) { "Send SIGKILL" } else { "Terminate immediately" },
                                crate::ui::actions::shortcut("Shift+Delete")
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.request_signal(pid, Signal::Kill, window, cx)
                            })),
                    )
                    .child(
                        Button::new("signal-more")
                            .small()
                            .ghost()
                            .label("Signal")
                            .dropdown_caret(true)
                            .dropdown_menu(move |menu, _, _| {
                                process_menu(menu, &menu_proc, menu_panel.clone())
                            }),
                    )
                    .child(
                        Button::new("close-details")
                            .small()
                            .ghost()
                            .icon(IconName::Close)
                            .tooltip("Hide details")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.update(cx, |s, cx| {
                                    s.update_settings(cx, |s| s.show_details = false)
                                })
                            })),
                    ),
            )
            .child(lineage)
            .child(kids)
            .child(
                h_flex()
                    .gap_4()
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(260.))
                            .gap_1()
                            .child(fact("Command", if p.cmd.is_empty() { format!("[{}]", p.name) } else { p.cmd.to_string() }))
                            .child(fact("Executable", p.exe.as_deref().unwrap_or("—").to_string()))
                            .child(fact("Started", started))
                            .child(fact(
                                "Memory",
                                format!(
                                    "{} resident · {} virtual{}",
                                    format::bytes(p.mem),
                                    format::bytes(p.virt),
                                    if mem_total > 0 {
                                        format!(" · {:.1}% of RAM", p.mem as f64 * 100.0 / mem_total as f64)
                                    } else {
                                        String::new()
                                    }
                                ),
                            ))
                            .child(fact(
                                "Disk I/O",
                                format!("{} read · {} write", format::rate(p.disk_read), format::rate(p.disk_write)),
                            )),
                    )
                    .child(chart_box("CPU", format::percent(p.cpu * scale), theme.blue, cpu_chart))
                    .child(chart_box("Memory", format::bytes(p.mem), theme.magenta, mem_chart))
                    .when_some(gpu_chart, |d, chart| {
                        d.child(chart_box("GPU", gpu_value, theme.green, chart))
                    }),
            )
            .into_any_element()
    }
}

impl Focusable for ProcessPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ProcessPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let show_details = self.state.read(cx).settings.show_details;
        let selected = self.selected.filter(|&pid| self.model(cx).get(pid).is_some());
        let details = match (selected, show_details) {
            (Some(pid), true) => Some(self.render_details(pid, window, cx)),
            _ => None,
        };
        let hidden_details = selected.is_some() && !show_details;
        v_flex()
            .id("process-panel")
            .key_context("ProcessPanel")
            .track_focus(&self.focus)
            .size_full()
            .on_action(cx.listener(|this, _: &FocusFilter, window, cx| this.focus_filter(window, cx)))
            .on_action(cx.listener(|this, _: &ToggleTree, _, cx| {
                let tree = !this.model(cx).tree;
                this.set_tree(tree, cx)
            }))
            .on_action(cx.listener(|this, _: &EndSelected, window, cx| {
                if let Some(pid) = this.selected {
                    this.request_signal(pid, Signal::Term, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &KillSelected, window, cx| {
                if let Some(pid) = this.selected {
                    this.request_signal(pid, Signal::Kill, window, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &CollapseRow, _, cx| this.set_collapsed_selected(true, cx)))
            .on_action(cx.listener(|this, _: &ExpandRow, _, cx| this.set_collapsed_selected(false, cx)))
            .child(self.render_toolbar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .pb_3()
                    .child(DataTable::new(&self.table).stripe(true).small()),
            )
            .children(details)
            .when(hidden_details, |d| {
                d.child(
                    h_flex()
                        .justify_center()
                        .border_t_1()
                        .border_color(cx.theme().border)
                        .child(
                            Button::new("show-details")
                                .ghost()
                                .xsmall()
                                .label("Show details")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.state.update(cx, |s, cx| {
                                        s.update_settings(cx, |s| s.show_details = true)
                                    })
                                })),
                        ),
                )
            })
    }
}
