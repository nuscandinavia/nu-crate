<img src="Ship/gatefold.svg" width="80" alt="Gatefold">

# NU CRATE

NU CRATE is a DJ app for macOS that plays, edits and exports the music in your Rekordbox library. You can keep Rekordbox as your main library. NU CRATE stores edits locally and lets you review them before publishing. You can also start without a library by dropping in music.

## Install

The first macOS build is pending. When it is ready, download `NU-CRATE-<version>.zip` from [Releases](https://github.com/nuscandinavia/nu-crate/releases). Unzip it and move **NU CRATE.app** to **Applications**. GitHub’s source archives contain only the project files.

You can [build from source](#build-from-source) now. The analyzer and its models are closed source. Access to encrypted Rekordbox and USB libraries requires separate database keys.

## Features

### Playback

- Two or four decks with three-band waveforms
- Sync, key sync, master tempo, slip, reverse, quantize and beat jump
- Hot cues, memory cues, beat loops and saved loops
- Three-band EQ or isolator, filter, crossfader curve, limiter and auto gain
- Echo, Reverb, Echo Out, Roll, Flanger, Delay and Gate
- Headphone cue, split cue, booth output and microphone with talkover
- Recording to 24-bit AIFF with a tracklist and a cue sheet

The master panel and Settings › Decks offer **Load lock** for playing decks. It starts as in Rekordbox, or off. Turn it on to prevent Return from replacing a playing track.

Settings › Decks offers **Section colors**. It gives each section of the waveform the color of its cue and is off by default.

### Library

- Playlists, intelligent playlists, My Tags, ratings, colors and comments
- Metadata editor, covers and filter bar
- Matching by tempo and key, and a list of songs you have mixed together
- Play history and tracklists
- Library check for missing files and duplicates
- Import of AIFF, WAV, MP3, FLAC, AAC and ALAC files, and M3U, M3U8 and PLS playlists
- Optional automatic import from watched folders, including ZIP files
- Daily backup of edits, playlists and settings

Settings › Library › Browser lets you set **Mark played after** from 1 to 60 seconds. The default is 20 seconds with **Fader up only** on. Closing the channel or crossfader pauses the count. History also requires mixing with another qualifying track.

The playlist heading totals visible tracks or selected rows. Right-click a playlist and choose **Export to** for M3U8, CSV or text. M3U8 and CSV include file paths. Press ⌘Z to restore a deleted playlist. In History, choose **Copy recording tracklist** on a recording to copy its own timestamps.

Click the **Cover** column or choose **Cover color** in the sort menu. Black and white covers run from dark to light, followed by the color spectrum. Click again to reverse it. Missing covers stay last. Choose **Playlist order** to go back. The **Color** column still sorts by the track’s color tag.

### Analysis with the separate engine

- Beatgrid and key detection
- A BPM range for half and double tempo, taken from Rekordbox until you set your own
- Automatic hot cues and memory cues
- Four stems (vocals, instruments, bass and drums) with Demucs, which the app downloads by itself

### USB

- Export and update for Pioneer DJ and AlphaTheta players with both `export.pdb` and `exportLibrary.db`
- Several USBs at once, player settings, and formatting as FAT32 or exFAT
- Instant Import of play history, ratings, colors and recordings, with optional cue import
- **USB Export › … › Check USB…** checks both libraries, playlist entries and analysis links, and samples the start and end of each audio file without writing to the drive.

### Controllers

Choose ZK SPLIT, the Rekordbox layout or your own keyboard shortcuts.

For MIDI, start with [Two decks](Controllers/generic.json) or a [device layout](Controllers/SOURCES.md) for Pioneer DJ, AlphaTheta, Denon DJ, Hercules, Numark, Reloop or Traktor. The bundled layouts have not been tested on physical controllers. Settings › Controls › Controllers offers **Learn**, **Calibrate** and compatible mappings from installed copies of Rekordbox and djay.

## Requirements

- A Mac with Apple silicon
- macOS 14 or later
- Rekordbox 6 or 7, if you want to use a Rekordbox library. Rekordbox 5 libraries are not supported.

Streaming tracks cannot be played.

## First launch

NU CRATE looks for your Rekordbox library and copies compatible settings such as tempo range, beat jump, EQ, columns and key format. Rekordbox can stay open. The introduction leaves your Rekordbox library unchanged. You can skip it.

- Choose the Rekordbox keyboard layout or ZK SPLIT, with deck 1 on the left and deck 2 on the right.
- **Audio model** shows the Demucs download. With the engine, the app contacts Meta by itself on first launch and downloads the 84 MB file in the background. Meta sees your IP address. Press **Cancel** in the introduction or in Settings › Analysis to stop it for good. Analysis uses the included Spleeter model until Demucs is installed. See [PRIVACY.md](PRIVACY.md#downloads).
- **Assisted Analysis** is off by default. The analysis runs on your Mac without it. If Codex is installed, it can check uncertain results, or every track. Settings › Analysis compares the levels by their share of your plan and shows your plan usage. See [PRIVACY.md](PRIVACY.md).

## Your Rekordbox library

Make your own Rekordbox backup first. Review edits in Changes, close Rekordbox, then press **Publish**. Relinking files, merging duplicates and publishing play history can write to Rekordbox directly from their own screens.

NU CRATE checks the library at each step.

1. **Rehearsal.** All changes are made in a private copy of the library. The copy has to pass an integrity check, and only the planned rows may differ.
2. **Backup.** The library, the playlist file and every analysis file that will be replaced are copied and compared by checksum.
3. **Write.** The same changes are made in the real library and compared with the rehearsal.

If a write fails, NU CRATE attempts to restore the backup. After an interruption it checks the last write before allowing another one. If recovery stops, keep the backup and check your library before trying again.

Find dated backups in Settings › Library › Files and backups › Show backups. Restore backs up the current library first, then undoes later changes in Rekordbox. Your music files stay as they are. Later edits you published return to Changes where history is available. Check any tracks flagged for reanalysis.

The last 10 publish backups are kept in `~/Library/Application Support/NU CRATE/Backups`. Each can be as large as your library file or larger.

NU CRATE stops publishing if Rekordbox is open, disk space is low or the library layout is unknown. It lists changes it cannot write safely, such as edits to a locked beatgrid, with the reason.

> A later Rekordbox version can change the database format. Keep your own library backup.

### Your song files

- **Write edits into the files** is on by default. New metadata edits go straight into supported track files. Turn it off in Settings › Library › Files and backups to keep those edits in NU CRATE.
- **Changing a cover writes to supported files even when metadata writing is off.** Only one front cover may be recoverable.
- Removing a track keeps its file unless you select **Also delete from disk**. NU CRATE can also move the folder to the Trash if only system files and recognized artwork remain. It identifies artwork by name, including common cover names and names matching the song file, album or folder. Check these files before confirming.
- ZIP imports stop if the selected contents would expand beyond 100 times their compressed size or 60 GiB. Nested archives share the outer archive’s limit.

## Build from source

Install both tools on an Apple silicon Mac.

- Install the Xcode command line tools with `xcode-select --install`.
- Install Rust through [rustup](https://rustup.rs) with `rustup toolchain install 1.93.0 --profile minimal`.

From the repository root, run

```
cd Studio
./ship.sh fetch
./ship.sh
```

`fetch` downloads the Rust packages from crates.io. Subsequent builds use locked, offline packages. No Homebrew or Python installation is required. The app is written to `Studio/build/ship/NU CRATE.app`.

| Variable | Use | Default |
| --- | --- | --- |
| `JOBS=4` | Parallel jobs | 2 |
| `IDENTITY="…"` | Signing identity | Ad hoc. macOS can then ask for folder access again after each build. |
| `VERSION=2027-01-01`, `BUILD=1` | Version and build number | Build date and the build number in `Ship/Info.plist` |
| `ANALYZER=<folder>` | Adds the analysis engine, if you have it | None |
| `NU_REKORDBOX_KEY`, `NU_USB_KEY` | Keys for the Rekordbox library and the newer USB library | None |

Set the keys at build time. Without `NU_REKORDBOX_KEY`, the app cannot open the encrypted Rekordbox library. Without `NU_USB_KEY`, it cannot export the newer USB library. Keep keys out of the repository and issue reports.

[CONTRIBUTING.md](../.github/CONTRIBUTING.md) describes the folders and the tests.

## What is open and what is closed

| Part | Source |
| --- | --- |
| App, decks, mixer, audio engine | Open |
| Reading and writing the Rekordbox library | Open |
| USB export, update and formatting | Open |
| Analysis engine and its models | Closed. Included in the finished app as a separate program. |

The engine runs locally in a separate process. Its [draft terms](ENGINE-TERMS.md) are under review.

Without the engine, beatgrid detection, key detection, automatic cues and stems are unavailable. You can still play, mix and edit local tracks. NU CRATE measures the tempo of songs you add.

Set `ANALYZER` to a folder containing `studio_engine`, `engine.json`, `ship.sb`, `LICENSES.txt`, `licenses.json` and `models/`. Leave Demucs weights out of this folder. Packaging rejects `.th` files.

## Privacy

NU CRATE has no account of its own. In builds configured for updates, Settings › About lets you turn off daily GitHub checks. [PRIVACY.md](PRIVACY.md) lists what can leave the Mac and where files are kept.

## Help

- Report a problem or suggest a feature under Issues. Do not attach your library or music.
- Report a security problem as described in [SECURITY.md](../.github/SECURITY.md).
- [CHANGELOG.md](CHANGELOG.md) lists the changes in each version and the known limits.

## License

The source in this repository is under the Apache License 2.0. See [LICENSE](../LICENSE) and [NOTICE](../NOTICE). The analysis engine and its models are not covered by it.

See [THIRD-PARTY.md](THIRD-PARTY.md) for the default build and Settings › About › Show licenses for the installed app.

## Trademarks

Rekordbox, CDJ, Pioneer DJ, AlphaTheta and OneLibrary are names of AlphaTheta Corporation. Denon DJ and PRIME GO are names of inMusic. Codex and ChatGPT are names of OpenAI. macOS and Xcode are names of Apple. All other names belong to their owners.

They are used here only to say what NU CRATE works with. NU CRATE is not made, approved or supported by any of these companies.
