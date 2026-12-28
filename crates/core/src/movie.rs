//! Pictures and sound side by side in one file.

use crate::job::{AAC_RATES, AC3_RATES, BLOCK, Control, MP3_RATES, OPUS_RATES};
use crate::sound::Sound;
use crate::source::Colour;
use crate::timing::FrameRate;
use crate::video_out::{Coded, START_CODE, VideoOut};
use crate::{Container, Error, OutputFormat, Result, Settings};
use craft_audio::{CodecId, EncodeFormat, EncodeOptions, EncodedPacket, PacketEncoder};
use craft_media::avi::{AudioSpec, AudioTiming, AviWriter, StreamSpec, VideoSpec, WaveFormat};
use craft_media::bitstream::length_prefixed_nals;
use craft_media::isobmff::{Brand, Mp4Writer, PcmConfig, SampleEntry, TrackConfig, WriteSample, WriterOptions};
use craft_media::matroska::{Color, MkvWriter, MuxOptions, TrackKind, TrackSpec};
use craft_media::mpegts::mux as mpegts;
use craft_media::mxf::Rational;
use craft_media::mxf::write as mxf;
use std::fs::File;
use std::io::BufWriter;
use std::time::{SystemTime, UNIX_EPOCH};

const SECOND: f64 = 1e9;
/// What a player decodes before a place it jumps to, so that Opus has settled.
const OPUS_PRE_ROLL_NS: u64 = 80_000_000;

/// The ticks MPEG-TS counts in, a second.
const TS_CLOCK: f64 = 90_000.0;
/// Where an MPEG-TS file starts counting, which leaves room for the start of the sound encoder before it.
const TS_START: i64 = 90_000;
/// The frames of an MP3 packet.
const MP3_FRAMES: u32 = 1152;

/// The sound a movie gets.
pub(crate) struct SoundKind {
    /// `None` is 24-bit PCM.
    codec: Option<CodecId>,
    /// The sample rates to choose from; empty means any.
    pub rates: &'static [u32],
    /// The most channels.
    pub most: u16,
}

impl SoundKind {
    pub fn of(format: OutputFormat, container: Container) -> SoundKind {
        let kind = |codec, rates, most| SoundKind { codec, rates, most };
        match (format, container) {
            (_, Container::WebM) => kind(Some(CodecId::Opus), &OPUS_RATES, 8),
            // What broadcasters and editing programs expect.
            (_, Container::Mxf) => kind(None, &OPUS_RATES, 8),
            (OutputFormat::Mpeg2, _) => kind(Some(CodecId::Ac3), &AC3_RATES, 6),
            (OutputFormat::Mpeg4, _) => kind(Some(CodecId::Mp3), &MP3_RATES, 2),
            (_, Container::Avi) => kind(None, &[], 2),
            (_, Container::Ts) => kind(Some(CodecId::Aac), &AAC_RATES, 6),
            _ if format.has_audio_rate() => kind(Some(CodecId::Aac), &AAC_RATES, 8),
            _ => kind(None, &[], 8),
        }
    }
}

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

struct Ts {
    writer: mpegts::Muxer<BufWriter<File>>,
    /// Pictures written, and how many of them decode before the first is shown.
    written: i64,
    delay: i64,
    /// What goes before each key picture.
    headers: Vec<u8>,
    /// The pictures are units after their lengths, not a stream yet.
    lengths: bool,
}

/// The clock of an MPEG-TS file `frames` pictures in.
fn ts_time(frames: i64, rate: FrameRate) -> i64 {
    TS_START + (frames as f64 / rate.as_f64() * TS_CLOCK).round() as i64
}

enum Writer {
    Mp4(Box<Mp4>),
    Mkv { writer: Box<MkvWriter<File>>, video: usize },
    Ts(Box<Ts>),
    Avi(Box<AviWriter<BufWriter<File>>>),
    Mxf(Box<mxf::MxfWriter<BufWriter<File>>>),
}

pub(crate) struct Movie {
    writer: Writer,
    rate: FrameRate,
    /// Pictures written.
    pictures: u64,
    track: Option<Track>,
}

fn mp4_error(e: craft_media::isobmff::Error) -> Error {
    match e {
        craft_media::isobmff::Error::Io(e) => Error::Io(e),
        other => Error::Encode(other.to_string()),
    }
}

fn encode_error(e: impl std::fmt::Display) -> Error {
    Error::Encode(e.to_string())
}

fn flushed(w: BufWriter<File>) -> Result<()> {
    w.into_inner().map_err(|e| Error::Io(e.into_error()))?;
    Ok(())
}

fn ts_error(e: mpegts::Error) -> Error {
    match e {
        mpegts::Error::Io(e) => Error::Io(e),
        other => encode_error(other),
    }
}

fn avi_error(e: craft_media::avi::Error) -> Error {
    match e {
        craft_media::avi::Error::Io(e) => Error::Io(e),
        other => encode_error(other),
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
            Writer::Ts(ts) => {
                let mut stream = if p.key { ts.headers.clone() } else { Vec::new() };
                if ts.lengths {
                    for unit in length_prefixed_nals(&p.data, 4).map_err(encode_error)? {
                        stream.extend_from_slice(&START_CODE);
                        stream.extend_from_slice(unit);
                    }
                } else {
                    stream.extend_from_slice(&p.data);
                }
                let (pts, dts) = (ts_time(p.shown + ts.delay, rate), ts_time(ts.written, rate));
                ts.written += 1;
                ts.writer.write_frame(0, &mpegts::Frame { data: &stream, pts, dts: Some(dts), key: p.key }).map_err(ts_error)
            }
            Writer::Avi(writer) => writer.write_chunk(0, &p.data, p.key).map_err(avi_error),
            Writer::Mxf(writer) => Ok(writer.push_picture(&p.data, mxf::FrameInfo::intra())?),
        }
    }

    /// One packet of sound; `padding` frames at its end are silence the encoder added.
    fn sound(&mut self, track: usize, encoder: &PacketEncoder, p: &EncodedPacket, padding: u64, rate: FrameRate) -> Result<()> {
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
            Writer::Ts(ts) => {
                let seconds = (p.pts as f64 - f64::from(encoder.priming())) / f64::from(encoder.sample_rate());
                let pts = ts_time(ts.delay, rate) + (seconds * TS_CLOCK).round() as i64;
                ts.writer.write_frame(track, &mpegts::Frame { data: &p.data, pts, dts: None, key: true }).map_err(ts_error)
            }
            Writer::Avi(writer) => writer.write_chunk(track, &p.data, true).map_err(avi_error),
            Writer::Mxf(_) => Err(Error::Unsupported("compressed sound in an MXF file".into())),
        }
    }
}

fn pcm(writer: &mut Writer, track: usize, data: &[u8]) -> Result<()> {
    match writer {
        Writer::Mp4(m) => m.writer.write_sample(track, sound_sample(data, 1)).map_err(mp4_error),
        Writer::Avi(writer) => writer.write_chunk(track, data, true).map_err(avi_error),
        Writer::Mxf(writer) => Ok(writer.push_sound(0, data)?),
        Writer::Mkv { .. } | Writer::Ts(_) => Err(Error::Unsupported("uncompressed sound in this file type".into())),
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
        let kind = SoundKind::of(settings.format, container).codec;
        let sound = match (sound, kind) {
            (Some(mut sound), Some(codec)) => {
                let options = EncodeOptions::new(EncodeFormat::Aac).with_bitrate(settings.audio_kbps * 1000).with_layout(sound.layout);
                let encoder = PacketEncoder::new(codec, &options, sound.sample_rate, sound.layout.channels())?;
                if container == Container::Avi {
                    // AVI cannot say how much sound the encoder puts in front. That much of the source is left out
                    // instead, a few hundredths of a second, and all that follows is in time.
                    sound.read(encoder.priming() as usize)?;
                }
                Some((sound, Codec::Packets(Box::new(encoder))))
            }
            (Some(sound), None) => Some((sound, Codec::Pcm)),
            (None, _) => None,
        };
        let (writer, index) = match container {
            Container::Mp4 | Container::Mov => mp4(encoder, sound.as_ref(), container, file, rate, colour, aspect)?,
            Container::Mkv | Container::WebM => mkv(encoder, sound.as_ref(), container, file, rate, colour)?,
            Container::Ts => (ts(encoder, sound.as_ref(), file)?, 1),
            Container::Avi => (avi(encoder, sound.as_ref(), file, rate, settings.audio_kbps)?, 1),
            Container::Mxf => (mxf(encoder, sound.as_ref(), file, rate, colour, aspect)?, 1),
        };
        let track = sound.map(|(sound, codec)| Track { sound, codec, index, frames: 0, ended: false });
        Ok(Movie { writer, rate, pictures: 0, track })
    }

    /// Writes pictures, each followed by its sound, so that the two lie side by side in the file.
    pub fn write_video(&mut self, pictures: Vec<Coded>, control: &Control) -> Result<()> {
        for p in &pictures {
            self.writer.picture(p, self.rate)?;
            self.pictures += 1;
            self.write_sound(self.pictures as f64 / self.rate.as_f64(), control)?;
        }
        Ok(())
    }

    /// Writes sound up to `seconds`.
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
                        self.writer.sound(t.index, encoder, p, padding, self.rate)?;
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
                    pcm(&mut self.writer, t.index, &data)?;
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
            Writer::Ts(ts) => flushed(ts.writer.finish().map_err(ts_error)?)?,
            Writer::Avi(writer) => flushed(writer.finish().map_err(avi_error)?)?,
            Writer::Mxf(writer) => flushed(writer.finish()?)?,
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

fn ts(encoder: &VideoOut, sound: Option<&(Sound, Codec)>, file: File) -> Result<Writer> {
    let (codec, headers) = encoder.transport()?;
    let lengths = !matches!(codec, mpegts::Codec::Mpeg2Video);
    let mut streams = vec![mpegts::Stream::new(0x100, codec)];
    if let Some((_, Codec::Packets(encoder))) = sound {
        let codec = match encoder.extradata() {
            asc if !asc.is_empty() && lengths => mpegts::Codec::aac_from_asc(&asc).map_err(ts_error)?,
            _ => mpegts::Codec::Ac3,
        };
        streams.push(mpegts::Stream::new(0x101, codec));
    }
    let config = mpegts::Config { hold_packets: true, ..mpegts::Config::default() };
    let writer = mpegts::Muxer::new(BufWriter::new(file), config, &streams).map_err(ts_error)?;
    Ok(Writer::Ts(Box::new(Ts { writer, written: 0, delay: encoder.delay() as i64, headers, lengths })))
}

fn avi(encoder: &VideoOut, sound: Option<&(Sound, Codec)>, file: File, rate: FrameRate, kbps: u32) -> Result<Writer> {
    let (width, height) = encoder.size();
    let mut streams = vec![StreamSpec::Video(VideoSpec::new(encoder.avi()?, width, height, rate.num(), rate.den()))];
    if let Some((sound, codec)) = sound {
        let (sample_rate, channels) = (sound.sample_rate, sound.layout.channels());
        streams.push(StreamSpec::Audio(match codec {
            Codec::Pcm => AudioSpec::pcm(sample_rate, channels, 24),
            Codec::Packets(_) => {
                let bytes_per_second = kbps * 125;
                // MPEGLAYER3WAVEFORMAT: the kind, padding as needed, the size of a packet, one frame in each, no delay.
                let packet = u16::try_from(bytes_per_second * MP3_FRAMES / sample_rate).unwrap_or(0);
                let extra = [&[1, 0, 0, 0, 0, 0][..], &packet.to_le_bytes(), &[1, 0, 0, 0]].concat();
                let format = WaveFormat {
                    format_tag: 0x55,
                    channels,
                    sample_rate,
                    avg_bytes_per_sec: bytes_per_second,
                    block_align: MP3_FRAMES as u16,
                    bits_per_sample: 0,
                    extra,
                };
                AudioSpec { format, timing: AudioTiming::Packets { samples_per_packet: MP3_FRAMES }, name: None }
            }
        }));
    }
    let writer = AviWriter::new(BufWriter::new(file), streams, craft_media::avi::MuxOptions::default()).map_err(avi_error)?;
    Ok(Writer::Avi(Box::new(writer)))
}

fn mxf(encoder: &VideoOut, sound: Option<&(Sound, Codec)>, file: File, rate: FrameRate, colour: Colour, aspect: (u32, u32)) -> Result<Writer> {
    let whole = |v: u32| i32::try_from(v).map_err(encode_error);
    let rate = Rational::new(whole(rate.num())?, whole(rate.den())?);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    // Every file needs an identity of its own.
    let ids = mxf::PackageIds::from_seed(&format!("{}-{}", now.as_nanos(), std::process::id()), "EncodeCraft");
    let mut config = mxf::WriterConfig::new(mxf::Pattern::Op1a, rate, ids);
    let (width, height) = encoder.size();
    let mut picture = mxf::PictureDesc::new(encoder.mxf()?, width, height);
    if aspect.0 != aspect.1 {
        let shape = f64::from(width) * f64::from(aspect.0) / (f64::from(height) * f64::from(aspect.1));
        picture.aspect = Rational::new((shape * 10_000.0).round() as i32, 10_000);
    }
    picture.color = match colour.transfer {
        16 => mxf::ColorSpace::Rec2020Pq,
        18 => mxf::ColorSpace::Rec2020Hlg,
        _ => mxf::ColorSpace::Rec709,
    };
    config.picture = Some(picture);
    config.sound =
        sound.map(|(s, _)| mxf::SoundDesc { sample_rate: s.sample_rate, channels: s.layout.channels().into(), bits: 24 }).into_iter().collect();
    config.timecode = Some(mxf::StartTimecode { frames: 0, rate, drop_frame: false });
    (config.company, config.product) = ("EncodeCraft".into(), "EncodeCraft".into());
    config.version = env!("CARGO_PKG_VERSION").into();
    config.modified = mxf::Timestamp::from_unix(now.as_secs() as i64);
    Ok(Writer::Mxf(Box::new(mxf::MxfWriter::new(BufWriter::new(file), config)?)))
}
