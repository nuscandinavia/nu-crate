# Contributing

Bug reports, fixes, tests and controller layouts are welcome. For a larger change, open an issue first, so that the approach can be agreed on before you write it.

## Folders in `Studio/`

| Folder | Content |
| --- | --- |
| `App` | Windows, lists, settings and menus. Swift, SwiftUI and AppKit. |
| `Player` | Decks, waveforms and mixer controls. Swift. |
| `Kernel` | Audio, beatgrids, keys, matching, imports and edits. Rust, linked into the app, plus the programs `studio_*`. |
| `Rekordbox` | `studio_library` reads and writes the Rekordbox library. Rust. |
| `Export` | `nu-studio-export` writes, updates and formats USBs. Rust. See [Export/README.md](../Studio/Export/README.md). |
| `Stick` | The file formats on a USB. Rust. |
| `Kit` | Colors, fonts and the cover view, shared by the app and its tests |
| `Controllers`, `Profiles` | MIDI layouts, keyboard layouts and the cue profile. JSON and keyboard mapping files. |
| `Ship` | Licenses, checks and settings of the finished app |
| `Bench` | Swift tests and fixtures for the interface, playback and controllers |

New logic goes into Rust. Swift is for the interface.

The analysis engine is not in this repository. You can contribute to its interface and the open cue planner. Please describe engine problems with synthetic examples.

## Build and test

[Build from source](../Studio/README.md#build-from-source) lists the tools you need.

```
cd Studio
./ship.sh fetch
./test.sh
```

| Command | Runs |
| --- | --- |
| `./test.sh` | Both suites below |
| `./test.sh tools` | Default Rust tests for Ship, Stick, Export, Rekordbox and Kernel |
| `./test.sh app` | Swift tests listed in [Bench/list.txt](../Studio/Bench/list.txt) |
| `./test.sh app Loops Slip` | Only the named entries in that list |

Run in a macOS user session. Check `build/test/logs` and `build/test/pictures`. If any requested name is missing from `Bench/list.txt`, the runner exits with status 2 before compiling. Add new entries with their arguments and confirm the run prints each name.

The runner sets a temporary home and test database keys. Tests use synthetic libraries, virtual MIDI ports and temporary disk images. Disk formatting tests are ignored by default. Some optional [USB tests](../Studio/Export/README.md#tests) erase the volumes you specify. Use disposable images only.

## Protect your library while you work

Work on a separate copy of the Rekordbox library. `studio_library where --library <copy> --copy` identifies an existing copy. The flag does not create it. Use a separate `--backups` folder for writes. For USB work, use an empty drive or disk image.

## Before you send a change

- Run the tests for the part you changed, and `./ship.sh` once.
- Add a test that fails without your change.
- Use made-up names. Do not add names of real people, songs from your collection, paths on your Mac or IDs of your USBs.
- Keep database keys, music, Rekordbox libraries and USB contents out of commits and reports.
- Do not use files or code from Rekordbox, a player's firmware or other DJ software.
- Say in the pull request if you learned a file format from another project, and name the project and its license.

A change to `Rekordbox`, `Export` or `Stick` can damage a library or a USB. Include both of the following.

- a test for a write that is cut off in the middle
- a note on how you compared the result, for example with a copy opened in Rekordbox

## Packages

Propose dependencies under MIT, Apache 2.0, BSD, ISC, Zlib or MPL 2.0. Include the license and attribution requirements in your proposal. Renew the list with `./ship.sh licenses`.

## Text in the app

Use concise, technical American English. In Settings, use short uppercase labels and preserve unit symbols. For errors, describe the problem and the next action.

## Controller layouts

Use one JSON file per layout in `Controllers`. Start with [generic.json](../Studio/Controllers/generic.json) and document sources and limits in [SOURCES.md](../Studio/Controllers/SOURCES.md). Use published MIDI lists or MIDI Learn. Report the device and firmware tested or say the layout is untested.

## License of your change

By sending a change you agree that it is published under the Apache License 2.0, and you confirm that you have the right to do so.
