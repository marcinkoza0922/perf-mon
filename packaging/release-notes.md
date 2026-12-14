The first release of **perf-mon**, a fast, friendly process viewer and resource monitor. 🎉

![perf-mon](https://raw.githubusercontent.com/marcinkoza0922/perf-mon/main/docs/processes-dracula.png)

### Highlights

- **Process list with a fork tree.** See which process started which, with the full lineage of any process one click away.
- **Powerful filtering**: `user:root`, `cpu>5`, `mem>1g`, `gpu>10`, `under:1234`, negation and more.
- **End, kill, pause, resume or signal** processes, with a confirmation for anything destructive.
- **Smooth live charts** for CPU (per core too), memory, swap, GPU, network and disk, with an adjustable update rate (250 ms – 10 s) and history window.
- **GPU monitoring.** Full detail on NVIDIA, and on AMD and Intel under Linux.
- **9 themes**, each in light and dark: Solarized, Dracula, Gruvbox, Nord, Catppuccin, Tokyo Night, One, Rosé Pine and the default.

### Downloads

| System | File |
|---|---|
| Linux x86_64 | `perf-mon-*-linux-x86_64.tar.gz`: unpack, then run `./install.sh` (or just `./perf-mon`) |
| Linux ARM64 | `perf-mon-*-linux-aarch64.tar.gz` |
| Windows x64 | `perf-mon-*-windows-x86_64.zip`: unzip and run `perf-mon.exe` |
| Windows ARM64 | `perf-mon-*-windows-aarch64.zip` |
| macOS (Apple Silicon + Intel) | `perf-mon-*-macos-universal.dmg` |

The Windows and macOS builds aren't signed yet. See the [install notes](https://github.com/marcinkoza0922/perf-mon#install) for the one-time "open anyway" step. Checksums are in `SHA256SUMS.txt`.

Linux is the most tested platform. Windows and macOS builds are new, so please [open an issue](https://github.com/marcinkoza0922/perf-mon/issues) if anything looks off.
