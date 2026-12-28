# EncodeCraft

A batch media encoder in the style of the [ArtCraft](https://github.com/storytold) suite, written in Rust on the
suite's shared libraries. *EncodeCraft* is a working title.

**Status:** the conversion engine and a command line. The app window, queue, presets, hardware encoding, downloads
and watch folders are not built yet.

## What works

| | |
|---|---|
| Reads | MP4, MOV, MKV, WebM with H.264, H.265, ProRes, VP8, VP9, AV1, DNxHR or Motion JPEG; common audio files |
| Writes | H.264 + AAC (MP4), ProRes 422 + PCM (MOV), MP3, M4A, WAV, FLAC |
| Adjusts | picture size, frame rate, quality or bit rate, speed, channels |

Not yet: HDR to H.264 (refused with a message, because tone mapping is missing), deinterlacing (converted as it is,
with a warning), MPEG-2, AVI, MXF and MPEG-TS sources.

## Try it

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
- `apps/encodecraft-cli`: the command line.

Every craft-libs crate is pinned to one commit in `Cargo.toml`. Move them together, in a change of its own.

## Tests

```sh
cargo test --release
cargo clippy --all-targets
```

Some tests use an installed `ffmpeg` as an outside judge and skip themselves without it. EncodeCraft itself neither
contains nor calls FFmpeg.

## Licence

MIT OR Apache-2.0, at your option.
