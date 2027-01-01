# Releasing NU CRATE

Configured builds request `latest.json` from the latest GitHub release. Settings › About shows the result and links to the release page. NU CRATE leaves downloading and installing the app to the user.

## Before the first release

Check that `NUReleases` in `Ship/Info.plist` points to `nuscandinavia/nu-crate` and `source` in `Ship/extra.json` contains its full HTTPS URL. An empty `NUReleases` disables update checks. An empty `source` hides the source link. Keep the repository address stable and enable private vulnerability reporting.

Rehearse updates with two versions in a test repository. Confirm the first offers the second. Restore the public repository settings before rebuilding. Finalize [engine terms](ENGINE-TERMS.md) before distributing the engine.

## Prepare the files

1. From `Studio/`, run `./ship.sh fetch` and `./test.sh`. The version is the date of the build, such as 2027-02-14. Choose a higher integer build. Write `notes.md` beside `ship.sh`. For the finished app, supply `ANALYZER`, `NU_REKORDBOX_KEY` and `NU_USB_KEY` privately in the build environment. See [Build from source](README.md#build-from-source). This example uses version and tag `2027-02-14` and build 12. Without `VERSION` the script takes today's date.

   ```sh
   VERSION=2027-02-14 BUILD=12 IDENTITY="Developer ID Application: …" STAMP=--timestamp ./ship.sh
   ```

   Confirm the printed version, build, repository and “NU CRATE is complete” message. A build without analysis can also pass. The draft `build/ship/latest.json` still needs the final download size and SHA-256.

2. Notarize the app. Save your Apple login once with `xcrun notarytool store-credentials PROFILE`, then use that name.

   ```sh
   ./ship.sh notarize PROFILE
   ```

   This checks the app, submits it to Apple and waits. On acceptance it staples and validates the ticket, verifies the signature, checks Gatekeeper and writes `build/ship/NU-CRATE-2027-02-14.zip`. It then fills in the size and SHA-256 in `latest.json`. To resume a pending submission for the same build, append its submission ID to the command.

3. Check the printed version, build, minimum macOS, size, SHA-256 and page against the app and ZIP.

   For a DMG, build it from the stapled app, notarize and staple it, then run `build/ship/target/tools/release/ship-tools seal build/ship/latest.json <file.dmg>`. Verify the app inside yourself. Adjust the filename below and the README install instructions.

## Publish on GitHub

Use the public repository and tag the exact source commit that produced the app. Push the tag before using `--verify-tag`. Upload both files to a draft.

```sh
cd build/ship
repo=nuscandinavia/nu-crate
gh release create 2027-02-14 --repo "$repo" --verify-tag --draft --title "NU CRATE 2027-02-14" --notes-file ../../notes.md NU-CRATE-2027-02-14.zip latest.json
```

Check the draft’s notes and exact filename `latest.json`. On a clean Mac or account, download the draft ZIP and follow [Install](README.md#install). Verify launch, permissions, playback and analysis, then publish and restore a test library and export to a spare USB. Confirm the source link in Settings › About opens the public repository.

Publish the draft as the latest stable release and compare both public files with the local copies. Stop if either comparison fails.

```sh
gh release edit 2027-02-14 --repo "$repo" --draft=false --latest
base="https://github.com/$repo/releases/latest/download"
curl -fsSL "$base/latest.json" | cmp - latest.json
curl -fsSL "$base/NU-CRATE-2027-02-14.zip" | cmp - NU-CRATE-2027-02-14.zip
```

In the previous version, pause playback and press **Check now** in Settings › About. Confirm that 2027-02-14 appears on a compatible Mac and **Open release page** opens the correct tag.

## Withdraw a bad release

Mark the bad release as a prerelease. Explicitly select the last good release as latest if one exists.

```sh
gh release edit 2027-02-14 --repo "$repo" --prerelease
gh release edit 2027-01-01 --repo "$repo" --latest
curl -fsSL "$base/latest.json"
```

Check that the response names the good version. If there is no previous release, confirm the URL returns 404. The app removes the offer at its next successful check or on HTTP 404 or 410. Other errors preserve the last valid result. Warn readers at the top of the bad release notes and remove the download if possible.

Publish a fix with a later date and a higher build, such as 2027-02-15 (13). A second release on the same day gets a number, such as 2027-02-14.2. The app compares the dates first and uses the build to tell packages with the same date apart. **Always increase the build, even after a withdrawn release.** Reusing a pair leaves installed copies unable to detect the fix. Never replace published files in place.

## Keep the format compatible

Keep all six fields in a UTF-8 JSON object of at most 65,536 bytes. The string `version` is a date as YYYY-MM-DD, with `.2` to `.99` for more releases on one day. The string `minimum` contains one to four dot-separated numbers, each one to nine digits without leading zeros. Use the generated GitHub tag URL for `page` and 64 hexadecimal digits for `sha256`. Both `build` and `size` (bytes) must be positive integers below 2⁴⁰.

`./test.sh tools` covers the update logic and packaging tools. For the [UpdateLook bench](Bench/UpdateLook.swift), check that `UpdateLook @` is in [Bench/list.txt](Bench/list.txt) before running `./test.sh app UpdateLook`. Verify that the output names UpdateLook. The runner rejects unlisted tests.
