# Rejive

A minimal desktop music player for Windows and macOS: a lightweight Library to find music, a Queue to listen to it.

## Language

### Music

**Track**:
A single playable audio file.
_Avoid_: Song, file, item

**Library**:
The indexed set of Tracks found under the user's chosen music folders, kept so music can be found without rescanning the disk.
_Avoid_: Collection, catalogue, database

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

**Shuffle**:
A one-off action that randomly reorders the Queue.
_Avoid_: Random

**Random**:
A playback mode where the next Track is picked at random from the Queue each time, leaving its order untouched.
_Avoid_: Shuffle, jukebox mode
