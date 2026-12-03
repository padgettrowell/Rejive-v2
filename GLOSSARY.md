# Rejive

A minimal desktop music player for Windows and macOS: a lightweight Library to find music, a Queue to listen to it.

## Language

### Music

**Track**:
A single playable audio file, identified by its path.
_Avoid_: Song, file, item

**Library**:
The indexed set of Tracks found under the Library folders, kept so music can be found without reading the disk each time.
_Avoid_: Collection, catalogue, database

**Library folder**:
A folder the user has added to the Library; every Track beneath it belongs to the Library.
_Avoid_: Music folder, root, source, watch folder

**Rescan**:
A user-triggered pass over the Library folders that brings the Library up to date with what is on disk.
_Avoid_: Refresh, sync, import

**Unreachable**:
The state of a Library folder that cannot currently be read, such as an unmounted network share; its Tracks are kept, not removed.
_Avoid_: Offline, disconnected, missing

**Missing**:
The state of a Track in the Queue or a Playlist whose file no longer exists at its path.
_Avoid_: Broken, dead, orphaned

**Playlist**:
A named, saved, ordered list of Tracks that the user keeps in the Library.
_Avoid_: List, mix

### Playback

**Queue**:
The ordered list of Tracks lined up to play now, persisted between sessions; the legacy app called this the "Playlist".
_Avoid_: Play queue, now playing list, playlist

**Current Track**:
The Track in the Queue that is playing or paused.
_Avoid_: Now playing, selected track

**Player**:
The always-visible part of the main window that shows the Current Track and holds the transport controls; the Queue and the Library are panels below it.
_Avoid_: Now playing bar, header, mini player

**Shuffle**:
A one-off action that randomly reorders the Queue.
_Avoid_: Random

**Random**:
A playback mode where the next Track is picked at random from the Queue each time, leaving its order untouched.
_Avoid_: Shuffle, jukebox mode

### Output

**Normal mode**:
The default way Rejive plays audio: it shares the output device with other apps, resamples to the device's rate, and plays gaplessly.
_Avoid_: Shared mode, default mode

**Bit-perfect mode**:
An opt-in way of playing where the device receives exactly the samples in the file, at the file's sample rate, with Rejive holding the device exclusively.
_Avoid_: Exclusive mode, hog mode, audiophile mode, exact mode

**Signal path**:
The route a Track's audio takes from file to device, shown so the user can see whether it was resampled or arrived bit-perfect.
_Avoid_: Format info, status line

### Setup

**Portable mode**:
Running Rejive with all of its saved state kept in a data folder beside the program instead of the user's OS profile; switched on by the user creating that folder.
_Avoid_: Portable install, local mode
