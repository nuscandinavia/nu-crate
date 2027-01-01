# Security

## Report a problem

Do not open a public issue for a security problem. Open the Security tab of this repository and choose "Report a vulnerability". If private reporting is unavailable, ask the maintainers for a private contact without disclosing details.

Please include the following details.

- the version of NU CRATE and of macOS
- the steps, with a made-up file if one is needed
- what an attacker could read, change or start

Keep database keys, account credentials, music, libraries and the NU CRATE data folder out of reports. Use a small synthetic file if needed.

Please coordinate disclosure with the maintainers.

## Supported versions

Only the latest version gets security fixes.

## In scope

| Area | Examples |
| --- | --- |
| Files from others | A song, cover, playlist, zip file or controller layout that makes NU CRATE run code, write outside its folders or fill the disk |
| USBs | A prepared USB that does harm when it is connected, updated or read by Instant Import |
| Rekordbox library | An unintended write, an incorrect restore or a lost backup |
| Formatting and deleting | A way to format the wrong drive, or to delete a file that was not chosen |
| Codex | A way to start a program other than OpenAI's, to send more than [PRIVACY.md](../Studio/PRIVACY.md) says, or to send while Codex is off |
| Analysis engine | A way out of its sandbox. The engine is closed, but reports are welcome. |
| Update checks | An unexpected network destination or a release link outside the configured repository |

## Out of scope

- Problems that need full control of the Mac or of the user account first
- Problems in Rekordbox, Codex, macOS or the firmware of a player. Report these to their makers.
- Builds with changes by others

## How NU CRATE is protected

- The app uses the hardened runtime. The only entitlement is audio input, for the microphone.
- The app is not in the macOS App Sandbox. It can read and write the files your user account can, within the folder permissions of macOS.
- Local analysis uses the supplied engine sandbox profile. The model download runs separately.
- NU CRATE checks the Codex executable’s identifier and signing team. Track checks request a read-only sandbox in an empty folder with shell commands and web search disabled.
- Update checks follow HTTPS redirects only to GitHub and selected GitHub asset hosts. The app validates the release page against the configured repository. You download and install updates yourself.
- Every publish to Rekordbox is tried on a copy and backed up first. See [Your Rekordbox library](../Studio/README.md#your-rekordbox-library).
