# Changelog

## Unreleased

First public version.

### Playback

- Two or four decks with three-band waveforms, optional section colors, sync, key sync, master tempo, slip, reverse and quantize
- Hot cues, memory cues, beat jump, beat loops, saved loops and active loops
- Three-band EQ or isolator, filter, crossfader curve, limiter and auto gain
- Echo, Reverb, Echo Out, Roll, Flanger, Delay and Gate
- Headphone cue, split cue, booth output and microphone with talkover
- Recording to 24-bit AIFF with a tracklist and a cue sheet

### Library

- Reads Rekordbox 6 and 7 libraries and works without one
- Playlists, intelligent playlists, My Tags, metadata editor, covers and filter bar
- Matching, songs mixed with, play history and tracklists
- Library check, removal of tracks, playlist files, and automatic import from watched folders
- Publish to Rekordbox with rehearsal, backup and restore. Key edits use the library’s notation and Rekordbox settings when available.

### USB

- Export and update for Pioneer DJ and AlphaTheta players, on several USBs at once
- Formatting as FAT32 or exFAT, and player settings
- Instant Import of play history, ratings, colors and recordings. Cue import is off by default.

### Control

- Keyboard layouts ZK SPLIT, Rekordbox and your own
- A general two-deck layout, [29 device layouts](Controllers/SOURCES.md), MIDI Learn and jog wheel calibration

### Analysis with the separate engine

- Beatgrids, keys and automatic cues on this Mac, with a BPM range taken from Rekordbox or set by hand
- Analysis of tracks with missing beatgrids, named cues or saved loops. Review proposed edits in Changes for any names or loops that would be lost.
- Spleeter for analysis, or Demucs for analysis and four stems. The app downloads the 84 MB Demucs file from Meta by itself, in the background from the first launch. **Cancel** next to **Audio model** stops it for good.

### Connections

- Assisted Analysis, an optional check by Codex, off by default. Five levels from local only to thorough, compared by their share of your plan. Notes saved while Codex is off wait for your approval.
- Configured builds check GitHub automatically at most once a day. Manage checks in Settings › About.

### Known limits

- Tracks from streaming services cannot be played.
- Decks follow changing Rekordbox beatgrids. Tracks with several tempos skip grid and cue reanalysis. New variable grids stay in NU CRATE.
- Decks show hot cues A–H and count any additional cues. Publishing preserves Rekordbox cues I–P.
- The MIDI layouts have not been tested on physical controllers.
