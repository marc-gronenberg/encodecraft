use encodecraft_core::Settings;

/// Brings what changed from `before` to `after` onto other settings: an edit of several files changes what was
/// edited and leaves every other setting of each file alone.
pub fn carry(before: &Settings, after: &Settings, onto: &Settings) -> Settings {
    fn pick<T: PartialEq + Clone>(before: &T, after: &T, now: &T) -> T {
        if before == after { now.clone() } else { after.clone() }
    }
    Settings {
        format: pick(&before.format, &after.format, &onto.format),
        container: pick(&before.container, &after.container, &onto.container),
        max_size: pick(&before.max_size, &after.max_size, &onto.max_size),
        frame_rate: pick(&before.frame_rate, &after.frame_rate, &onto.frame_rate),
        video_rate: pick(&before.video_rate, &after.video_rate, &onto.video_rate),
        speed: pick(&before.speed, &after.speed, &onto.speed),
        hardware: pick(&before.hardware, &after.hardware, &onto.hardware),
        prores: pick(&before.prores, &after.prores, &onto.prores),
        dnxhr: pick(&before.dnxhr, &after.dnxhr, &onto.dnxhr),
        hap: pick(&before.hap, &after.hap, &onto.hap),
        audio_kbps: pick(&before.audio_kbps, &after.audio_kbps, &onto.audio_kbps),
        channels: pick(&before.channels, &after.channels, &onto.channels),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use encodecraft_core::{OutputFormat, Speed};

    #[test]
    fn an_edit_leaves_the_other_settings_alone() {
        let before = Settings::new(OutputFormat::H264);
        let after = Settings { audio_kbps: 320, ..before.clone() };
        let other = Settings { speed: Speed::Best, max_size: Some((640, 360)), ..Settings::new(OutputFormat::Mp3) };
        assert_eq!(carry(&before, &after, &other), Settings { audio_kbps: 320, ..other.clone() });
    }
}
