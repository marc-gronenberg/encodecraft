//! The video encoders behind one interface.

use crate::picture::{Planes, Target, rgba};
use crate::source::Colour;
use crate::timing::FrameRate;
use crate::{DnxProfile, Error, HapProfile, OutputFormat, ProResProfile, Result, Settings, Speed, VideoRate};
use craft_media::isobmff::{ApvConfig, Av1Config, AvcConfig, CodecConfig, ColorInfo, FourCc, HevcConfig, SampleEntry};
use craft_media::mpegts::mux as mpegts;
use craft_media::mxf::write::PictureCoding;
use craft_video::{apv, av1, dnx, h264, hap, hevc, mjpeg, mpeg2, mpeg4, prores, vp9};
use encodecraft_platform::{Codec, Config, HardwareEncoder, Packet, Rate};

/// What stands before each unit of H.264 and H.265 in a stream.
pub(crate) const START_CODE: [u8; 4] = [0, 0, 0, 1];
/// The matrix a JPEG picture always has.
const JPEG_MATRIX: u16 = 6;
/// Parts of a Hap picture that players unpack side by side.
const HAP_CHUNKS: usize = 8;

/// One coded picture, in decoding order. `shown` is the frame number it is displayed as.
pub(crate) struct Coded {
    pub data: Vec<u8>,
    pub shown: i64,
    pub key: bool,
}

enum Encoder {
    /// The machine's own encoder.
    Hardware(Box<HardwareEncoder>, Codec),
    H264(Box<h264::Encoder>),
    Hevc(Box<hevc::Encoder>),
    Av1(Box<av1::Encoder>),
    Vp9(Box<vp9::Vp9Encoder>),
    ProRes(Box<prores::Encoder>),
    Dnx(Box<dnx::Encoder>),
    Apv(Box<apv::Encoder>),
    Hap(hap::Encoder, HapProfile),
    Jpeg(mjpeg::Encoder),
    Mpeg2(Box<mpeg2::Encoder>),
    Mpeg4(Box<mpeg4::Encoder>),
}

pub(crate) struct VideoOut {
    encoder: Encoder,
    settings: Settings,
    to: Target,
    rate: FrameRate,
    colour: Colour,
    aspect: (u32, u32),
}

fn encode_error(e: impl std::fmt::Display) -> Error {
    Error::Encode(e.to_string())
}

/// What the format takes, for a picture of this size.
pub(crate) fn target(settings: &Settings, (width, height): (u32, u32), colour: Colour) -> Target {
    let (chroma_y, bits) = match settings.format {
        OutputFormat::ProRes | OutputFormat::Apv => (0, 10),
        OutputFormat::DnxHr => (0, if settings.dnxhr == DnxProfile::Hqx { 10 } else { 8 }),
        OutputFormat::Hap | OutputFormat::MotionJpeg => (0, 8),
        OutputFormat::Hevc | OutputFormat::Av1 if colour.is_hdr() => (1, 10),
        _ => (1, 8),
    };
    Target { width, height, chroma_y, bits }
}

/// `quality` from 0 (best) to 51 on a scale from `best` to `worst`.
fn scaled(quality: f32, best: f32, worst: f32) -> u8 {
    (best + (worst - best) * quality / 51.0).round().clamp(0.0, 255.0) as u8
}

fn bytes(p: &Planes) -> [Vec<u8>; 3] {
    p.planes.each_ref().map(|p| p.iter().map(|v| *v as u8).collect())
}

impl VideoOut {
    pub fn new(settings: &Settings, to: Target, rate: FrameRate, colour: Colour, aspect: (u32, u32)) -> Result<VideoOut> {
        let encoder = match hardware(settings, to, rate, colour) {
            Some(encoder) => encoder,
            None => encoder(settings, to, rate, colour, aspect)?,
        };
        Ok(VideoOut { encoder, settings: settings.clone(), to, rate, colour, aspect })
    }

    pub fn is_hardware(&self) -> bool {
        matches!(self.encoder, Encoder::Hardware(..))
    }

    /// Codes the first picture, after which the file's header can be written. A hardware encoder that does not get
    /// that far is replaced by the built-in one.
    pub fn first(&mut self, p: &Planes) -> Result<Vec<Coded>> {
        match self.encode(p, 0) {
            Err(_) if self.is_hardware() => {
                self.encoder = encoder(&self.settings, self.to, self.rate, self.colour, self.aspect)?;
                self.encode(p, 0)
            }
            done => done,
        }
    }

    /// Pictures the encoder holds back to reorder them.
    pub fn delay(&self) -> usize {
        match &self.encoder {
            Encoder::H264(e) => e.delay(),
            Encoder::Mpeg2(_) => 1,
            _ => 0,
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.to.width, self.to.height)
    }

    /// How MP4 and QuickTime describe the pictures.
    pub fn entry(&self, colour: Colour, aspect: (u32, u32), quicktime: bool) -> Result<SampleEntry> {
        let side = |v: u32| u16::try_from(v).map_err(|_| Error::Unsupported("a picture wider or taller than 65535 pixels".into()));
        let (width, height) = (side(self.to.width)?, side(self.to.height)?);
        let mut entry = match &self.encoder {
            Encoder::Hardware(e, codec) => match hardware_config(e, *codec)? {
                HardwareConfig::Avc(config) => SampleEntry::avc(config, width, height),
                HardwareConfig::Hevc(record) => SampleEntry::hevc(HevcConfig::parse(&record).map_err(encode_error)?, width, height),
            },
            Encoder::H264(e) => SampleEntry::avc(AvcConfig::parse(&e.avcc()).map_err(encode_error)?, width, height),
            Encoder::Hevc(e) => SampleEntry::hevc(HevcConfig::parse(&e.hvcc()).map_err(encode_error)?, width, height),
            Encoder::Av1(e) => SampleEntry::av1(Av1Config::parse(&e.av1c()).map_err(encode_error)?, width, height),
            Encoder::Vp9(_) | Encoder::Mpeg2(_) | Encoder::Mpeg4(_) => return Err(Error::Unsupported("this format in this file type".into())),
            Encoder::ProRes(e) => SampleEntry::prores(FourCc(e.config().profile.fourcc()), width, height),
            Encoder::Dnx(_) => SampleEntry::dnx(FourCc(*b"AVdh"), width, height),
            Encoder::Apv(e) => SampleEntry::apv(ApvConfig::parse(&e.decoder_config_record()).map_err(encode_error)?, width, height),
            Encoder::Hap(_, profile) => {
                let fourcc = FourCc(variant(*profile).fourcc());
                // Written like Motion JPEG: a plain picture entry under the format's own name.
                SampleEntry::video(fourcc, CodecConfig::Jpeg { fourcc }, width, height)
            }
            Encoder::Jpeg(_) => SampleEntry::jpeg(width, height),
        };
        if let Some(v) = &mut entry.video {
            let (primaries, transfer) = (colour.primaries.into(), colour.transfer.into());
            let matrix = if matches!(self.encoder, Encoder::Jpeg(_)) { JPEG_MATRIX } else { colour.matrix.into() };
            v.color = Some(if quicktime {
                ColorInfo::Nclc { primaries, transfer, matrix }
            } else {
                ColorInfo::Nclx { primaries, transfer, matrix, full_range: false }
            });
            v.pixel_aspect = (aspect.0 != aspect.1).then_some(aspect);
        }
        Ok(entry)
    }

    /// The codec's name and private data in Matroska and WebM.
    pub fn matroska(&self) -> Result<(&'static str, Vec<u8>)> {
        match &self.encoder {
            Encoder::Hardware(e, codec) => Ok(match hardware_config(e, *codec)? {
                HardwareConfig::Avc(config) => ("V_MPEG4/ISO/AVC", config.to_bytes()),
                HardwareConfig::Hevc(record) => ("V_MPEGH/ISO/HEVC", record),
            }),
            Encoder::H264(e) => Ok(("V_MPEG4/ISO/AVC", e.avcc())),
            Encoder::Hevc(e) => Ok(("V_MPEGH/ISO/HEVC", e.hvcc())),
            Encoder::Av1(e) => Ok(("V_AV1", e.av1c())),
            Encoder::Vp9(_) => Ok(("V_VP9", Vec::new())),
            _ => Err(Error::Unsupported("this format in a Matroska file".into())),
        }
    }

    /// What MPEG-TS calls the codec, and what goes before each key picture there: the headers other files keep apart.
    pub fn transport(&self) -> Result<(mpegts::Codec, Vec<u8>)> {
        if matches!(self.encoder, Encoder::Mpeg2(_)) {
            return Ok((mpegts::Codec::Mpeg2Video, Vec::new()));
        }
        let (codec, record) = self.matroska()?;
        let (codec, units) = if codec == "V_MPEG4/ISO/AVC" {
            let config = AvcConfig::parse(&record).map_err(encode_error)?;
            (mpegts::Codec::H264, config.sps.into_iter().chain(config.pps).collect::<Vec<_>>())
        } else {
            let config = HevcConfig::parse(&record).map_err(encode_error)?;
            (mpegts::Codec::Hevc, config.arrays.into_iter().flat_map(|a| a.nalus).collect())
        };
        Ok((codec, units.iter().flat_map(|unit| [&START_CODE, &unit[..]].concat()).collect()))
    }

    /// The FourCC of the pictures in AVI.
    pub fn avi(&self) -> Result<[u8; 4]> {
        match &self.encoder {
            // Not `XVID`: some decoders read that as the name of the encoder and imitate its rounding.
            Encoder::Mpeg4(_) => Ok(*b"FMP4"),
            Encoder::Jpeg(_) => Ok(*b"MJPG"),
            _ => Err(Error::Unsupported("this format in an AVI file".into())),
        }
    }

    /// The pictures as MXF describes them.
    pub fn mxf(&self) -> Result<PictureCoding> {
        match &self.encoder {
            Encoder::Dnx(e) => Ok(PictureCoding::Vc3 { cid: e.config().profile.cid() }),
            Encoder::ProRes(e) => Ok(PictureCoding::ProRes {
                profile: match e.config().profile {
                    prores::Profile::Proxy => 1,
                    prores::Profile::Lt => 2,
                    prores::Profile::Standard => 3,
                    _ => 4,
                },
            }),
            _ => Err(Error::Unsupported("this format in an MXF file".into())),
        }
    }

    pub fn encode(&mut self, p: &Planes, number: i64) -> Result<Vec<Coded>> {
        let (strides, [y, u, v]) = ((p.width as usize, p.width.div_ceil(2) as usize), &p.planes);
        let whole = |data| vec![Coded { data, shown: number, key: true }];
        Ok(match &mut self.encoder {
            Encoder::Hardware(e, _) => {
                let [y, u, v] = bytes(p);
                e.encode(number.unsigned_abs(), &y, &u, &v).map_err(Error::Encode)?.into_iter().map(from_hardware).collect()
            }
            Encoder::H264(e) => {
                let [y, u, v] = bytes(p);
                let frame = h264::YuvFrame { y: &y, u: &u, v: &v, y_stride: strides.0, uv_stride: strides.1 };
                e.encode(&frame, number).map_err(encode_error)?.into_iter().map(coded).collect()
            }
            Encoder::Hevc(e) => {
                let packet = e.encode_at(&hevc::Frame { y, u, v, y_stride: strides.0, uv_stride: strides.1 }, number).map_err(encode_error)?;
                vec![Coded { data: packet.data, shown: packet.pts, key: packet.keyframe }]
            }
            Encoder::Av1(e) => {
                let packet = e.encode(&av1::Frame { y, u, v, y_stride: strides.0, uv_stride: strides.1 }).map_err(encode_error)?;
                vec![Coded { data: packet.data, shown: number, key: packet.keyframe }]
            }
            Encoder::Vp9(e) => {
                let [y, u, v] = bytes(p);
                let frame = e.encode_frame(&y, &u, &v, false);
                if frame.is_empty() {
                    return Err(Error::Encode("VP9 took no picture".into()));
                }
                vec![Coded { data: frame.data, shown: number, key: frame.key }]
            }
            Encoder::ProRes(e) => {
                let mut frame = prores::Frame::new(2, 2, prores::ChromaFormat::Yuv422, 10, false).map_err(encode_error)?;
                (frame.width, frame.height, frame.color) = (p.width, p.height, e.config().color);
                [frame.y, frame.cb, frame.cr] = p.planes.clone();
                whole(e.encode(&frame).map_err(encode_error)?)
            }
            Encoder::Dnx(e) => {
                let mut frame = dnx::Frame::new(2, 2, dnx::ChromaFormat::Yuv422, self.to.bits, false);
                (frame.width, frame.height, frame.color_volume) = (p.width, p.height, e.config().color_volume);
                [frame.y, frame.cb, frame.cr] = p.planes.clone();
                whole(e.encode(&frame).map_err(encode_error)?)
            }
            Encoder::Apv(e) => {
                let mut frame = apv::Frame::new(2, 2, apv::ChromaFormat::Yuv422, 10, false);
                (frame.width, frame.height, frame.color) = (p.width, p.height, e.config().color);
                [frame.y, frame.cb, frame.cr] = p.planes.clone();
                whole(e.encode(&frame).map_err(encode_error)?)
            }
            Encoder::Hap(e, _) => whole(e.encode_rgba(&rgba(p, self.colour.matrix)).map_err(encode_error)?),
            Encoder::Mpeg2(e) => {
                let [y, cb, cr] = bytes(p);
                let frame = mpeg2::YuvFrame { y: &y, cb: &cb, cr: &cr, y_stride: strides.0, c_stride: strides.1 };
                e.encode(&frame, number).map_err(encode_error)?.into_iter().map(from_mpeg2).collect()
            }
            Encoder::Mpeg4(e) => {
                let [y, u, v] = bytes(p);
                let frame = mpeg4::YuvFrame { y: &y, u: &u, v: &v, y_stride: strides.0, uv_stride: strides.1 };
                let packet = e.encode(&frame).map_err(encode_error)?;
                vec![Coded { data: packet.data, shown: number, key: packet.keyframe }]
            }
            Encoder::Jpeg(e) => whole(e.encode(p.width, p.height, 4, &rgba(p, self.colour.matrix)).map_err(encode_error)?),
        })
    }

    pub fn finish(&mut self) -> Result<Vec<Coded>> {
        Ok(match &mut self.encoder {
            Encoder::Hardware(e, _) => e.flush().map_err(Error::Encode)?.into_iter().map(from_hardware).collect(),
            Encoder::H264(e) => e.flush().into_iter().map(coded).collect(),
            Encoder::Mpeg2(e) => e.flush().into_iter().map(from_mpeg2).collect(),
            _ => Vec::new(),
        })
    }
}

fn variant(profile: HapProfile) -> hap::Variant {
    match profile {
        HapProfile::Hap => hap::Variant::Hap,
        HapProfile::HapQ => hap::Variant::HapQ,
    }
}

fn from_mpeg2(p: mpeg2::Packet) -> Coded {
    Coded { data: p.data, shown: p.pts, key: p.keyframe }
}

fn coded(p: h264::Packet) -> Coded {
    Coded { data: p.data, shown: p.pts, key: p.keyframe }
}

fn from_hardware(p: Packet) -> Coded {
    Coded { data: p.data, shown: p.number, key: p.key }
}

/// What a file states about a hardware encoder's stream.
enum HardwareConfig {
    Avc(AvcConfig),
    /// The `hvcC` record.
    Hevc(Vec<u8>),
}

fn hardware_config(encoder: &HardwareEncoder, codec: Codec) -> Result<HardwareConfig> {
    let sets = encoder.parameter_sets().ok_or_else(|| Error::Encode("the hardware encoder gave no header".into()))?;
    match codec {
        Codec::H264 => Ok(HardwareConfig::Avc(AvcConfig::new(sets.sps, sets.pps, 4))),
        Codec::Hevc => sets.hvcc.map(HardwareConfig::Hevc).ok_or_else(|| Error::Encode("the hardware encoder gave no header".into())),
    }
}

/// The machine's own encoder, if it is wanted and there is one for these pictures.
fn hardware(settings: &Settings, to: Target, rate: FrameRate, colour: Colour) -> Option<Encoder> {
    let codec = match settings.format {
        OutputFormat::H264 => Codec::H264,
        OutputFormat::Hevc => Codec::Hevc,
        _ => return None,
    };
    let bt709 = [colour.primaries, colour.transfer, colour.matrix] == [1; 3];
    if !settings.hardware || !bt709 || to.bits != 8 {
        return None;
    }
    let config = Config {
        codec,
        width: to.width,
        height: to.height,
        timescale: rate.num(),
        frame_duration: rate.den(),
        keyframe_interval: keyint(rate),
        rate: match settings.video_rate {
            // The built-in encoders' 20 looks about like 0.65 here.
            VideoRate::Quality(quality) => Rate::Quality(f64::from(1.0 - quality * 0.0175)),
            VideoRate::Average(kbps) => Rate::Average { kbps, max_kbps: kbps.saturating_mul(2) },
        },
    };
    let encoder = HardwareEncoder::new(config).ok().filter(HardwareEncoder::uses_hardware)?;
    Some(Encoder::Hardware(Box::new(encoder), codec))
}

/// A key frame every two seconds keeps seeking quick in browsers.
fn keyint(rate: FrameRate) -> u32 {
    (rate.as_f64() * 2.0).round().max(1.0) as u32
}

fn encoder(settings: &Settings, to: Target, rate: FrameRate, colour: Colour, aspect: (u32, u32)) -> Result<Encoder> {
    let (width, height) = (to.width, to.height);
    let keyint = keyint(rate);
    let quality = match settings.video_rate {
        VideoRate::Quality(q) => q,
        VideoRate::Average(_) => 20.0,
    };
    Ok(match settings.format {
        OutputFormat::ProRes => {
            let profile = match settings.prores {
                ProResProfile::Proxy => prores::Profile::Proxy,
                ProResProfile::Lt => prores::Profile::Lt,
                ProResProfile::Standard => prores::Profile::Standard,
                ProResProfile::Hq => prores::Profile::Hq,
            };
            let mut cfg = prores::EncoderConfig::new(profile, width, height);
            cfg.color = prores::ColorInfo { primaries: colour.primaries, transfer: colour.transfer, matrix: colour.matrix };
            cfg.threads = true;
            Encoder::ProRes(Box::new(prores::Encoder::with_config(cfg)))
        }
        OutputFormat::DnxHr => {
            let profile = match settings.dnxhr {
                DnxProfile::Lb => dnx::Profile::Lb,
                DnxProfile::Sq => dnx::Profile::Sq,
                DnxProfile::Hq => dnx::Profile::Hq,
                DnxProfile::Hqx => dnx::Profile::Hqx,
            };
            let mut cfg = dnx::EncoderConfig::new(profile, width, height);
            cfg.color_volume = match colour.matrix {
                1 => dnx::ColorVolume::Bt709,
                9 => dnx::ColorVolume::Bt2020Ncl,
                _ => dnx::ColorVolume::OutOfBand,
            };
            Encoder::Dnx(Box::new(dnx::Encoder::with_config(cfg).map_err(encode_error)?))
        }
        OutputFormat::Apv => {
            let mut cfg = apv::EncoderConfig::new(apv::Profile::P422_10, width, height);
            cfg.color = apv::ColorInfo { primaries: colour.primaries, transfer: colour.transfer, matrix: colour.matrix, full_range: false };
            Encoder::Apv(Box::new(apv::Encoder::with_config(cfg).map_err(encode_error)?))
        }
        OutputFormat::Hap => {
            let encoder = hap::Encoder::new(width, height, variant(settings.hap)).map_err(encode_error)?;
            Encoder::Hap(encoder.with_snappy(true).with_chunks(HAP_CHUNKS), settings.hap)
        }
        OutputFormat::MotionJpeg => {
            let cfg = mjpeg::EncoderConfig { quality: scaled(quality, 100.0, 30.0), subsampling: mjpeg::ChromaSubsampling::S422 };
            Encoder::Jpeg(mjpeg::Encoder::new(cfg).map_err(encode_error)?)
        }
        OutputFormat::Mpeg2 => {
            let mut cfg = mpeg2::EncoderConfig::new(width, height, rate.num(), rate.den());
            cfg.gop_size = (rate.as_f64() / 2.0).round() as u32;
            cfg.rate = match settings.video_rate {
                VideoRate::Quality(q) => mpeg2::RateControl::Quantiser(scaled(q, 1.0, 12.0)),
                VideoRate::Average(kbps) => mpeg2::RateControl::Abr { kbps },
            };
            Encoder::Mpeg2(Box::new(mpeg2::Encoder::new(cfg).map_err(encode_error)?))
        }
        OutputFormat::Mpeg4 => {
            let mut cfg = mpeg4::EncoderConfig::new(width, height, rate.num(), rate.den());
            cfg.keyint = keyint;
            cfg.rate = match settings.video_rate {
                VideoRate::Quality(q) => mpeg4::RateControl::Quant(scaled(q, 1.0, 12.0)),
                VideoRate::Average(kbps) => mpeg4::RateControl::Bitrate { kbps },
            };
            cfg.color = Some(mpeg4::ColorConfig { primaries: colour.primaries, transfer: colour.transfer, matrix: colour.matrix, full_range: false });
            Encoder::Mpeg4(Box::new(mpeg4::Encoder::new(cfg).map_err(encode_error)?))
        }
        OutputFormat::Hevc => {
            let mut cfg = hevc::EncoderConfig::new(width, height, rate.num(), rate.den());
            cfg.profile = if to.bits > 8 { hevc::Profile::Main10 } else { hevc::Profile::Main };
            cfg.rate = match settings.video_rate {
                VideoRate::Quality(q) => hevc::RateControl::ConstantQp(q.round() as u8),
                VideoRate::Average(kbps) => hevc::RateControl::Bitrate { kbps },
            };
            cfg.keyint = keyint;
            (cfg.colour_primaries, cfg.transfer_characteristics, cfg.matrix_coeffs) = (colour.primaries, colour.transfer, colour.matrix);
            Encoder::Hevc(Box::new(hevc::Encoder::new(cfg).map_err(encode_error)?))
        }
        OutputFormat::Av1 => {
            let mut cfg = av1::EncoderConfig::new(width, height, rate.num(), rate.den());
            cfg.bit_depth = to.bits;
            cfg.rate = match settings.video_rate {
                VideoRate::Quality(q) => av1::RateControl::ConstantQ(scaled(q, 1.0, 255.0)),
                VideoRate::Average(kbps) => av1::RateControl::Bitrate { kbps },
            };
            cfg.keyint = keyint;
            (cfg.color_primaries, cfg.transfer_characteristics, cfg.matrix_coefficients) = (colour.primaries, colour.transfer, colour.matrix);
            Encoder::Av1(Box::new(av1::Encoder::new(cfg).map_err(encode_error)?))
        }
        OutputFormat::Vp9 => Encoder::Vp9(Box::new(vp9::Vp9Encoder::new(vp9::EncoderConfig {
            width,
            height,
            quality: scaled(quality, 99.0, 14.0),
            keyframe_interval: keyint,
            target_kbps: if let VideoRate::Average(kbps) = settings.video_rate { Some(kbps) } else { None },
            frame_rate: rate.as_f64(),
            ..vp9::EncoderConfig::default()
        }))),
        _ => {
            let mut cfg = h264::EncoderConfig::new(width, height, rate.num(), rate.den());
            cfg.preset = match settings.speed {
                Speed::Fast => h264::Preset::Speed,
                Speed::Balanced => h264::Preset::Balanced,
                Speed::Best => h264::Preset::Quality,
            };
            cfg.rate = match settings.video_rate {
                VideoRate::Quality(q) => h264::RateControl::Crf(q),
                VideoRate::Average(kbps) => h264::RateControl::Vbr { target_kbps: kbps, max_kbps: kbps.saturating_mul(2) },
            };
            cfg.keyint = keyint;
            cfg.color = h264::ColorConfig { primaries: colour.primaries, transfer: colour.transfer, matrix: colour.matrix, full_range: false };
            if let (Ok(w), Ok(h)) = (u16::try_from(aspect.0), u16::try_from(aspect.1)) {
                cfg.sar = (w, h);
            }
            cfg.format = h264::PacketFormat::LengthPrefixed;
            cfg.writer = concat!("EncodeCraft ", env!("CARGO_PKG_VERSION")).into();
            Encoder::H264(Box::new(h264::Encoder::new(cfg).map_err(encode_error)?))
        }
    })
}
