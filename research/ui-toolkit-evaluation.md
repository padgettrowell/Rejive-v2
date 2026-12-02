# Research: UI toolkit for Rejive v2

Ticket: `.scratch/rejive-v2/issues/01-ui-toolkit-evaluation.md`. Researched 2026-12-02.
Candidates: **Rune** (preferred), **Slint**, **Iced**, **egui**, **Tauri**. All claims below cite
the repo or doc that owns them. Repos were read at their default-branch HEAD on 2026-12-02
(Rune `dev` @ `edb36c6`, 2026-12-02).

## TL;DR / recommendation

**Use Rune, pinned to one `dev` rev, behind a thin seam, with egui as the named fallback.**

Rune is the only candidate that covers *every* Rejive requirement first-party in the toolkit
itself: per-platform window chrome (macOS full-size content + traffic lights; Windows custom
titlebar with Rune-drawn caption buttons, Aero Snap and resize edges), OS file/folder drops,
a native folder picker, runtime always-on-top, a virtualised sortable `Table` that scrolls
100k+ rows, a documented keyboard routing model, token-based theming, and AccessKit
accessibility with upstream-patched screen-reader adapters. It is MIT. Its cost is maturity:
six weeks old, no releases, no semver, consumed by git rev with a nine-crate
`[patch.crates-io]` block, one company, no external PRs, and Windows tests that run on a
6-hourly schedule rather than per PR. It is also the heaviest native option: a measured
hello-world is 28 MiB stripped at release defaults (19 MiB size-tuned) vs. egui's 11 MiB (7 MiB).

The trade-off is therefore **features-today vs. risk-over-time**. Rejive is small (one
window, two lists, a transport bar), so the blast radius of a toolkit change is small too —
provided UI code is kept out of the player core. That makes the risk affordable.

- **If Rune is rejected, pick egui (eframe).** It has every window/drop/always-on-top/a11y
  capability via `ViewportBuilder` + winit, row virtualisation (`ScrollArea::show_rows`), the
  most permissive licence (MIT OR Apache-2.0), 0.x but released ~6-weekly. You build your own
  table and titlebar and write a folder picker with `rfd`.
- **Slint** is the most mature retained-mode option but OS file drops on its default (winit)
  backend need a raw winit-event hook, and its licence is GPLv3 / royalty-free-with-attribution /
  commercial. Largest binary of the native set.
- **Iced**: no accessibility upstream and no virtualised list widget on `master`; last
  release 0.14.0 is a year old. Not recommended for a list-centric app.
- **Tauri**: smallest Rust binary and best accessibility/theming (it's a browser), but the UI
  is HTML/JS, Windows depends on the WebView2 runtime (portable builds can't bundle an
  installer step), and a webview is the opposite of "minimal player".

Decisions the user needs to make are listed at the end.

## Requirements → candidates

Legend: **Yes** = first-party in the toolkit; **Hook** = possible via the underlying
winit/OS handle or a small companion crate; **No** = not available.

| Need | Rune | Slint 1.19 | Iced 0.14 / master | egui 0.38 | Tauri 2.13 |
|---|---|---|---|---|---|
| Windows custom/borderless frame | Yes: `WindowOptions::borderless` (bare) or `App::titlebar` (custom titlebar *with* OS resize edges, Aero Snap, system menu; Rune draws caption buttons or `controls(false)`) [R1] | Yes: `no-frame`, `resize-border-width` (winit only), `WindowMoveArea` [S1] | Yes: `Settings::decorations: false` [I1]; drag/resize via window tasks | Yes: `with_decorations(false)` [E1] | Yes: `decorations: false` [T1] |
| macOS transparent titlebar | Yes: `Chrome { full_size_content, traffic_lights: Some((x,y)), drag_regions }`; full-size is the **default** [R2] | Hook: `with_winit_window_attributes_hook` + winit macOS attrs [S2] | Yes: `platform_specific.titlebar_transparent`, `fullsize_content_view`, `title_hidden` [I1] | Yes: `with_fullsize_content_view`, `with_titlebar_shown`, `with_title_shown` [E1] | Yes: `titleBarStyle: Transparent / Overlay`, `hiddenTitle` [T1] |
| OS file/folder drop into window | Yes: per-element `El::on_drop_files(&[PathBuf])`, `accepts_drag`, hover state; macOS/Windows/Wayland/X11; `examples/drop-files` [R3] | Hook on winit: `DropArea` accepts external drops only "on platforms that support it" — native DnD is implemented in the **Qt** backend; winit backend needs `on_winit_window_event` for `DroppedFile` [S3] | Yes: `window::Event::FileHovered/FileDropped` (window-level, one path per event) [I2] | Yes: `RawInput::dropped_files` / `hovered_files` (window-level) [E2] | Yes: `DragDropEvent` (Enter/Over/Drop with paths); `dragDropEnabled` [T1] |
| Native folder picker | Yes: `Tx::open_folder` / `FileDialogs::open_folder` (feature `native-file-dialog`, wraps `rfd` 0.17); headless-scriptable for tests [R4] | Hook: `rfd` [X1] | Hook: `rfd` (open issue #1002 for built-in) [X1] | Hook: `rfd` [X1] | Yes: `tauri-plugin-dialog` |
| Always-on-top (toggle at runtime) | Yes: `WindowOptions::always_on_top`, `WindowHandle::set_always_on_top` [R1] | Yes: `always-on-top` property (bindable) [S1] | Yes: `Level::AlwaysOnTop` + `window::set_level` [I1] | Yes: `with_always_on_top` / `ViewportCommand::WindowLevel` [E1] | Yes: `alwaysOnTop` / `set_always_on_top` [T1] |
| Virtualised list, 10k+ Tracks | Yes: `El::virtual_rows` (builds only visible rows, skips `view` on pure scroll); rune-kit `Table` (sticky resizable/reorderable headers, sorting, 100k+ rows) and `SortableList` (keyboard reorder — fits the Queue) [R5] | Yes: `ListView` instantiates only visible items; `StandardTableView` [S4]. Open issue: `accessibility` feature has big perf impact on big ListView (#3867, open since 2023) | **No** virtual list widget in `widget/src` on master; a forked `List` exists (pop-os/iced, referenced in iced#3429). Hand-roll with `Scrollable::on_scroll` | Yes: `ScrollArea::show_rows` (uniform row height) / `show_viewport` [E3]; table via `egui_extras::TableBuilder` | Via JS (e.g. a virtual-list library); DOM handles it well |
| Keyboard | Yes: 13-step documented routing (capture, key layers, preview/bubble, default button, focus navigation, viewport paging) + global shortcuts + native menus with key equivalents [R6] | Yes: `FocusScope`, key bindings (logical keys) [S5] | Yes: `keyboard` subscriptions; focus model limited | Yes: `InputState::key_pressed`, `Modifiers`, `KeyboardShortcut` | Yes: DOM + `global-shortcut` plugin |
| Theming (5 colour themes) | Yes: `tok::Theme`, `Theme::from_json`, rune-kit `Kit` semantic tokens; spring-animated colour transitions in OKLab; native `ColorScheme` [R7] | Yes: built-in styles (fluent/cupertino/material/cosmic) + `global` palette properties | Yes: `Theme::custom(palette)` | Yes: `Visuals` / `Style` | Yes: CSS |
| Accessibility | Yes: AccessKit on by default; VoiceOver, Narrator/NVDA; Rune ships **patched** `accesskit_macos/windows` (headings, scroll areas, table cells) [R8] | Yes: AccessKit (`accessibility` feature) [S6] | **No** upstream (AccessKit PR #3281 closed unmerged 2026-03-14; drafts #1849, #3111 still open) [I3] | Yes: AccessKit in eframe default features [E4] | Yes: the browser engine's a11y tree |
| Licence | MIT (Chromium cursor bitmaps BSD-3; optional KaTeX fonts OFL) [R9] | GPLv3 **or** Royalty-free 2.0 (must show `AboutSlint` widget or put a "Made with Slint" badge on the download page; not for embedded) **or** commercial [S7] | MIT | MIT OR Apache-2.0 | Apache-2.0 OR MIT |
| Release binary (macOS arm64, stripped) | **28.1 MiB measured** (default release); 19.1 MiB measured with fat LTO + `opt-level="s"` | 13.2 MiB, *reported* (third-party, todo app) [B1] | 8.5 MiB, *reported* [B1] | **10.9 MiB measured** (6.8 MiB size-tuned); 10.5 MiB *reported* for 0.35 [B1] | 6.4 MiB *reported* [B1] (plus system WebView) |
| Maturity | Pre-release; created 2026-10-22; ~3,300 issues+PRs in 6 weeks; no tagged releases; `dev` never rewritten | 1.x semver since 2023; 1.19.1 on 2026-11-24; commercial backer (SixtyFPS) | 0.x; last release 0.14.0 on 2025-12-07; master is 0.15-dev | 0.x; 0.38.0 on 2026-12-01, ~6-weekly breaking releases | 2.x stable; 2.13.0 on 2026-11-28 |

## Rune in detail

### What fits Rejive unusually well

- **Window chrome per platform** is exactly the shape the map anticipates ("borderless made sense on
  2010-era Windows but may not suit macOS"). `Chrome::DEFAULT` is
  `full_size_content: true` on macOS — content under a transparent, title-less titlebar with
  the traffic lights kept, positionable via `traffic_lights`, and `drag_regions` to make only
  `.window_drag()` areas move the window [R2]. On Windows, `App::titlebar(Titlebar::new(h))`
  gives a custom-drawn titlebar while keeping OS resize edges, Aero Snap and the system menu;
  plain `borderless: true` deliberately has **no** resize edges [R1]. This is the right
  distinction for a modern take on the legacy borderless window.
- **Drop targets are per element**, not per window: `El::on_drop_files`, `El::accepts_drag`,
  `El::on_drop_hover` — so "drop on Queue" vs. "drop on Library folder list" is trivial [R3].
  `App::on_open_files` also handles macOS "Open With…" / Finder double-click.
- **Lists**: `virtual_rows` + `memo` is designed for chat-scale lists; rune-kit `Table`
  advertises sorting, resizable/reorderable sticky headers and 100k+ rows; `SortableList` gives
  drag- and keyboard-reorderable rows with edge auto-scroll [R5]. That is most of the Library
  and Queue UI off the shelf.
- **Headless testing**: every app can render to PNG, dump its element + accessibility tree, and
  be driven by `App::headless_runtime` in `cargo test`; file dialogs have scripted fixtures [R4].
  This fits the TDD/agent workflow the map implies.
- **Extras Rejive may want later**: tray icon, global shortcuts (media keys fallback),
  `Live<f32>` for a 60–120 Hz progress/seek bar without re-running `view`, `Pixels` for a
  waveform or visualiser, `single_instance`, native menus [R10].

### What it costs

- **Binary size** — ~3× egui's (see Binary size below), largely fixed cost from the GPU/text core;
  feature trimming saves only ~1.2 MiB.
- **Dependency mechanics.** Consumers must copy Rune's `[patch.crates-io]` block (winit,
  sctk-adwaita, parley_engine, wgpu-hal, naga, accesskit_windows, accesskit_macos,
  accesskit_atspi_common, accesskit_unix) into the workspace root at the *same* rev; Cargo does
  not inherit patches from a dependency, and every Rune line must share one URL + rev or Cargo
  builds two Rune copies or silently skips patches [R11]. Rune provides
  `scripts/check_rune_pins.py` and `rune check` to verify. This also means **any other crate in
  Rejive that depends on winit/wgpu/naga/accesskit gets Rune's patched copy** — fine as long as
  versions line up.
- **No stability contract.** "Rune has no releases yet; consumers pin `dev` revs." The CHANGELOG
  only lists changes that move output without a code change (~8,000 lines in six weeks); API
  renames happen (e.g. `ShapeGradient` rename, #3241) [R12]. Bumping is a deliberate chore, not a
  `cargo update`.
- **Governance.** "We don't take pull requests" — issues only, which the maintainers' agents
  turn around. Two human contributors account for ~3,800 of ~4,100 commits (GitHub contributors
  API). Bus factor and direction are Anomaly's (the opencode company); Rune exists to power
  their apps (`themes/opencode`, `rune-kit` mirrors `@opencode/ui`).
- **Windows is tested less than macOS/Linux.** CI runs a Windows *compile* check per PR
  (`check.yml`) but Windows (and macOS) *tests* run on a 6-hourly schedule
  (`linux-windows-tests.yml`, `macos-tests.yml`). Open Windows issues today include
  CPU-first→GPU handover flicker (#3300) and live-resize smoothness. Expect to find and report
  Windows bugs.
- **Toolchain**: Rune's repo pins Rust 1.99.1 (`rust-toolchain.toml`), edition 2024.
- **Default features pull `symphonia 0.5.5`** (via `rune-media`'s `ogg-audio`), while the audio
  research recommends Symphonia 0.6 — disable `ogg-audio` (or default features) to avoid two
  Symphonia versions in the tree [R13].

## Comparators — the deciding points only

- **Slint.** Most mature retained-mode toolkit here (1.x semver, declarative `.slint` DSL with
  LSP/live preview, `ListView`/`StandardTableView` virtualised, AccessKit). Gaps for Rejive: OS
  file drops on the winit backend require intercepting raw winit events (`on_winit_window_event`)
  — the `DropArea` + `data-transfer` path is native only on the Qt backend, which isn't portable
  [S3]; macOS titlebar styling needs the winit attributes hook [S2]; no built-in folder dialog.
  Licence: the free proprietary option (Royalty-free 2.0) requires an `AboutSlint` widget in an
  About screen *or* a "Made with Slint" badge on the download page [S7]; GPLv3 is fine if Rejive
  is open source. Largest stripped binary in the third-party benchmark (13.2 MiB) [B1].
- **Iced.** Elm architecture, MIT, good custom window settings and window-level file drop events.
  But: **no accessibility upstream** (the most complete AccessKit PR, #3281, was closed unmerged
  on 2026-03-14; earlier drafts #1849 and #3111 are still open) [I3], **no virtualised list on master**, and the last release (0.14.0) is from
  2025-12-07 — tracking master means git-pinning anyway, removing Iced's maturity advantage over
  Rune.
- **egui.** Immediate mode; trivially simple state model; every window capability Rejive needs
  through `ViewportBuilder` [E1]; drops via `RawInput` [E2]; `ScrollArea::show_rows` handles 10k+
  uniform rows [E3]; AccessKit on by default [E4]. Weaknesses: look is "tool-like" unless heavily
  styled; custom titlebars are hand-built (egui's `custom_window_frame` example); repaints on
  input (fine at idle, but a playing progress bar means continuous repaints unless throttled
  with `request_repaint_after`); breaking 0.x releases roughly every 6 weeks — but they are
  *releases* on crates.io, not git revs.
- **Tauri.** Everything is available (decorations, `titleBarStyle`, always-on-top, drag-drop
  events, dialog plugin) [T1] and HTML/CSS makes 5 themes and accessibility easy. But the UI is
  a webview: on Windows it needs the **WebView2 runtime**; Tauri's install modes are all
  installer-based (bootstrapper or ~127–180 MB offline/fixed runtime) [T2], which collides with
  "portable, no installer" (Windows 11 ships WebView2; Windows 10 usually has it via Edge, but
  it's not guaranteed). It also splits the app into Rust + JS. Smallest reported binary, but the
  smallest *footprint* claim is misleading because the engine lives in the OS.

## Binary size

### Measured (this Mac, 2026-12-02)

Built on an Apple M1 (8 cores), macOS 27.2.1, rustc 1.99.1 (Rune's pinned toolchain), into a
throwaway directory. Both apps are "hello world" equivalents: Rune's own `examples/hello`
(a label and a spring-animated switch) and an eframe app with a heading and a checkbox.
Rune was built as an external consumer would build it: a separate crate with Rune's nine-crate
`[patch.crates-io]` block (path deps to the `edb36c6` checkout instead of git URLs, to avoid
re-fetching the 200 MB repo; same source). All sizes are macOS arm64 executables, `strip = true`,
and link only system frameworks (no bundled dylibs). The binaries were built, not launched.

| Build | Rune (`edb36c6`) | egui/eframe 0.38.0 |
|---|---:|---:|
| `--release` (defaults: opt 3, no LTO, `strip = true`), default features | **28.14 MiB** (29,512,864 B) | **10.88 MiB** (11,414,608 B) |
| `--release`, Rune trimmed to what Rejive needs¹ | 26.93 MiB (28,247,168 B) | — |
| size profile: `lto = "fat"`, `codegen-units = 1`, `opt-level = "s"`, strip | **19.13 MiB** (20,069,168 B) (trimmed features) | **6.76 MiB** (7,092,992 B) |
| Clean release build time (incl. crate downloads) | 161 s (default features); 208 s for the size profile | ~73 s |
| Unique packages in the normal dependency tree | 274 (trimmed) | 234 |

¹ `default-features = false` with `accessibility`, `embedded-fonts`, `metal-backend`, `png`,
`svg`, `native-file-dialog`; `rune-media` without `ogg-audio`/`web-video`. Dropping
`hunspell`, `dbus`, `x11`, Ogg audio and web video saves only ~1.2 MiB, so the bulk is the
core (wgpu + naga + Metal path, Parley/ICU text, precompiled shaders, AccessKit, embedded Inter
≈1.25 MB per Rune's Cargo.toml).

**Read**: Rune's floor is roughly **3× egui's** (~19 MiB vs ~7 MiB with size tuning; ~28 vs ~11
MiB at defaults). For a portable single-file player that's still small next to Electron-class
apps, and binary size is a preference not a constraint (`map.md`), but it is the one criterion
where Rune is clearly worst among the native options. Windows sizes were not measured.

### Reported (third party)

[B1] GoldStrikeArch, *rust-gui-desktop-ecosystem-state*, `report/10-empirical-results.md`
(run 2026-07-07; Apple M4 Pro, macOS 26.5.2, rustc 1.96.1; identical "Tasks" todo app per
framework; release defaults, `strip -Sx`). Stripped: iced 0.14.0 **8.5 MiB**, egui 0.35.0
**10.5 MiB**, Slint 1.17.1 **13.2 MiB**, Tauri 2.11.5 **6.4 MiB** (+ system WebView). This is an
AI-assisted study; numbers are disclosed and reproducible (`measure.sh`) but not independently
validated. Rune is not in it (it predates Rune).

## Open questions for the user

1. **Accept a git-pinned, pre-release toolkit?** Rune covers every requirement today but has no
   semver and a patched dependency set. Is "pin a rev, bump deliberately, report bugs as issues
   (no PRs accepted)" acceptable for a hobby/personal app's lifetime?
2. **Windows as a first-class target with Rune.** Windows tests run on a schedule, not per PR.
   Willing to be an early Windows reporter? If Windows polish is critical for v1, consider a
   short spike (borderless/custom titlebar + drop + 10k-row Table on a Windows box) before
   committing.
3. **Open source or not?** Only matters if Slint is chosen (GPLv3 vs Royalty-free attribution).
4. **Fallback trigger.** Agree up front what would make you switch to egui (e.g. a blocking
   Windows bug unfixed for N weeks), and keep the UI behind a thin seam so that switch is cheap.
5. **Is ~19–28 MiB acceptable** for the portable executable (vs. ~7–11 MiB with egui)?
6. **Windows custom titlebar shape**: Rune-drawn caption buttons via `App::titlebar` (snap +
   resize edges) vs. fully bare `borderless` like the legacy app (no OS resize edges). This feeds
   ticket 08 (main window shape).

## Sources

Rune (github.com/anomalyco/rune, `dev` @ `edb36c63ff4b94e7f48081e252a83acafb4557e6`)
- [R1] `crates/rune/src/window/spec/options.rs` (`WindowOptions::{borderless, always_on_top, resizable}` docs); `crates/rune/src/app/options.rs` (`App::titlebar`, `App::chrome`); `crates/rune/src/window/handle.rs` (`set_always_on_top`)
- [R2] `crates/rune/src/tooling.rs` (`struct Chrome`, `Chrome::DEFAULT`)
- [R3] `crates/rune/src/el/drop.rs` (`El::on_drop_files`); `crates/rune/README.md` §Windows, trays…; `examples/README.md` (`drop-files`)
- [R4] `crates/rune/src/file_dialog.rs` (`FileDialogKind::Folder`, `open_folder`, scripted fixtures); `crates/rune/Cargo.toml` (`native-file-dialog = ["dep:rfd", …]`, `rfd 0.17`)
- [R5] `crates/rune/src/el/virtual_rows.rs`; `crates/rune/README.md` §Large lists; `crates/rune-kit/README.md` (Tree and Table; SortableList #3210)
- [R6] `crates/rune/README.md` §Key routing
- [R7] `crates/rune/README.md` §Motion; `crates/rune-kit/README.md` (Kit tokens, `Theme::from_json`)
- [R8] `crates/rune/README.md` §Accessibility; root `Cargo.toml` `[patch.crates-io]` comments
- [R9] `LICENSE`, `THIRD_PARTY_NOTICES.md`
- [R10] `crates/rune/README.md` §Windows, trays, overlays, and media; §Core model (`Live<T>`)
- [R11] `README.md` §Add it; `crates/rune/README.md` §Depending on Rune / Bumping Rune
- [R12] `CHANGELOG.md` header; issue/PR list via GitHub API; `.github/workflows/*.yml`
- [R13] `crates/rune-media/Cargo.toml` (`ogg-audio = ["dep:symphonia", …]`, `symphonia 0.5.5`); `crates/rune/Cargo.toml` default features

Slint (github.com/slint-ui/slint, master, 2026-12-02)
- [S1] `internal/compiler/builtin_elements.rs` (`Window`: `always-on-top`, `no-frame`, `resize-border-width`; `WindowMoveArea`)
- [S2] `internal/backends/selector/api.rs` (`with_winit_window_attributes_hook`)
- [S3] `docs/astro/src/content/docs/guide/development/drag-and-drop.mdx`; `internal/backends/qt/qt_window.rs` (`dragEnterEvent`/`dropEvent`); `internal/backends/winit/lib.rs` (`WinitWindowAccessor::on_winit_window_event`); no `DroppedFile` handling in `internal/backends/winit`; CHANGELOG 1.18.0 "Qt: Added native drag-and-drop"
- [S4] `docs/astro/src/content/docs/reference/std-widgets/views/listview.mdx`; issue #3867
- [S5] `docs/astro/src/content/docs/reference/property-types/other-types.mdx` (keys)
- [S6] `internal/backends/winit/Cargo.toml` (`accessibility = ["dep:accesskit", …]`)
- [S7] `LICENSE.md`; `LICENSES/LicenseRef-Slint-Royalty-free-2.0.md` §(a)/(b)

Iced (github.com/iced-rs/iced, master 0.15.0-dev, 2026-12-01)
- [I1] `core/src/window/settings.rs` (`decorations`, `transparent`, `level`); `core/src/window/settings/macos.rs` (`title_hidden`, `titlebar_transparent`, `fullsize_content_view`)
- [I2] `core/src/window/event.rs` (`FileHovered`, `FileDropped`)
- [I3] PR #3281 (closed 2026-03-14, not merged); draft PRs #1849, #3111 (open); `runtime/src/window.rs` (`drag`, `drag_resize`, `set_level`); no `accesskit` in any manifest; `widget/src/` listing (no list/virtual widget)

egui (github.com/emilk/egui, 0.38.0)
- [E1] `crates/egui/src/viewport.rs` (`with_decorations`, `with_transparent`, `with_fullsize_content_view`, `with_titlebar_shown`, `with_window_level`, `with_always_on_top`, `with_drag_and_drop`)
- [E2] `crates/egui/src/data/input/raw_input.rs` (`hovered_files`, `dropped_files`)
- [E3] `crates/egui/src/containers/scroll_area.rs` (`show_rows`, `show_viewport`)
- [E4] `crates/eframe/Cargo.toml` (default features include `accesskit`); root `Cargo.toml` (`license = "MIT OR Apache-2.0"`)

Tauri (github.com/tauri-apps/tauri, 2.13.0)
- [T1] `crates/tauri-utils/src/config.rs` (`decorations`, `always_on_top`, `transparent`, `title_bar_style`, `hidden_title`, `drag_drop_enabled`); `crates/tauri-utils/src/lib.rs` (`TitleBarStyle`); `crates/tauri-runtime/src/window.rs` (`DragDropEvent`)
- [T2] `crates/tauri-utils/src/config.rs` (`WebviewInstallMode`: bootstrapper, ~127 MB offline installer, ~180 MB fixed runtime)

Other
- [X1] `rfd` (github.com/PolyMeilex/rfd, MIT): `FileDialog::pick_folder` / `pick_folders`, sync and async
- Measured sizes: throwaway crates built in a session scratchpad (not committed). Rune app = `examples/hello/src/main.rs` minus tests; egui app = 20-line `eframe::run_native` with a heading + checkbox; toolchain installed into the scratchpad, not system-wide.
- [B1] github.com/GoldStrikeArch/rust-gui-desktop-ecosystem-state — `report/10-empirical-results.md`, `measurements/results-iter1.csv` (cited via Rune's own `research/09-agent-native-and-perf-targets.md`)
