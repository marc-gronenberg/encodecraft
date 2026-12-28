//! Puts the picture of one file and the sound of another into one, as they are.

use crate::job::Control;
use crate::{Error, Result};
use craft_media::isobmff::{self, Brand, ByteSource, Mp4Writer, TrackConfig, WriteSample, WriterOptions};
use craft_media::matroska::{self, MkvWriter, MuxOptions, TrackSpec};
use std::fs::File;
use std::path::Path;

fn damaged(e: impl std::fmt::Display) -> Error {
    Error::Damaged(e.to_string())
}

fn written(e: impl std::fmt::Display) -> Error {
    Error::Encode(e.to_string())
}

fn open(path: &Path) -> Result<File> {
    File::open(path).map_err(|source| Error::Open { path: path.into(), source })
}

/// Writes the picture of `video` and the sound of `audio` to `output`, without coding either again. Both files are MP4,
/// or both are WebM, and `output` gets the same type.
pub fn join(video: &Path, audio: &Path, output: &Path, control: &Control) -> Result<()> {
    copy(&[(video, Part::Picture), (audio, Part::Sound)], output, control)
}

/// Writes the sound of `input`, an MP4 or WebM file, to `output` as it is; the type stays the same.
pub fn sound_of(input: &Path, output: &Path, control: &Control) -> Result<()> {
    copy(&[(input, Part::Sound)], output, control)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Picture,
    Sound,
}

impl Part {
    fn missing(self) -> Error {
        match self {
            Part::Picture => Error::NoVideo,
            Part::Sound => Error::NoAudio,
        }
    }
}

fn copy(parts: &[(&Path, Part)], output: &Path, control: &Control) -> Result<()> {
    let files = parts.iter().map(|(path, part)| Ok((open(path)?, *part))).collect::<Result<Vec<_>>>()?;
    let folder = output.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let new = tempfile::NamedTempFile::new_in(folder)?;
    let webm = |file: &File| -> Result<bool> {
        let mut head = [0; 4];
        ByteSource::read_at(file, 0, &mut head)?;
        Ok(head == [0x1A, 0x45, 0xDF, 0xA3])
    };
    let kinds = files.iter().map(|(file, _)| webm(file)).collect::<Result<Vec<_>>>()?;
    if kinds.iter().all(|webm| *webm) {
        mkv(&files, new.reopen()?, control)?;
    } else if kinds.iter().any(|webm| *webm) {
        return Err(Error::Unsupported("picture and sound from different file types".into()));
    } else {
        mp4(&files, new.reopen()?, control)?;
    }
    new.persist_noclobber(output).map_err(|e| match e.error.kind() {
        std::io::ErrorKind::AlreadyExists => Error::OutputExists(output.into()),
        _ => Error::Io(e.error),
    })?;
    Ok(())
}

/// The tracks' packets by time, as (track, packet).
fn by_time(times: &[Vec<f64>]) -> Vec<(usize, usize)> {
    let mut next = vec![0; times.len()];
    let mut order = Vec::with_capacity(times.iter().map(Vec::len).sum());
    let time = |track: usize, packet: usize| times[track].get(packet).copied();
    while let Some(track) = (0..times.len())
        .filter(|track| time(*track, next[*track]).is_some())
        .min_by(|a, b| time(*a, next[*a]).unwrap_or(f64::MAX).total_cmp(&time(*b, next[*b]).unwrap_or(f64::MAX)))
    {
        order.push((track, next[track]));
        next[track] += 1;
    }
    order
}

fn mp4(files: &[(File, Part)], new: File, control: &Control) -> Result<()> {
    let sources = files.iter().map(|(file, _)| isobmff::open(file).map_err(damaged)).collect::<Result<Vec<_>>>()?;
    let mut writer = Mp4Writer::new(new, WriterOptions::new(Brand::Mp4)).map_err(written)?;
    let (mut at, mut to, mut times) = (Vec::new(), Vec::new(), Vec::new());
    for (source, (_, part)) in sources.iter().zip(files) {
        let kind = if *part == Part::Picture { isobmff::TrackKind::Video } else { isobmff::TrackKind::Audio };
        let from = source.track_of_kind(kind).ok_or(part.missing())?;
        let track = &source.tracks[from];
        let mut config = TrackConfig::new(track.decoded_entry().ok_or_else(|| damaged("a track without a description"))?.clone(), track.timescale);
        config.language.clone_from(&track.language);
        config.media_start = (track.edit_offset < 0).then_some(-track.edit_offset);
        config.roll_distance = (*part == Part::Sound).then_some(-1);
        at.push(from);
        to.push(writer.add_track(config).map_err(written)?);
        times.push(track.samples.iter().map(|s| s.dts as f64 / f64::from(track.timescale.max(1))).collect());
    }
    let order = by_time(&times);
    for (done, (i, packet)) in order.iter().copied().enumerate() {
        control.check()?;
        let s = &sources[i].tracks[at[i]].samples[packet];
        let data = sources[i].read_sample(&files[i].0, at[i], packet).map_err(damaged)?;
        let composition_offset = i32::try_from(s.pts - s.dts).map_err(damaged)?;
        writer.write_sample(to[i], WriteSample { data: &data, duration: s.duration, composition_offset, is_sync: s.is_sync }).map_err(written)?;
        control.set(done as f64 / order.len() as f64);
    }
    writer.finish_faststart_with_progress(|_, _| control.check().is_ok()).map_err(written)?.ok_or(Error::Cancelled)?;
    Ok(())
}

fn mkv(files: &[(File, Part)], new: File, control: &Control) -> Result<()> {
    let sources = files.iter().map(|(file, _)| matroska::open(file).map_err(damaged)).collect::<Result<Vec<_>>>()?;
    let (mut at, mut specs, mut times) = (Vec::new(), Vec::new(), Vec::new());
    for (source, (_, part)) in sources.iter().zip(files) {
        let kind = if *part == Part::Picture { matroska::TrackKind::Video } else { matroska::TrackKind::Audio };
        let from = source.track_of_kind(kind).ok_or(part.missing())?;
        let track = &source.tracks[from];
        at.push(from);
        let mut spec = TrackSpec::new(track.kind, track.codec_id.clone());
        spec.codec_private.clone_from(&track.codec_private);
        spec.default_duration_ns = track.default_duration_ns;
        spec.codec_delay_ns = track.codec_delay_ns;
        spec.seek_pre_roll_ns = track.seek_pre_roll_ns;
        spec.video_size = track.video.as_ref().map(|v| (v.pixel_width, v.pixel_height));
        spec.color = track.video.as_ref().and_then(|v| v.color.clone());
        spec.audio = track.audio.as_ref().map(|a| (a.sampling_frequency, a.channels, a.bit_depth));
        specs.push(spec);
        times.push(track.samples.iter().map(|s| track.ticks_to_ns(s.pts) as f64 / 1e9).collect());
    }
    let options =
        MuxOptions { doc_type: "webm".into(), writing_app: concat!("EncodeCraft ", env!("CARGO_PKG_VERSION")).into(), ..MuxOptions::default() };
    let mut writer = MkvWriter::new(new, specs, options).map_err(written)?;
    let order = by_time(&times);
    for (done, (i, packet)) in order.iter().copied().enumerate() {
        control.check()?;
        let track = &sources[i].tracks[at[i]];
        let s = &track.samples[packet];
        let data = sources[i].read_sample(&files[i].0, at[i], packet).map_err(damaged)?;
        // The file's times are rounded, the delay before its first packet is not.
        let at_ns = track.ticks_to_ns(s.pts).max(-(track.codec_delay_ns as i64));
        writer.write_frame(i, at_ns, s.keyframe, &data, None).map_err(written)?;
        control.set(done as f64 / order.len() as f64);
    }
    writer.finish().map_err(written)?;
    Ok(())
}
