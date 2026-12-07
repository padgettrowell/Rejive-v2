# Rejive v1 spec

**Status: ready for sign-off.** This is what to build for Rejive v1 on Windows and macOS. Terms in capitals (Track, Queue, Library folder, Bit-perfect mode…) are defined in [`GLOSSARY.md`](../GLOSSARY.md) and aren't redefined here.

How to read this document:

- Each section says **what** to build. The **why** lives in the linked ticket on the [Rejive v2 map](https://github.com/padgettrowell/Rejive-v2/issues/1), or in an ADR under [`docs/adr/`](adr/).
- **Open:** marks something not yet decided, with the ticket that will decide it. Don't build past an `Open:` callout by guessing.
- **Changing it:** a decision is revisited through a new ticket or ADR, and this file is edited in the same change. Closed tickets are never reopened. ([Writing the spec itself](https://github.com/padgettrowell/Rejive-v2/issues/20))
- The legacy C# app in `legacy/` is a feature reference, not a parity target.

## Contents

1. [Product](#1-product)
2. [Architecture](#2-architecture)
3. [Playback](#3-playback)
4. [Library](#4-library)
5. [Persistence](#5-persistence)
6. [User interface](#6-user-interface)
7. [Platform integration](#7-platform-integration)
8. [Feature matrix](#8-feature-matrix)
9. [Dependencies and toolchain](#9-dependencies-and-toolchain)
10. [Testing and CI](#10-testing-and-ci)
11. [Packaging and distribution](#11-packaging-and-distribution)
12. [Risks and switch triggers](#12-risks-and-switch-triggers)
13. [Later and out of scope](#13-later-and-out-of-scope)
14. [Open items](#14-open-items)

---

## 1. Product

A minimal desktop music player for Windows and macOS, written in Rust. A lightweight Library finds music, and a Queue plays it.

- **Platforms:** Windows x64 and macOS arm64. Linux and mobile are out of scope.
- **Design target:** about 9,000 FLAC Tracks (208 GB) on a NAS. The hard cases are network latency and the NAS being Unreachable, not the number of Tracks. ([Library model](https://github.com/padgettrowell/Rejive-v2/issues/6))
- **Preferences used to weigh trade-offs:** portable (no installer) is a strong preference. Small binary size is a preference, not a hard constraint. Audio must be verifiably exact when the user asks for it.

---

## 2. Architecture

### 2.1 Crates

A Cargo workspace of five crates. ([Workspace and testing strategy](https://github.com/padgettrowell/Rejive-v2/issues/18), [ADR 0001](adr/0001-rune-ui-toolkit.md))

| Crate | Holds | Depends on |
|---|---|---|
| `rejive-core` | The domain: Queue, Playlists, Library model, Player state. It also defines the interfaces the other crates implement: `AudioOutput`, storage, `MediaSession`. Plain Rust with no I/O crates. | nothing in the workspace |
| `rejive-audio` | The player engine: Symphonia decoding, cpal output, rubato resampling, and the macOS Bit-perfect output stage (later the Windows `wasapi` one). | `rejive-core` |
| `rejive-library` | Library folder scanning, lofty tag reading, cover art, thumbnail cache and SQLite persistence. | `rejive-core` |
| `rejive-media` | souvlaki behind `MediaSession`. | `rejive-core` |
| `rejive` | The Rune binary. Kept thin: it wires the other crates together and draws the UI. | all of the above, Rune |

```mermaid
graph TD
  rejive["rejive (Rune binary)"] --> core["rejive-core"]
  rejive --> audio["rejive-audio"]
  rejive --> library["rejive-library"]
  rejive --> media["rejive-media"]
  audio --> core
  library --> core
  media --> core
  audio -.-> sym["Symphonia · cpal · rubato · coreaudio-rs"]
  library -.-> lib["lofty · rusqlite"]
  media -.-> souv["souvlaki"]
  rejive -.-> rune["Rune (pinned rev)"]
```

Rules:

- Only `rejive` depends on Rune. Switching to egui must touch only that crate. ([Commit to a UI toolkit](https://github.com/padgettrowell/Rejive-v2/issues/11))
- `rejive-core` has no dependency on any I/O crate. Anything that touches a device, the disk or the OS sits behind an interface defined in `rejive-core`.
- The engine's output stage is the `AudioOutput` interface, so Normal mode, macOS Bit-perfect mode and the later Windows exclusive-mode path are interchangeable implementations. ([Playback quality policy](https://github.com/padgettrowell/Rejive-v2/issues/10))

### 2.2 Data flow

What flows between the parts:

```mermaid
graph LR
  UI["rejive UI"] -- "commands: play, pause, seek, next, enqueue…" --> Core["rejive-core<br/>Queue · Player state · Playlists"]
  Core -- "state changes" --> UI
  Core -- "Track to play, transport" --> Audio["rejive-audio engine"]
  Audio -- "position, Track ended, Signal path, errors" --> Core
  Core -- "Now Playing details, play state" --> Media["rejive-media"]
  Media -- "OS media commands" --> Core
  UI -- "browse, search, Rescan" --> Library["rejive-library"]
  Library -- "results, Rescan progress, Unreachable" --> UI
  Core -- "every change" --> DB[("SQLite")]
  Library -- "Rescan batches" --> DB
```

- `rejive-core` is the one owner of Queue, Player and Playlist state. The UI, media session and engine all send commands to it and react to its state changes. None of them change state directly.
- OS media commands go through the same command path as UI clicks, so both behave the same.
- The engine reports position, end of Track, the Signal path and errors back to the core. The core decides what plays next (Random, skipping Missing Tracks).
- Library browsing and search are read-only and don't go through the core. Anything that changes the Queue or a Playlist (enqueue, add to Playlist) does.
- Every state change is saved as it happens (see [5.4](#54-writes)).

### 2.3 Threads

([Engine threading and data flow](https://github.com/padgettrowell/Rejive-v2/issues/23))

Plain `std::thread` with `crossbeam-channel`. No async runtime.

| Thread | Owns / does |
|---|---|
| UI (Rune main loop) | Its own copy of the state, for drawing. Reads the play position directly. Sends commands to the core. |
| Core | The `rejive-core` state machine (Queue, Player, Playlists). One inbound channel, so every event is handled in the order it arrived. |
| Engine | Decodes, resamples and fills a ring of about 2 s (`rtrb`). Opens and primes the next Track. Reopens the output on device or rate changes. |
| cpal callback (real time) | Pops from the ring, applies software volume in Normal mode, and counts frames played in an atomic. |
| SQLite writer | Owns the write connection (WAL mode). Saves each change from the core and Rescan's batches. |
| SQLite reader | Owns a read-only connection. Answers Library browse and search queries from the UI. |
| Rescan | Walks the Library folders. Sends batches to the writer and tells the UI to re-query after each committed batch. |
| Library I/O | Cover art and thumbnails. |
| Media | Owns souvlaki's `MediaControls`. Keeps only the latest Now Playing update. |
| IPC listener | Single instance: turns a second launch's paths into an Enqueue message. |

**Core and UI**

- `rejive-core` stays thread-free: a synchronous `handle(message)` that updates state and calls the interfaces it owns. The `rejive` binary creates the threads and channels; each adapter crate hides its worker thread behind its interface. Core tests drive `handle` directly.
- State changes go out through a `StateSink` interface defined in `rejive-core`, one typed change per area (Player, Queue, Playlists, Signal path, errors). The binary implements it with Rune's `AppHandle::update_if`. The Queue travels as a shared `Arc` list with a version number, which feeds `virtual_rows_version`.
- The UI reads the callback's frame counter in Rune's `poll` and asks to be woken again in about 100 ms (`Tx::wake_after`) while playing. It isn't woken while paused. The engine reports a coarse position to the core about once a second, for the 5-second save and Previous's 5-second rule.
- The core never waits for a write. A failed write is reported back as an error.
- Library browse and search go from the UI straight to the reader thread (search debounced with Rune's `Latest`), and results come back through `AppHandle`.

**The cpal callback** never allocates, locks, logs, does I/O or sends on a channel. If the ring is empty it outputs silence and counts an underrun.

**Gapless playback (Normal mode)**

- The core tells the engine the next Track whenever the Current Track or the Queue changes. With Random on, the core picks the next Track at that point.
- The engine opens and primes the next Track about 15 s before the current one ends, then carries straight on into the same ring.
- The engine records the frame where each Track starts. When the callback's counter passes it, the engine tells the core the Track has changed, so the UI switches when the new Track is *heard*, not when it's decoded.
- An edit that changes the next Track once that Track is already in the ring (the last ~2 s) is too late; the old next Track plays.

**Seek and rate changes**

- Seek, Next and Previous mark the ring's write position. The callback discards everything before the mark unheard, and the engine refills from the new position. The play clock counts from the mark, so it shows the new position at once.
- Bit-perfect mode, at a Track boundary with a different rate: the engine waits for the ring to drain, closes the stream, reopens at the new rate and carries on.
- cpal's error callback and an OS device-change listener (a CoreAudio property listener on macOS, `IMMNotificationClient` on Windows) only post a message to the engine, which reopens the output (see [3.2](#32-normal-mode-default)).

**Disk and network shares**

- The UI, core and callback threads never touch the filesystem: no open, stat or read, including cover art.
- The engine opens Tracks through a helper with a timeout of about **5 s**. On timeout it reports the Track's Library folder as **Unreachable** (the "can't reach" message) and stops rather than skipping onwards.
- Cover-art reads and Rescan have no timeout. They just report late.

**Media session:** `MediaControls` is created on the UI thread in `on_window` (Windows needs the window handle), then moved to the media thread. On Windows, souvlaki's `set_metadata` with a `file://` cover waits on the cover-art load with no timeout (souvlaki #39), so it must never run on the UI thread. OS button presses go straight to the core's channel.

**Quit**

1. A quit goes to the core as a message.
2. The core saves the final position and stops the engine.
3. The engine restores the device's original rate and releases hog mode if Bit-perfect mode held it.
4. The writer finishes every queued write and closes the database.
5. The process exits.

Rescan is cancelled at its next file. The batches it has already saved are kept.

**Panics:** `panic = "abort"` after logging. State is saved as it changes, so the app is never left running with a dead engine or writer.

---

## 3. Playback

### 3.1 Engine and formats

- Decode with **Symphonia 0.6.1**, output with **cpal 0.18.2**, through a small player engine of our own. Don't use rodio. ([Audio stack](https://github.com/padgettrowell/Rejive-v2/issues/3))
- Resample with **rubato 5.1**, and only when the device's rate differs from the Track's.
- Keep decoded samples in their native integer format (S16, S24) until the output stage. Never apply gain to samples in Bit-perfect mode.
- **v1 formats:** MP3, FLAC, WAV, AIFF, M4A (AAC and ALAC), Ogg Vorbis. Opus comes later. No HE-AAC, no WMA. ([v1 feature scope per platform](https://github.com/padgettrowell/Rejive-v2/issues/7))
- Gapless playback works for MP3, FLAC, Vorbis, WAV and AIFF in Symphonia. AAC and ALAC in M4A are not gapless in Symphonia 0.6 (Symphonia #544).

- M4A plays with a small gap between Tracks in v1. Rejive doesn't read the iTunes gapless tag (`iTunSMPB`) itself; it waits for Symphonia to support gapless M4A. ([Playback loose ends](https://github.com/padgettrowell/Rejive-v2/issues/24))

### 3.2 Normal mode (default)

([Playback quality policy](https://github.com/padgettrowell/Rejive-v2/issues/10))

- Shares the output device with other apps.
- Opens the stream at **the device's current rate** when playback starts (on macOS, whatever is set in Audio MIDI Setup; on Windows, the shared-mode mix format) and never changes it. Each Track is resampled to that rate with rubato, so playback is gapless across Tracks of different rates. ([Playback loose ends](https://github.com/padgettrowell/Rejive-v2/issues/24))
- If the device's rate or the output device changes during playback, reopen the stream at the new rate, resume at the same position, and update the Signal path.
- On macOS, open the cpal stream at that fixed rate on purpose. cpal changes the device's nominal rate to whatever rate the stream is opened at ([macOS audio spike](https://github.com/padgettrowell/Rejive-v2/issues/14)), so opening at each Track's rate would switch the device.
- Volume is a software gain in Rejive.

### 3.3 Bit-perfect mode

Opt-in, switched on in Settings. It ships on **macOS in v1** and on **Windows in v1.x**. ([Playback quality policy](https://github.com/padgettrowell/Rejive-v2/issues/10))

What it guarantees: the device receives exactly the samples in the file, at the file's rate. The UI promises "exactly what's in the file", never "sounds better". ([Bit-perfect playback](https://github.com/padgettrowell/Rejive-v2/issues/4))

Behaviour on both platforms:

- Reopen the device at each Track's sample rate. A rate change causes a gap, and sometimes a click. Tracks at the same rate play gaplessly.
- Volume uses the device's hardware volume where the OS offers it. Otherwise the volume slider is disabled. Software gain is never applied.
- No ReplayGain, crossfade or EQ in this mode.
- Other apps and system sounds are silent while Rejive holds the device.

**macOS implementation** (from [macOS audio spike](https://github.com/padgettrowell/Rejive-v2/issues/14)):

1. Pick a specific output device by enumerating cpal devices **before** taking hog mode, and keep that `Device` handle. Bit-perfect mode can't follow the system default output: while Rejive holds the device, the system default becomes device 0 and cpal's `default_output_device()` fails.
2. Take hog mode on that device with **coreaudio-rs 0.14** (`toggle_hog_mode`).
3. Open the cpal stream at the Track's sample rate. cpal sets the device's physical format and nominal rate itself.
4. Drive volume through the device's `VolumeScalar` / `VirtualMainVolume` properties, which stay readable and settable while hogged.
5. On leaving Bit-perfect mode or quitting: record the device's original nominal rate before step 3, put it back afterwards (cpal doesn't restore it), then release hog mode.

If hog mode turns out not to work with some device, fall back to matching the Track's rate without exclusive access.

Still to check during implementation, on a USB DAC (the spike only had float-only built-in speakers): whether cpal picks an integer physical format (16/24-bit) when the device offers one, and whether turning off mixing works while hogged.

**Windows implementation (v1.x):** a separate output stage using the `wasapi` crate's exclusive mode, or cpal 0.19 if it ships with exclusive mode first. It needs format negotiation (24-in-32, then packed 24, then 16-bit), a polling fallback for USB drivers that stutter in event mode, and handling for "device busy" and "exclusive mode not allowed". Estimated at 1–2 weeks. ([Bit-perfect playback](https://github.com/padgettrowell/Rejive-v2/issues/4)) In v1 on Windows, the Bit-perfect mode setting isn't shown.

### 3.4 Signal path

A line under the Player shows the Signal path for the Current Track. It replaces the legacy format info line. ([Playback quality policy](https://github.com/padgettrowell/Rejive-v2/issues/10)) Examples:

- `FLAC 24/96 → 96 kHz · bit-perfect`
- `MP3 320 → 48 kHz (resampled)`

### 3.5 Transport and Queue behaviour

([v1 feature scope per platform](https://github.com/padgettrowell/Rejive-v2/issues/7), [Library model](https://github.com/padgettrowell/Rejive-v2/issues/6))

- Play/Pause, Next, Previous, seek, volume.
- **Previous** restarts the Current Track if more than 5 seconds have played. Otherwise it goes to the previous Track. With Random on, "previous" means the Track played before this one: Previous goes back through what Random played.
- **Next** on the last Track, and the end of the Queue, stop playback back at the first Track.
- **Volume** follows a perceptual (cubic) curve: half-way on the slider is 0.5³ of full scale.
- **Shuffle** randomly reorders the Queue once. It never changes a Playlist.
- **Random** picks the next Track at random from the Queue, leaving its order untouched. It never picks the Current Track again unless it's the only one, and never stops on its own. It's a saved setting.
- A **Missing** Track in the Queue is skipped.
- Playing a Track whose Library folder is **Unreachable** shows a clear "can't reach" message instead of silently skipping.
- Launch never starts playback (see [5.5](#55-restored-at-launch)).

- No ReplayGain in v1. When it comes later, it's off in Bit-perfect mode and shown in the Signal path. ([Playback loose ends](https://github.com/padgettrowell/Rejive-v2/issues/24))

---

## 4. Library

([Library model](https://github.com/padgettrowell/Rejive-v2/issues/6))

### 4.1 Library folders

- The user adds one or more Library folders in Settings. Every Track beneath them belongs to the Library.
- Files or folders dropped onto the window, opened from the command line or through Open With only join the **Queue**, never the Library.
- No handling of duplicate copies (for example the same album in FLAC and MP3).
- One Library per computer. No syncing between machines.

### 4.2 What's recorded for each Track

- **File:** path, size, modified time.
- **Tags** (read with lofty 0.25.5): title, artist, album artist, album, track number, disc number, year, genre.
- **Audio:** duration, format, sample rate, bit depth, channels.
- Whether it has embedded art.
- No play counts, ratings or lyrics.

**Tracks without tags:** the title comes from the filename. Album and artist come from the parent and grandparent folders (`Artist/Album/track`), falling back to "Unknown".

### 4.3 Rescan

- Manual only. No Rescan at startup and no file watching.
- Runs in the background with progress shown, adds Tracks as it finds them, and never interrupts playback.
- Re-reads tags only for files whose size or modified time changed.
- Saves in batches, so progress survives a crash.
- A Track whose file has gone is removed from the Library.
- An **Unreachable** Library folder is skipped: its Tracks are kept, and the user is told.

### 4.4 Track identity

A Track is identified by its path. A moved or renamed file is a delete plus a new Track. A Track in the Queue or a Playlist whose file has gone shows as **Missing** and is skipped.

### 4.5 Browsing and search

- One search box matching title, artist and album. Search runs over Tracks held in memory. ([Persistence](https://github.com/padgettrowell/Rejive-v2/issues/8))
- Browse Artists → Albums → Tracks, with albums grouped by album artist.
- A Folders view comes later.

### 4.6 Cover art

- Embedded art first, then `folder.jpg`, `cover.jpg` or `front.jpg` in the Track's folder.
- Thumbnails are cached on disk in the OS cache folder (see [5.1](#51-location)).
- Nothing is fetched online.

### 4.7 Playlists

- Make one by saving the Queue as a Playlist, or by adding Library Tracks to one.
- A Playlist can hold Tracks from outside the Library.
- **Play** on a Playlist replaces the Queue with a copy of it. **Add** appends it to the Queue.
- Changes to the Queue never change a Playlist unless it's saved again.
- Playlists live only in that machine's database: no sharing across machines and no `.m3u8` import or export in v1. ([Playlists across machines](https://github.com/padgettrowell/Rejive-v2/issues/19))

---

## 5. Persistence

([Persistence](https://github.com/padgettrowell/Rejive-v2/issues/8))

### 5.1 Location

| | Database (`rejive.db`) | Thumbnail cache |
|---|---|---|
| Windows | `%APPDATA%\Rejive` | `%LOCALAPPDATA%\Rejive` |
| macOS | `~/Library/Application Support/Rejive` | `~/Library/Caches/Rejive` |
| Windows Portable mode | `Rejive-data\` beside the exe | `Rejive-data\` beside the exe |

- Portable mode is Windows only. It's on when a `Rejive-data` folder exists beside the exe, which the user creates. Rejive never creates it.
- Nothing is ever written inside the macOS `.app`, which would break its signature.

### 5.2 Storage

One SQLite database (rusqlite with SQLite built in) holds the Library (Library folders and Tracks), Playlists, the Queue and settings.

Queue and Playlist entries store the Track's **path**. They aren't foreign keys to Library Tracks. Each entry keeps cached tags, so it still reads properly when its file is outside the Library or its Library folder is Unreachable.

### 5.3 Schema (v1)

A starting point for migration 1. Column names may change during implementation as long as the rules in 5.2–5.7 hold.

**`library_folder`**

| Column | Type | Notes |
|---|---|---|
| `id` | INTEGER PK | |
| `path` | TEXT UNIQUE NOT NULL | |
| `added_at` | INTEGER | Unix seconds |

**`track`**: the Library. A migration may drop and rebuild this table (see 5.6).

| Column | Type | Notes |
|---|---|---|
| `id` | INTEGER PK | |
| `folder_id` | INTEGER NOT NULL → `library_folder.id` ON DELETE CASCADE | |
| `path` | TEXT UNIQUE NOT NULL | Track identity |
| `size` | INTEGER NOT NULL | |
| `mtime` | INTEGER NOT NULL | used by Rescan to skip unchanged files |
| `title`, `artist`, `album_artist`, `album`, `genre` | TEXT | after the untagged fallback in 4.2 |
| `track_no`, `disc_no`, `year` | INTEGER | nullable |
| `duration_ms` | INTEGER | |
| `format` | TEXT | e.g. `FLAC` |
| `sample_rate`, `bit_depth`, `channels` | INTEGER | |
| `has_embedded_art` | INTEGER (bool) | |

**`playlist`**

| Column | Type | Notes |
|---|---|---|
| `id` | INTEGER PK | |
| `name` | TEXT NOT NULL | |
| `created_at`, `updated_at` | INTEGER | |

**`playlist_entry`** and **`queue_entry`** have the same shape. `playlist_entry` adds `playlist_id` (→ `playlist.id` ON DELETE CASCADE) and its key is (`playlist_id`, `position`). `queue_entry` is keyed by `position` alone.

| Column | Type | Notes |
|---|---|---|
| `position` | INTEGER NOT NULL | order in the list |
| `path` | TEXT NOT NULL | not a foreign key |
| `title`, `artist`, `album` | TEXT | cached tags |
| `duration_ms` | INTEGER | cached |

**`setting`**: key/value rows (`key` TEXT PK, `value` TEXT). Holds:

- Player: Current Track (Queue position), playback position, volume, Random, always-on-top, Bit-perfect mode, output device.
- Window: position, size, visible panels, tabbed or stacked, splitter position.
- Appearance: accent colour.

### 5.4 Writes

- Save each change as it happens, in its own transaction. There's no save-on-exit step.
- Rescan saves in batches.
- Save the Current Track's playback position about every 5 seconds while playing, and on pause, stop and quit.

### 5.5 Restored at launch

- The Queue, and the Current Track at its last position, **paused**. Rejive never autoplays.
- Volume, Random, always-on-top, Bit-perfect mode.
- Window position and size, but only if the window would still be on a connected screen. Visible panels, arrangement and splitter position.
- **Not restored:** the last view and search. Rejive opens on the Queue.

### 5.6 Migrations

- The schema version is SQLite's `user_version`.
- Migrations are numbered, only move forward, are built into the binary, and run in one transaction at startup.
- Before migrating, copy the database to `rejive.db.bak-v<N>`, where N is the version being migrated from.
- A database written by a newer Rejive is refused, with an explanation.
- A migration may drop the `track` table and ask the user to Rescan. It must always carry Playlists, the Queue, settings and Library folders forward.

### 5.7 Corruption

A database that fails to open or fails `PRAGMA quick_check` is renamed to `rejive.db.corrupt-<timestamp>`. A fresh one is started, and the user is told once. Nothing is deleted automatically.

There's no import of the legacy `.profile`.

---

## 6. User interface

([Main window shape](https://github.com/padgettrowell/Rejive-v2/issues/9), prototype A2 on branch `prototype/main-window-shape`)

### 6.1 Main window

- One compact window, always one column. Resizable above a minimum of about **340×480**.
- **Player** at the top: cover art, title, artist and album, seek bar with elapsed and total time, Shuffle, Random, always-on-top, transport, volume.
- **Signal path** on its own line below the Player.
- **Panels** below that: the Queue and the Library. Each can be shown or hidden, arranged either:
  - **tabbed** (Queue | Library), or
  - **stacked** (Queue above Library, with a splitter, each down to its minimum height).
- With one panel hidden, the other fills the space. With both hidden, the window becomes a **mini player** that can't be resized.
- The Player is always visible.
- The window title is the Current Track, then " — Rejive".

### 6.2 Titlebar band

- A drag area with no label.
- On the right: the Queue, Library and tabbed/stacked toggles.
- **macOS:** native traffic lights on the left, transparent titlebar.
- **Windows:** a custom borderless titlebar drawn by Rune (`App::titlebar`) with Aero Snap and edge resize. Rune's caption buttons on the right, plus a Settings gear.
- No custom window snapping on either platform. ([v1 feature scope per platform](https://github.com/padgettrowell/Rejive-v2/issues/7))

### 6.3 Queue panel

- One line per row: title, the artist in muted text, and the time, truncated to fit. A Missing Track shows "Missing" in place of the time.
- Drag rows to reorder. Shift-click and Cmd/Ctrl-click select multiple rows. Delete (and Backspace on macOS) removes them.
- Empty: "Drop music here, or find it in the Library", with an Open Library button.

### 6.4 Library panel

- Search box, then **Playlists**, then **Artists**.
- Drill down Artists → Albums → Tracks with breadcrumbs. A Playlist opens like an album.
- Typing replaces the list with results grouped as Artists, Albums and Tracks. Clearing the search goes back.
- Rescan progress shows as a thin line under the Library tab.
- Empty: "Add a Library folder", with a button that opens Settings.

### 6.5 Getting music into the Queue

- On an album or Playlist: **Play** replaces the Queue with a copy and switches to the Queue tab. **Add** appends without switching.
- Double-clicking a Track, or pressing Enter on it, appends it.
- Dropping files or folders anywhere on the window appends them (folders recursively) and switches to the Queue tab.
- With nothing playing, the Player shows "Nothing playing".

### 6.6 Settings window

A separate window. Opened with Rejive › Settings… (Cmd+,) on macOS, and the gear or Ctrl+, on Windows. It holds:

- Library folders (add, remove) and Rescan.
- Bit-perfect mode (macOS only in v1) and the output device.
- Accent colour.

### 6.7 Keyboard shortcuts

Active only while Rejive's window has focus; there's no global keyboard hook, and media keys cover control from elsewhere. ([v1 feature scope per platform](https://github.com/padgettrowell/Rejive-v2/issues/7)) "Mod" is Cmd on macOS and Ctrl on Windows.

| Shortcut | Action |
|---|---|
| Space | Play/Pause |
| ← / → | Seek back / forward |
| Mod+← / Mod+→ | Previous / Next |
| Mod+A | Select all in the Queue |
| Delete (macOS also Backspace) | Remove selection from the Queue |
| Mod+F | Open the Library and focus search |
| Mod+1 / Mod+2 | Show or hide the Queue / Library |
| Mod+, | Settings |

On macOS, the panel toggles are also in a View menu.

### 6.8 Theming

Follow the OS light/dark setting, plus one user-chosen accent colour. Theme presets and custom themes come later.

### 6.9 Closing

- **Windows:** closing the window quits.
- **macOS:** closing hides the window and playback continues. Clicking the Dock icon reopens it. Cmd+Q quits.
- No tray icon or menu-bar extra in v1.

---

## 7. Platform integration

### 7.1 Media keys and Now Playing

([OS media integration](https://github.com/padgettrowell/Rejive-v2/issues/5), [Platform-integration spike](https://github.com/padgettrowell/Rejive-v2/issues/15))

- Use **souvlaki 0.9.3** behind Rejive's own `MediaSession` interface (defined in `rejive-core`, implemented in `rejive-media`).
- Supports play/pause, next, previous, stop and seek. Reports title, artist, album, duration, play state and cover art (as a `file://` URL to the cached image).
- Media keys come from the OS, not Rune. Rune's `App::media_keys()` stays off: it only works while the window has focus.
- Create the media session in Rune's `App::on_window` and drop it in `on_window_released`. On Windows, souvlaki needs the window handle (`WindowHandle::with_raw_handle`).
- **macOS (verified):** media keys reach Rejive once per press, focused or not. Control Center shows title, artist and cover art, and its buttons work. A `.app` bundle is needed for Control Center to show Rejive's name and icon (a bare binary shows its executable name). No entitlements are needed.
- **Fallback:** if souvlaki falls short, write direct bindings behind `MediaSession`: `objc2-media-player` on macOS, the `windows` crate (SMTC) on Windows. See [9.3](#93-souvlaki-on-macos) for when.

Known weak spots to keep an eye on: souvlaki doesn't report playback rate on macOS, so the Now Playing position may drift. On Windows, artwork loading is a blocking call with a reported hang (souvlaki #39), so the media session runs on its own thread (see [2.3](#23-threads)).

- **Windows (verified):** media keys reach Rejive once per press, focused or not. The media flyout shows title, artist and cover art, and its buttons work. ([Platform-integration spike](https://github.com/padgettrowell/Rejive-v2/issues/15))
- **Windows flyout name and icon:** these come only from a Start-menu shortcut carrying Rejive's AppUserModelID. A runtime AppUserModelID alone, or with a registry name and icon, shows "Unknown app". Once the shortcut exists, launching the exe directly is enough. ([Packaging and distribution](https://github.com/padgettrowell/Rejive-v2/issues/16))
  - Rejive sets its AppUserModelID at launch.
  - On a normal run, it creates the shortcut at launch, and repairs the shortcut's target if the exe has moved.
  - In Portable mode it writes nothing outside its folder. Settings has an "Add to Start menu" switch, and until it's on the flyout shows "Unknown app".
  - Settings can always remove the shortcut, because the zip has no uninstaller.

- The OS shuffle and repeat buttons aren't offered in v1. souvlaki 0.9.3 emits shuffle on macOS only (`MediaControlEvent::SetShuffle`) and has no repeat event on either platform. Shuffle stays disabled on both, because no Control Center button is confirmed and Windows has no shuffle event. If enabled later (macOS only), it switches **Random** on and off, never the one-off Shuffle, and `set_shuffle` keeps the OS in step. ([Playback loose ends](https://github.com/padgettrowell/Rejive-v2/issues/24), [macOS Control Center shuffle button](https://github.com/padgettrowell/Rejive-v2/issues/25))

### 7.2 Single instance

A second launch hands its paths to the running instance, which appends them to the Queue without interrupting the Current Track, then exits. ([v1 feature scope per platform](https://github.com/padgettrowell/Rejive-v2/issues/7))

### 7.3 Getting files in from the OS

- Command-line paths (files and folders) are appended to the Queue.
- **macOS:** also Open With and drops onto the Dock icon.
- The Explorer/Finder "Enqueue folder" context-menu entry comes later. On Windows it starts as an opt-in per-user (HKCU) registration, so it needs no installer. It appears under "Show more options" on Windows 11; the Windows 11 top-level menu would need package identity. ([Packaging and distribution](https://github.com/padgettrowell/Rejive-v2/issues/16))

---

## 8. Feature matrix

| Feature | macOS v1 | Windows v1 | Source |
|---|---|---|---|
| Transport, seek, volume | ✅ | ✅ | [v1 feature scope](https://github.com/padgettrowell/Rejive-v2/issues/7) |
| Previous restarts after 5 s | ✅ | ✅ | v1 feature scope |
| Shuffle, Random | ✅ | ✅ | v1 feature scope |
| Always-on-top | ✅ | ✅ | v1 feature scope |
| Library, search, Playlists, cover art | ✅ | ✅ | [Library model](https://github.com/padgettrowell/Rejive-v2/issues/6) |
| Normal mode (gapless, resampled) | ✅ | ✅ | [Playback quality policy](https://github.com/padgettrowell/Rejive-v2/issues/10) |
| Bit-perfect mode | ✅ | v1.x | Playback quality policy |
| Signal path line | ✅ | ✅ | Playback quality policy |
| Media keys and Now Playing | ✅ verified | ✅ verified; flyout name via Start-menu shortcut | [OS media integration](https://github.com/padgettrowell/Rejive-v2/issues/5) |
| Window chrome | native traffic lights, transparent titlebar | custom titlebar, Aero Snap, edge resize | v1 feature scope |
| Closing the window | hides; playback continues | quits | v1 feature scope |
| Drag-drop and command-line paths into the Queue | ✅ | ✅ | v1 feature scope |
| Open With, Dock-icon drop | ✅ | — | v1 feature scope |
| Single instance | ✅ | ✅ | v1 feature scope |
| OS light/dark + accent | ✅ | ✅ | v1 feature scope |
| Portable mode | — | ✅ | [Persistence](https://github.com/padgettrowell/Rejive-v2/issues/8) |
| Formats: MP3, FLAC, WAV, AIFF, M4A, Ogg Vorbis | ✅ | ✅ | v1 feature scope |
| ReplayGain | later | later | [Playback loose ends](https://github.com/padgettrowell/Rejive-v2/issues/24) |
| Gapless M4A (AAC/ALAC) | gap until Symphonia supports it | gap until Symphonia supports it | Playback loose ends |
| OS shuffle/repeat buttons | not offered | not offered | Playback loose ends, [macOS Control Center shuffle button](https://github.com/padgettrowell/Rejive-v2/issues/25) |
| Package | arm64 `.app` in a `.dmg`, signed and notarised | portable zip, unsigned | [Packaging and distribution](https://github.com/padgettrowell/Rejive-v2/issues/16) |
| Update check | none | none | Packaging and distribution |
| Tray / menu-bar extra, context-menu enqueue, theme presets, Opus, waveform, visualisation | later | later | v1 feature scope |

---

## 9. Dependencies and toolchain

([Dependency pinning](https://github.com/padgettrowell/Rejive-v2/issues/17))

### 9.1 Versions

| Crate | Version | Source |
|---|---|---|
| Rune | git `rev = "edb36c63ff4b94e7f48081e252a83acafb4557e6"`, audio and media features **off** | github.com/anomalyco/rune |
| Rune's patched crates (winit, sctk-adwaita, parley_engine, wgpu-hal, naga, accesskit crates) | same revision, under `[patch.crates-io]` | Rune repo |
| symphonia | 0.6.1 (take 0.6.2 when released) | crates.io |
| cpal | 0.18.2 | crates.io |
| coreaudio-rs | 0.14 (macOS: hog mode, device rate, hardware volume) | crates.io |
| rubato | 5.1 | crates.io |
| lofty | 0.25.5 | crates.io |
| rusqlite | with bundled SQLite | crates.io |
| souvlaki | 0.9.3 | crates.io |

With Rune's audio and media features off, neither Symphonia 0.5 nor cpal appears in Rune's part of the tree. Keep it that way.

### 9.2 Pinning rules

- Commit `Cargo.lock`. Update crates.io dependencies only deliberately, with `cargo update`.
- A git dependency always uses an exact `rev`, never a branch.
- Rune and its patched crates are the only git pins allowed by default. Any other git pin needs a `Cargo.toml` comment giving its reason and its exit condition (for example "until cpal 0.19"). Review each git pin whenever its upstream publishes a release.
- **cpal master** is pinned only if testing Bit-perfect mode on the Schiit Ragnarok 2 hits one of its unreleased fixes: the device ending up at the wrong rate on hardware with a continuous rate range, or `supported_configs()` reporting only F32.
- **Rune upgrades:** Rune and its patched crates move together, on their own branch and PR. Bump only for a needed fix or feature, or about every 2 months, never while a release is being stabilised. Merge only when CI passes, the headless snapshot tests pass (with intended changes re-approved), and a quick manual check is done on both platforms. Check pins with `scripts/check_rune_pins.py`.

### 9.3 souvlaki on macOS

Accept souvlaki's `block` 0.1.6 future-incompatibility warning for v1. Write the `objc2-media-player` backend behind `MediaSession` only if the pinned toolchain turns the warning into an error, or if the Now Playing position drift turns out to be a real problem.

### 9.4 Toolchain

`rust-toolchain.toml` pins one stable Rust version. Edition 2024. Raise it deliberately, about every quarter or when a dependency needs it, and check each time whether souvlaki's warning has become an error.

---

## 10. Testing and CI

([Workspace and testing strategy](https://github.com/padgettrowell/Rejive-v2/issues/18))

### 10.1 Audio engine

Test the engine against a recording `AudioOutput` that captures every sample, rate change and gap it receives. Check that:

- Normal mode joins Tracks gaplessly, with no lost or repeated samples.
- Resampling happens only when rates differ.
- Bit-perfect mode passes samples through unchanged and reopens the output at each new rate.
- Seek, pause and skipping Missing Tracks behave correctly.

### 10.2 Test audio

A committed script generates short sine and ramp signals in each supported format, at several sample rates and bit depths, with known tags and embedded art. Commit the generated files too, so CI needs no encoders. No real music clips.

### 10.3 Loopback null test

The definition of "verified bit-perfect": play through a software loopback (BlackHole on macOS, VB-Cable on Windows) and compare sample by sample with the file. ([Playback quality policy](https://github.com/padgettrowell/Rejive-v2/issues/10))

- Opt-in: `--features loopback`, marked `#[ignore]`.
- Run locally before any release that changes audio. Not in CI.
- On real hardware, also check the device rate the OS reports while playing on the Schiit Ragnarok 2. No check relies on the DAC's own display.

### 10.4 Library and persistence

- Real temporary folders and a real SQLite database (in memory or a temp file). No fake filesystem, no real NAS.
- Simulate Unreachable by removing or renaming a Library folder mid-test, and Missing by deleting a Track's file.
- Test every migration from a committed database at each earlier schema version, checking that Playlists, the Queue, settings and Library folders carry forward.

### 10.5 UI

A few headless Rune snapshot tests of the main window states: mini player, Queue only, Library only, tabbed, stacked, each in light and dark. No interaction tests.

### 10.6 CI

GitHub Actions on every push and PR, on `macos-latest` (arm64) and `windows-latest` (x64):

- `cargo fmt --check`
- `cargo clippy -- -D warnings`
- `cargo test` for the whole workspace
- a release build; the Windows exe is uploaded as an artifact.

Measured release size with Rune's audio and media features off and the size profile (fat LTO, `opt-level = "s"`, stripped): **19.72 MiB** on Windows x64 ([Windows Rune spike](https://github.com/padgettrowell/Rejive-v2/issues/12)), about 19.1 MiB on macOS for a hello-world ([UI toolkit evaluation](https://github.com/padgettrowell/Rejive-v2/issues/2)).

---

## 11. Packaging and distribution

([Packaging and distribution](https://github.com/padgettrowell/Rejive-v2/issues/16), facts from [Signing and distribution research](https://github.com/padgettrowell/Rejive-v2/issues/13))

v1 is distributed through public GitHub Releases. No app stores.

### 11.1 Windows

- A portable zip containing `Rejive.exe` only. It ships without a `Rejive-data` folder; creating one is how a user turns on Portable mode.
- **Unsigned in v1.** The README and release notes explain SmartScreen's "Windows protected your PC" warning ("More info › Run anyway"), and that Smart App Control on Windows 11 may block the exe.
- The media flyout's name and icon come from the Start-menu shortcut described in [7.1](#71-media-keys-and-now-playing).

### 11.2 macOS

- arm64 only. `Rejive.app` in a `.dmg`.
- Signed with a Developer ID Application certificate (the existing paid Apple Developer Program membership), then notarised and stapled by `rcodesign` in CI. The App Store Connect API key is a GitHub Actions secret. A stapled `.dmg` works offline, and the bundle gives Now Playing Rejive's name and icon.

### 11.3 Releases

- Versions are SemVer. Pushing a `vX.Y.Z` tag on `main` starts a GitHub Actions workflow, which:
  - builds the Windows x64 zip and the macOS arm64 `.dmg`
  - signs, notarises and staples the macOS build
  - attaches `SHA256SUMS`
  - opens a **draft** Release, which is published by hand.
- Nothing is built locally. Pre-releases are tagged `-beta.N`.
- The repo is licensed MIT/Apache-2.0 (dual). Rune is MIT.
- **Updates:** none in v1. No update check and no self-update; users watch GitHub.

---

## 12. Risks and switch triggers

| Risk | Watch for | Response | Source |
|---|---|---|---|
| Rune is pre-release, run by one company | A bug blocking a v1 feature on either platform stays unfixed about 4 weeks after we report it; or Rune goes quiet or changes its licence | Switch the `rejive` crate to egui. Nothing else changes. | [ADR 0001](adr/0001-rune-ui-toolkit.md), [Commit to a UI toolkit](https://github.com/padgettrowell/Rejive-v2/issues/11) |
| Rune on Windows (less testing) | The [Windows Rune spike](https://github.com/padgettrowell/Rejive-v2/issues/12) passed. The one known gap: dragging to the side edges or corners doesn't snap; report it upstream. Memory was about 92 MB idle, 108 MB with a 10k-row table. | A new Windows bug that blocks a v1 feature counts as the first switch trigger above. | Windows Rune spike |
| cpal 0.18.2 misbehaves on real DACs | The Ragnarok 2 test hits the continuous-rate or F32-only bug | Pin cpal master at an exact `rev` with a reason comment | [Dependency pinning](https://github.com/padgettrowell/Rejive-v2/issues/17) |
| souvlaki's macOS `block` warning | The pinned toolchain makes it an error, or Now Playing position drift is a real problem | Write the `objc2-media-player` backend | Dependency pinning |
| souvlaki on Windows | The artwork hang (souvlaki #39) shows up in practice. The media thread keeps it off the UI, but the flyout stops updating. | Write the `windows` crate (SMTC) backend | [OS media integration](https://github.com/padgettrowell/Rejive-v2/issues/5), [Platform-integration spike](https://github.com/padgettrowell/Rejive-v2/issues/15) |
| Unsigned Windows exe | Users actually hit Smart App Control blocks | Revisit signing with Certum's €49 open-source certificate | [Packaging and distribution](https://github.com/padgettrowell/Rejive-v2/issues/16) |
| Windows Bit-perfect mode slips | cpal 0.19 doesn't arrive | Write the `wasapi` exclusive-mode output stage (about 1–2 weeks) | [Playback quality policy](https://github.com/padgettrowell/Rejive-v2/issues/10) |
| Hog mode fails on some device | Hog mode can't be taken alongside cpal | Fall back to rate-matching without exclusive access | Playback quality policy |
| Binary size | Grows well beyond about 20 MiB | Accepted as a preference, not a constraint; revisit only with the toolkit | Commit to a UI toolkit |

---

## 13. Later and out of scope

**Later (after v1):** Bit-perfect mode on Windows (v1.x); ReplayGain; the OS shuffle button (macOS, mapped to Random); winget and Homebrew listings; an installer or MSIX (needed for the Windows 11 top-level context menu); gapless M4A once Symphonia supports it; Folders view; tray icon or menu-bar extra; Explorer/Finder "Enqueue folder"; theme presets and custom themes; Opus; waveform seek bar and visualisation; Winamp-style separate Player, Queue and Library windows that dock and merge into tabs (about 2–4 weeks).

**Out of scope:** Linux and mobile; streaming services; tag editing; crossfade; ASIO; sharing Playlists across machines; `.m3u8` import and export; app stores; update checks and self-update; Intel and universal Mac builds. The reasons are in the map's Out of scope section on the [Rejive v2 map](https://github.com/padgettrowell/Rejive-v2/issues/1).

---

## 14. Open items

Every `Open:` callout in this document, and where it's decided. The spec is complete when this list is empty. ([Writing the spec itself](https://github.com/padgettrowell/Rejive-v2/issues/20))

None. Every `Open:` callout has been replaced by its decision ([Close the spec's Open callouts](https://github.com/padgettrowell/Rejive-v2/issues/22)).
