use crate::timing::FrameRate;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// What a job writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum OutputFormat {
    /// H.264 with AAC in MP4.
    H264,
    /// Apple ProRes 422 with 24-bit PCM in QuickTime.
    ProRes,
    Mp3,
    /// AAC in M4A.
    M4a,
    Wav,
    Flac,
}

impl OutputFormat {
    pub const ALL: [Self; 6] = [Self::H264, Self::ProRes, Self::Mp3, Self::M4a, Self::Wav, Self::Flac];

    pub fn extension(self) -> &'static str {
        match self {
            Self::H264 => "mp4",
            Self::ProRes => "mov",
            Self::Mp3 => "mp3",
            Self::M4a => "m4a",
            Self::Wav => "wav",
            Self::Flac => "flac",
        }
    }

    pub fn has_video(self) -> bool {
        matches!(self, Self::H264 | Self::ProRes)
    }
}

/// How the size of an H.264 stream is decided.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VideoRate {
    /// Constant quality, 0 to 51; lower looks better and is larger.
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

/// Everything a preset stores.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub format: OutputFormat,
    /// The box the picture is made to fit, keeping its shape. A picture is never enlarged.
    pub max_size: Option<(u32, u32)>,
    /// `None` keeps the source's frame rate.
    pub frame_rate: Option<FrameRate>,
    pub video_rate: VideoRate,
    pub speed: Speed,
    pub prores: ProResProfile,
    /// Bit rate of AAC and MP3 in kbit/s, for all channels together.
    pub audio_kbps: u32,
    pub channels: Channels,
}

impl Settings {
    pub fn new(format: OutputFormat) -> Self {
        Settings {
            format,
            max_size: None,
            frame_rate: None,
            video_rate: VideoRate::Quality(20.0),
            speed: Speed::default(),
            prores: ProResProfile::default(),
            audio_kbps: 192,
            channels: Channels::default(),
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
