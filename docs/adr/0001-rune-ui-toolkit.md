---
status: accepted
---

# Rune as the UI toolkit, behind a core crate

Rejive v2 uses Rune (github.com/anomalyco/rune), a pre-release, GPU-rendered Rust UI toolkit pinned to a single git revision, even though egui would build roughly 12 MiB smaller. Rune is the only toolkit we evaluated that has everything Rejive needs built in: per-platform window chrome, file drop onto elements, a virtualised table and a reorderable list, screen-reader support, and headless rendering that lets an agent check its own UI work. To limit the risk of depending on a young toolkit, everything except the UI (playback, Library, Queue, Playlists, saved state) lives in a core crate with no Rune dependency. We switch to egui if a bug that blocks a v1 feature stays unfixed for about 4 weeks after we report it, or if Rune stalls or changes its licence. The decision depends on the Windows Rune spike passing.

## Considered options

- **egui:** the fallback. It's small and stable, but the titlebar, table and folder picker would have to be built by hand.
- **Slint:** dropping files from Finder or Explorer only works natively on its Qt backend, and closed-source apps must show a Slint credit to avoid GPLv3.
- **Iced:** no screen-reader support or virtualised list upstream.
- **Tauri:** the UI is a webview, which needs the WebView2 runtime and an installer on Windows.

Details are in Commit to a UI toolkit (https://github.com/padgettrowell/Rejive-v2/issues/11) and UI toolkit evaluation (https://github.com/padgettrowell/Rejive-v2/issues/2).
