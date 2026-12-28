//! The window, driven as a user drives it, without a display.

use craft::settings::Location;
use craft::timeline::ui::RenderQueueWords;
use craft::ui::runtime::commands::CommandSet as _;
use craft::ui::runtime::env::WordSet;
use craft::ui::testing::snapshot::Renderer;
use craft::ui::testing::{Fixture, app_fixture};
use encodecraft_app::{App, AppCommand, I18N, Services};
use encodecraft_core::OutputFormat;
use encodecraft_queue::Status;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

const WINDOW: egui::Vec2 = egui::vec2(1120.0, 720.0);
/// How long a conversion of a second of sound may take on a busy machine.
const PATIENCE: Duration = Duration::from_secs(60);

type Shown = Rc<RefCell<App>>;

fn open(language: &str) -> (Shown, Fixture) {
    let services = Services::at(Location::Memory).expect("the queue's threads start");
    let app = Rc::new(RefCell::new(App::new(&egui::Context::default(), services, None)));
    app.borrow_mut().set_language(language);
    let mut fixture = app_fixture(Rc::clone(&app));
    fixture.window(WINDOW).settle();
    (app, fixture)
}

/// A second of a quiet tone as 16-bit stereo WAV.
fn tone(folder: &Path, name: &str) -> PathBuf {
    let samples: Vec<u8> = (0..48_000u32)
        .flat_map(|at| {
            let value = ((f64::from(at) * 440.0 / 48_000.0 * std::f64::consts::TAU).sin() * 8000.0) as i16;
            [value, value]
        })
        .flat_map(i16::to_le_bytes)
        .collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + samples.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    for half in [1u16, 2] {
        wav.extend(half.to_le_bytes());
    }
    wav.extend(48_000u32.to_le_bytes());
    wav.extend(192_000u32.to_le_bytes());
    for half in [4u16, 16] {
        wav.extend(half.to_le_bytes());
    }
    wav.extend(b"data");
    wav.extend((samples.len() as u32).to_le_bytes());
    wav.extend(samples);
    let path = folder.join(name);
    std::fs::write(&path, wav).expect("a writable folder");
    path
}

fn texts(fixture: &Fixture) -> String {
    fixture.texts().iter().map(|text| text.text.as_str()).collect::<Vec<_>>().join("\n")
}

fn wait(app: &Shown, fixture: &mut Fixture, what: &str, holds: impl Fn(&App) -> bool) {
    let start = Instant::now();
    loop {
        fixture.settle();
        if holds(&app.borrow()) {
            return;
        }
        assert!(start.elapsed() < PATIENCE, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn click(fixture: &mut Fixture, label: &str) {
    let target = fixture.by_label(label).unwrap_or_else(|| panic!("{label:?} is not shown in:\n{}", texts(fixture)));
    fixture.click(&target).settle();
}

fn read(app: &App) -> bool {
    app.snapshot().items.iter().all(|item| item.info.is_some())
}

/// Every word the window can show has a German row; those that read the same in German are named here.
#[test]
fn german_has_every_word() {
    const SAME: &[&str] = &["Format", "Stereo", "Mono", "Name", "H.264, 4K", "H.264, Full HD", "ProRes 422 Proxy", "H.265, 4K"];
    let german = I18N.from_code("de").expect("German is offered");
    let mut english: Vec<String> = encodecraft_app::word_lists().into_iter().flatten().map(|word| word.english.to_owned()).collect();
    // Counts are plural rows, which `check_all` below reads; the app has its own text for the empty queue.
    let elsewhere = |word: &str| word.starts_with("{n} ") || word.starts_with("Send exports here");
    english.extend(<RenderQueueWords as WordSet>::WORDS.iter().map(|word| word.english.to_owned()));
    english.extend(encodecraft_queue::built_in().into_iter().map(|preset| preset.name));
    english.extend(AppCommand::defs().expect("valid commands").into_iter().map(|def| def.label.to_string()));
    let missing: Vec<&String> =
        english.iter().filter(|word| !SAME.contains(&word.as_str()) && !elsewhere(word) && I18N.t(german, word) == word.as_str()).collect();
    assert!(missing.is_empty(), "no German for {missing:?}");
    assert_eq!(I18N.check_all(), Vec::<String>::new());
}

#[test]
fn adds_a_file_changes_its_preset_and_converts_it() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let (app, mut fixture) = open("en");
    assert!(texts(&fixture).contains("Add files, or drop them on this window."), "{}", texts(&fixture));
    app.borrow_mut().add(vec![tone(folder.path(), "tone.wav")]);
    wait(&app, &mut fixture, "the source is read", read);
    assert!(texts(&fixture).contains("48 kHz, Stereo"), "{}", texts(&fixture));

    // A new file is selected, so a preset is for it.
    app.borrow_mut().choose_preset("MP3, high quality");
    fixture.settle();
    assert_eq!(app.borrow().snapshot().items[0].output, folder.path().join("tone.mp3"));

    click(&mut fixture, "Start Queue");
    wait(&app, &mut fixture, "the queue ends", |app| !app.snapshot().running);
    let status = app.borrow().snapshot().items[0].status.clone();
    assert!(matches!(status, Status::Done(_)), "{status:?}");
    assert!(texts(&fixture).contains("Done"), "{}", texts(&fixture));
    assert!(std::fs::metadata(folder.path().join("tone.mp3")).expect("the output is there").len() > 10_000);
}

#[test]
fn a_file_that_is_no_media_says_why() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let path = folder.path().join("notes.mov");
    std::fs::write(&path, b"no film at all").expect("a writable folder");
    let (app, mut fixture) = open("de");
    app.borrow_mut().add(vec![path]);
    wait(&app, &mut fixture, "the source is read", read);
    assert!(texts(&fixture).contains("Die Datei ist beschädigt"), "{}", texts(&fixture));
}

#[test]
fn an_own_preset_is_kept_and_offered() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let (app, mut fixture) = open("en");
    app.borrow_mut().add(vec![tone(folder.path(), "tone.wav")]);
    fixture.settle();
    app.borrow_mut().fire(AppCommand::SavePreset);
    fixture.settle();
    assert!(craft::ui::testing::snapshot::modal_open(fixture.ctx()), "{}", texts(&fixture));
    fixture.type_text("Podcast").settle();
    fixture.key(egui::Key::Enter, egui::Modifiers::NONE).settle();
    assert_eq!(app.borrow().snapshot().items[0].preset.as_deref(), Some("Podcast"), "{}", texts(&fixture));
}

#[test]
fn a_format_is_offered_once_it_is_switched_on() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let (app, mut fixture) = open("en");
    app.borrow_mut().add(vec![tone(folder.path(), "tone.wav")]);
    fixture.settle();
    app.borrow_mut().fire(AppCommand::Settings);
    fixture.settle();
    assert!(texts(&fixture).contains("More video formats") && texts(&fixture).contains("Motion JPEG"), "{}", texts(&fixture));
    click(&mut fixture, "Opus");
    fixture.key(egui::Key::Enter, egui::Modifiers::NONE).settle();
    assert!(!craft::ui::testing::snapshot::modal_open(fixture.ctx()), "{}", texts(&fixture));
    assert_eq!(app.borrow().extra_formats(), [OutputFormat::Opus]);

    app.borrow_mut().choose_preset("Opus, small file");
    app.borrow_mut().offer(Vec::new());
    fixture.settle();
    // Switched off again, the format stays with the file that has it.
    assert!(texts(&fixture).contains("Opus, small file"), "{}", texts(&fixture));
}

#[test]
fn the_language_changes_at_once() {
    let (app, mut fixture) = open("en");
    assert!(texts(&fixture).contains("Settings"));
    app.borrow_mut().set_language("de");
    fixture.settle();
    let shown = texts(&fixture);
    assert!(shown.contains("Einstellungen") && !shown.contains("Settings"), "{shown}");
}

/// Writes pictures of the window to `ENCODECRAFT_SHOTS`, from the files in `ENCODECRAFT_SHOT_FILES`.
#[test]
#[ignore = "needs a graphics driver"]
fn pictures() {
    let to = PathBuf::from(std::env::var_os("ENCODECRAFT_SHOTS").expect("ENCODECRAFT_SHOTS names a folder"));
    let files: Vec<PathBuf> = std::env::var_os("ENCODECRAFT_SHOT_FILES").map(|files| std::env::split_paths(&files).collect()).unwrap_or_default();
    let mut renderer = Renderer::new();
    for language in ["de", "en"] {
        let (app, mut fixture) = open(language);
        fixture.pixels_per_point(2.0).record_paint();
        let mut shoot = |fixture: &mut Fixture, name: &str| {
            fixture.settle();
            fixture.frame(Vec::new());
            let paint = fixture.take_paint().expect("a painted frame");
            println!("--- {language} {name}\n{}", texts(fixture));
            renderer.render(fixture.ctx(), paint).expect("a picture").save(to.join(format!("{language}-{name}.png"))).expect("a writable folder");
        };
        shoot(&mut fixture, "empty");
        app.borrow_mut().add(files.clone());
        wait(&app, &mut fixture, "the sources are read", read);
        // The last file is a sound file, the first ones hold a picture.
        for (at, preset) in ["H.264, Full HD", "ProRes 422 Proxy", "MP3, high quality"].into_iter().enumerate() {
            app.borrow_mut().select(at);
            app.borrow_mut().choose_preset(preset);
        }
        app.borrow_mut().select(0);
        shoot(&mut fixture, "queue");
        app.borrow_mut().choose_preset("H.265, like the source");
        shoot(&mut fixture, "hevc");
        app.borrow_mut().fire(AppCommand::Settings);
        shoot(&mut fixture, "settings");
        fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();
        app.borrow_mut().choose_preset("H.264, Full HD");
        app.borrow_mut().fire(AppCommand::Start);
        wait(
            &app,
            &mut fixture,
            "the second file runs",
            |app| matches!(app.snapshot().items.get(1).map(|item| &item.status), Some(Status::Encoding { progress, .. }) if *progress > 0.2),
        );
        shoot(&mut fixture, "running");
        app.borrow_mut().fire(AppCommand::SavePreset);
        shoot(&mut fixture, "dialog");
        app.borrow_mut().fire(AppCommand::Stop);
        wait(&app, &mut fixture, "the queue stops", |app| !app.snapshot().running);
    }
}
