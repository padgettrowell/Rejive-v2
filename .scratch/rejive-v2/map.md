# Rejive v2

Label: wayfinder:map

## Destination

A settled v1 spec for Rejive in Rust (Windows + macOS): UI toolkit, audio stack, Library model, persistence, per-platform v1 feature set, and packaging — written down so implementation can begin with nothing left to decide. The legacy C# app (`legacy/`, github.com/padgettrowell/Rejive) is a feature reference, not a parity target.

## Notes

- Domain language lives in `GLOSSARY.md`. Note the rename: the legacy "Playlist" is the **Queue**; a **Playlist** is now a named, saved list in the **Library**.
- Rune (github.com/anomalyco/rune) is the preferred UI toolkit, not a fixed one.
- Binary size is a preference to weigh in trade-offs, not a hard constraint. Portable (no installer) is a strong preference.
- "Player, not manager" has been relaxed: a lightweight Library is in, to avoid rescanning the disk every time.
- Features may differ per platform, e.g. borderless made sense on 2010-era Windows but may not suit macOS.
- Audio quality matters: the user wants to understand bit-perfect playback and whether it's achievable.
- Every grilling session also uses the domain-modeling skill. Research tickets use the research skill, writing findings to a `research/<name>` branch.
- Tracker: local markdown under `.scratch/rejive-v2/`; to move to a GitHub "Rejive v2" repo later.

## Decisions so far

- Library is built from user-chosen music folders; dropped files join the Queue only (see `GLOSSARY.md`).

## Not yet specified

- Packaging & distribution: macOS signing/notarisation, Windows SmartScreen, installer vs portable.
- Crate/workspace structure and testing strategy.
- Theming in the new UI.
- Cover art sources beyond `folder.jpg` / `cover.jpg` (embedded art? online?).
- Wishlist: waveform seek bar, visualisation.

## Out of scope

- Linux and mobile targets.
- Streaming services.
- Tag editing.
