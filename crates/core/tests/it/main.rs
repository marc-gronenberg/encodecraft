//! Whole conversions, on files the tests make themselves.
#![allow(clippy::unwrap_used)]

mod oracle;

use craft_media::isobmff::{Brand, FourCc, Mp4Writer, PcmConfig, SampleEntry, TrackConfig, WriteSample, WriterOptions};
use craft_video::prores;
use encodecraft_core::{Channels, Container, Control, Error, Job, OutputFormat, Settings, convert, first_picture, probe};
use std::path::{Path, PathBuf};

const FPS: u32 = 25;
const RATE: u32 = 48_000;

/// A two-second ProRes movie: grey, with a white picture and a beep at the start of the second second.
fn movie(folder: &Path) -> PathBuf {
    let path = folder.join("source.mov");
    let mut w = Mp4Writer::new(std::fs::File::create(&path).unwrap(), WriterOptions::new(Brand::Mov)).unwrap();
    let video = w.add_track(TrackConfig::new(SampleEntry::prores(FourCc(*b"apch"), 128, 64), FPS)).unwrap();
    let pcm = PcmConfig { bits: 16, float: false, big_endian: false, signed: true, channels: 2, sample_rate: RATE.into() };
    let audio = w.add_track(TrackConfig::new(SampleEntry::pcm(pcm), RATE)).unwrap();
    let mut encoder = prores::Encoder::new(prores::Profile::Hq, 128, 64);
    let per_frame = RATE / FPS;
    for n in 0..2 * FPS {
        let mut f = prores::Frame::new(128, 64, prores::ChromaFormat::Yuv422, 10, false).unwrap();
        f.y.fill(if n == FPS { 940 } else { 300 });
        let sound: Vec<u8> = (0..per_frame)
            .flat_map(|i| {
                let v = if n == FPS { ((i as f32 * 0.13).sin() * 16_000.0) as i16 } else { 0 };
                [v, v].into_iter().flat_map(i16::to_le_bytes)
            })
            .collect();
        let picture = encoder.encode(&f).unwrap();
        let sample = |data, duration| WriteSample { data, duration, composition_offset: 0, is_sync: true };
        w.write_sample(video, sample(&picture, 1)).unwrap();
        w.write_sample(audio, sample(&sound, 1)).unwrap();
    }
    w.finish().unwrap();
    path
}

fn job(input: &Path, name: &str, format: OutputFormat) -> Job {
    Job { input: input.into(), output: input.with_file_name(name), settings: Settings::new(format), overwrite: false }
}

fn run(job: &Job) -> encodecraft_core::Report {
    convert(job, &Control::default()).unwrap()
}

/// Whether the engine reads the file type back. The tests against ffmpeg judge the others.
fn readable(container: Container) -> bool {
    !matches!(container, Container::Ts | Container::Avi | Container::Mxf)
}

#[test]
fn the_first_and_the_reached_picture_can_be_looked_at() {
    let folder = tempfile::tempdir().unwrap();
    let source = movie(folder.path());
    let first = first_picture(&source).unwrap().unwrap();
    assert_eq!((first.width, first.height, first.rgba.len()), (128, 64, 128 * 64 * 4));
    // A grey of 300 on the scale from 64 to 940.
    assert!(first.rgba.as_chunks::<4>().0.iter().all(|p| p[..3].iter().all(|v| v.abs_diff(69) <= 2) && p[3] == 255), "{:?}", &first.rgba[..4]);
    let control = Control::default();
    convert(&job(&source, "small.mp4", OutputFormat::H264), &control).unwrap();
    assert_eq!(control.preview().map(|picture| (picture.width, picture.height)), Some((128, 64)));
    run(&job(&source, "sound.wav", OutputFormat::Wav));
    assert!(first_picture(&folder.path().join("sound.wav")).unwrap().is_none());
}

/// Seconds at which the sound first gets loud.
fn beep(path: &Path) -> f64 {
    let (_, sound) = craft_audio::decode(&std::fs::read(path).unwrap(), None).unwrap();
    let at = sound.channels[0].iter().position(|v| v.abs() > 0.1).unwrap();
    at as f64 / f64::from(sound.sample_rate)
}

#[test]
fn every_format_keeps_length_and_sync() {
    let dir = tempfile::tempdir().unwrap();
    let source = movie(dir.path());
    for format in OutputFormat::ALL.into_iter().filter(|f| f.containers().iter().take(1).all(|c| readable(*c))) {
        let job = job(&source, &format!("{format:?}.{}", Settings::new(format).extension()), format);
        let control = Control::default();
        let report = convert(&job, &control).unwrap();
        assert_eq!(control.progress(), 1.0);
        assert!((report.seconds - 2.0).abs() < 0.01, "{format:?}: {report:?}");
        assert_eq!(report.video_frames, if format.has_video() { 50 } else { 0 });
        let info = probe(&job.output).unwrap();
        assert_eq!(info.video.is_some(), format.has_video());
        assert!((info.seconds - 2.0).abs() < 0.1, "{format:?}: {info:?}");
        // MP3 players also hear the encoder's start, which the file has no field for.
        let late = if format == OutputFormat::Mp3 { 0.03 } else { 0.0 };
        assert!((beep(&job.output) - 1.0 - late).abs() < 0.03, "{format:?}: {}", beep(&job.output));
    }
}

#[test]
fn every_file_type_holds_its_formats() {
    let dir = tempfile::tempdir().unwrap();
    let source = movie(dir.path());
    for format in OutputFormat::ALL {
        for container in format.containers().iter().skip(1).filter(|c| readable(**c)) {
            let mut settings = Settings::new(format);
            settings.container = Some(*container);
            assert_eq!(settings.extension(), container.extension());
            let job = Job { settings, ..job(&source, &format!("{format:?}.{}", container.extension()), format) };
            assert_eq!(run(&job).video_frames, 50);
            let info = probe(&job.output).unwrap();
            assert!((info.seconds - 2.0).abs() < 0.05 && info.video.is_some(), "{format:?} in {container:?}: {info:?}");
            assert!((beep(&job.output) - 1.0).abs() < 0.03, "{format:?} in {container:?}: {}", beep(&job.output));
        }
    }
    // A file type that cannot hold the format gives way to the usual one.
    let mut settings = Settings::new(OutputFormat::Vp9);
    settings.container = Some(Container::Mov);
    assert_eq!(settings.extension(), "webm");
}

#[test]
fn the_picture_is_scaled_and_retimed_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let source = movie(dir.path());
    let mut job = job(&source, "small.mp4", OutputFormat::H264);
    job.settings.max_size = Some((64, 64));
    job.settings.frame_rate = encodecraft_core::FrameRate::new(50, 1);
    let report = run(&job);
    assert_eq!((report.size, report.video_frames), (Some((64, 32)), 100));
    let video = probe(&job.output).unwrap().video.unwrap();
    assert_eq!((video.width, video.height, video.frame_rate.as_f64()), (64, 32, 50.0));
}

#[test]
fn mono_is_one_channel() {
    let dir = tempfile::tempdir().unwrap();
    let source = movie(dir.path());
    let mut job = job(&source, "mono.flac", OutputFormat::Flac);
    job.settings.channels = Channels::Mono;
    run(&job);
    assert_eq!(probe(&job.output).unwrap().audio.unwrap().channels, 1);
}

#[test]
fn existing_files_are_safe() {
    let dir = tempfile::tempdir().unwrap();
    let source = movie(dir.path());
    let before = std::fs::read(&source).unwrap();
    let mut onto_itself = job(&source, "source.mov", OutputFormat::ProRes);
    onto_itself.overwrite = true;
    assert!(matches!(convert(&onto_itself, &Control::default()), Err(Error::OutputIsInput)));
    assert_eq!(std::fs::read(&source).unwrap(), before);

    let mut job = job(&source, "taken.wav", OutputFormat::Wav);
    std::fs::write(&job.output, "mine").unwrap();
    assert!(matches!(convert(&job, &Control::default()), Err(Error::OutputExists(_))));
    assert_eq!(std::fs::read(&job.output).unwrap(), b"mine");
    job.overwrite = true;
    run(&job);
    assert!(probe(&job.output).is_ok());
}

#[test]
fn failed_and_cancelled_jobs_leave_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let source = movie(dir.path());
    let stopped = Control::default();
    stopped.cancel();
    for format in [OutputFormat::H264, OutputFormat::Mp3] {
        assert!(matches!(convert(&job(&source, "stopped", format), &stopped), Err(Error::Cancelled)));
    }
    let broken = dir.path().join("broken.mov");
    let mut bytes = std::fs::read(&source).unwrap();
    let middle = bytes.len() / 4;
    bytes[middle..middle + 4000].fill(0xFF);
    std::fs::write(&broken, bytes).unwrap();
    assert!(convert(&job(&broken, "from-broken.mp4", OutputFormat::H264), &Control::default()).is_err());
    let text = dir.path().join("notes.txt");
    std::fs::write(&text, "not a movie at all").unwrap();
    assert!(matches!(convert(&job(&text, "notes.mp3", OutputFormat::Mp3), &Control::default()), Err(Error::UnknownContainer)));

    let mut left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    left.sort();
    assert_eq!(left, ["broken.mov", "notes.txt", "source.mov"]);
}

#[test]
fn settings_survive_a_preset_file() {
    let mut settings = Settings::new(OutputFormat::H264);
    settings.frame_rate = encodecraft_core::FrameRate::new(30000, 1001);
    let text = serde_json::to_string(&settings).unwrap();
    assert_eq!(serde_json::from_str::<Settings>(&text).unwrap(), settings);
    assert!(serde_json::from_str::<Settings>(&text.replace("[30000,1001]", "[30000,0]")).is_err());
    // A preset from before there was a choice of file types.
    let old = text.replace("\"container\":null,", "").replace(",\"dnxhr\":\"hq\",\"hap\":\"hap\"", "");
    assert!(old.len() < text.len() - 30, "{text}");
    assert_eq!(serde_json::from_str::<Settings>(&old).unwrap(), settings);
}

#[test]
fn every_offered_sound_rate_works() {
    let dir = tempfile::tempdir().unwrap();
    let source = movie(dir.path());
    for format in OutputFormat::ALL.into_iter().filter(|f| f.has_audio_rate()) {
        // A file can bring the highest rates along from another format.
        for (kbps, channels) in [(64, Channels::Stereo), (320, Channels::Mono), (640, Channels::Stereo)] {
            let settings = Settings { audio_kbps: kbps, channels, ..Settings::new(format) };
            let job = Job { overwrite: true, settings, ..job(&source, &format!("rate-{format:?}"), format) };
            let done = convert(&job, &Control::default());
            assert!(done.is_ok(), "{format:?} at {kbps} kbit/s, {channels:?}: {done:?}");
        }
    }
}

#[test]
fn picture_and_sound_of_two_files_are_joined() {
    let dir = tempfile::tempdir().unwrap();
    let source = movie(dir.path());
    // B pictures and AAC's start have to survive in MP4, Opus's in WebM.
    for format in [OutputFormat::H264, OutputFormat::Vp9] {
        let whole = job(&source, &format!("whole.{}", Settings::new(format).extension()), format);
        run(&whole);
        let joined = dir.path().join(format!("joined.{}", whole.settings.extension()));
        encodecraft_core::join(&whole.output, &whole.output, &joined, &Control::default()).unwrap();
        let (before, after) = (probe(&whole.output).unwrap(), probe(&joined).unwrap());
        assert_eq!(before.video, after.video);
        assert!((before.seconds - after.seconds).abs() < 0.03, "{before:?} {after:?}");
        assert!((beep(&whole.output) - beep(&joined)).abs() < 0.001);
        let sound = dir.path().join(format!("sound.{}", whole.settings.extension()));
        encodecraft_core::sound_of(&whole.output, &sound, &Control::default()).unwrap();
        assert!(probe(&sound).unwrap().video.is_none());
        assert!((beep(&whole.output) - beep(&sound)).abs() < 0.001);
        let again = encodecraft_core::join(&whole.output, &whole.output, &joined, &Control::default());
        assert!(matches!(again, Err(Error::OutputExists(_))));
    }
}
