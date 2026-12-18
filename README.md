# hc-tui

An unofficial terminal UI for [herdr-core](https://github.com/herdrdev/herdr-core) (`hc`). Use it if you work in a
terminal or on a machine with no desktop, and want the Herdr TUI on top of `hc` for coding agents like Claude Code,
Codex, Gemini, Cursor, Devin, OpenCode, and Antigravity.

![hc-tui with a sidebar of projects and agents, and three panes](docs/images/hc-tui.png)

## Features

- **Spaces, agents & expandable sidebar trees.** Track live agent status (`blocked`, `done`, `working`, `◌ waiting`,
  `idle`) across local and remote machines in one sidebar. Spaces and tabs come from the same `herdr-app` document the
  desktop app uses. Enable `[ui] workspace_tab_rows = true` *(hc-tui only)* to list each workspace's tabs and
  multi-agent rows right under it in the expanded sidebar with click-to-focus.
- **Clickable file links & built-in Quick Preview *(hc-tui only)*.** `Ctrl+Click` (or `Super+Click`) OSC 8 `file://`
  URIs or plain-text file paths (`src/app.rs:42-60`, `sandbox:/...`, bare filenames, even across soft-wrapped lines) in
  any local or remote pane, with a zero-overhead `Ctrl+Hover` hint bar:
  - **Code & text:** async cross-machine read (`file.read` / `machine.exec`), target line/range highlighting, `/`
    in-preview search (`n`/`N`), `c` OSC 52 path copy, `e` `$EDITOR` at line in an ephemeral popup on that machine, and
    `o` for a custom `[ui] file_link_opener`.
  - **Images:** `.png`, `.jpg`, `.gif`, `.webp`, and `.bmp` rendered locally or streamed from remote machines —
    full-resolution Kitty graphics when `[terminal] kitty_graphics = true`, with a 24-bit TrueColor half-block fallback
    otherwise.
  - **Audio:** `.mp3`, `.wav`, `.ogg`, and `.flac` decoded in pure Rust (`symphonia`, zero C dependencies) with a live
    waveform, clickable progress bar, `Space` play/pause, `←`/`→` seek (±5s / `Shift` ±15s), `r` replay, and chunked
    remote transfer.
- **Inline Kitty graphics in panes.** Set `[terminal] kitty_graphics = true` to display `kitten icat` and
  agent-generated images inside tiled panes (local and remote), with zlib compression, SHA-256 content deduplication, a
  bounded 64 MiB off-screen LRU cache, and smooth trackpad scrolling.
- **Git branches, ahead/behind & worktrees.** Even on official `hc`, the sidebar displays each workspace's Git branch,
  upstream ahead/behind counts (`↑N ↓M`), and groups linked worktrees under their main checkout. Built-in **New**,
  **Open**, and **Delete worktree** overlays run directly on the workspace's machine (local or remote) with dirty and
  unpushed-submodule safety checks.
- **Multi-machine & SSH workflow.** Works locally or over plain SSH (`hc-tui --remote host-a`); terminals keep running
  on the server when you detach. Press `Ctrl+B m` *(hc-tui only)* to open the machines popup with live state
  (`! needs login`, `· unreachable`), run `hc machine login` in a full-width popup (including Tailscale SSH check mode),
  or press `n` to start a new workspace on any online machine. Over SSH or in a remote pane, `Ctrl+V` uploads a local
  clipboard image to the agent's machine (`Ctrl+Shift+V` stays text paste).
- **Tabs, splits, floats & Peek.** Tabs, split panes, zoom, `Ctrl+G` keyboard lock, layered popups with dimmed backdrop
  and shadow, a persistent per-tab floating terminal (bind `Alt+F` — see [docs/keys.md](docs/keys.md)), and
  observe-only agent Peek from the agents panel.
- **Selection, copy mode & Herdr config carry-over.** Drag to select and auto-copy via OSC 52 (`Shift+Left-Drag`
  selects even inside mouse-reporting TUIs), or press `Ctrl+B [` for vi-style copy mode across scrollback. Your existing
  `~/.config/herdr/config.toml` (theme, key bindings, sidebar layout) carries over and reloads live with
  `Ctrl+B Shift+R`.
- **In-client upgrades & agent skill.** Startup release check (cached 24h; opt out with `update.version_check = false`
  or `HC_TUI_NO_UPDATE_CHECK=1`), `hc-tui --upgrade`, and `Ctrl+B u` release notes + in-place upgrade/restart (safely
  refusing mise/Nix/cargo/dev builds with their native command). Coding agents can read `hc-tui --skill` directly.

Agents can also show `◌ waiting`: their own turn is quiet, but work they started is still running — a background `-c`
shell under the agent's process tree, or, for Claude Code, a `shell` status in its own session file (with automatic 30s
retry for remote machines after outages). The check runs through the core (`machine.exec`, `file.read`) and never
changes the agent's reported status, marks anything seen, or raises a notification.

| Quick Preview (`Ctrl+Click` code, images & audio) | Sidebar tab trees, Git worktrees & Machines (`Ctrl+B m`) |
|---|---|
| ![Quick Preview demo showing Ctrl+Click code search, PNG preview, and pure-Rust audio waveform playback](docs/images/quick-preview.gif) | ![Sidebar workspace tab trees, linked Git worktrees, Open Worktree modal, and Machines popup](docs/images/worktrees-tabs.gif) |

| Mouse selection | Settings |
|---|---|
| ![Text selected with the mouse in a pane](docs/images/selection.png) | ![The settings overlay with its list of themes](docs/images/settings.png) |

| Key bindings | A floating shell |
|---|---|
| ![The searchable key bindings overlay](docs/images/keybinds.png) | ![A floating shell popup over the workspace](docs/images/popup.png) |

## Install

```sh
curl -fsSL https://followcat.github.io/hc-tui/install.sh | sh
```

This installs hc-tui and, when it's missing, the `hc` core it talks to. hc-tui goes into `~/.local/bin`, without sudo,
after verifying against the release's `sha256sums.txt`. Static Linux builds (`x86_64` and `aarch64`) and macOS builds
(`arm64` and Intel) are published on every release.

With [mise](https://mise.jdx.dev/):

```sh
mise use -g github:followcat/hc-tui
```

To pin a version, skip the core install, upgrade, or uninstall, see [docs/install.md](docs/install.md).

## Usage

```sh
hc-tui                                  # the default session
hc-tui --session work
hc-tui --remote host-a --session work   # over SSH
hc-tui --skill                          # print the coding-agent manual
```

Coding agents that run in an hc terminal can read `hc-tui --skill` for how the person sees their terminals. To install
it as a skill, copy [`skills/hc-tui`](skills/hc-tui/SKILL.md) into your agent's skills folder.

hc-tui starts the `hc` core itself when nothing answers on the session socket. `Ctrl+B q` detaches and leaves the core
and your terminals running; run `hc-tui` again to reattach.

The prefix is `Ctrl+B`, as in Herdr:

| Keys | Action |
|---|---|
| `Ctrl+B w` | Navigate workspaces |
| `Ctrl+B c` | New tab |
| `Ctrl+B v`, `Ctrl+B -` | Split right, split down |
| `Ctrl+B h/j/k/l` | Move focus between panes |
| `Ctrl+B z` | Zoom or unzoom the pane |
| `Ctrl+B b` | Show or hide the sidebar |
| `Ctrl+B [` | Copy mode (vi scrollback & OSC 52 yank) |
| `Ctrl+B m` | Machines popup (`Enter` log in, `n` new workspace) *(hc-tui only)* |
| `Ctrl+B s` | Open Settings (theme, indicators, notifications) |
| `Ctrl+B u` | Release notes & in-client upgrade |
| `Ctrl+B ?` | Search active key bindings |
| `Ctrl+B q` | Detach (the core and your terminals keep running) |
| `Ctrl+G` | Lock / unlock keyboard shortcuts |
| `Ctrl+Click` / `Shift+Drag` | Quick Preview file/image/audio link / select over mouse apps |

If you've changed these in your Herdr config, your bindings apply instead.

### Alt shortcuts

With a few lines in your Herdr config, you can switch without the prefix and open a floating shell. They aren't bound
by default: [docs/keys.md](docs/keys.md#alt-shortcuts) has the config to copy.

| Keys | Action |
|---|---|
| `Alt+Left`, `Alt+Right` | Previous or next tab |
| `Alt+Up`, `Alt+Down` | Previous or next agent, across tabs, workspaces and machines |
| `Alt+F` | A floating shell over the current tab |

| Switching with `Alt` and the arrow keys | A floating shell with `Alt+F` |
|---|---|
| ![Switching tabs and agents with Alt and the arrow keys](docs/images/alt-arrows.gif) | ![A floating shell opened with Alt+F](docs/images/alt-f.gif) |

![Opening an agent Peek from the agents panel, typing, and closing it](docs/images/peek.gif)

## Status

hc-tui runs on both official `hc` and the fork, and CI builds a pinned herdr-core from source to drive the real UI
against it.

Official `hc` **0.1.23** is the tested build; older 0.1.x cores keep working, with each missing capability switched off.
The [followcat/herdr-core](https://github.com/followcat/herdr-core) fork publishes extra facts (screen-read status,
hostname details, completion ordinals); its client contract is
[docs/fork-features.md](https://github.com/followcat/herdr-core/blob/v0.1.22-followcat.1/docs/fork-features.md).

On official `hc`, agents show a status when they report it via OSC 7501, and hc-tui probes each workspace's Git branch,
upstream ahead/behind counts (`↑N ↓M`), and linked worktrees itself via `machine.exec`. See
[Core compatibility](docs/compatibility.md).

Linux (`x86_64`/`aarch64` static `musl`) and macOS (`arm64`/`x86_64`) builds pass CI; macOS `arm64` has been tried live
against official `hc` 0.1.23 (Intel macOS is CI-tested only).

hc-tui stays a plain terminal client for `hc`. Multi-agent coordination is built as a separate project.

## Build from source

You need stable Rust (edition 2024) and Zig **0.16.0** on `PATH`, or set `ZIG=`. Zig builds `libghostty-vt` from the
pinned `vendor/ghostty` submodule.

```sh
git clone --recursive https://github.com/followcat/hc-tui
cd hc-tui
cargo build --release -p hc-tui
./target/release/hc-tui --help
```

To run the tests: `git submodule update --init --depth 1`, then `cargo test`.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md): what belongs in hc-tui, and one purpose per pull request. Open an issue before
a large pull request.

## Docs

- [Install, upgrade, uninstall](docs/install.md)
- [Keys, Quick Preview & Alt shortcuts](docs/keys.md)
- [Sidebar data & presentation](docs/sidebar.md)
- [Shared structure & layout](docs/layout.md)
- [Remote use over SSH](docs/remote.md)
- [Core compatibility](docs/compatibility.md)
- [Runtime behaviour & Kitty graphics](docs/runtime.md)
- [Troubleshooting](docs/troubleshooting.md)

For development: [requirements](docs/requirements.md), [plan](docs/plan.md), [progress](docs/progress.md),
[parity with Herdr](docs/parity.md) and the [parity harness](scripts/parity/README.md).

## License

[Apache License 2.0](LICENSE). Not affiliated with or endorsed by the Herdr project.
