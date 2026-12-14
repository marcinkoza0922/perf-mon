<div align="center">

<img src="assets/icons/perf-mon.svg" width="112" alt="perf-mon icon">

# perf-mon

**A fast, friendly process viewer and resource monitor.**<br>
See what's running, what forked it, and what it's costing you: CPU, memory, GPU, disk and network, live.

[![CI](https://github.com/marcinkoza0922/perf-mon/actions/workflows/ci.yml/badge.svg)](https://github.com/marcinkoza0922/perf-mon/actions/workflows/ci.yml)
[![Latest release](https://img.shields.io/github/v/release/marcinkoza0922/perf-mon?sort=semver)](https://github.com/marcinkoza0922/perf-mon/releases/latest)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-blue.svg)](LICENSE)

[**Download**](https://github.com/marcinkoza0922/perf-mon/releases/latest) · [Features](#features) · [Install](#install) · [Filtering](#filtering) · [Shortcuts](#keyboard-shortcuts) · [Building](#building-from-source)

</div>

![The process list in fork-tree mode, with the details pane open](docs/processes-dracula.png)

<table>
  <tr>
    <td><img src="docs/performance-tokyo-night.png" alt="Performance page: CPU, per-core, memory and swap charts"></td>
    <td><img src="docs/gpu-tokyo-night.png" alt="GPU section: utilization, VRAM, temperature, power, clocks and top GPU processes"></td>
  </tr>
</table>

## Features

- **🌳 See who forked what.** Flip on **Tree** (`Ctrl+T`) to see the
  parent/child hierarchy, with guide lines and collapsible branches. Select
  any process to get its full lineage (*systemd › sddm › kwin › konsole ›
  fish › cargo › rustc*, every step clickable), its children, and what its
  whole subtree is using.
- **🔎 Find anything fast.** The filter box understands plain text and
  handy terms like `user:root`, `cpu>5`, `mem>1g`, `gpu>10` or `under:1234`
  (a process and everything it started). See [Filtering](#filtering).
- **🛑 Take action.** End, kill, pause, resume or signal a process from its
  right-click menu, the details pane, or the keyboard. Anything destructive
  asks first, and you can turn that off.
- **📈 Smooth, honest charts.** CPU (total and per core), memory, swap, GPU,
  network and disk. Charts glide between samples instead of jumping, and the
  time axis stays true when you change the update rate.
- **🎛️ You choose the update rate.** Sample every 250 ms up to every 10 s,
  show 30 s to 10 min of history, and pick smooth, eased or no animation. A
  small pulse shows each update, and you can pause any time.
- **🎮 GPU monitoring.** Utilization, video memory, temperature, power,
  clocks, fan and video engine load, plus per-process GPU use and a list of
  the busiest GPU processes. See [GPU support](#gpu-support).
- **🎨 Themes.** Default, Solarized, Dracula, Gruvbox, Nord, Catppuccin,
  Tokyo Night, One and Rosé Pine, each in light and dark. Follow the system
  setting or pick one yourself. Every palette is checked for readable
  contrast.
- **⚡ Light on your machine.** Sampling runs on a background thread, the
  process table only redraws when its data changes, and the app goes fully
  idle between samples. The status bar shows how long each sample took.

## Install

Grab the file for your system from the
[**latest release**](https://github.com/marcinkoza0922/perf-mon/releases/latest):

| System | Download | |
|---|---|---|
| **Linux** x86_64 | `perf-mon-<version>-linux-x86_64.tar.gz` | Most PCs |
| **Linux** ARM64 | `perf-mon-<version>-linux-aarch64.tar.gz` | Raspberry Pi 4/5, ARM laptops and servers |
| **Windows** x64 | `perf-mon-<version>-windows-x86_64.zip` | Most PCs |
| **Windows** ARM64 | `perf-mon-<version>-windows-aarch64.zip` | Snapdragon / Copilot+ PCs |
| **macOS** | `perf-mon-<version>-macos-universal.dmg` | Apple Silicon and Intel |

Each release also has a `SHA256SUMS.txt` so you can verify your download.

### Linux

```sh
tar xzf perf-mon-*-linux-*.tar.gz
cd perf-mon-*/
./install.sh            # installs to ~/.local/bin, adds a launcher entry and icon
```

Or just run `./perf-mon` from the folder. `./install.sh --uninstall` removes
it again.

You'll need a Vulkan-capable graphics driver (Mesa or NVIDIA) and
`libxkbcommon-x11`, both standard on desktop distributions. Wayland and X11
both work.

### Windows

Unzip and run `perf-mon.exe`. The builds aren't code-signed yet, so the
first time, SmartScreen may say *"Windows protected your PC"*. Click **More
info → Run anyway**.

### macOS

Open the `.dmg` and drag **perf-mon** into **Applications**. The app is not
notarized yet, so the first time, right-click it and choose **Open**, then
**Open** again. If macOS still refuses, run:

```sh
xattr -dr com.apple.quarantine /Applications/perf-mon.app
```

## A quick tour

**Processes** (`Ctrl+1`) lists everything running.
- Sort by any column; drag the column edges to resize.
- Click a row to open the **details pane**:
  - the full command line and executable;
  - start time, memory and disk I/O;
  - the *Forked from* lineage and children;
  - mini charts of the process's CPU, memory and GPU use.
- Right-click a row for every action at once.

**Performance** (`Ctrl+2`) shows the whole machine:
- a big CPU chart plus a tile per core (busy cores turn orange, then red);
- memory and swap;
- one section per GPU;
- network and disk.

Click any card in the left sidebar to jump straight to its section.

### Where do the "forked from" links come from?

Every process records the ID of its parent, the process that started it.
perf-mon builds the tree from that. One caveat: if a parent exits before
its child, the operating system hands the orphan to a new parent. That's
usually `init`/`systemd` on Linux, `launchd` on macOS. The tree shows who
the parent is *now*, so the original creator of an orphan can't be known.

## Filtering

Type in the filter box (`Ctrl+F`). Separate terms with spaces; a process has
to match all of them.

| You type | It finds |
|---|---|
| `fire` | processes whose name or command line contains "fire" |
| `1234` | PID 1234, or "1234" anywhere in the name or command |
| `"two words"` | a phrase with spaces |
| `user:root` | processes run by a user containing "root" (also `name:`, `cmd:`, `state:`) |
| `pid:42`, `ppid:1` | an exact process / parent ID |
| `under:1234` | process 1234 **and everything it started**, all the way down |
| `cpu>5` | more than 5 % CPU. Also `>=`, `<`, `<=`, `=` |
| `mem>1.5g`, `vram>500m` | memory or GPU memory over a size (`k`, `m`, `g`, `t`; a bare number means MiB) |
| `gpu>10`, `threads>50`, `read>1m`, `write>0` | GPU %, thread count, disk read/write per second |
| `-name:kworker`, `!user:root` | anything *except* matches (works on every term) |
| `--release` | a leading `--` is searched literally, handy for command-line flags |

A term that doesn't make sense is shown in red under the box and ignored,
so a half-typed query never empties the list. In tree mode, the parents of
each match stay visible (dimmed), so you can still see where it came from.

## Keyboard shortcuts

On macOS, use **⌘** wherever it says Ctrl.

| Key | Action |
|---|---|
| `Ctrl+F` | Focus the filter |
| `Ctrl+T` | Toggle the fork tree |
| `Ctrl+1` / `Ctrl+2` | Processes / Performance |
| `Ctrl+P` | Pause / resume updates |
| `F5` or `Ctrl+R` | Update now |
| `Ctrl+Shift+L` | Cycle light / dark / system appearance |
| `↑ ↓ PgUp PgDn Home End` | Move through the list |
| `←` / `→` | Collapse / expand a branch |
| `Delete` (macOS: `⌘⌫`) | End the selected process |
| `Shift+Delete` (macOS: `⌘⌥⌫`) | Kill the selected process |
| `Ctrl+Q` | Quit |

## Platform support

Linux is the main platform and the best tested. Windows and macOS builds
are new, so please [report anything odd](https://github.com/marcinkoza0922/perf-mon/issues).

| | Linux | Windows | macOS |
|---|---|---|---|
| Processes, tree, filtering, charts, themes | ✅ | ✅ | ✅ |
| Signals | All (TERM, KILL, HUP, INT, STOP, CONT, USR1/2) | End / kill | All |
| Window and taskbar icon | ✅ (sets up its own launcher entry on Wayland) | ✅ | ✅ |

You can only signal processes you own, unless you run perf-mon with
administrator / root rights.

### GPU support

| GPU | What you get |
|---|---|
| **NVIDIA** (proprietary driver, any OS) | Everything: utilization, VRAM, temperature, power vs. limit, clocks, fan, encoder/decoder, per-process GPU and VRAM (via NVML, which ships with the driver) |
| **AMD** on Linux (`amdgpu`) | Utilization, VRAM, temperature, power, clocks, fan, per-process use |
| **Intel** on Linux (`i915`/`xe`) | Clocks, per-process use; utilization is estimated from per-process use and marked `~` |
| Other GPUs on Windows / macOS | Utilization and memory where the OS reports them |

Missing metrics are simply hidden. Curious what your machine reports? Run
`cargo run --example gpu_probe` from a source checkout.

## Settings

Your choices (theme, update rate, sorting, tree mode and so on) are saved
automatically:

- **Linux:** `~/.config/perf-mon/settings.json`
- **macOS:** `~/Library/Application Support/perf-mon/settings.json`
- **Windows:** `%APPDATA%\perf-mon\settings.json`

On Linux, perf-mon also creates `~/.local/share/applications/perf-mon.desktop`
and its icons on first launch. Wayland desktops need that file to show the
app's icon instead of a generic one. It never overwrites an entry it didn't
create. Set `PERF_MON_NO_DESKTOP_ENTRY=1` to turn this off.

## Building from source

You need a recent stable [Rust](https://rustup.rs).

```sh
git clone https://github.com/marcinkoza0922/perf-mon
cd perf-mon
cargo run --release
```

- **Linux:** install the development headers first, e.g. on Debian/Ubuntu:
  ```sh
  sudo apt install pkg-config libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
    libx11-xcb-dev libwayland-dev libfontconfig-dev libfreetype-dev libvulkan-dev
  ```
  On Fedora: `sudo dnf install libxcb-devel libxkbcommon-x11-devel wayland-devel fontconfig-devel vulkan-loader-devel`.
- **macOS:** install Xcode (needed for the Metal shaders).
- **Windows:** install the Visual Studio Build Tools with the C++ workload.

To package a macOS `.app`/`.dmg` yourself, run `scripts/package-macos.sh`.

## Contributing

Bug reports, ideas and pull requests are very welcome!

```sh
cargo nextest run              # the full test suite (or plain `cargo test`)
cargo t                        # same, quiet: prints only failures
cargo clippy --all-targets     # lint; CI keeps this warning-free
cargo shots                    # render screenshots headlessly into ./screenshots
cargo shots --theme nord --light --page performance
```

The tests cover:
- the filter language, tree building and sorting;
- formatting, history, settings, and theme validity and contrast;
- the real sampler on your machine;
- the actual UI in headless windows: filtering, keyboard shortcuts,
  selection tracking, theme switching, and the kill confirmation dialog;
- delivery of real signals to a child process.

Every screenshot in this README comes from `cargo shots`, using built-in demo
data. `CLAUDE.md` has a short architecture tour.

| Path | What's there |
|---|---|
| `src/sampler.rs` | background sampling thread, snapshots, signals |
| `src/gpu.rs` | GPU metrics (NVML, Linux sysfs, OS fallbacks) |
| `src/process.rs` | process model: filtering, sorting, fork tree, lineage |
| `src/filter.rs` | the filter query language |
| `src/history.rs` | time-stamped metric history for the charts |
| `src/themes.rs` | color palettes → UI themes |
| `src/ui/` | the interface: window, sidebar, Performance page, process table, charts |
| `tests/ui.rs` | headless UI tests |

## License

perf-mon is licensed under the [Apache License, Version 2.0](LICENSE).

It's built on the shoulders of
[GPUI](https://www.gpui.rs) and [GPUI Kit](https://gpui-kit.com),
[sysinfo](https://github.com/GuillaumeGomez/sysinfo),
[nvml-wrapper](https://github.com/rust-nvml/nvml-wrapper), and icons from
[Lucide](https://lucide.dev). Thank you!
