# What the USB program is built from

This covers `Stick` and `Export` together. Everything comes from crates.io and is built without a network. No part of it is under GPL.
`symphonia` is under MPL-2.0: it may be used in a closed program as it is. If we ever change a file of it, that file has to be published. We did not change any.
SQLCipher (BSD 3-Clause, Zetetic LLC) and SQLite (public domain) come inside `libsqlite3-sys`. The BSD text has to be shown in the app's list of licenses, like the MIT, BSD, Zlib and Apache texts of the other parts.
The encryption SQLCipher calls and the key of `exportLibrary.db` come from macOS itself (Security and CommonCrypto). OpenSSL and `ring` are not in here. Do not set `OPENSSL_DIR` when building: SQLCipher would take that OpenSSL instead.
There is no MP3 encoder in here.

| Part | Version | License | What we use it for |
| --- | --- | --- | --- |
| arrayvec | 0.7.8 | MIT OR Apache-2.0 | comes with another part |
| bitflags | 1.3.2 | MIT/Apache-2.0 | comes with another part |
| bitflags | 2.13.1 | MIT OR Apache-2.0 | comes with another part |
| blake3 | 1.8.7 | CC0-1.0 OR Apache-2.0 OR Apache-2.0 WITH LLVM-exception | fast check sums |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | comes with another part |
| cfg-if | 1.0.4 | MIT OR Apache-2.0 | comes with another part |
| constant_time_eq | 0.4.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 | comes with another part |
| encoding_rs | 0.8.40 | (Apache-2.0 OR MIT) AND BSD-3-Clause | comes with another part |
| errno | 0.3.14 | MIT OR Apache-2.0 | comes with another part |
| extended | 0.1.0 | MIT | comes with another part |
| fallible-iterator | 0.3.0 | MIT/Apache-2.0 | comes with another part |
| fallible-streaming-iterator | 0.1.9 | MIT/Apache-2.0 | comes with another part |
| fastrand | 2.5.0 | Apache-2.0 OR MIT | comes with another part |
| foldhash | 0.2.0 | Zlib | comes with another part |
| getrandom | 0.4.3 | MIT OR Apache-2.0 | comes with another part |
| hashbrown | 0.17.1 | MIT OR Apache-2.0 | comes with another part |
| hashlink | 0.12.2 | MIT OR Apache-2.0 | comes with another part |
| itoa | 1.0.18 | MIT OR Apache-2.0 | comes with another part |
| lazy_static | 1.5.0 | MIT OR Apache-2.0 | comes with another part |
| libc | 0.2.189 | MIT OR Apache-2.0 | macOS calls |
| libsqlite3-sys | 0.38.2 | MIT | SQLite with SQLCipher, built into the program |
| log | 0.4.34 | MIT OR Apache-2.0 | comes with another part |
| memchr | 2.8.3 | Unlicense OR MIT | comes with another part |
| multiversion_no_op | 1.0.0 | Apache-2.0 OR MIT | comes with another part |
| num-complex | 0.4.6 | MIT OR Apache-2.0 | comes with another part |
| num-integer | 0.1.47 | MIT OR Apache-2.0 | comes with another part |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | comes with another part |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macOS calls |
| objc2-disk-arbitration | 0.3.2 | Zlib OR Apache-2.0 OR MIT | tells which drive a folder is on |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | comes with another part |
| primal-check | 0.3.4 | MIT OR Apache-2.0 | comes with another part |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | comes with another part |
| quote | 1.0.47 | MIT OR Apache-2.0 | comes with another part |
| realfft | 3.5.0 | MIT | spectrum for tempo and waves |
| rubato | 0.16.2 | MIT | changes the sample rate when a song is converted |
| rusqlite | 0.40.2 | MIT | opens exportLibrary.db |
| rustfft | 6.4.1 | MIT OR Apache-2.0 | comes with another part |
| rustix | 1.1.4 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | file calls |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | comes with another part |
| serde | 1.0.229 | MIT OR Apache-2.0 | our JSON |
| serde_core | 1.0.229 | MIT OR Apache-2.0 | comes with another part |
| serde_derive | 1.0.229 | MIT OR Apache-2.0 | comes with another part |
| serde_json | 1.0.151 | MIT OR Apache-2.0 | our JSON |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 | comes with another part |
| smallvec | 1.16.0 | MIT OR Apache-2.0 | comes with another part |
| strength_reduce | 0.2.4 | MIT OR Apache-2.0 | comes with another part |
| symphonia | 0.5.5 | MPL-2.0 | reads MP3, AAC, ALAC, FLAC, WAV and AIFF |
| symphonia-bundle-flac | 0.5.5 | MPL-2.0 | comes with another part |
| symphonia-bundle-mp3 | 0.5.5 | MPL-2.0 | comes with another part |
| symphonia-codec-aac | 0.5.5 | MPL-2.0 | comes with another part |
| symphonia-codec-alac | 0.5.5 | MPL-2.0 | comes with another part |
| symphonia-codec-pcm | 0.5.5 | MPL-2.0 | comes with another part |
| symphonia-core | 0.5.5 | MPL-2.0 | comes with another part |
| symphonia-format-isomp4 | 0.5.5 | MPL-2.0 | comes with another part |
| symphonia-format-riff | 0.5.5 | MPL-2.0 | comes with another part |
| symphonia-metadata | 0.5.5 | MPL-2.0 | comes with another part |
| symphonia-utils-xiph | 0.5.5 | MPL-2.0 | comes with another part |
| syn | 3.0.5 | MIT OR Apache-2.0 | comes with another part |
| tempfile | 3.27.0 | MIT OR Apache-2.0 | private folders |
| tinyvec | 1.13.2 | Zlib OR Apache-2.0 OR MIT | comes with another part |
| tinyvec_macros | 0.1.1 | MIT OR Apache-2.0 OR Zlib | comes with another part |
| transpose | 0.2.3 | MIT OR Apache-2.0 | comes with another part |
| unicode-ident | 1.0.24 | (MIT OR Apache-2.0) AND Unicode-3.0 | comes with another part |
| unicode-normalization | 0.1.25 | MIT OR Apache-2.0 | Unicode forms of names |
| zmij | 1.0.23 | MIT | comes with another part |

Only used while building, not part of the program:

| Part | Version | License |
| --- | --- | --- |
| autocfg | 1.5.1 | Apache-2.0 OR MIT |
| autocfg | 1.5.2 (only when `Stick` is built alone) | Apache-2.0 OR MIT |
| cc | 1.4.5 | MIT OR Apache-2.0 |
| find-msvc-tools | 0.1.12 | MIT OR Apache-2.0 |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 |
| rustversion | 1.0.23 | MIT OR Apache-2.0 |
| shlex | 2.0.1 | MIT OR Apache-2.0 |
| vcpkg | 0.2.15 | MIT/Apache-2.0 |

In the lock files, but not built on a Mac with an Apple chip (`cargo tree --target aarch64-apple-darwin` does not name them). They belong to Windows, Linux, the web and other processors. A build for Intel Macs would take some of them. "Not checked" means that the package is not on this Mac, so its license could not be read without a network.

| Part | Version | Comes with | License |
| --- | --- | --- | --- |
| bumpalo | 3.20.3 | wasm-bindgen-macro-support | MIT OR Apache-2.0 |
| core_detect | 1.0.0 | encoding_rs | not checked |
| cpufeatures | 0.3.1 | blake3 | MIT OR Apache-2.0 |
| hashbrown | 0.16.1 | rsqlite-vfs | not checked |
| js-sys | 0.3.105 | sqlite-wasm-rs | not checked |
| linux-raw-sys | 0.12.1 | rustix | not checked |
| multiversion | 0.8.0 (only in `Export`) | encoding_rs | not checked |
| multiversion | 0.8.1 (only in `Stick`) | encoding_rs | not checked |
| multiversion-macros | 0.8.0 (only in `Export`) | multiversion | not checked |
| multiversion-macros | 0.8.1 (only in `Stick`) | multiversion | not checked |
| r-efi | 6.0.0 | getrandom | not checked |
| rsqlite-vfs | 0.1.1 | sqlite-wasm-rs | not checked |
| sqlite-wasm-rs | 0.5.5 | rusqlite | not checked |
| syn | 2.0.119 | multiversion-macros | MIT OR Apache-2.0 |
| target-features | 0.1.6 | multiversion, multiversion-macros | not checked |
| thiserror | 2.0.20 | rsqlite-vfs | MIT OR Apache-2.0 |
| thiserror-impl | 2.0.20 | thiserror | MIT OR Apache-2.0 |
| wasm-bindgen | 0.2.128 | js-sys, sqlite-wasm-rs | not checked |
| wasm-bindgen-macro | 0.2.128 | wasm-bindgen | not checked |
| wasm-bindgen-macro-support | 0.2.128 | wasm-bindgen-macro | not checked |
| wasm-bindgen-shared | 0.2.128 | wasm-bindgen, wasm-bindgen-macro-support | not checked |
| windows-link | 0.2.1 | windows-sys | not checked |
| windows-sys | 0.61.2 | errno, rustix, tempfile | not checked |
