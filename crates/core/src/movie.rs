//! Pictures and sound side by side in one file.

use crate::job::{BLOCK, Control};
use crate::sound::Sound;
use crate::source::Colour;
use crate::timing::FrameRate;
use crate::video_out::{Coded, VideoOut};
use crate::{Container, Error, Result, Settings};
use craft_audio::{CodecId, EncodeFormat, EncodeOptions, EncodedPacket, PacketEncoder};
use craft_media::isobmff::{Brand, Mp4Writer, PcmConfig, SampleEntry, TrackConfig, WriteSample, WriterOptions};
use craft_media::matroska::{Color, MkvWriter, MuxOptions, TrackKind, TrackSpec};
use std::fs::File;

const SECOND: f64 = 1e9;
/// What a player decodes before a place it jumps to, so that Opus has settled.
const OPUS_PRE_ROLL_NS: u64 = 80_000_000;

enum Codec {
    Packets(Box<PacketEncoder>),
    /// 24-bit PCM.
    Pcm,
}

struct Track {
    sound: Sound,
    codec: Codec,
    index: usize,
    frames: u64,
    ended: bool,
}

struct Mp4 {
    writer: Mp4Writer<File>,
    video: usize,
    frame_ticks: u32,
    delay: i64,
    written: i64,
}

enum Writer {
    Mp4(Box<Mp4>),
    Mkv { writer: Box<MkvWriter<File>>, video: usize },
}

pub(crate) struct Movie {
    writer: Writer,
    rate: FrameRate,
    track: Option<Track>,
}

fn mp4_error(e: craft_media::isobmff::Error) -> Error {
    match e {
        craft_media::isobmff::Error::Io(e) => Error::Io(e),
        other => Error::Encode(other.to_string()),
    }
}

fn mkv_error(e: craft_media::matroska::Error) -> Error {
    match e {
        craft_media::matroska::Error::Io(e) => Error::Io(e),
        other => Error::Encode(other.to_string()),
    }
}

impl Writer {
    fn picture(&mut self, p: &Coded, rate: FrameRate) -> Result<()> {
        match self {
            Writer::Mp4(m) => {
                // Pictures decode one frame time apart, starting `delay` frames before the first is shown.
                let ahead = p.shown + m.delay - m.written;
                let composition_offset = i32::try_from(ahead * i64::from(m.frame_ticks)).map_err(|e| Error::Encode(e.to_string()))?;
                let sample = WriteSample { data: &p.data, duration: m.frame_ticks, composition_offset, is_sync: p.key };
                m.written += 1;
                m.writer.write_sample(m.video, sample).map_err(mp4_error)
            }
            Writer::Mkv { writer, video } => {
                let time = (p.shown as f64 / rate.as_f64() * SECOND).round() as i64;
                writer.write_frame(*video, time, p.key, &p.data, None).map_err(mkv_error)
            }
        }
    }

    /// One packet of sound; `padding` frames at its end are silence the encoder added.
    fn sound(&mut self, track: usize, encoder: &PacketEncoder, p: &EncodedPacket, padding: u64) -> Result<()> {
        match self {
            Writer::Mp4(m) => m.writer.write_sample(track, sound_sample(&p.data, p.duration)).map_err(mp4_error),
            Writer::Mkv { writer, .. } => {
                let ns = |frames: i64| (frames as f64 / f64::from(encoder.sample_rate()) * SECOND).round() as i64;
                let time = ns(p.pts as i64 - i64::from(encoder.priming()));
                if padding > 0 {
                    let length = ns(i64::from(p.duration)) as u64;
                    writer.write_frame_with_discard_padding(track, time, true, &p.data, Some(length), ns(padding as i64)).map_err(mkv_error)
                } else {
                    writer.write_frame(track, time, true, &p.data, None).map_err(mkv_error)
                }
            }
        }
    }
}

fn sound_sample(data: &[u8], duration: u32) -> WriteSample<'_> {
    WriteSample { data, duration, composition_offset: 0, is_sync: true }
}

impl Movie {
    #[expect(clippy::too_many_arguments, reason = "what a file's header states, asked for once")]
    pub fn start(
        encoder: &VideoOut,
        sound: Option<Sound>,
        settings: &Settings,
        container: Container,
        file: File,
        rate: FrameRate,
        colour: Colour,
        aspect: (u32, u32),
    ) -> Result<Movie> {
        let sound = match sound {
            Some(sound) if settings.format.has_audio_rate() => {
                let codec = if container == Container::WebM { CodecId::Opus } else { CodecId::Aac };
                let options = EncodeOptions::new(EncodeFormat::Aac).with_bitrate(settings.audio_kbps * 1000).with_layout(sound.layout);
                let encoder = PacketEncoder::new(codec, &options, sound.sample_rate, sound.layout.channels())?;
                Some((sound, Codec::Packets(Box::new(encoder))))
            }
            Some(sound) => Some((sound, Codec::Pcm)),
            None => None,
        };
        let (writer, index) = match container {
            Container::Mp4 | Container::Mov => mp4(encoder, sound.as_ref(), container, file, rate, colour, aspect)?,
            Container::Mkv | Container::WebM => mkv(encoder, sound.as_ref(), container, file, rate, colour)?,
        };
        let track = sound.map(|(sound, codec)| Track { sound, codec, index, frames: 0, ended: false });
        Ok(Movie { writer, rate, track })
    }

    pub fn write_video(&mut self, pictures: Vec<Coded>) -> Result<()> {
        pictures.iter().try_for_each(|p| self.writer.picture(p, self.rate))
    }

    /// Writes sound up to `seconds`, so that it lies beside its pictures in the file.
    pub fn write_sound(&mut self, seconds: f64, control: &Control) -> Result<()> {
        let Some(t) = &mut self.track else { return Ok(()) };
        let rate = f64::from(t.sound.sample_rate);
        while !t.ended && (t.frames as f64) < seconds * rate {
            control.check()?;
            let block = t.sound.read(BLOCK)?;
            let n = block.first().map_or(0, Vec::len);
            t.frames += n as u64;
            t.ended = n == 0;
            match &mut t.codec {
                Codec::Packets(encoder) => {
                    let packets = if t.ended { encoder.finish()? } else { encoder.encode(&block, n)? };
                    let last = packets.len().saturating_sub(1);
                    for (i, p) in packets.iter().enumerate() {
                        let padding = if t.ended && i == last { encoder.padding() } else { 0 };
                        self.writer.sound(t.index, encoder, p, padding)?;
                    }
                }
                Codec::Pcm if n > 0 => {
                    let mut data = Vec::with_capacity(n * block.len() * 3);
                    for i in 0..n {
                        for channel in &block {
                            let v = (channel[i].clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                            data.extend_from_slice(&v.to_le_bytes()[..3]);
                        }
                    }
                    // Only the QuickTime formats carry PCM.
                    if let Writer::Mp4(m) = &mut self.writer {
                        m.writer.write_sample(t.index, sound_sample(&data, 1)).map_err(mp4_error)?;
                    }
                }
                Codec::Pcm => {}
            }
        }
        Ok(())
    }

    /// The length of the sound written so far.
    pub fn sound_seconds(&self) -> f64 {
        self.track.as_ref().map_or(0.0, |t| t.frames as f64 / f64::from(t.sound.sample_rate))
    }

    pub fn finish(self, control: &Control) -> Result<()> {
        match self.writer {
            Writer::Mp4(m) => {
                m.writer.finish_faststart_with_progress(|_, _| control.check().is_ok()).map_err(mp4_error)?.ok_or(Error::Cancelled)?;
            }
            Writer::Mkv { writer, .. } => {
                writer.finish().map_err(mkv_error)?;
            }
        }
        Ok(())
    }
}

fn mp4(
    encoder: &VideoOut,
    sound: Option<&(Sound, Codec)>,
    container: Container,
    file: File,
    rate: FrameRate,
    colour: Colour,
    aspect: (u32, u32),
) -> Result<(Writer, usize)> {
    let quicktime = container == Container::Mov;
    let mut writer = Mp4Writer::new(file, WriterOptions::new(if quicktime { Brand::Mov } else { Brand::Mp4 })).map_err(mp4_error)?;
    // A finer clock than one tick per frame, which some players expect.
    let fine = 12_000u32.div_ceil(rate.num()).max(1);
    let frame_ticks = rate.den() * fine;
    let delay = encoder.delay() as i64;
    let mut config = TrackConfig::new(encoder.entry(colour, aspect, quicktime)?, rate.num() * fine);
    config.media_start = (delay > 0).then_some(delay * i64::from(frame_ticks));
    let video = writer.add_track(config).map_err(mp4_error)?;
    let track = match sound {
        Some((sound, codec)) => {
            let (sr, channels) = (sound.sample_rate, u32::from(sound.layout.channels()));
            let config = match codec {
                Codec::Pcm => {
                    let pcm = PcmConfig { bits: 24, float: false, big_endian: false, signed: true, channels, sample_rate: sr.into() };
                    TrackConfig::new(SampleEntry::pcm(pcm), sr)
                }
                Codec::Packets(aac) => {
                    let mut config = TrackConfig::new(SampleEntry::aac(aac.extradata().to_vec(), channels, sr), sr);
                    config.media_start = Some(i64::from(aac.priming()));
                    config.roll_distance = Some(-1);
                    config
                }
            };
            writer.add_track(config).map_err(mp4_error)?
        }
        None => 0,
    };
    Ok((Writer::Mp4(Box::new(Mp4 { writer, video, frame_ticks, delay, written: 0 })), track))
}

fn mkv(
    encoder: &VideoOut,
    sound: Option<&(Sound, Codec)>,
    container: Container,
    file: File,
    rate: FrameRate,
    colour: Colour,
) -> Result<(Writer, usize)> {
    let (codec, private) = encoder.matroska()?;
    let mut video = TrackSpec::new(TrackKind::Video, codec);
    video.codec_private = private;
    video.default_duration_ns = Some((SECOND / rate.as_f64()).round() as u64);
    video.video_size = Some(encoder.size());
    video.color = Some(Color {
        matrix_coefficients: Some(colour.matrix.into()),
        transfer_characteristics: Some(colour.transfer.into()),
        primaries: Some(colour.primaries.into()),
        range: Some(1),
        ..Color::default()
    });
    let mut tracks = vec![video];
    if let Some((sound, Codec::Packets(encoder))) = sound {
        let opus = container == Container::WebM;
        let mut track = TrackSpec::new(TrackKind::Audio, if opus { "A_OPUS" } else { "A_AAC" });
        track.codec_private = encoder.extradata().to_vec();
        track.audio = Some((f64::from(sound.sample_rate), sound.layout.channels().into(), None));
        track.codec_delay_ns = (f64::from(encoder.priming()) / f64::from(sound.sample_rate) * SECOND).round() as u64;
        track.seek_pre_roll_ns = if opus { OPUS_PRE_ROLL_NS } else { 0 };
        tracks.push(track);
    }
    let options = MuxOptions {
        doc_type: if container == Container::WebM { "webm" } else { "matroska" }.into(),
        writing_app: concat!("EncodeCraft ", env!("CARGO_PKG_VERSION")).into(),
        ..MuxOptions::default()
    };
    let writer = MkvWriter::new(file, tracks, options).map_err(mkv_error)?;
    Ok((Writer::Mkv { writer: Box::new(writer), video: 0 }, 1))
}
