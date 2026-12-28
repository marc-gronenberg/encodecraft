# EncodeCraft

A batch media encoder in the style of the [ArtCraft](https://github.com/storytold) suite, written in Rust on the
suite's shared libraries. *EncodeCraft* is a working title.

**Status:** the conversion engine, a command line, and the app window with its queue, presets and settings in English
and German. Hardware encoding, the optional formats, downloads and watch folders are not built yet.

## What works

| | |
|---|---|
| Reads | MP4, MOV, MKV, WebM with H.264, H.265, ProRes, VP8, VP9, AV1, DNxHR or Motion JPEG; common audio files |
| Writes | H.264 + AAC (MP4), ProRes 422 + PCM (MOV), MP3, M4A, WAV, FLAC |
| Adjusts | picture size, frame rate, quality or bit rate, speed, channels |

Not yet: HDR to H.264 (refused with a message, because tone mapping is missing), deinterlacing (converted as it is,
with a warning), MPEG-2, AVI, MXF and MPEG-TS sources.

## Try it

The window takes files by drag and drop, from its Add Files panel, or as arguments:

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

## Layout

- `crates/core`: the engine. No user interface, no network.
- `crates/queue`: the queue and the presets. It runs without a window.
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

Some tests use an installed `ffmpeg` as an outside judge and skip themselves without it. EncodeCraft itself neither
contains nor calls FFmpeg.

## Licence

MIT OR Apache-2.0, at your option.
