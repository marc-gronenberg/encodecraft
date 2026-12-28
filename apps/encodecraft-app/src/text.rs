use crate::words::{AppWords, ErrorWords};
use craft::ui::runtime::env::{Env, WordTemplate};
use encodecraft_core::{Channels, Error, MediaInfo, OutputFormat, Settings, Warning};
use std::path::Path;
use std::time::Duration;

/// The last part of a path, or the whole of one without a last part.
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned())
}

pub fn format_name(format: OutputFormat) -> &'static str {
    match format {
        OutputFormat::H264 => "H.264",
        OutputFormat::Hevc => "H.265 (HEVC)",
        OutputFormat::ProRes => "ProRes",
        OutputFormat::Av1 => "AV1",
        OutputFormat::Vp9 => "VP9",
        OutputFormat::DnxHr => "DNxHR",
        OutputFormat::Apv => "APV",
        OutputFormat::Hap => "Hap",
        OutputFormat::MotionJpeg => "Motion JPEG",
        OutputFormat::Mpeg2 => "MPEG-2",
        OutputFormat::Mpeg4 => "MPEG-4 Part 2 (DivX, Xvid)",
        OutputFormat::Mp3 => "MP3",
        OutputFormat::M4a => "AAC (M4A)",
        OutputFormat::Wav => "WAV",
        OutputFormat::Flac => "FLAC",
        OutputFormat::Opus => "Opus",
        OutputFormat::Vorbis => "Vorbis (OGG)",
        OutputFormat::Alac => "ALAC (M4A)",
        OutputFormat::Aiff => "AIFF",
        OutputFormat::Ac3 => "AC-3",
        OutputFormat::Eac3 => "E-AC-3",
        _ => "?",
    }
}

pub fn error(env: &Env, error: &Error) -> String {
    let words = env.words::<ErrorWords>();
    let detail = |word: &WordTemplate, detail: &str| word.fill(&[("detail", detail)]);
    match error {
        Error::Open { path, source } => words.open.fill(&[("name", &file_name(path)), ("reason", &source.to_string())]),
        Error::OutputExists(path) => words.exists.fill(&[("name", &file_name(path))]),
        Error::OutputIsInput => words.is_input.as_str().to_owned(),
        Error::UnknownContainer => words.container.as_str().to_owned(),
        Error::NoVideo => words.no_video.as_str().to_owned(),
        Error::NoAudio => words.no_audio.as_str().to_owned(),
        Error::Unsupported(what) => detail(&words.unsupported, what),
        Error::HdrNeedsToneMapping => words.hdr.as_str().to_owned(),
        Error::Damaged(what) => detail(&words.damaged, what),
        Error::Setting(what) => detail(&words.setting, what),
        Error::Encode(what) => detail(&words.encode, what),
        Error::Io(what) => detail(&words.io, &what.to_string()),
        other => detail(&words.other, &other.to_string()),
    }
}

pub fn download_error(env: &Env, error: &encodecraft_fetch::Error) -> String {
    use encodecraft_fetch::Error as Fetch;
    let words = env.words::<ErrorWords>();
    match error {
        Fetch::Nothing => words.page_empty.as_str().to_owned(),
        Fetch::Live => words.page_live.as_str().to_owned(),
        Fetch::NoTool => words.no_tool.as_str().to_owned(),
        Fetch::NoLink => env.words::<AppWords>().no_link.as_str().to_owned(),
        other => words.page.fill(&[("detail", &other.to_string())]),
    }
}

pub fn warning(env: &Env, warning: Warning) -> String {
    let words = env.words::<AppWords>();
    match warning {
        Warning::Interlaced => words.interlaced.as_str().to_owned(),
        Warning::TransparencyLost => words.transparency.as_str().to_owned(),
    }
}

/// What a select holds for settings that are no preset; no preset can have this name.
pub const NO_PRESET: &str = "\0";

pub fn duration(env: &Env, seconds: f64) -> String {
    craft::timeline::ui::format_eta(env, Duration::from_secs_f64(seconds.max(0.0)))
}

/// What the settings make, a line each for the picture and the sound.
pub fn settings(env: &Env, settings: &Settings) -> String {
    let words = env.words::<AppWords>();
    let format = env.format();
    let mut lines = Vec::new();
    if settings.format.has_video() {
        let size = settings.max_size.map(|(w, h)| format!("{w} × {h}"));
        let rate = settings.frame_rate.map(|rate| words.fps.fill(&[("n", &format.number(rate.as_f64(), decimals(rate.as_f64())))]));
        let mut parts = vec![format_name(settings.format).to_owned()];
        if size.is_none() && rate.is_none() {
            parts.push(words.like_source.as_str().to_owned());
        }
        parts.extend(size.into_iter().chain(rate));
        lines.push(parts.join(", "));
    }
    let mut parts = Vec::new();
    if !settings.format.has_video() {
        parts.push(format_name(settings.format).to_owned());
    }
    if settings.format.has_audio_rate() {
        parts.push(format!("{} kbit/s", format.integer(settings.audio_kbps)));
    }
    parts.push(match settings.channels {
        Channels::Source => words.sound_like_source.as_str().to_owned(),
        Channels::Stereo => words.stereo.as_str().to_owned(),
        Channels::Mono => words.mono.as_str().to_owned(),
    });
    lines.push(parts.join(", "));
    lines.join("\n")
}

/// The picture and the sound of a source, a line each.
pub fn media(env: &Env, info: &MediaInfo) -> Vec<String> {
    let words = env.words::<AppWords>();
    let format = env.format();
    let duration = duration(env, info.seconds);
    let mut lines = Vec::new();
    if let Some(video) = &info.video {
        let hdr = if video.hdr { ", HDR" } else { "" };
        let fps = words.fps.fill(&[("n", &format.number(video.frame_rate.as_f64(), decimals(video.frame_rate.as_f64())))]);
        lines.push(format!("{}, {} × {}, {fps}{hdr}", video.codec, video.width, video.height));
    }
    lines.push(match &info.audio {
        Some(audio) => {
            let channels = match audio.channels {
                1 => words.mono.as_str().to_owned(),
                2 => words.stereo.as_str().to_owned(),
                n => words.channel_count.fill(&[("n", &format.integer(u64::from(n)))]),
            };
            format!(
                "{}, {} kHz, {channels}",
                audio.codec,
                format.number(f64::from(audio.sample_rate) / 1000.0, usize::from(audio.sample_rate % 1000 != 0))
            )
        }
        None => words.no_sound.as_str().to_owned(),
    });
    lines.push(duration);
    lines
}

/// A frame rate to three decimals.
fn rounded(fps: f64) -> f64 {
    (fps * 1000.0).round() / 1000.0
}

/// The decimals a frame rate is written with: 25, 29.97, 23.976.
pub fn decimals(fps: f64) -> usize {
    let off = |scale: f64| ((fps * scale).round() / scale - rounded(fps)).abs() > 0.0005;
    if !off(1.0) {
        0
    } else if !off(100.0) {
        2
    } else {
        3
    }
}

#[cfg(test)]
mod tests {
    use super::decimals;

    #[test]
    fn frame_rates_are_written_as_people_write_them() {
        assert_eq!([25.0, 30_000.0 / 1001.0, 24_000.0 / 1001.0, 60_000.0 / 1001.0, 12.5].map(decimals), [0, 2, 3, 2, 2]);
    }
}
