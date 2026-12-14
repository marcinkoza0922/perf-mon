# perf-mon: notes for agents

Rust process viewer / resource monitor on GPUI Kit (`gpui-kit` 0.13, which
re-exports GPUI as `gpui_kit::*` and components as `gpui_kit::component`).

## Rules

- Never open or modify anything under `target/`.
- Don't open `Cargo.lock`.

## Commands

- Test: `cargo t` (= `cargo nextest run --profile agent`). It prints only
  failures, with their captured output at the end, and doesn't stop at the
  first failure. The JUnit report goes to `test-results/agent/junit.xml`.
  Filter with nextest expressions, e.g. `cargo t -E 'test(filter::)'` or
  `cargo t --test ui`.
- Lint: `cargo clippy --all-targets` (keep it warning-free).
- See the UI without a display: `cargo shots [OUT_DIR] [--theme ID]
  [--light|--dark] [--page processes|performance] [--flat]
  [--section cpu|memory|gpu|io]` writes PNGs
  (default `./screenshots/`) rendered headlessly from `src/demo.rs` data. Open
  the PNGs to check visual changes.
- Builds are large (GPUI). Avoid running several cargo builds in parallel:
  linking can fill the tmpfs `/tmp`.

## Architecture

- The core (`sampler`, `gpu`, `process`, `filter`, `history`, `themes`,
  `settings`, `format`, `demo`, `desktop`) has no UI dependency. Unit test it
  directly.
- GPU: `gpu::GpuMonitor` runs on the sampler thread. NVML covers NVIDIA
  (the proprietary driver has no DRM fdinfo), sysfs covers amdgpu, i915 and
  xe. Per-process GPU = sysinfo's fdinfo (`gpu` feature) + NVML. Every
  `GpuSample` metric is an `Option`; the UI hides what is missing.
  `cargo run --example gpu_probe` shows real data.
- `desktop::ensure_installed` (called from `ui::run`) writes
  `~/.local/share/applications/perf-mon.desktop` so Wayland compositors find
  the window icon. It only touches entries carrying `X-PerfMon-Managed=true`.
- `ui::state::MonitorState` is the shared model entity: settings, history,
  latest snapshot, sampler handle, and the chart animation clock
  (`display_now`). `MonitorState::detached` + `ingest` feeds data without a
  sampler (tests, screenshots).
- `ui::processes::ProcessPanel` is rendered as a cached view, so chart
  animation frames don't re-render the table. It owns
  `TableState<ProcDelegate>`, and the delegate owns the `ProcessTable` model.
  Selection is tracked by PID and re-synced after every rebuild
  (`sync_selection`).
- Charts (`ui::chart`) are painted paths on a time x-axis. Animation calls
  `window.request_animation_frame()` only while `is_animating`/`pulse` say so,
  so the app idles between samples.

## Gotchas

- In test modules of files that `use gpui_kit::*`, don't `use super::*`: the
  glob brings GPUI's `test` macro, which shadows `#[test]` (recursion-limit
  error). Import items explicitly.
- Only ~100 Lucide icons are embedded by default. To use another
  `gpui_kit::assets::IconName`, add it to `icon_assets!(ExtraIcons, [...])` in
  `src/ui/mod.rs`, or it renders blank. A test in `ui::tests` lists the extra
  icons in use.
- Theme JSON keys must match gpui-component's schema (e.g. `base.red`,
  `slider.background`). `themes::tests::palette_keys_are_all_recognised`
  catches typos.
- sysinfo 0.40 constructors return `Result`; threads appear as processes with
  `thread_kind() == Some(Userland)` and are folded into their owner.
