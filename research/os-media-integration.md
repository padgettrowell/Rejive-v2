# OS media integration (Windows SMTC, macOS Now Playing)

Research for ticket `.scratch/rejive-v2/issues/04-os-media-integration.md`. Researched 2026-12-02.

**Question:** How can Rejive v2 support hardware media keys and the OS Now Playing surface on Windows (SMTC) and macOS (`MPNowPlayingInfoCenter` / `MPRemoteCommandCenter`)? Which crates or direct bindings should it use, what does each platform need, and what does that mean for the UI toolkit and packaging?

Sources pinned for this note:

- Rune at `anomalyco/rune@edb36c6` (branch `dev`, pushed 2026-12-02)
- souvlaki at `Sinono3/souvlaki@ba2b21e` (`master`, which is release 0.9.3)

## TL;DR

1. **Use souvlaki 0.9.x for v1, behind a small Rejive-owned `MediaSession` interface.** It covers both platforms with one API: play/pause/toggle/next/previous/stop, seek-to-position, title/artist/album/duration, artwork from a `file://` URL, and opt-in shuffle on macOS. It is maintained: four releases on 2026-10-27, 0.9.3 the latest, about 406k downloads. It uses the same `windows` 0.62 crate as Rune. Its weak spots are a legacy `objc`/`block` stack on macOS (issue #84) and a few gaps (covered below). Plan to swap the macOS backend for `objc2-media-player` if #84 isn't fixed by the time it matters.
2. **Rune does what both platforms need.** On Windows, `WindowHandle::with_raw_handle` gives a `raw_window_handle::WindowHandle` (Win32 → HWND), and `App::on_window` / `App::on_window_released` run on the UI thread each time the native window is created or destroyed. On macOS, Rune runs winit's `NSApplication` event loop on the main thread, and that loop drains the main dispatch queue (`rune_core::main_queue::on_main`). `MPRemoteCommandCenter` callbacks need that queue.
3. **Background media keys come from the OS integration itself, not from keyboard hooks.** Rune's own `App::media_keys()` only works while a Rune window has focus. On macOS it installs a *local* `NSEvent` monitor that "claims system media keys while the window is key". Rejive should leave it off and rely on SMTC / `MPRemoteCommandCenter`.
4. **Packaging constraints:**
   - **Windows:** a portable, unregistered exe works functionally. The media flyout will probably label it "Unknown app" with no icon. Fixing that needs an AppUserModelID that the shell can resolve. A Start-menu shortcut that carries the AUMID is the reliable route. The registry-only route (`HKCU\Software\Classes\AppUserModelId\<id>`, which `rune-notify` already does for toasts) is **unverified** for the media flyout.
   - **macOS:** Now Playing does not strictly need an `.app` bundle (souvlaki says "No config needed"), but the name and icon in Control Center come from the bundle. Shipping as a `.app` is needed anyway for signing and notarisation.

## Platform requirements

### Windows: System Media Transport Controls (SMTC)

**How a Win32 app gets a session.** There are two routes.

- **`ISystemMediaTransportControlsInterop::GetForWindow(HWND)`** returns the `SystemMediaTransportControls` for a top-level window ([MS Learn: ISystemMediaTransportControlsInterop](https://learn.microsoft.com/en-us/windows/win32/api/systemmediatransportcontrolsinterop/nn-systemmediatransportcontrolsinterop-isystemmediatransportcontrolsinterop)). souvlaki and mpv use this route. It **requires an HWND**, and the session lives as long as that window (souvlaki README: "a window needs to be opened to create media controls").
- **`Windows.Media.Playback.MediaPlayer.SystemMediaTransportControls`** with `CommandManager.IsEnabled = false`. This is the documented "manual control" setup ([MS Learn: Manual control of the SMTC](https://learn.microsoft.com/en-us/windows/apps/develop/media-playback/system-media-transport-controls)). Rejive would only use the `MediaPlayer` to get the SMTC, never to play audio, and that needs no HWND. It is aimed at WinUI apps. It has **not been verified** for an unpackaged Win32 exe; that would be a prototype item if HWND coupling becomes a problem.

**What the app must do to stay controllable.** "At a minimum, your app must enable the play and pause buttons by setting IsPlayEnabled and IsPauseEnabled to true. Your app must also handle the ButtonPressed event" ([MS Learn: Manual control](https://learn.microsoft.com/en-us/windows/apps/develop/media-playback/system-media-transport-controls)).

**Threading.** "the ButtonPressed event handler is not called from the UI thread" (same page). Handlers must marshal events to the UI or audio thread. In Rune, that means a channel plus a `Waker` / `AppHandle`.

**Metadata.**
- Set fields through `DisplayUpdater` (`Type = Music`, `MusicProperties.Title/Artist/AlbumArtist`, `Thumbnail`), then call `Update()`.
- Microsoft also recommends `DisplayUpdater.CopyFromFileAsync(MediaPlaybackType.Music, file)`, which "will automatically extract the metadata and thumbnail image from the file". That would give embedded cover art for free on formats Windows can read. souvlaki does not expose it.
- Apps "should set a value for the Type property" even without other metadata, partly to stop the screen saver during playback (same page).

**Artwork.** `Thumbnail` is a `RandomAccessStreamReference`, created from a URI, a `StorageFile`, or a stream (`CreateFromStream`, for in-memory bytes).

**Timeline and seek.**
- "You must provide a value for the StartTime, EndTime and Position" for a timeline to show.
- "You must set MinSeekTime and MaxSeekTime in order for the PositionChangeRequest to be raised."
- Update "approximately every 5 seconds during playback and again whenever the state of playback changes" ([MS Learn: Manual control](https://learn.microsoft.com/en-us/windows/apps/develop/media-playback/system-media-transport-controls)).

**Shuffle, repeat and rate.** `ShuffleEnabled`, `AutoRepeatMode` and `PlaybackRate` each have a `…ChangeRequested` event. Each event is only raised after the app sets an initial value (same page).

**App identity (name and icon in the flyout).**
- An AUMID is set per process with `SetCurrentProcessExplicitAppUserModelID`, which must be called "before the application presents any UI". It can also be set per window through `SHGetPropertyStoreForWindow`. The same ID should go on the app's shortcut ([MS Learn: AppUserModelIDs](https://learn.microsoft.com/en-us/windows/win32/shell/appids)).
- Format: `CompanyName.ProductName[.SubProduct]`, at most 128 characters, no spaces.
- souvlaki issue [#67 "Windows: Change the app display name"](https://github.com/Sinono3/souvlaki/issues/67) is still open. Contributors concluded that the flyout resolves the app via `AppInfo` and that portable apps show "Unknown app". The mpv maintainer reached the same conclusion ([mpv#14338](https://github.com/mpv-player/mpv/pull/14338)). Both are secondary, empirical sources.
- The `playwire` crate's README says the name and icon appear once an AUMID is registered "on your installed Start Menu shortcut (or app package)", and the same ID is used for the process and `DisplayUpdater.AppMediaId`.
- Microsoft documents `SystemMediaTransportControlsDisplayUpdater.AppMediaId` only as "the media id of the app" ([MS Learn](https://learn.microsoft.com/en-us/uwp/api/windows.media.systemmediatransportcontrolsdisplayupdater.appmediaid)).
- **Not verified:** whether the registry-only AUMID registration that `rune-notify` uses for toasts (`HKCU\Software\Classes\AppUserModelId\<id>` with name and icon; see `crates/rune-notify/src/windows.rs`) is enough for the media flyout. It would let a portable app get its name and icon without a shortcut.

**Hardware media keys.** With an active SMTC session that has play/pause enabled, Windows routes hardware media keys to the current SMTC session, including when the app is in the background. This is what SMTC is for: "a consistent way for users to control media playback for all running apps" ([MS Learn: Integrate with the SMTC](https://learn.microsoft.com/en-us/windows/apps/develop/media-playback/integrate-with-systemmediatransportcontrols)). The exact key-routing behaviour is not spelled out on Learn; the prototype should confirm it.

### macOS: `MPNowPlayingInfoCenter` and `MPRemoteCommandCenter`

**What makes an app the Now Playing app.** Apple's sample "Becoming a Now Playable App" (macOS 10.14+) says to adopt "best practices for providing Now Playing info and registering for remote command center actions" ([Apple](https://developer.apple.com/documentation/mediaplayer/becoming-a-now-playable-app)).

**`playbackState`** is macOS-only: "You must set this property every time the app begins or halts playback, otherwise remote control functionality may not work as expected" ([Apple: playbackState](https://developer.apple.com/documentation/mediaplayer/mpnowplayinginfocenter/playbackstate)).

**Commands.** Use `MPRemoteCommandCenter.shared()`. "Don't create instances of this class yourself" ([Apple](https://developer.apple.com/documentation/mediaplayer/mpremotecommandcenter)). The commands Rejive needs are `play`, `pause`, `togglePlayPause`, `nextTrack`, `previousTrack`, `changePlaybackPosition` (seek) and optionally `changeShuffleMode`. For `changePlaybackPosition`, "You can disable the command if your app does not support it" ([Apple](https://developer.apple.com/documentation/mediaplayer/mpremotecommandcenter/changeplaybackpositioncommand)).

**Metadata keys.** `nowPlayingInfo` accepts `MPMediaItemProperty{Title, Artist, AlbumTitle, Artwork, PlaybackDuration, AlbumTrackNumber, DiscNumber, Genre, Composer, …}` plus the `MPNowPlayingInfoProperty*` keys ([Apple: MPNowPlayingInfoCenter](https://developer.apple.com/documentation/mediaplayer/mpnowplayinginfocenter)).

**Position.** "Elapsed time is automatically calculated, by the system, from the previously provided elapsed time and the playback rate. It isn't necessary to update this property frequently" ([Apple: ElapsedPlaybackTime](https://developer.apple.com/documentation/mediaplayer/mpnowplayinginfopropertyelapsedplaybacktime)). So the app should publish `PlaybackRate` (0 when paused) together with the elapsed time. souvlaki 0.9.3 does **not** publish the rate; the open PR [#91](https://github.com/Sinono3/souvlaki/pull/91) adds it.

**Artwork.** Use `MPMediaItemArtwork(boundsSize:requestHandler:)`. "The requested size must be less than the boundsSize" ([Apple](https://developer.apple.com/documentation/mediaplayer/mpmediaitemartwork/init(boundssize:requesthandler:))).

**Run loop.**
- Command handlers are delivered on the main queue, so the app must run an AppKit main loop. souvlaki: "requires an AppDelegate/winit event loop (an open window is not required)" ([README](https://github.com/Sinono3/souvlaki#usage), [#23](https://github.com/Sinono3/souvlaki/issues/23)). playwire: "the process needs a running NSApplication".
- Rune meets this: winit's macOS loop is `NSApplication`, and `rune_core::main_queue::on_main` is documented as "Run `f` on the main queue, which the window event loop drains".

**Hardware media keys.** On current macOS the media keys (F7–F9, headphone buttons, AirPods) go through the system's Now Playing routing to whichever app last became Now Playing via `MPRemoteCommandCenter`, foreground or background. No Accessibility permission or event tap is needed. Apple documents this as "Now Playing", not as "media keys".

**Bundle and identity.**
- No Apple doc found that requires an `.app` bundle for the MediaPlayer APIs, and souvlaki's examples run from `cargo run`.
- The name and icon Control Center shows for the app come from the bundle (`CFBundleName`, icon), so an unbundled dev binary will show a generic entry. Treat this as an expectation to confirm in the prototype.
- No entitlement or `Info.plist` usage string is needed for Now Playing, unlike the microphone (compare `NSMicrophoneUsageDescription` in `rune-media`).

## What Rune provides (`anomalyco/rune@edb36c6`)

- **Native handle.**
  - `crates/rune/src/window/handle.rs`: `WindowHandle::with_raw_handle(|h: raw_window_handle::WindowHandle| …)`. "Borrow a raw native handle while alive. Platform thread restrictions still apply; do not retain an extracted pointer beyond the callback."
  - `rune::raw_window_handle` is re-exported (`crates/rune/src/lib.rs`).
  - The handle is `RawWindowHandle::Win32` on Windows and `AppKit` (NSView) on macOS.
  - Copying the HWND out for SMTC goes against the "don't retain" guidance. Instead, create the SMTC object inside the callback; the HWND stays valid until `on_window_released`.
- **Lifecycle hooks.**
  - `App::on_window` "Runs on the UI thread each time the native window is created (again after a Wayland close or a GPU release)".
  - `App::on_window_released` fires 1:1 before the native window is destroyed (`crates/rune/src/app/hooks.rs`).
  - "A default close destroys its host; use App::keep_running to reopen."
  - **Implication:** the SMTC session (tied to the HWND) must be created in `on_window` and dropped in `on_window_released`. If Rejive should keep playing and stay controllable with its window closed, use `keep_running` and hide the window, or own a hidden message-only window for SMTC.
- **Patched winit.** Rune vendors winit 0.30.13 with a small patch (taskbar registration, initial position, system DLL loading; root `Cargo.toml` `[patch.crates-io]`). Apps that build Rune must apply the same patch. Nothing in the patch touches handles or the run loop, so SMTC and Now Playing are not affected.
- **Media keys in Rune.**
  - `App::media_keys()` (`crates/rune/src/app/options.rs`) turns on `Key::Media(MediaKey::…)` in `on_key`.
  - On macOS this installs "the local `NSEventTypeSystemDefined` monitor that claims system media keys while the window is key" (`crates/rune/src/input/media_keys.rs`).
  - It is focused-window only, so it is not a substitute for OS integration. Leave it off to avoid handling the same press twice through both paths.
- **No Now Playing support.** No Now Playing or SMTC support exists in Rune (`rune-media` covers AVFoundation and audio I/O only).
- **Shared crates.** Rune already depends on `windows` 0.62 and `objc2` 0.6 / `objc2-*` 0.3 (root `Cargo.toml`). souvlaki also uses `windows` 0.62, so there is no duplicate on Windows. On macOS souvlaki adds the legacy `objc` 0.2 + `block` 0.1.6 stack next to Rune's `objc2`.
- **Identity helpers.** `rune-notify` already sets an AUMID with `SetCurrentProcessExplicitAppUserModelID` and registers the name and icon under `HKCU\Software\Classes\AppUserModelId\<id>`. `rune::jump_list` notes that "On Windows the list belongs to the process's AppUserModelID". Rejive should pick one AUMID and use it for all three (toasts, jump list, media).

## Options compared

| | souvlaki 0.9.3 | Direct: `windows` + `objc2-media-player` | playwire 2.1.0 |
|---|---|---|---|
| Maintenance | Active: 0.9.0–0.9.3 released 2026-10-27, 155★, 22 open issues, 1.0 rewrite tracked in #66 | `windows` (Microsoft; 0.62 used by Rune, 0.101 out 2026-11-30); `objc2-media-player` 0.3.2 (2025-10, part of `madsmtm/objc2`) | New (2026-08), single author, 0★ |
| Windows session | `GetForWindow(HWND)` | Either route (HWND or `MediaPlayer`) | `GetForWindow(HWND)` |
| Controls | Play/Pause/Toggle/Stop/Next/Prev/FF/Rew, SetPosition | Everything, including shuffle and repeat | Plus shuffle, repeat, capability flags |
| Position | Windows: StartTime/EndTime/Min/MaxSeek/Position. macOS: elapsed time, **no rate** (PR #91 open) | Full control | Yes |
| Artwork | `cover_url` only (`file://` or http). Windows uses `StorageFile` + blocking `.join()` (hang reported in #39). macOS loads with `NSImage` on a global queue | In-memory bytes (`CreateFromStream`, `NSImage(data:)`), or `CopyFromFileAsync` on Windows | URL; fetched on macOS |
| Windows AUMID / `AppMediaId` | Not exposed (#67) | Yes | Yes (`app_media_id`) |
| macOS bindings | Legacy `objc` / `block` 0.1.6. Future-incompat lint, will stop compiling when it becomes a hard error (#84). Debug-build null-pointer panic on bad artwork in 0.8.3 (#77), said fixed in 0.9 | `objc2`, the same stack Rune uses | Unknown |
| Effort | Lowest | Roughly 300–500 lines across two platforms | Low, but bus-factor risk |

Other crates looked at and ruled out: `media-remote` (bindings to the private MediaRemote.framework; reads other apps' state), `nowhear`, `smtc-suite` and `win-gsmtc` (consumers of *global* sessions, not publishers), and `mpris-*` (Linux only, out of scope).

## Recommendation

1. Define a Rejive-owned `MediaSession` trait in the playback layer.
   - **Inputs:** `set_track(meta, artwork)`, `set_state(playing/paused/stopped, position)`, `set_shuffle(bool)`.
   - **Output:** a channel of `Command { Play, Pause, Toggle, Next, Previous, Stop, SeekTo(Duration), SetShuffle(bool) }`. Rejive's **Shuffle** is a one-off reorder action, but macOS's shuffle command is a mode toggle, so it fits better with Rejive's **Random** playback mode, or should be left disabled. This needs a decision.
2. Implement it first with **souvlaki 0.9**, behind that trait.
   - Create it in `App::on_window` (Windows passes the HWND from `with_raw_handle`; macOS passes `hwnd: None`) and drop it in `on_window_released`.
   - Forward events through a channel plus Rune `Waker`.
   - For embedded artwork, write the extracted image to a cache file and pass `file://`. The Library will likely cache art anyway.
3. Expect to replace pieces with direct bindings. The trait keeps that local. Replace the **macOS** backend with `objc2-media-player` if any of these happen:
   - souvlaki #84 is still open by the time `block` stops compiling;
   - the missing playback rate (#91) causes visible drift;
   - the double ObjC stack is a problem.

   Replace the **Windows** backend if AUMID / `AppMediaId`, in-memory artwork, or `CopyFromFileAsync` are wanted.
4. Leave Rune's `App::media_keys()` off. Keep Space or other in-window shortcuts for focused control.

## Constraints on toolkit and packaging

- **Toolkit:**
  - It must expose the HWND on Windows and run an `NSApplication` main loop on macOS. Rune does both.
  - Any toolkit change should be re-checked against these two needs.
  - On Windows the SMTC session follows the window's lifetime, so "close window, keep playing" needs `keep_running` + hide, or a hidden helper window.
- **Windows packaging:**
  - Portable works, but the flyout probably shows "Unknown app".
  - A proper name and icon need a resolvable AUMID. A shortcut with `System.AppUserModel.ID` (installer, or a first-run "add to Start menu") is the known-good route. The registry-only route and MSIX / "package with external location" are the alternatives.
  - This ties into the packaging ticket and the "portable preferred" note.
- **macOS packaging:** ship as a signed `.app` with `CFBundleName` and an icon, so Control Center labels it correctly. No entitlements are needed for Now Playing.

## Open questions for the user

1. **Windows identity vs portable:** Is "Unknown app" in the Windows media flyout acceptable for a portable build? Or is a Start-menu shortcut created on first run, an installer, or MSIX acceptable to get the name and icon?
2. **Background behaviour:** When the window is closed, should Rejive keep playing (tray or menu-bar presence) and stay controllable from media keys? This decides whether SMTC is tied to the main window or to a hidden helper window.
3. **Shuffle on the OS surface:** macOS's shuffle toggle (and SMTC `ShuffleEnabled`) is a *mode*. Should it map to **Random**, to one-off **Shuffle**, or stay disabled?
4. **Dependency appetite:** Is a dependency with a known future-incompat warning on macOS (souvlaki → `block` 0.1.6) acceptable for v1, or should Rejive write the ~200-line `objc2-media-player` backend from the start?

## Suggested prototype checks (unverified items)

- Windows, portable exe with only `SetCurrentProcessExplicitAppUserModelID` + `HKCU\Software\Classes\AppUserModelId\<id>`: does the flyout show the name and icon? Then repeat with a Start-menu `.lnk` that carries the same AUMID.
- Windows: do hardware media keys reach Rejive through SMTC while another window has focus? With Rune's `media_keys()` off, are the keys delivered only once?
- Windows: does `MediaPlayer.SystemMediaTransportControls` (no HWND) work from an unpackaged Win32 process?
- macOS: what does Control Center show for an unbundled `cargo run` binary compared with a `.app`? Does Now Playing keep media keys after the window closes while the app keeps running?
