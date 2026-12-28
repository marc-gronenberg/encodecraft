use encodecraft_core::{Channels, OutputFormat, ProResProfile, Settings, VideoRate};
use serde::{Deserialize, Serialize};

/// Settings under a name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    /// The name shown. A built-in preset's name is English and doubles as its translation key.
    pub name: String,
    pub settings: Settings,
}

/// The presets that come with the app, in the order they are listed.
pub fn built_in() -> Vec<Preset> {
    let preset = |name: &str, format, change: fn(&mut Settings)| {
        let mut settings = Settings::new(format);
        change(&mut settings);
        Preset { name: name.into(), settings }
    };
    vec![
        preset("H.264, like the source", OutputFormat::H264, |_| {}),
        preset("H.264, 4K", OutputFormat::H264, |s| s.max_size = Some((3840, 2160))),
        preset("H.264, Full HD", OutputFormat::H264, |s| s.max_size = Some((1920, 1080))),
        preset("H.264, small file", OutputFormat::H264, |s| {
            s.max_size = Some((1280, 720));
            s.video_rate = VideoRate::Quality(26.0);
            s.audio_kbps = 128;
        }),
        preset("H.265, like the source", OutputFormat::Hevc, |_| {}),
        preset("H.265, 4K", OutputFormat::Hevc, |s| s.max_size = Some((3840, 2160))),
        preset("ProRes 422 HQ, for editing", OutputFormat::ProRes, |s| s.prores = ProResProfile::Hq),
        preset("ProRes 422 Proxy", OutputFormat::ProRes, |s| s.prores = ProResProfile::Proxy),
        preset("AV1, like the source", OutputFormat::Av1, |_| {}),
        preset("VP9, for the web", OutputFormat::Vp9, |s| s.max_size = Some((1920, 1080))),
        preset("DNxHR HQ, for editing", OutputFormat::DnxHr, |_| {}),
        preset("APV, for editing", OutputFormat::Apv, |_| {}),
        preset("Hap, for live shows", OutputFormat::Hap, |_| {}),
        preset("Motion JPEG, high quality", OutputFormat::MotionJpeg, |s| s.video_rate = VideoRate::Quality(8.0)),
        preset("MPEG-2, for television", OutputFormat::Mpeg2, |s| s.audio_kbps = 384),
        preset("MPEG-4 in AVI, for old players", OutputFormat::Mpeg4, |s| s.max_size = Some((720, 576))),
        preset("MP3, high quality", OutputFormat::Mp3, |s| s.audio_kbps = 320),
        preset("MP3, speech", OutputFormat::Mp3, |s| {
            s.audio_kbps = 96;
            s.channels = Channels::Mono;
        }),
        preset("AAC, high quality", OutputFormat::M4a, |s| s.audio_kbps = 256),
        preset("WAV, uncompressed", OutputFormat::Wav, |_| {}),
        preset("FLAC, lossless", OutputFormat::Flac, |_| {}),
        preset("Opus, small file", OutputFormat::Opus, |s| s.audio_kbps = 128),
        preset("Vorbis, high quality", OutputFormat::Vorbis, |s| s.audio_kbps = 256),
        preset("ALAC, lossless", OutputFormat::Alac, |_| {}),
        preset("AIFF, uncompressed", OutputFormat::Aiff, |_| {}),
        preset("AC-3, for home cinema", OutputFormat::Ac3, |s| s.audio_kbps = 448),
        preset("E-AC-3, for home cinema", OutputFormat::Eac3, |s| s.audio_kbps = 448),
    ]
}
