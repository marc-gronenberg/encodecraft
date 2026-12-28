use crate::movie::Movie;
use crate::picture::{fitted, prepare};
use crate::sound::Sound;
use crate::source::{Colour, Source, VideoTrack};
use crate::video_out::{VideoOut, target};
use crate::{Container, Error, OutputFormat, Result, Settings, ogg};
use craft_audio::{EncodeFormat, EncodeOptions, FileEncoder};
use craft_video::frame::FieldOrder;
use craft_video::frame::VideoFrame;
use serde::Serialize;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

/// Audio frames handled at a time.
pub(crate) const BLOCK: usize = 4096;
pub(crate) const AAC_RATES: [u32; 13] = [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];
const AC3_RATES: [u32; 3] = [48_000, 44_100, 32_000];
const OPUS_RATES: [u32; 1] = [48_000];
const MP3_RATES: [u32; 6] = [48_000, 44_100, 32_000, 24_000, 22_050, 16_000];

/// One file to convert.
#[derive(Clone, Debug)]
pub struct Job {
    pub input: PathBuf,
    pub output: PathBuf,
    pub settings: Settings,
    /// Replace a file already at `output`. Without it that is [`Error::OutputExists`].
    pub overwrite: bool,
}

/// Shared with a running job: how far it is, and the way to stop it.
#[derive(Debug, Default)]
pub struct Control {
    cancelled: AtomicBool,
    progress: AtomicU32,
}

impl Control {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// From 0.0 to 1.0. It is 1.0 only once the output is in place.
    pub fn progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }

    fn set(&self, done: f64) {
        self.progress.store((done as f32).to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.cancelled.load(Ordering::Relaxed) { Err(Error::Cancelled) } else { Ok(()) }
    }
}

/// Something the person should know about a file that did convert.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Warning {
    /// The source is interlaced and was not deinterlaced.
    Interlaced,
    /// The source's transparency is not in the output.
    TransparencyLost,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub seconds: f64,
    pub video_frames: u64,
    pub size: Option<(u32, u32)>,
    pub bytes: u64,
    /// Whether the machine's own encoder made the pictures.
    pub hardware: bool,
    pub warnings: Vec<Warning>,
}

/// Runs `job` to its end. The output appears under its name only when it is complete; a failed or
/// cancelled job leaves nothing behind.
pub fn convert(job: &Job, control: &Control) -> Result<Report> {
    job.settings.check()?;
    control.set(0.0);
    let source = Source::open(&job.input)?;
    if job.output.exists() {
        if job.output.canonicalize()? == job.input.canonicalize()? {
            return Err(Error::OutputIsInput);
        }
        if !job.overwrite {
            return Err(Error::OutputExists(job.output.clone()));
        }
    }
    let folder = job.output.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut builder = tempfile::Builder::new();
    builder.prefix(".encodecraft-").suffix(".partial");
    #[cfg(unix)]
    builder.permissions(std::os::unix::fs::PermissionsExt::from_mode(0o666));
    let part = builder.tempfile_in(folder).map_err(|source| Error::Open { path: folder.into(), source })?;

    let mut report = if job.settings.format.has_video() {
        write_movie(&source, &job.settings, part.as_file().try_clone()?, control)?
    } else {
        write_audio(&source, &job.settings, part.as_file().try_clone()?, control)?
    };
    control.check()?;
    part.as_file().sync_all()?;
    report.bytes = part.as_file().metadata()?.len();
    let saved = if job.overwrite { part.persist(&job.output) } else { part.persist_noclobber(&job.output) };
    saved.map_err(|e| match e.error.kind() {
        std::io::ErrorKind::AlreadyExists => Error::OutputExists(job.output.clone()),
        _ => Error::Io(e.error),
    })?;
    control.set(1.0);
    Ok(report)
}

/// The writer of a sound file.
enum AudioOut {
    File(Box<FileEncoder<File>>),
    Ogg(ogg::Writer),
}

fn write_audio(source: &Source, settings: &Settings, file: File, control: &Control) -> Result<Report> {
    let bps = settings.audio_kbps.saturating_mul(1000);
    let (options, rates, most): (_, &[u32], _) = match settings.format {
        OutputFormat::Mp3 => (EncodeOptions::new(EncodeFormat::Mp3).with_bitrate(bps), &MP3_RATES, 2),
        OutputFormat::M4a => (EncodeOptions::new(EncodeFormat::Aac).with_bitrate(bps), &AAC_RATES, 8),
        OutputFormat::Flac => (EncodeOptions::new(EncodeFormat::Flac), &[], 8),
        OutputFormat::Alac => (EncodeOptions::new(EncodeFormat::Alac), &[], 8),
        OutputFormat::Aiff => (EncodeOptions::new(EncodeFormat::Aiff), &[], u16::MAX),
        OutputFormat::Ac3 => (EncodeOptions::new(EncodeFormat::Ac3).with_bitrate(bps), &AC3_RATES, 6),
        OutputFormat::Eac3 => (EncodeOptions::new(EncodeFormat::Eac3).with_bitrate(bps), &AC3_RATES, 6),
        OutputFormat::Opus => (EncodeOptions::new(EncodeFormat::Ogg).with_bitrate(bps), &OPUS_RATES, 8),
        // Ogg orders the speakers of surround sound its own way.
        OutputFormat::Vorbis => (EncodeOptions::new(EncodeFormat::Ogg).with_bitrate(bps), &[], 2),
        _ => (EncodeOptions::new(EncodeFormat::Wav), &[], u16::MAX),
    };
    let mut sound = Sound::open(source, settings.channels, rates, most)?;
    let total = sound.seconds();
    let options = options.with_layout(sound.layout);
    let mut encoder = match settings.format {
        OutputFormat::Opus | OutputFormat::Vorbis => AudioOut::Ogg(ogg::Writer::new(file, settings, &options, &sound)?),
        _ => AudioOut::File(Box::new(FileEncoder::new(file, &options, sound.sample_rate, sound.layout.channels())?)),
    };
    let mut frames = 0u64;
    loop {
        control.check()?;
        let block = sound.read(BLOCK)?;
        let n = block.first().map_or(0, Vec::len);
        if n == 0 {
            break;
        }
        match &mut encoder {
            AudioOut::File(encoder) => encoder.write(&block, n)?,
            AudioOut::Ogg(writer) => writer.write(&block, n)?,
        }
        frames += n as u64;
        control.set((frames as f64 / f64::from(sound.sample_rate) / total.max(1e-3)).min(0.99));
    }
    match encoder {
        AudioOut::File(encoder) => drop(encoder.finish()?),
        AudioOut::Ogg(writer) => writer.finish()?,
    }
    Ok(Report { seconds: frames as f64 / f64::from(sound.sample_rate), video_frames: 0, size: None, bytes: 0, hardware: false, warnings: Vec::new() })
}

/// Decodes the whole track into `out`. Ends early, without an error, when the receiver is gone.
fn decode(source: &Source, video: &VideoTrack, out: &SyncSender<Result<(VideoFrame, f64)>>) {
    let run = || -> Result<()> {
        let error = |e: craft_video::VideoError| match e {
            craft_video::VideoError::Unsupported(what) => Error::Unsupported(what.to_string()),
            other => Error::Damaged(other.to_string()),
        };
        if video.params.codec == craft_media::CodecId::Unknown {
            return Err(Error::Unsupported("this video codec".into()));
        }
        let mut decoder = craft_video::TrackDecoder::new(&video.params).map_err(error)?;
        for i in 0..=video.packet_count() {
            // The packet's number stands in for its time, so no clock is rounded on the way.
            let (frames, own) = if i < video.packet_count() {
                (decoder.decode(&source.read_video_packet(i)?, i as i64).map_err(error)?, i)
            } else {
                (decoder.flush().map_err(error)?, i.saturating_sub(1))
            };
            for frame in frames {
                let packet = frame.pts.and_then(|p| usize::try_from(p).ok()).unwrap_or(own);
                if out.send(Ok((frame, video.seconds(packet)))).is_err() {
                    return Ok(());
                }
            }
        }
        Ok(())
    };
    if let Err(e) = run() {
        // Nobody left to tell means the job has already failed.
        let _ = out.send(Err(e));
    }
}

fn write_movie(source: &Source, settings: &Settings, file: File, control: &Control) -> Result<Report> {
    let video = source.video.as_ref().ok_or(Error::NoVideo)?;
    // Ask for the sound first: a file whose sound cannot be read should fail before the long part.
    let container = settings.container().ok_or(Error::NoVideo)?;
    let sound = if source.has_audio {
        let rates: &[u32] = match (container, settings.format.has_audio_rate()) {
            (Container::WebM, _) => &OPUS_RATES,
            (_, true) => &AAC_RATES,
            (_, false) => &[],
        };
        Some(Sound::open(source, settings.channels, rates, 8)?)
    } else {
        None
    };
    std::thread::scope(|scope| {
        let (send, frames) = sync_channel(4);
        scope.spawn(move || decode(source, video, &send));
        encode_movie(video, sound, settings, container, file, control, frames)
    })
}

fn encode_movie(
    video: &VideoTrack,
    sound: Option<Sound>,
    settings: &Settings,
    container: Container,
    file: File,
    control: &Control,
    frames: Receiver<Result<(VideoFrame, f64)>>,
) -> Result<Report> {
    let mut frames = frames.into_iter().peekable();
    let first = match frames.next_if(|f| f.is_err()) {
        Some(Err(e)) => return Err(e),
        _ => match frames.peek() {
            Some(Ok((frame, _))) => frame,
            _ => return Err(Error::Damaged("no picture could be decoded".into())),
        },
    };
    let turned = |(a, b): (u32, u32)| if video.turns % 2 == 1 { (b, a) } else { (a, b) };
    let stated = Colour { primaries: first.color.primaries, transfer: first.color.transfer, matrix: first.color.matrix };
    let colour = video.colour.or(stated).or(Colour::assumed(first.width().min(first.height())));
    if colour.is_hdr() && !settings.holds_hdr() {
        return Err(Error::HdrNeedsToneMapping);
    }
    let mut warnings = Vec::new();
    if first.field_order != FieldOrder::Progressive {
        warnings.push(Warning::Interlaced);
    }
    if first.alpha().is_some() {
        warnings.push(Warning::TransparencyLost);
    }
    let mut aspect = turned(video.pixel_aspect.or(first.sar).filter(|(w, h)| *w > 0 && *h > 0).unwrap_or((1, 1)));
    let mut natural = turned((first.width(), first.height()));
    // The Matroska writer has no field for pixels that are not square, so those are made square.
    if matches!(container, Container::Mkv | Container::WebM) && aspect.0 != aspect.1 {
        natural.0 = (f64::from(natural.0) * f64::from(aspect.0) / f64::from(aspect.1)).round() as u32;
        aspect = (1, 1);
    }
    let size = fitted(natural, settings.max_size);
    let to = target(settings, size, colour);
    let rate = settings.frame_rate.unwrap_or(video.frame_rate);

    let mut encoder = VideoOut::new(settings, to, rate, colour, aspect)?;
    let planes = prepare(first, video.turns, colour, to)?;
    let coded = encoder.first(&planes)?;
    let mut movie = Movie::start(&encoder, sound, settings, container, file, rate, colour, aspect)?;
    movie.write_video(coded)?;
    let total = ((video.end * rate.as_f64()).round() as i64).max(1);
    let seconds_of = |n: i64| n as f64 / rate.as_f64();

    let mut shown: Option<VideoFrame> = None;
    let mut ready = Some(planes);
    // Picture 0 is written already.
    let mut number = 1i64;
    let mut begun = false;
    // Each output frame shows the source frame current at its middle, so small timing jitter
    // neither drops nor repeats a picture.
    loop {
        let next = frames.next().transpose()?;
        let until = match (&next, &shown) {
            (Some((_, t)), Some(_)) => ((t * rate.as_f64() - 0.5).ceil() as i64).min(total),
            (Some(_), None) => 0,
            (None, _) => total,
        };
        while number < until {
            control.check()?;
            let Some(frame) = &shown else { break };
            let planes = match ready.take() {
                Some(p) => p,
                None => prepare(frame, video.turns, colour, to)?,
            };
            let coded = encoder.encode(&planes, number)?;
            ready = Some(planes);
            movie.write_video(coded)?;
            number += 1;
            movie.write_sound(seconds_of(number), control)?;
            control.set((number as f64 / total as f64).min(0.98));
        }
        match next {
            Some((frame, _)) => {
                shown = Some(frame);
                // The first picture is prepared already.
                if std::mem::replace(&mut begun, true) {
                    ready = None;
                }
            }
            None => break,
        }
        if number >= total {
            break;
        }
    }
    drop(frames);
    movie.write_video(encoder.finish()?)?;
    movie.write_sound(f64::INFINITY, control)?;
    let sound_seconds = movie.sound_seconds();
    movie.finish(control)?;
    Ok(Report {
        seconds: seconds_of(number).max(sound_seconds),
        video_frames: number as u64,
        size: Some(size),
        bytes: 0,
        hardware: encoder.is_hardware(),
        warnings,
    })
}
