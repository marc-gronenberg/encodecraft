//! EncodeCraft on the command line: `encodecraft probe` and `encodecraft convert`.

use clap::{Parser, Subcommand, ValueEnum};
use encodecraft_core::{Channels, Control, Error, FrameRate, Job, OutputFormat, ProResProfile, Settings, Speed, VideoRate, convert, probe};
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Parser)]
#[command(name = "encodecraft", version, about = "Convert video and audio files")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show what a file holds, as JSON
    Probe { file: PathBuf },
    /// Convert a file
    Convert(ConvertArgs),
}

#[derive(clap::Args)]
struct ConvertArgs {
    input: PathBuf,
    #[arg(short, long, value_enum)]
    format: Format,
    /// Where to write; by default beside the source, with the format's extension
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Replace an existing output file
    #[arg(long)]
    overwrite: bool,
    /// Fit the picture into this box, such as 1280x720; never enlarges
    #[arg(long, value_parser = size)]
    max_size: Option<(u32, u32)>,
    /// Frames per second, such as 25 or 30000/1001
    #[arg(long, value_parser = rate)]
    fps: Option<FrameRate>,
    /// H.264 quality, 0 to 51; lower looks better and is larger
    #[arg(long, default_value_t = 20.0, conflicts_with = "video_kbps")]
    quality: f32,
    /// H.264 average bit rate, instead of a quality
    #[arg(long)]
    video_kbps: Option<u32>,
    #[arg(long, value_enum, default_value = "balanced")]
    speed: SpeedArg,
    #[arg(long, value_enum, default_value = "hq")]
    prores: ProResArg,
    /// AAC and MP3 bit rate
    #[arg(long, default_value_t = 192)]
    audio_kbps: u32,
    #[arg(long, value_enum, default_value = "source")]
    channels: ChannelsArg,
}

#[derive(Clone, Copy, ValueEnum)]
enum Format {
    H264,
    Prores,
    Mp3,
    M4a,
    Wav,
    Flac,
}

#[derive(Clone, Copy, ValueEnum)]
enum SpeedArg {
    Fast,
    Balanced,
    Best,
}

#[derive(Clone, Copy, ValueEnum)]
enum ProResArg {
    Proxy,
    Lt,
    Standard,
    Hq,
}

#[derive(Clone, Copy, ValueEnum)]
enum ChannelsArg {
    Source,
    Stereo,
    Mono,
}

fn size(s: &str) -> Result<(u32, u32), String> {
    let (w, h) = s.split_once('x').ok_or("expected WIDTHxHEIGHT")?;
    Ok((w.parse().map_err(|_| "bad width")?, h.parse().map_err(|_| "bad height")?))
}

fn rate(s: &str) -> Result<FrameRate, String> {
    let (n, d) = s.split_once('/').unwrap_or((s, "1"));
    let number = |v: &str| v.parse().map_err(|_| "expected a number such as 25 or 30000/1001".to_string());
    FrameRate::new(number(n)?, number(d)?).ok_or_else(|| "the frame rate runs from 1 to 240".into())
}

impl ConvertArgs {
    fn job(self) -> Job {
        let format = match self.format {
            Format::H264 => OutputFormat::H264,
            Format::Prores => OutputFormat::ProRes,
            Format::Mp3 => OutputFormat::Mp3,
            Format::M4a => OutputFormat::M4a,
            Format::Wav => OutputFormat::Wav,
            Format::Flac => OutputFormat::Flac,
        };
        let mut settings = Settings::new(format);
        settings.max_size = self.max_size;
        settings.frame_rate = self.fps;
        settings.video_rate = self.video_kbps.map_or(VideoRate::Quality(self.quality), VideoRate::Average);
        settings.speed = match self.speed {
            SpeedArg::Fast => Speed::Fast,
            SpeedArg::Balanced => Speed::Balanced,
            SpeedArg::Best => Speed::Best,
        };
        settings.prores = match self.prores {
            ProResArg::Proxy => ProResProfile::Proxy,
            ProResArg::Lt => ProResProfile::Lt,
            ProResArg::Standard => ProResProfile::Standard,
            ProResArg::Hq => ProResProfile::Hq,
        };
        settings.audio_kbps = self.audio_kbps;
        settings.channels = match self.channels {
            ChannelsArg::Source => Channels::Source,
            ChannelsArg::Stereo => Channels::Stereo,
            ChannelsArg::Mono => Channels::Mono,
        };
        let output = self.output.unwrap_or_else(|| self.input.with_extension(format.extension()));
        Job { input: self.input, output, settings, overwrite: self.overwrite }
    }
}

fn run(command: Command) -> Result<String, Error> {
    let json = |v: serde_json::Result<String>| v.map_err(|e| Error::Io(e.into()));
    match command {
        Command::Probe { file } => json(serde_json::to_string_pretty(&probe(&file)?)),
        Command::Convert(args) => {
            let job = args.job();
            let control = Control::default();
            let done = AtomicBool::new(false);
            let shown = std::io::stderr().is_terminal();
            let report = std::thread::scope(|scope| {
                let ticker = scope.spawn(|| {
                    while shown && !done.load(Ordering::Relaxed) {
                        let _ = write!(std::io::stderr(), "\r{:3.0} %", control.progress() * 100.0);
                        std::thread::park_timeout(Duration::from_millis(200));
                    }
                });
                let report = convert(&job, &control);
                done.store(true, Ordering::Relaxed);
                ticker.thread().unpark();
                report
            })?;
            json(serde_json::to_string_pretty(&serde_json::json!({ "output": job.output, "report": report })))
        }
    }
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
