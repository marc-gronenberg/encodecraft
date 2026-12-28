//! Conversions of files other programs write, judged by ffmpeg. It runs as a separate program and
//! only here; without it on the machine these tests say so and pass.

use crate::{job, run};
use encodecraft_core::{Control, DnxProfile, Error, HapProfile, Job, OutputFormat, Settings, VideoRate, convert};
use std::path::Path;
use std::process::Command;

fn ffmpeg(folder: &Path, args: &str) -> Option<String> {
    let out = match Command::new("ffmpeg").current_dir(folder).args(["-hide_banner", "-y"]).args(args.split_whitespace()).output() {
        Ok(out) => out,
        Err(_) => {
            eprintln!("skipped: ffmpeg is not installed");
            return None;
        }
    };
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{args}\n{text}");
    Some(text)
}

const PICTURE: &str = "-f lavfi -i testsrc2=s=320x180:r=30000/1001:d=1";

fn number_after(text: &str, key: &str) -> f64 {
    let (_, rest) = text.split_once(key).unwrap_or_else(|| panic!("no {key} in {text}"));
    let digits: String = rest.trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    digits.parse().unwrap_or_else(|_| panic!("no number after {key} in {text}"))
}

/// Converts `source` to H.264 and says how alike the pictures are, in dB, frame by frame.
fn likeness(folder: &Path, source: &str) -> f64 {
    run(&job(&folder.join(source), "converted.mp4", OutputFormat::H264));
    let same = "settb=1/30,setpts=N,format=yuv420p";
    let text = ffmpeg(folder, &format!("-i converted.mp4 -i {source} -lavfi [0:v]{same}[a];[1:v]{same}[b];[a][b]psnr -f null -")).unwrap();
    std::fs::remove_file(folder.join("converted.mp4")).unwrap();
    number_after(&text, "average:")
}

#[test]
fn pictures_survive_from_common_sources() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    if ffmpeg(at, &format!("{PICTURE} -c:v libx264 -bf 2 -pix_fmt yuv420p h264.mp4")).is_none() {
        return;
    }
    ffmpeg(at, "-i h264.mp4 -c copy h264.mkv");
    ffmpeg(at, "-display_rotation:v:0 90 -i h264.mp4 -c copy turned.mp4");
    ffmpeg(at, &format!("{PICTURE} -c:v libx265 -pix_fmt yuv420p10le -tag:v hvc1 hevc.mp4"));
    ffmpeg(at, &format!("{PICTURE} -c:v libvpx-vp9 -deadline realtime vp9.webm"));
    for source in ["h264.mp4", "h264.mkv", "turned.mp4", "hevc.mp4", "vp9.webm"] {
        let db = likeness(at, source);
        assert!(db > 38.0, "{source}: {db} dB");
    }
}

#[test]
fn late_and_delayed_sound_stays_with_its_picture() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    // One white picture and one beep, both at 1 s.
    let flash = "-f lavfi -i color=black:s=160x90:r=25:d=2,drawbox=c=white:t=fill:enable='between(t,0.99,1.03)'";
    let beep = "-f lavfi -i aevalsrc=sin(6000*t)*between(t\\,1\\,1.04):s=48000:d=2";
    if ffmpeg(at, &format!("{flash} {beep} -c:v libx264 -c:a aac plain.mp4")).is_none() {
        return;
    }
    ffmpeg(at, "-i plain.mp4 -c copy plain.mkv");
    ffmpeg(at, "-i plain.mp4 -c:v libvpx-vp9 -deadline realtime -c:a libopus plain.webm");
    // The sound track starts half a second in.
    ffmpeg(at, "-i plain.mp4 -ss 0.5 -itsoffset 0.5 -i plain.mp4 -map 0:v -map 1:a -c:v copy -c:a aac late.mp4");
    for source in ["plain.mp4", "plain.mkv", "plain.webm", "late.mp4"] {
        for (format, name) in [(OutputFormat::H264, "out.mp4"), (OutputFormat::ProRes, "out.mov")] {
            run(&job(&at.join(source), name, format));
            let text = ffmpeg(at, &format!("-i {name} -vf blackdetect=d=0.1:pix_th=0.3 -af silencedetect=n=-30dB:d=0.1 -f null -")).unwrap();
            let (seen, heard) = (number_after(&text, "black_end:"), number_after(&text, "silence_end:"));
            assert!((seen - 1.0).abs() < 0.001 && (heard - 1.0).abs() < 0.003, "{source} to {name}: seen {seen}, heard {heard}");
            std::fs::remove_file(at.join(name)).unwrap();
        }
    }
}

#[test]
fn sound_and_picture_meet_in_every_file_type() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    let flash = "-f lavfi -i color=black:s=160x90:r=30000/1001:d=2,drawbox=c=white:t=fill:enable='between(t,1,1.02)'";
    let beep = "-f lavfi -i aevalsrc=sin(6000*t)*between(t\\,1.001\\,1.04):s=48000:d=2";
    if ffmpeg(at, &format!("{flash} {beep} -c:v libx264 -c:a pcm_s16le source.mov")).is_none() {
        return;
    }
    for format in OutputFormat::ALL.into_iter().filter(|f| !UNKNOWN_TO_FFMPEG.contains(f)) {
        for container in format.containers() {
            let settings = Settings { container: Some(*container), ..Settings::new(format) };
            let name = format!("{format:?}.{}", container.extension());
            run(&Job { settings, ..job(&at.join("source.mov"), &name, format) });
            let text = ffmpeg(at, &format!("-i {name} -vf blackdetect=d=0.1:pix_th=0.3 -af silencedetect=n=-30dB:d=0.1 -f null -")).unwrap();
            let (seen, heard) = (number_after(&text, "black_end:"), number_after(&text, "silence_end:"));
            println!("{name}: seen {seen}, heard {heard}");
            // A transport stream starts with the start of its sound encoder, before the picture.
            assert!((seen - heard).abs() < 0.004 && (seen - 1.0).abs() < 0.08, "{name}: seen {seen}, heard {heard}");
        }
    }
}

/// The formats this version of ffmpeg may not know; the crate's own decoder judges those.
const UNKNOWN_TO_FFMPEG: [OutputFormat; 1] = [OutputFormat::Apv];

#[test]
fn outputs_decode_without_a_complaint() {
    let dir = tempfile::tempdir().unwrap();
    let source = crate::movie(dir.path());
    for format in OutputFormat::ALL.into_iter().filter(|f| !UNKNOWN_TO_FFMPEG.contains(f)) {
        let containers = format.containers();
        for container in containers.iter().copied().map(Some).chain(containers.is_empty().then_some(None)) {
            let mut settings = Settings::new(format);
            settings.container = container;
            let job = Job { settings: settings.clone(), ..job(&source, &format!("strict-out.{}", settings.extension()), format) };
            run(&job);
            let name = job.output.file_name().unwrap().to_str().unwrap();
            let Some(text) = ffmpeg(dir.path(), &format!("-v error -err_detect explode -i {name} -f null -")) else { return };
            assert_eq!(text, "", "{format:?} in {container:?}");
            std::fs::remove_file(&job.output).unwrap();
        }
    }
}

#[test]
fn every_video_format_looks_like_its_source() {
    let dir = tempfile::tempdir().unwrap();
    let at = dir.path();
    // Saturated moving bars show swapped, shifted and wrongly scaled colours.
    let tags = "-vf scale=out_color_matrix=bt709 -color_primaries bt709 -color_trc bt709 -colorspace bt709";
    if ffmpeg(at, &format!("{PICTURE} {tags} -c:v libx264 -qp 1 -pix_fmt yuv420p source.mp4")).is_none() {
        return;
    }
    let mut kinds: Vec<Settings> = OutputFormat::ALL.into_iter().filter(|f| f.has_video()).map(Settings::new).collect();
    kinds.push(Settings { dnxhr: DnxProfile::Hqx, ..Settings::new(OutputFormat::DnxHr) });
    kinds.push(Settings { video_rate: VideoRate::Quality(2.0), ..Settings::new(OutputFormat::MotionJpeg) });
    kinds.push(Settings { hap: HapProfile::HapQ, ..Settings::new(OutputFormat::Hap) });
    for settings in kinds {
        let name = format!("{:?}.{}", settings.format, settings.extension());
        run(&Job { settings: settings.clone(), overwrite: true, ..job(&at.join("source.mp4"), &name, settings.format) });
        let judged = if UNKNOWN_TO_FFMPEG.contains(&settings.format) {
            run(&job(&at.join(&name), "decoded.mov", OutputFormat::ProRes));
            "decoded.mov"
        } else {
            &name
        };
        // JPEG pictures always have the matrix of BT.601.
        let matrix = if settings.format == OutputFormat::MotionJpeg { "bt601" } else { "bt709" };
        let same = |matrix| format!("settb=1/30,setpts=N,scale=in_color_matrix={matrix}:out_color_matrix=bt709:out_range=tv,format=yuv420p");
        let (out, original) = (same(matrix), same("bt709"));
        let text = ffmpeg(at, &format!("-i {judged} -i source.mp4 -lavfi [0:v]{out}[a];[1:v]{original}[b];[a][b]psnr -f null -")).unwrap();
        let db = number_after(&text, "average:");
        println!("{:?} {:?} {:?}: {db} dB", settings.format, settings.dnxhr, settings.hap);
        // Hap has two colours and two mixtures of them for every 4 by 4 pixels.
        let least = match settings.format {
            OutputFormat::Hap => 27.0,
            OutputFormat::MotionJpeg => 33.0,
            _ => 34.0,
        };
        assert!(db > least, "{settings:?}: {db} dB");
    }
}

#[test]
fn hdr_is_kept_or_refused() {
    let dir = tempfile::tempdir().unwrap();
    let tags = "-color_primaries bt2020 -color_trc arib-std-b67 -colorspace bt2020nc -x265-params colorprim=9:transfer=18:colormatrix=9";
    if ffmpeg(dir.path(), &format!("{PICTURE} -c:v libx265 -pix_fmt yuv420p10le {tags} -tag:v hvc1 hdr.mp4")).is_none() {
        return;
    }
    let source = dir.path().join("hdr.mp4");
    for format in OutputFormat::ALL.into_iter().filter(|f| f.has_video()) {
        let settings = Settings { dnxhr: DnxProfile::Hqx, ..Settings::new(format) };
        let job = Job { settings: settings.clone(), ..job(&source, &format!("{format:?}.{}", settings.extension()), format) };
        if settings.holds_hdr() {
            run(&job);
            assert!(encodecraft_core::probe(&job.output).unwrap().video.unwrap().hdr, "{format:?}");
        } else {
            assert!(matches!(convert(&job, &Control::default()), Err(Error::HdrNeedsToneMapping)), "{format:?}");
        }
    }
}
