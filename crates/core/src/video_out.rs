//! The video encoders behind one interface.

use crate::picture::{Planes, Target};
use crate::source::Colour;
use crate::timing::FrameRate;
use crate::{Error, OutputFormat, ProResProfile, Result, Settings, Speed, VideoRate};
use craft_media::isobmff::{AvcConfig, ColorInfo, FourCc, SampleEntry};
use craft_video::{h264, prores};

/// One coded picture, in decoding order. `shown` is the frame number it is displayed as.
pub(crate) struct Coded {
    pub data: Vec<u8>,
    pub shown: i64,
    pub key: bool,
}

pub(crate) enum VideoOut {
    H264(Box<h264::Encoder>),
    ProRes(Box<prores::Encoder>),
}

fn encode_error(e: impl std::fmt::Display) -> Error {
    Error::Encode(e.to_string())
}

/// What `format` takes, for a picture of this size.
pub(crate) fn target(format: OutputFormat, (width, height): (u32, u32)) -> Target {
    match format {
        OutputFormat::ProRes => Target { width, height, chroma_y: 0, bits: 10 },
        _ => Target { width, height, chroma_y: 1, bits: 8 },
    }
}

impl VideoOut {
    pub fn new(settings: &Settings, to: Target, rate: FrameRate, colour: Colour, aspect: (u32, u32)) -> Result<VideoOut> {
        if settings.format == OutputFormat::ProRes {
            let profile = match settings.prores {
                ProResProfile::Proxy => prores::Profile::Proxy,
                ProResProfile::Lt => prores::Profile::Lt,
                ProResProfile::Standard => prores::Profile::Standard,
                ProResProfile::Hq => prores::Profile::Hq,
            };
            let mut cfg = prores::EncoderConfig::new(profile, to.width, to.height);
            cfg.color = prores::ColorInfo { primaries: colour.primaries, transfer: colour.transfer, matrix: colour.matrix };
            cfg.threads = true;
            return Ok(VideoOut::ProRes(Box::new(prores::Encoder::with_config(cfg))));
        }
        let mut cfg = h264::EncoderConfig::new(to.width, to.height, rate.num(), rate.den());
        cfg.preset = match settings.speed {
            Speed::Fast => h264::Preset::Speed,
            Speed::Balanced => h264::Preset::Balanced,
            Speed::Best => h264::Preset::Quality,
        };
        cfg.rate = match settings.video_rate {
            VideoRate::Quality(q) => h264::RateControl::Crf(q),
            VideoRate::Average(kbps) => h264::RateControl::Vbr { target_kbps: kbps, max_kbps: kbps.saturating_mul(2) },
        };
        // A key frame every two seconds keeps seeking quick in browsers.
        cfg.keyint = (rate.as_f64() * 2.0).round().max(1.0) as u32;
        cfg.color = h264::ColorConfig { primaries: colour.primaries, transfer: colour.transfer, matrix: colour.matrix, full_range: false };
        if let (Ok(w), Ok(h)) = (u16::try_from(aspect.0), u16::try_from(aspect.1)) {
            cfg.sar = (w, h);
        }
        cfg.format = h264::PacketFormat::LengthPrefixed;
        cfg.writer = concat!("EncodeCraft ", env!("CARGO_PKG_VERSION")).into();
        Ok(VideoOut::H264(Box::new(h264::Encoder::new(cfg).map_err(encode_error)?)))
    }

    /// Pictures the encoder holds back to reorder them.
    pub fn delay(&self) -> usize {
        match self {
            VideoOut::H264(e) => e.delay(),
            VideoOut::ProRes(_) => 0,
        }
    }

    pub fn entry(&self, colour: Colour, aspect: (u32, u32), quicktime: bool) -> Result<SampleEntry> {
        let side = |v: u32| u16::try_from(v).map_err(|_| Error::Unsupported("a picture wider or taller than 65535 pixels".into()));
        let mut entry = match self {
            VideoOut::H264(e) => {
                let c = e.config();
                SampleEntry::avc(AvcConfig::parse(&e.avcc()).map_err(encode_error)?, side(c.width)?, side(c.height)?)
            }
            VideoOut::ProRes(e) => {
                let c = e.config();
                SampleEntry::prores(FourCc(c.profile.fourcc()), side(c.width)?, side(c.height)?)
            }
        };
        if let Some(v) = &mut entry.video {
            let (primaries, transfer, matrix) = (colour.primaries.into(), colour.transfer.into(), colour.matrix.into());
            v.color = Some(if quicktime {
                ColorInfo::Nclc { primaries, transfer, matrix }
            } else {
                ColorInfo::Nclx { primaries, transfer, matrix, full_range: false }
            });
            v.pixel_aspect = (aspect.0 != aspect.1).then_some(aspect);
        }
        Ok(entry)
    }

    pub fn encode(&mut self, p: &Planes, number: i64) -> Result<Vec<Coded>> {
        match self {
            VideoOut::H264(e) => {
                let [y, u, v] = p.planes.each_ref().map(|p| p.iter().map(|v| *v as u8).collect::<Vec<u8>>());
                let frame = h264::YuvFrame { y: &y, u: &u, v: &v, y_stride: p.width as usize, uv_stride: p.width.div_ceil(2) as usize };
                Ok(e.encode(&frame, number).map_err(encode_error)?.into_iter().map(coded).collect())
            }
            VideoOut::ProRes(e) => {
                let mut frame = prores::Frame::new(2, 2, prores::ChromaFormat::Yuv422, 10, false).map_err(encode_error)?;
                (frame.width, frame.height, frame.color) = (p.width, p.height, e.config().color);
                [frame.y, frame.cb, frame.cr] = p.planes.clone();
                Ok(vec![Coded { data: e.encode(&frame).map_err(encode_error)?, shown: number, key: true }])
            }
        }
    }

    pub fn finish(&mut self) -> Vec<Coded> {
        match self {
            VideoOut::H264(e) => e.flush().into_iter().map(coded).collect(),
            VideoOut::ProRes(_) => Vec::new(),
        }
    }
}

fn coded(p: h264::Packet) -> Coded {
    Coded { data: p.data, shown: p.pts, key: p.keyframe }
}
