# Privacy

NU CRATE has no account of its own. It does not upload your music. Local playback and library editing do not require Codex. This page covers what the app requests and stores. Other programs and services have their own privacy settings.

## What can leave the Mac

| What | Goes to | When |
| --- | --- | --- |
| [Update checks](#update-checks) | GitHub | Automatically at most once a day in configured builds, or when you press **Check now** |
| Track measurements and notes you send through Codex | OpenAI | Only while Codex is on. It is off by default. |
| The [Demucs download](#downloads) | Meta | Automatically from the first launch of a build with the analysis engine until the file is installed or you press **Cancel**, and when you press a download button |
| Pages for Codex, usage, licenses, source code or releases | The linked site | When you open a link |

macOS and Rekordbox have their own connections. This page does not cover them.

## Update checks

In builds with a release repository, automatic checks are on by default. Turn off **Update checks** in Settings › About to stop them. **Check now** still works when playback is paused. Builds with no repository skip these checks.

NU CRATE makes an HTTPS GET request to `github.com/<owner>/<repository>/releases/latest/download/latest.json`. GitHub and its download servers see your IP address. The request sets `User-Agent` to `NU CRATE`, `Accept-Language` to `en` and `Accept` to `application/json, application/octet-stream`. NU CRATE sends no cookies, credentials, library data or device ID. Your app version, build and macOS version stay on the Mac for comparison. You open the release page and install updates yourself.

## Codex

Codex is a separate program by OpenAI. If it is installed, you can turn it on in Settings › Analysis or in the introduction. Codex uses your account to send questions to OpenAI. Sign-in is handled by Codex, in your browser. NU CRATE does not read your password or token.

### Account

While Codex is on, NU CRATE can ask it for the account type, plan, usage limits and available models. It can do this when you turn Codex on, return to the app, or start or finish a check. Settings › Analysis shows the plan and its limits. They are not sent anywhere. It identifies itself to Codex as NU CRATE with the helper’s version.

The app can look for an installed copy while Codex is off. Signing in and checking the account are separate from sending a track for review.

### Checks

| When | What is sent |
| --- | --- |
| **Automatic check.** No deck has played for a minute and the local analysis is uncertain, or the level is **Every track** or **Thorough**. | Depending on the question, possible tempos, fit, beat accents, bar count, uncertainties, bass, treble and vocal levels every four bars, transitions, drops, outro, possible keys and genre estimates. **Thorough** sends more transitions and keys, and can ask twice about a track. |
| **Note.** You send an analysis note. | Up to 600 characters, length in bars, BPM, beatgrid, cues, key, genre, manual cue choices, available measurements and earlier values for edits. |

The rules of the cue profile go along with both, for example how many bars a phrase has.

**Notes saved while Codex is off stay on this Mac.** When you turn it on, you can send pending notes or keep them here. You can also send an individual note later. A reply can change the track’s local preparation. Press ⌘Z to undo.

### What NU CRATE leaves out of track measurements

- Audio and song files
- Title, artist, album, file name, folder and playlists
- Protected tracks

The app also tries to remove the title, artist, file name, email addresses, links and paths from each note. This works by comparing words. A name of one or two letters, or one that is spelled differently in the note, is not recognized. Do not write private things into a note.

### Limits

For both automatic checks and note reviews, NU CRATE starts Codex in an empty folder with a read-only sandbox. It requests an ephemeral session, skips user configuration and disables web search, shell commands, apps and plugins. It also asks Codex to turn off analytics, local history and startup update checks for that session.

Check your OpenAI account settings for data controls.

### Cost

The level in Settings › Analysis decides how much is asked. **Local only** and **On request** never check by themselves. At **Uncertain**, automatic checks can run up to four times in 24 hours, 12 with Pro and once with Free or Go. **Every track** allows twice as many and **Thorough** three times. At every level they pause at 50% of a short usage limit or 70% of a limit longer than a day. These limits exclude notes.

Token figures and plan shares are estimates. To make them, the app keeps the token counts of recent checks and notes in `Data/usage.json`, without track information.

For an API key or a plan billed by use, press **Allow** in the Codex controls to permit paid checks.

## Downloads

Demucs is a separate download of 84 MB. In builds with the analysis engine, NU CRATE contacts Meta by itself. The download starts about two seconds after the window opens for the first time. It does not wait for the introduction and does not depend on the stems switch or on settings copied from Rekordbox. If it does not finish, it continues later or on the next launch until the file is installed. Builds without the engine have no model download.

The automatic download waits while the Mac is offline, on a personal hotspot or in Low Data Mode. After a failure it retries after 30 seconds, 2 minutes and 10 minutes, then on the next launch or when a lost connection returns. If the disk is full or the file is wrong, it waits for the next launch.

**To stop it,** press **Cancel** next to **Audio model** on the last page of the introduction or in Settings › Analysis. Settings › Stems shows the same control until the file is installed. NU CRATE deletes the partial file and does not start the download again by itself, also not on later launches. **Download Demucs** starts it again on any connection.

The first request can be sent before you reach **Cancel**. To prevent it, run `defaults write app.nucrate studio.audio.model -bool false` in Terminal before you open the app for the first time.

The request is an HTTPS GET to `dl.fbaipublicfiles.com/demucs/hybrid_transformer/955717e8-8726e21a.th`, made with the `curl` that comes with macOS. Meta and its download servers see your IP address. The request sets `User-Agent` to `curl` and `Accept` to `*/*`, and redirects are not followed. When a download continues, it also states how much of the file is already here. NU CRATE sends no cookies, credentials, library data or device ID. The size and SHA-256 checksum of the file are checked on your Mac before it is used. The license link beside the download discusses the weights separately from the code.

For developers, `./ship.sh fetch` requests the locked Rust packages from crates.io.

## Files on your Mac

| Place | Content |
| --- | --- |
| `~/Library/Application Support/NU CRATE/Data` | Edits, playlists, history, covers, analysis, stems, saved notes and replies, USB records and daily backups of edits, playlists and settings |
| `~/Library/Application Support/NU CRATE/Backups` | Rekordbox backups made before publishing or restoring |
| `~/Library/Preferences/app.nucrate.plist` | Settings, note drafts, check times, release information and skipped versions |
| `~/Music/NU CRATE/Recordings` | Your recordings, and recordings copied from a USB |
| `IMPORT` in your music folder or `~/Music/IMPORT` | Suggested destination for automatic imports |

The app uses temporary folders and saves Demucs in `Data/Models`. An unfinished download stays there as a `.part` file until it continues or you cancel it. **Automatic import** is off by default. In Settings › Library › Import, check the watched folders and destination before turning it on. It can move tracks from Downloads, unpack ZIP files and optionally trash finished archives.

Removing the app does not undo published edits or remove music files. Keep your backups, imported music and recordings when clearing local settings.

### What NU CRATE reads

- The Rekordbox library, in `~/Library/Pioneer/rekordbox` or where Rekordbox keeps it
- Rekordbox settings in `~/Library/Application Support/Pioneer`. The app reads the agent’s `options.json` for library and analysis paths. The file can contain other values.
- The songs in your library, and the folders you choose
- MIDI mappings from installed copies of Rekordbox and djay to match connected controllers
- The Codex configuration file to find the sign-in storage setting

## USBs

A USB gets the tracks, playlists and settings you export. A drive prepared with an older version can keep a file list with paths from your Mac. Anyone with the drive can read it.

Instant Import is on by default. Connecting a player USB can import play history, ratings and colors and copy recordings, even from a borrowed drive. Cue and loop import is off by default. Change these choices in Settings › USB.

## Microphone

While the mic is on, its sound goes into the mix and any recording in progress. You can include it in the booth output.

## Problem reports

Nothing is reported automatically. If you open an issue, you decide what it contains. Do not attach your library, your music or the Data folder.
