# EncodeCraft

A batch media encoder in the style of the [ArtCraft](https://github.com/storytold) suite, written in Rust on the
suite's shared libraries. *EncodeCraft* is a working title.

**Status:** the conversion engine, a command line, and the app window with its queue, presets, downloads and watched
folders in English and German. A disk image for the Mac is built by hand or by GitHub.

## What works

| | |
|---|---|
| Reads | MP4, MOV, MKV, WebM with H.264, H.265, ProRes, VP8, VP9, AV1, DNxHR, APV or Motion JPEG; common audio files |
| Writes | H.264 and H.265 (MP4, MOV, MKV, MPEG-TS), ProRes 422 (MOV, MXF), MP3, M4A, WAV, FLAC |
| Writes, once switched on in the settings | AV1 (MP4, MKV, WebM), VP9 (WebM, MKV), DNxHR (MOV, MXF), APV and Hap (MOV), Motion JPEG (MOV, AVI), MPEG-2 (MPEG-TS), MPEG-4 Part 2 (AVI), Opus, Vorbis, ALAC, AIFF, AC-3, E-AC-3 |
| Adjusts | file type, picture size, frame rate, quality or bit rate, speed, channels |

On a Mac, H.264 and H.265 are made by its hardware encoder where that can do what is asked for: 8-bit BT.709 video,
and constant quality only on Apple silicon. The built-in encoder does the rest, and everything on other systems.

HDR video stays HDR in H.265, AV1, ProRes, APV and DNxHR HQX. The other formats refuse it with a message, because tone
mapping is missing. Interlaced video is converted as it is, with a warning. MPEG-2, MPEG-4 Part 2, Hap, AVI, MXF and
MPEG-TS are written but not read yet.

## The window

The window is laid out like a classic media encoder. At the left are the media browser, with the folders of the
computer, and the preset browser. At the right is the queue, with the watched folders behind it, and below it what is
being encoded, with a preview and the time left. Every panel can be moved, resized, maximised and hidden; *Window* >
*Reset Workspace* brings the first arrangement back.

- A source in the queue holds one or more outputs, each with its own format, preset and file.
- Drag a preset onto an output to change it, or onto a source to add another output. Drag files in from the media
  browser or from the system.
- Double-click an output for its export settings.
- The preset used last is the one the next files get.

## Downloads

*Download from Link…* takes the link of a video, a sound or a list of them, and either keeps the files as they are or
converts them with the preset used last. Two separate programs do the fetching:
[yt-dlp](https://github.com/yt-dlp/yt-dlp), and [Deno](https://deno.com), which yt-dlp needs for some pages such as
YouTube. EncodeCraft contains neither. It uses the copies on your computer, or, once you agree, gets the official ones
from GitHub, checks them against their published checksums and keeps them in a folder of its own. Picture and sound
that come apart are joined without coding them again. Download only what you are allowed to.

## Watched folders

*Add Watched Folder…* puts every media file that arrives in a folder into the queue with a preset, while the app runs.
*Auto-Encode Watched Folders* above the queue decides whether that also starts the queue. The results go to the folder `EncodeCraft` inside it. Folders within a watched one are left alone.

## Try it

The window takes files by drag and drop, from its *Add Source…* panel, or as arguments:

```sh
cargo run --release -p encodecraft-app
```

The command line:

```sh
cargo build --release
./target/release/encodecraft probe clip.mov
./target/release/encodecraft convert clip.mov --format h264 --max-size 1920x1080
./target/release/encodecraft convert clip.mov --format mp3 --audio-kbps 256
```

The output lands beside the source unless `--output` says otherwise. Existing files stay untouched without
`--overwrite`, and an output appears only once it is complete.

### As a Mac app

On a Mac, `packaging/macos/package.sh` builds `target/dist/EncodeCraft-<version>.dmg` for Apple and Intel processors.
The *Mac package* workflow does the same on GitHub and keeps the image with its run. The app is not notarized by Apple
yet, so macOS stops it at the first start: open *System Settings*, *Privacy & Security* and choose *Open Anyway*.

## Layout

- `crates/core`: the engine. No user interface, no network.
- `crates/platform`: the hardware encoder of a Mac. The only crate that calls the system directly.
- `crates/queue`: the queue, the presets and the watched folders. It runs without a window.
- `crates/fetch`: the downloads. It runs yt-dlp as a program of its own.
- `apps/encodecraft-cli`: the command line, `encodecraft`.
- `apps/encodecraft-app`: the window, `encodecraft-app`. Its translations are in `locales/`, keyed by the English text.

Every craft-libs crate is pinned to one commit in `Cargo.toml`. Move them together, in a change of its own.

## Tests

```sh
cargo test --release
cargo clippy --all-targets
```

`cargo test -p encodecraft-app pictures -- --ignored` writes pictures of the window to the folder `ENCODECRAFT_SHOTS`,
with the files of `ENCODECRAFT_SHOT_FILES` in the queue.

`cargo test -p encodecraft-fetch -- --ignored` gets the official yt-dlp and Deno and downloads the links in
`ENCODECRAFT_LINKS`.

Some tests use an installed `ffmpeg` as an outside judge and skip themselves without it. EncodeCraft itself neither
contains nor calls FFmpeg.

## Licence

MIT OR Apache-2.0, at your option. `NOTICE` names the parts taken from other projects.
