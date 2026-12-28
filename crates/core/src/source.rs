//! What a file holds, whatever its container.

use crate::timing::FrameRate;
use crate::{Error, Result};
use craft_media::{ByteSource, CodecParams, isobmff, matroska};
use serde::Serialize;
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct VideoSummary {
    pub codec: String,
    /// The size shown, after the rotation a phone stores beside the picture.
    pub width: u32,
    pub height: u32,
    pub frame_rate: FrameRate,
    pub hdr: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct AudioSummary {
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MediaInfo {
    pub seconds: f64,
    pub video: Option<VideoSummary>,
    pub audio: Option<AudioSummary>,
}

enum Container {
    Mp4(Box<isobmff::Mp4File>),
    Mkv(Box<matroska::MkvFile>),
    AudioOnly,
}

/// Colour as ITU-T H.273 code points; 2 is "not stated".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Colour {
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
}

impl Colour {
    pub const UNSTATED: Colour = Colour { primaries: 2, transfer: 2, matrix: 2 };

    pub fn is_hdr(self) -> bool {
        matches!(self.transfer, 16 | 18)
    }

    /// `self`, with `other` where nothing is stated.
    pub fn or(self, other: Colour) -> Colour {
        let pick = |a, b| if matches!(a, 0 | 2) { b } else { a };
        Colour {
            primaries: pick(self.primaries, other.primaries),
            transfer: pick(self.transfer, other.transfer),
            matrix: pick(self.matrix, other.matrix),
        }
    }

    /// What players assume for a picture of this height that states nothing.
    pub fn assumed(height: u32) -> Colour {
        let code = if height > 576 { 1 } else { 6 };
        Colour { primaries: code, transfer: code, matrix: code }
    }
}

/// One video packet: where it is, and when its picture shows.
#[derive(Clone, Copy)]
struct Packet {
    index: usize,
    seconds: f64,
}

pub(crate) struct VideoTrack {
    track: usize,
    packets: Vec<Packet>,
    pub params: CodecParams,
    pub coded: (u32, u32),
    /// Clockwise quarter turns.
    pub turns: u8,
    pub pixel_aspect: Option<(u32, u32)>,
    pub colour: Colour,
    pub frame_rate: FrameRate,
    /// Where the picture ends, in seconds from the start of the file.
    pub end: f64,
}

impl VideoTrack {
    pub fn packet_count(&self) -> usize {
        self.packets.len()
    }

    pub fn seconds(&self, packet: usize) -> f64 {
        self.packets.get(packet).map_or(0.0, |p| p.seconds)
    }
}

pub(crate) struct Source {
    pub file: Arc<File>,
    pub extension: Option<String>,
    container: Container,
    pub video: Option<VideoTrack>,
    pub has_audio: bool,
    /// When the sound starts, in seconds; below zero, its first part comes before the file's start.
    pub audio_delay: f64,
}

fn damaged(e: impl std::fmt::Display) -> Error {
    Error::Damaged(e.to_string())
}

fn mp4_error(e: isobmff::Error) -> Error {
    match e {
        isobmff::Error::Unsupported(what) => Error::Unsupported(what.to_string()),
        other => damaged(other),
    }
}

impl Source {
    pub fn open(path: &Path) -> Result<Source> {
        let file = File::open(path).map_err(|source| Error::Open { path: path.into(), source })?;
        if !file.metadata()?.is_file() {
            return Err(Error::Open { path: path.into(), source: std::io::Error::other("not a file") });
        }
        let file = Arc::new(file);
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase());
        let mut head = [0u8; 12];
        let known = usize::try_from(file.len()).unwrap_or(usize::MAX).min(head.len());
        file.read_at(0, &mut head[..known])?;
        if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
            Self::matroska(file, extension)
        } else if matches!(&head[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip") {
            Self::mp4(file, extension)
        } else {
            Ok(Source { file, extension, container: Container::AudioOnly, video: None, has_audio: true, audio_delay: 0.0 })
        }
    }

    fn mp4(file: Arc<File>, extension: Option<String>) -> Result<Source> {
        let mp4 = isobmff::open(&*file).map_err(mp4_error)?;
        let movie = |ticks: u64| ticks as f64 / f64::from(mp4.timescale.max(1));
        let video = match mp4.track_of_kind(isobmff::TrackKind::Video) {
            Some(track) => {
                let t = &mp4.tracks[track];
                if t.has_mixed_descriptions() {
                    return Err(Error::Unsupported("a video track that changes its format part-way".into()));
                }
                let clock = f64::from(t.timescale.max(1));
                let at = |pts: i64| (pts + t.edit_offset) as f64 / clock;
                let packets: Vec<Packet> = t.samples.iter().enumerate().map(|(index, s)| Packet { index, seconds: at(s.pts) }).collect();
                let mut end = t.samples.iter().map(|s| at(s.pts + i64::from(s.duration))).fold(0.0, f64::max);
                let empty: u64 = t.edits.iter().take_while(|e| e.media_time < 0).map(|e| e.segment_duration).sum();
                match t.edits.iter().filter(|e| e.media_time >= 0).collect::<Vec<_>>()[..] {
                    [] => {}
                    [only] if only.segment_duration > 0 => end = end.min(movie(empty + only.segment_duration)),
                    [_] => {}
                    _ => return Err(Error::Unsupported("a video track cut into several parts by an edit list".into())),
                }
                let params = t.codec_params();
                let v = t.video();
                let colour = match v.and_then(|v| v.color.as_ref()) {
                    Some(
                        &(isobmff::ColorInfo::Nclx { primaries, transfer, matrix, .. } | isobmff::ColorInfo::Nclc { primaries, transfer, matrix }),
                    ) => {
                        let code = |c: u16| u8::try_from(c).unwrap_or(2);
                        Colour { primaries: code(primaries), transfer: code(transfer), matrix: code(matrix) }
                    }
                    _ => Colour::UNSTATED,
                };
                Some(VideoTrack {
                    track,
                    coded: v.map_or((t.width, t.height), |v| (v.width.into(), v.height.into())),
                    turns: t.display_rotation().ok_or_else(|| Error::Unsupported("a mirrored or slanted picture".into()))?,
                    pixel_aspect: v.and_then(|v| v.pixel_aspect),
                    colour,
                    frame_rate: rate_of(&packets, None),
                    params,
                    packets,
                    end,
                })
            }
            None => None,
        };
        let audio = mp4.track_of_kind(isobmff::TrackKind::Audio).map(|i| &mp4.tracks[i]);
        let audio_delay = audio.map_or(0.0, |t| movie(t.edits.iter().take_while(|e| e.media_time < 0).map(|e| e.segment_duration).sum()));
        let has_audio = audio.is_some();
        Ok(Source { file, extension, container: Container::Mp4(Box::new(mp4)), video, has_audio, audio_delay })
    }

    fn matroska(file: Arc<File>, extension: Option<String>) -> Result<Source> {
        let mkv = matroska::open(&*file).map_err(damaged)?;
        let picture = mkv.track_of_kind(matroska::TrackKind::Video);
        let sound = mkv.track_of_kind(matroska::TrackKind::Audio);
        let seconds = |t: &matroska::Track, ticks: i64| t.ticks_to_ns(ticks) as f64 / 1e9;
        let start_of = |t: &matroska::Track| t.samples.iter().map(|s| seconds(t, s.pts)).min_by(f64::total_cmp);
        // Cut and live recordings do not count from zero. Muxers also shift the picture by the few
        // milliseconds an audio encoder needs to start; there the picture is the start, and the
        // sound before it is cut, so no picture has to be repeated to fill the gap.
        let picture_start = picture.and_then(|i| start_of(&mkv.tracks[i]));
        // Timestamps have the codec's delay taken off; the decoder drops that much sound.
        let sound_start = sound.map(|i| &mkv.tracks[i]).and_then(|t| Some(start_of(t)? + t.codec_delay_ns as f64 / 1e9));
        let origin = match (picture_start, sound_start) {
            (Some(p), Some(s)) if p - s > 0.1 => s,
            (Some(p), _) => p,
            (None, s) => s.unwrap_or(0.0),
        };
        let video = match picture {
            Some(track) => {
                let t = &mkv.tracks[track];
                let packets: Vec<Packet> =
                    t.samples.iter().enumerate().map(|(index, s)| Packet { index, seconds: seconds(t, s.pts) - origin }).collect();
                let frame_rate = rate_of(&packets, t.default_duration_ns);
                let last = packets.iter().map(|p| p.seconds).fold(0.0, f64::max);
                let v = t.video.as_ref();
                let code = |c: Option<u64>| c.and_then(|c| u8::try_from(c).ok()).unwrap_or(2);
                let colour = v.and_then(|v| v.color.as_ref()).map_or(Colour::UNSTATED, |c| Colour {
                    primaries: code(c.primaries),
                    transfer: code(c.transfer_characteristics),
                    matrix: code(c.matrix_coefficients),
                });
                Some(VideoTrack {
                    track,
                    coded: v.map_or((0, 0), |v| (v.pixel_width, v.pixel_height)),
                    turns: v
                        .map_or(Some(0), matroska::VideoInfo::display_rotation)
                        .ok_or_else(|| Error::Unsupported("a mirrored, slanted or 360-degree picture".into()))?,
                    pixel_aspect: v.map(matroska::VideoInfo::pixel_aspect),
                    colour,
                    frame_rate,
                    params: t.codec_params(),
                    packets,
                    end: last + 1.0 / frame_rate.as_f64(),
                })
            }
            None => None,
        };
        let audio_delay = sound_start.map_or(0.0, |s| s - origin);
        Ok(Source { file, extension, video, has_audio: sound.is_some(), audio_delay, container: Container::Mkv(Box::new(mkv)) })
    }

    /// The bytes of the video track's packet `i`, in decoding order.
    pub fn read_video_packet(&self, i: usize) -> Result<Vec<u8>> {
        let video = self.video.as_ref().ok_or(Error::NoVideo)?;
        let packet = video.packets.get(i).ok_or_else(|| damaged("a video packet is missing"))?;
        match &self.container {
            Container::Mp4(f) => f.read_sample(&*self.file, video.track, packet.index).map_err(mp4_error),
            Container::Mkv(f) => f.read_sample(&*self.file, video.track, packet.index).map_err(damaged),
            Container::AudioOnly => Err(Error::NoVideo),
        }
    }

    pub fn open_audio(&self) -> Result<craft_audio::Decoder<'static>> {
        if !self.has_audio {
            return Err(Error::NoAudio);
        }
        if matches!(self.container, Container::AudioOnly) {
            let mut head = vec![0u8; usize::try_from(self.file.len()).unwrap_or(usize::MAX).min(64 * 1024)];
            self.file.read_at(0, &mut head)?;
            if craft_audio::detect_container(&head, self.extension.as_deref()).is_none() {
                return Err(Error::UnknownContainer);
            }
        }
        Ok(craft_audio::Decoder::open(self.file.clone(), self.extension.as_deref(), &craft_audio::DecodeOptions::default())?)
    }
}

fn rate_of(packets: &[Packet], stated_ns: Option<u64>) -> FrameRate {
    let mut times: Vec<f64> = match stated_ns.filter(|ns| *ns > 0) {
        Some(ns) => vec![0.0, ns as f64 / 1e9],
        None => packets.iter().map(|p| p.seconds).collect(),
    };
    times.sort_by(f64::total_cmp);
    // A single picture has no rate of its own.
    FrameRate::of_times(&times).unwrap_or(FrameRate::PAL)
}

/// What the file at `path` holds.
pub fn probe(path: &Path) -> Result<MediaInfo> {
    let source = Source::open(path)?;
    let video = source.video.as_ref().map(|v| {
        let (w, h) = v.coded;
        let (width, height) = if v.turns % 2 == 1 { (h, w) } else { (w, h) };
        VideoSummary { codec: v.params.codec.name().into(), width, height, frame_rate: v.frame_rate, hdr: v.colour.is_hdr() }
    });
    let mut seconds = source.video.as_ref().map_or(0.0, |v| v.end);
    let audio = if source.has_audio {
        let decoder = source.open_audio()?;
        let i = decoder.info();
        seconds = seconds.max(source.audio_delay + i.duration_secs());
        Some(AudioSummary { codec: i.codec.name().into(), sample_rate: i.sample_rate, channels: i.channels })
    } else {
        None
    };
    if video.is_none() && audio.is_none() {
        return Err(Error::NoVideo);
    }
    Ok(MediaInfo { seconds, video, audio })
}
