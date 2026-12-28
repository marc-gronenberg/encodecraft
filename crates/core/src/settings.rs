use crate::timing::FrameRate;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// What a job writes. The sound of a movie follows from it and from the file type: AAC in finished files, but Opus
/// in WebM, AC-3 beside MPEG-2 and MP3 beside MPEG-4 Part 2; 24-bit PCM in files for editing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum OutputFormat {
    H264,
    Hevc,
    /// Apple ProRes 422.
    #[serde(alias = "prores")]
    ProRes,
    Av1,
    Vp9,
    /// Avid DNxHR 4:2:2.
    #[serde(rename = "dnxhr")]
    DnxHr,
    /// Advanced Professional Video, 4:2:2 at 10 bits.
    Apv,
    Hap,
    MotionJpeg,
    /// The format of DVDs and older broadcasts, up to 1920 by 1088 at the rates of television.
    Mpeg2,
    /// MPEG-4 Part 2, known from DivX and Xvid.
    Mpeg4,
    Mp3,
    /// AAC in M4A.
    M4a,
    Wav,
    Flac,
    Opus,
    Vorbis,
    /// Apple Lossless in M4A.
    Alac,
    Aiff,
    Ac3,
    Eac3,
}

/// The file type that holds a movie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Container {
    Mp4,
    Mov,
    Mkv,
    #[serde(rename = "webm")]
    WebM,
    /// MPEG-TS.
    Ts,
    Avi,
    Mxf,
}

impl Container {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Mkv => "mkv",
            Self::WebM => "webm",
            Self::Ts => "ts",
            Self::Avi => "avi",
            Self::Mxf => "mxf",
        }
    }
}

impl OutputFormat {
    pub const ALL: [Self; 21] = [
        Self::H264,
        Self::Hevc,
        Self::ProRes,
        Self::Av1,
        Self::Vp9,
        Self::DnxHr,
        Self::Apv,
        Self::Hap,
        Self::MotionJpeg,
        Self::Mpeg2,
        Self::Mpeg4,
        Self::Mp3,
        Self::M4a,
        Self::Wav,
        Self::Flac,
        Self::Opus,
        Self::Vorbis,
        Self::Alac,
        Self::Aiff,
        Self::Ac3,
        Self::Eac3,
    ];

    /// Whether nearly everybody knows it. An app offers the others on request.
    pub fn is_common(self) -> bool {
        matches!(self, Self::H264 | Self::Hevc | Self::ProRes | Self::Mp3 | Self::M4a | Self::Wav | Self::Flac)
    }

    pub fn has_video(self) -> bool {
        !self.containers().is_empty()
    }

    /// The file types that can hold this video format, the usual one first; none for a sound format.
    pub fn containers(self) -> &'static [Container] {
        match self {
            Self::H264 | Self::Hevc => &[Container::Mp4, Container::Mov, Container::Mkv, Container::Ts],
            Self::Av1 => &[Container::Mp4, Container::Mkv, Container::WebM],
            Self::Vp9 => &[Container::WebM, Container::Mkv],
            Self::ProRes | Self::DnxHr => &[Container::Mov, Container::Mxf],
            Self::MotionJpeg => &[Container::Mov, Container::Avi],
            Self::Apv | Self::Hap => &[Container::Mov],
            Self::Mpeg2 => &[Container::Ts],
            Self::Mpeg4 => &[Container::Avi],
            _ => &[],
        }
    }

    /// Whether [`Settings::video_rate`] applies, and whether it may be a bit rate.
    pub fn video_rate(self) -> RateChoice {
        match self {
            Self::H264 | Self::Hevc | Self::Av1 | Self::Vp9 | Self::Mpeg2 | Self::Mpeg4 => RateChoice::QualityOrBitRate,
            Self::MotionJpeg => RateChoice::Quality,
            _ => RateChoice::Fixed,
        }
    }

    /// Whether a machine's own encoder can write it.
    pub fn has_hardware(self) -> bool {
        matches!(self, Self::H264 | Self::Hevc)
    }

    /// Whether [`Settings::audio_kbps`] applies.
    pub fn has_audio_rate(self) -> bool {
        matches!(
            self,
            Self::H264
                | Self::Hevc
                | Self::Av1
                | Self::Vp9
                | Self::Mpeg2
                | Self::Mpeg4
                | Self::Mp3
                | Self::M4a
                | Self::Opus
                | Self::Vorbis
                | Self::Ac3
                | Self::Eac3
        )
    }
}

/// How the size of a format's video can be controlled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateChoice {
    QualityOrBitRate,
    Quality,
    /// The format's profile decides.
    Fixed,
}

/// How the size of the video is decided.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VideoRate {
    /// Constant quality, 0 to 51 for every format; lower looks better and is larger.
    Quality(f32),
    /// An average bit rate in kbit/s.
    Average(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Speed {
    Fast,
    #[default]
    Balanced,
    Best,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProResProfile {
    Proxy,
    Lt,
    Standard,
    #[default]
    Hq,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Channels {
    /// The source's channels, or stereo where the format holds no more.
    #[default]
    Source,
    Stereo,
    Mono,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DnxProfile {
    Lb,
    Sq,
    #[default]
    Hq,
    /// 10 bits.
    Hqx,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HapProfile {
    #[default]
    Hap,
    /// Better colours at twice the size.
    HapQ,
}

/// Presets from before there was the choice.
fn on() -> bool {
    true
}

/// Everything a preset stores.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub format: OutputFormat,
    /// One of the format's [`containers`](OutputFormat::containers); `None` or another one means the usual one.
    #[serde(default)]
    pub container: Option<Container>,
    /// The box the picture is made to fit, keeping its shape. A picture is never enlarged.
    pub max_size: Option<(u32, u32)>,
    /// `None` keeps the source's frame rate.
    pub frame_rate: Option<FrameRate>,
    pub video_rate: VideoRate,
    pub speed: Speed,
    /// Uses the hardware encoder where the machine has one and it can do what is asked for; else the built-in one.
    #[serde(default = "on")]
    pub hardware: bool,
    pub prores: ProResProfile,
    #[serde(default)]
    pub dnxhr: DnxProfile,
    #[serde(default)]
    pub hap: HapProfile,
    /// Bit rate of compressed sound in kbit/s, for all channels together.
    pub audio_kbps: u32,
    pub channels: Channels,
}

impl Settings {
    pub fn new(format: OutputFormat) -> Self {
        Settings {
            format,
            container: None,
            max_size: None,
            frame_rate: None,
            video_rate: VideoRate::Quality(20.0),
            speed: Speed::default(),
            hardware: true,
            prores: ProResProfile::default(),
            dnxhr: DnxProfile::default(),
            hap: HapProfile::default(),
            audio_kbps: 192,
            channels: Channels::default(),
        }
    }

    /// The file type a movie gets; `None` for a sound format.
    pub fn container(&self) -> Option<Container> {
        let fitting = self.format.containers();
        self.container.filter(|wanted| fitting.contains(wanted)).or(fitting.first().copied())
    }

    /// The extension of the output's name.
    pub fn extension(&self) -> &'static str {
        match self.format {
            OutputFormat::Mp3 => "mp3",
            OutputFormat::M4a | OutputFormat::Alac => "m4a",
            OutputFormat::Wav => "wav",
            OutputFormat::Flac => "flac",
            OutputFormat::Opus => "opus",
            OutputFormat::Vorbis => "ogg",
            OutputFormat::Aiff => "aiff",
            OutputFormat::Ac3 => "ac3",
            OutputFormat::Eac3 => "eac3",
            _ => self.container().map_or("mov", Container::extension),
        }
    }

    /// Whether the output can hold HDR video.
    pub fn holds_hdr(&self) -> bool {
        match self.format {
            OutputFormat::Hevc | OutputFormat::Av1 | OutputFormat::ProRes | OutputFormat::Apv => true,
            OutputFormat::DnxHr => self.dnxhr == DnxProfile::Hqx,
            _ => false,
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        if let Some((w, h)) = self.max_size
            && (w < 16 || h < 16)
        {
            return Err(Error::Setting("the picture must be at least 16 by 16 pixels".into()));
        }
        match self.video_rate {
            VideoRate::Quality(q) if !(0.0..=51.0).contains(&q) => Err(Error::Setting("quality runs from 0 to 51".into())),
            VideoRate::Average(0) => Err(Error::Setting("the video bit rate is zero".into())),
            _ if !(8..=1_000).contains(&self.audio_kbps) => Err(Error::Setting("the audio bit rate runs from 8 to 1000 kbit/s".into())),
            _ => Ok(()),
        }
    }
}
