//! Which of the versions a page offers to download.

use serde_json::Value;

/// The versions to download, by yt-dlp's names for them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    One(String),
    /// Only the sound of this version was asked for, but it comes with a picture or may do so.
    SoundOf(String),
    /// Picture and sound apart, of the same kind of file, so that they can be joined.
    Pair {
        video: String,
        audio: String,
    },
}

/// One version, as far as it matters here.
struct Version<'a> {
    id: &'a str,
    extension: &'a str,
    /// `None` when yt-dlp does not know whether there is a picture.
    video: Option<bool>,
    audio: Option<bool>,
    /// What to prefer among the pictures, most important first; the last is yt-dlp's own order.
    rank: (u64, u64, bool, u8, usize),
    plain: bool,
}

fn has(format: &Value, key: &str) -> Option<bool> {
    format[key].as_str().map(|codec| codec != "none")
}

fn versions(info: &Value) -> Vec<Version<'_>> {
    let single = std::slice::from_ref(info);
    let formats = info["formats"].as_array().map_or(single, Vec::as_slice);
    formats.iter().enumerate().filter_map(|(order, f)| version(order, f)).collect()
}

fn version(order: usize, f: &Value) -> Option<Version<'_>> {
    let extension = f["ext"].as_str().unwrap_or_default();
    // Storyboards are pictures of the film for its progress bar.
    if f["has_drm"].as_bool() == Some(true) || extension == "mhtml" {
        return None;
    }
    let codec = f["vcodec"].as_str().unwrap_or_default();
    // At the same size, what more programs can read.
    let known = match codec.get(..4).unwrap_or_default() {
        "avc1" | "h264" => 3,
        "hvc1" | "hev1" => 2,
        "vp9" | "vp09" | "vp9." | "av01" => 1,
        _ => 0,
    };
    let range = f["dynamic_range"].as_str().unwrap_or("SDR");
    let number = |key: &str| f[key].as_f64().unwrap_or(0.0).round().max(0.0) as u64;
    Some(Version {
        id: f["format_id"].as_str()?,
        extension,
        video: has(f, "vcodec"),
        audio: has(f, "acodec"),
        // A portrait video is as large as a landscape one.
        rank: (
            number("height").min(number("width")).max(if f["width"].is_null() { number("height") } else { 0 }),
            number("fps"),
            range == "SDR",
            known,
            order,
        ),
        // The others come in pieces that need FFmpeg to become a proper file.
        plain: matches!(f["protocol"].as_str().unwrap_or("https"), "http" | "https" | "http_dash_segments"),
    })
}

/// The best versions of what `info`, yt-dlp's description of a page, offers.
pub(crate) fn choose(info: &Value, sound_only: bool) -> Option<Choice> {
    let all = versions(info);
    [true, false].into_iter().find_map(|plain| {
        let here: Vec<&Version<'_>> = all.iter().filter(|v| v.plain == plain).collect();
        among(&here, sound_only)
    })
}

fn among(all: &[&Version<'_>], sound_only: bool) -> Option<Choice> {
    let sound =
        |extensions: &[&str]| all.iter().rfind(|v| v.video == Some(false) && v.audio != Some(false) && extensions.contains(&v.extension)).copied();
    let one = |v: &Version<'_>| Choice::One(v.id.to_owned());
    if sound_only && let Some(v) = sound(&["m4a", "mp4"]).or_else(|| sound(&["webm", "opus", "ogg", "mp3", "flac", "wav"])) {
        return Some(one(v));
    }
    let whole = all.iter().filter(|v| v.video != Some(false) && v.audio != Some(false)).max_by_key(|v| v.rank);
    let pair = |video: &str, extensions: &[&str]| {
        let audio = sound(extensions)?;
        let video = all.iter().filter(|v| v.video == Some(true) && v.audio == Some(false) && v.extension == video).max_by_key(|v| v.rank)?;
        Some((video.rank, Choice::Pair { video: video.id.to_owned(), audio: audio.id.to_owned() }))
    };
    let best = [pair("mp4", &["m4a", "mp4"]), pair("webm", &["webm"]), whole.map(|v| (v.rank, one(v)))];
    let best = best.into_iter().flatten().max_by_key(|(rank, _)| *rank).map(|(_, choice)| choice);
    // A page can have a film without sound, or sound alone.
    let best = best.or_else(|| all.iter().max_by_key(|v| v.rank).map(|v| one(v)));
    if !sound_only {
        return best;
    }
    // No sound by itself, so the picture is left out afterwards. A version without sound is of no use.
    whole.map(|v| Choice::SoundOf(v.id.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn page() -> Value {
        json!({ "formats": [
            { "format_id": "sb0", "ext": "mhtml", "vcodec": "none", "acodec": "none", "protocol": "mhtml", "height": 90, "width": 160 },
            { "format_id": "251", "ext": "webm", "vcodec": "none", "acodec": "opus", "protocol": "https" },
            { "format_id": "140", "ext": "m4a", "vcodec": "none", "acodec": "mp4a.40.2", "protocol": "https" },
            { "format_id": "18", "ext": "mp4", "vcodec": "avc1.42001E", "acodec": "mp4a.40.2", "height": 360, "width": 640, "fps": 25, "protocol": "https" },
            { "format_id": "137", "ext": "mp4", "vcodec": "avc1.640028", "acodec": "none", "height": 1080, "width": 1920, "fps": 25, "protocol": "https" },
            { "format_id": "248", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 1080, "width": 1920, "fps": 25, "protocol": "https" },
            { "format_id": "616", "ext": "mp4", "vcodec": "vp09.00.40.08", "acodec": "none", "height": 2160, "width": 3840, "fps": 25, "protocol": "m3u8_native" },
        ]})
    }

    #[test]
    fn the_best_picture_that_can_be_joined_wins() {
        let mut page = page();
        assert_eq!(choose(&page, false), Some(Choice::Pair { video: "137".into(), audio: "140".into() }));
        assert_eq!(choose(&page, true), Some(Choice::One("140".into())));
        let larger = json!({ "format_id": "313", "ext": "webm", "vcodec": "vp9", "acodec": "none", "height": 2160, "width": 3840, "fps": 25 });
        page["formats"].as_array_mut().expect("a list").push(larger);
        assert_eq!(choose(&page, false), Some(Choice::Pair { video: "313".into(), audio: "251".into() }));
    }

    #[test]
    fn a_plain_link_and_odd_pages_give_what_they_have() {
        let file = json!({ "format_id": "0", "ext": "mp4", "protocol": "https", "url": "https://example.com/a.mp4" });
        assert_eq!(choose(&file, false), Some(Choice::One("0".into())));
        assert_eq!(choose(&file, true), Some(Choice::SoundOf("0".into())));
        let silent = json!({ "formats": [{ "format_id": "a", "ext": "mp4", "vcodec": "avc1", "acodec": "none", "height": 720 }] });
        assert_eq!(choose(&silent, false), Some(Choice::One("a".into())));
        assert_eq!(choose(&silent, true), None);
        assert_eq!(choose(&json!({ "formats": [] }), false), None);
        let locked = json!({ "formats": [{ "format_id": "a", "ext": "mp4", "has_drm": true }] });
        assert_eq!(choose(&locked, false), None);
    }
}
