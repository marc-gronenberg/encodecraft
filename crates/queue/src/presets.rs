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
        preset("ProRes 422 HQ, for editing", OutputFormat::ProRes, |s| s.prores = ProResProfile::Hq),
        preset("ProRes 422 Proxy", OutputFormat::ProRes, |s| s.prores = ProResProfile::Proxy),
        preset("MP3, high quality", OutputFormat::Mp3, |s| s.audio_kbps = 320),
        preset("MP3, speech", OutputFormat::Mp3, |s| {
            s.audio_kbps = 96;
            s.channels = Channels::Mono;
        }),
        preset("AAC, high quality", OutputFormat::M4a, |s| s.audio_kbps = 256),
        preset("WAV, uncompressed", OutputFormat::Wav, |_| {}),
        preset("FLAC, lossless", OutputFormat::Flac, |_| {}),
    ]
}
