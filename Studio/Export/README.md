# USB program

`nu-studio-export` writes songs, playlists and settings to a USB for Pioneer DJ and AlphaTheta players, and updates one that has a library already. The app starts it, gives it an order as one line of JSON and reads one line of JSON per step back. It never opens the live Rekordbox library.

The files themselves are made by [Stick](../Stick/src). This part decides what changes and gets it onto the USB safely.

| Word | What it does |
| --- | --- |
| `--watch` | A first export into an empty folder or onto an empty USB |
| `--preview`, `--update` | Say what an update would do, and do it |
| `--together` | Update several USBs at once |
| `--recover` | Finish or take back an update that was cut off |
| `--list`, `--history`, `--settings` | Read playlists, play history or saved player settings |
| `--returns`, `--returned` | Ratings, colors and cues that were changed on a player, and which of them are dealt with |
| `--tapes` | List or copy recordings made on a player |
| `--stick`, `--choose`, `--remember` | What belongs on this USB |
| `--probe`, `--drives`, `--drive`, `--format` | Look at a drive, or format it |
| `--check`, `--scan` | Check songs before an export, find the tempo of a new song |

## What keeps a USB safe

1. One program at a time writes to a USB. The others wait 5 seconds and then say so. A crash gives the USB free again, and nothing is left on it for this.
2. The new libraries are made in a private folder on the Mac, read back and compared with the order and with what was there.
3. A copy of both libraries and of every small file that will be replaced goes to `Data/usb`. It gets its name when all of it is on the disk.
4. Everything new goes into a work folder on the USB (`.nu-crate-update`), is saved to the drive and read back. Nothing at its final place has changed until now.
5. A journal in the work folder lists every file with its size and check sum: the new ones, the ones they replace and the ones that will leave. Then the new files are moved to their places, the libraries last. A move never writes over a file the journal does not know.
6. Every new file is compared with the journal. Only then the old ones are removed, each one only when it still is what NU CRATE wrote: it moves into the work folder first, is read there from start to end, and goes or comes back. The journal goes last.

If it is cut off before step 5, the USB still has its old library. After that `--recover` finishes the update when every new file is whole. Moves that are done already are not repeated. If a file is damaged, it brings the old library back. If neither side is whole, it deletes nothing and names the damaged files. The app runs it when the USB is connected again. A library it cannot read or that is damaged, a drive that changed since the preview or a file it does not know in its way stops the update before anything is written.

**Nothing on the USB is removed or replaced unless NU CRATE can prove that it wrote exactly this file.** That holds for songs, for each analysis file, for covers and for what an interrupted update left behind.

- A proof counts for the file that is there now, right before it goes, and never for a later step. A place that NU CRATE emptied is finished: what another program puts there afterwards stays, also after a repeat or a recovery, and the answer names it.
- A name proves nothing. A note of the run that made a file has to name it, and the file still has to hold what was written. A folder only goes when it is empty, and a `._` file counts as contents.
- While a file is copied its check sum is made. The record keeps it with the size and the date, for every file NU CRATE wrote. A file that was on the USB before, for example from Rekordbox, is never in there. A first export leaves its check sums in the temporary folder of the Mac, until `--remember` or the first update puts them into the record.
- Another size, or a date that differs by the smallest step the drive can store: the whole file is read and has to match the check sum in the record or in the receipt on the USB. Before a file goes it is always read whole, even when size and date are right. `quick` in the order leaves that last reading out.
- No check sum is known: size and exact date count for songs and analysis files of older records, everything else stays.
- New files get a date a few seconds before the update started. So a later change has another date, on FAT32 too, which only knows every second second.
- When something has to be renewed at such a place, the new song gets a free name beside it, new analysis files and covers get the next number.
- In the work folder the same rule holds. The record folder on the Mac keeps a list of what was put there. What it does not explain goes to a folder "NU CRATE set aside" with the date, at the top of the USB.
- Before a file or folder moves into the hold, and again before it is removed there, a line about it is on the Mac's disk. After a stop those lines say which places are finished. When they are missing, for example because another Mac repairs, no song, analysis file or cover is removed.
- On FAT32 and exFAT macOS treats `X` and `._X` as one. A `._X` that holds anything but macOS's own marks is looked for before each step, stays or is set aside, and is named.
- The record must not lie on the drive it describes, also not through a link.
- Inside the record folder no link is followed. Something of somebody else under one of our names, a file, a folder or a link, is never read as ours or written over. It moves to `….other-1` when the name is needed, and the answer names it.

All calls that remove, move, replace or create a file are in one small module, `Stick/src/hand.rs`, which asks for the proof and looks itself. `tests/hands.rs` reads the source and fails when such a call appears anywhere else, or when a file that works with the record opens something there itself.

Two kinds of files are replaced without that proof, and a copy of them goes to `Data/usb` first:

- The databases, the settings files and the receipt. They have fixed names, and players change them.
- Analysis files that are named in the library and carry the path of that very song inside, when its cues or its grid change. Rekordbox or a player may have written them. Any other file at that place stays.

The answer names files that stay in `stays` and says it in a sentence in `note`. Both are there only when there is something to say.

## What comes home from a USB

`--returns` compares a USB with the newest thing NU CRATE knows about it: the record of the last update, the receipt on the USB, or what this Mac saw there last time. It uses the same rules as `--preview`, so both tell the same story. It only reads the USB, also a write-protected one. `--returned` then remembers what was dealt with, and the same change never comes again. A new change on the player does.

What was seen is in `seen.bin` in the folder of the USB in the record: a few bytes per song, only for songs that differ from the record. `scan.bin` beside it is the last look.

`--tapes` copies recordings from `PIONEER REC` and Engine's `Sessions`. Each copy gets its name only when the recording is whole and the copy is the same as on the USB. A recording that was cut off stays on the USB and is named. `tapes.bin` in the record remembers every recording by its check sum, about 40 bytes each, for all USBs together. So a set is copied once, also when it was renamed on the USB or when the copy was moved or deleted.

| File | What it is about |
| --- | --- |
| `plan`, `choice`, `names`, `lists`, `loops` | What changes |
| `mirror`, `both`, `look` | The libraries as they are and as they will be |
| `judge`, `verify` | Checks before and after |
| `stick`, `carry`, `device` | Writing to the drive, one program at a time |
| `swap`, `stage`, `journal` | An update step by step, the work folder, the journal |
| `mend` | Finishing or taking back an update that was cut off |
| `grip` | The notes for each file that is removed, parked or put back on the USB, places that are finished |
| `owned`, `proof`, `finger` | Which files on the USB are ours, the check sums in the record, the samples of a song |
| `trail` | What an update put on the USB so far, kept on the Mac until it is done |
| `bond`, `ledger`, `twin`, `history` | What is remembered between updates |
| `known`, `seen`, `returns` | What was changed on a player, and what of it was seen |
| `tapes`, `whole`, `memory` | Recordings, whether they are finished, and which ones were copied |
| `together`, `pool`, `audio`, `scan` | Songs, several USBs at once |
| `format`, `player`, `progress` | Formatting, player settings, messages |

## Tests

`cargo test --offline` here and in `Stick`. These need more:

- `NU_UPDATE_VOLUMES`, `NU_MANY_VOLUMES` and `NU_NAME_VOLUMES` take mount points of your own FAT32 and exFAT disk images, with `:` between them. Everything on them is erased. `NU_MANY_ODD` takes four: a good one, one that is read only, one that is full and a copy of the first.
- `NU_HANDS_VOLUMES` takes the same two for the table over all callers of `hand`: something strange is put at every place, right before every step. `NU_HAND_VOLUMES` does it in `Stick` for the module alone.
- `NU_TAPE_VOLUMES` takes FAT32 and exFAT images for the recordings, `NU_TAPE_SMALL` one of about 560 MB that gets full, `NU_TAPE_PULL` with its disk in `NU_TAPE_NODE` one that is pulled out during the test.
- `NU_HOME_COUNT` makes the test of `--returns` larger, on the images in `NU_HOME_VOLUMES`, with the songs in `NU_HOME_ROOM`. `NU_LUCK` sets the number of random rounds of changes on a player.
- `NU_STICKS` in `Stick` takes a folder with finished exports. Every file in them is read, made again and compared.
- `NU_LONG` cuts an update off at every single step.

To compare two versions of this program:

```
cd Stick && cargo build --release --offline --example same
same OLD NEW ROOM                     the built-in stories
same OLD NEW ROOM --luck 1 100        random orders with random damage between them
same OLD NEW ROOM many long --times   500 songs and 100 long songs, with seconds and memory
same --folders ONE TWO                two finished USB folders
```

`ROOM` is an empty folder. The databases are compared row by row, everything else byte by byte, and so are the answers.
