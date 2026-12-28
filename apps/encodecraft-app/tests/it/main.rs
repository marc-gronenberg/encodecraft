//! The window, driven as a user drives it, without a display.

use craft::browse::ui::places::PlacesWords;
use craft::settings::Location;
use craft::ui::runtime::commands::CommandSet as _;
use craft::ui::runtime::env::WordSet;
use craft::ui::testing::snapshot::Renderer;
use craft::ui::testing::{Fixture, app_fixture};
use encodecraft_app::{App, AppCommand, I18N, Services};
use encodecraft_core::OutputFormat;
use encodecraft_fetch::Tools;
use encodecraft_queue::{Status, WATCH_OUTPUT};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

const WINDOW: egui::Vec2 = egui::vec2(1280.0, 800.0);
/// How long a conversion of a second of sound may take on a busy machine.
const PATIENCE: Duration = Duration::from_secs(60);

type Shown = Rc<RefCell<App>>;

fn open(language: &str) -> (Shown, Fixture) {
    open_with(language, Path::new("/nowhere"))
}

/// The window with the programs for downloads in the folder `tools`.
fn open_with(language: &str, tools: &Path) -> (Shown, Fixture) {
    let (app, mut fixture) = closed(language, tools);
    fixture.settle();
    (app, fixture)
}

/// The window before its first frame.
fn closed(language: &str, tools: &Path) -> (Shown, Fixture) {
    let services = Services::at(Location::Memory, Tools::only(tools.into())).expect("the queue's threads start");
    let app = Rc::new(RefCell::new(App::new(&egui::Context::default(), services, None)));
    app.borrow_mut().set_language(language);
    let mut fixture = app_fixture(Rc::clone(&app));
    fixture.window(WINDOW);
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

fn wait_shown(fixture: &mut Fixture, text: &str) {
    let start = Instant::now();
    while !texts(fixture.settle()).contains(text) {
        assert!(start.elapsed() < PATIENCE, "{text:?} never showed in:\n{}", texts(fixture));
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn click(fixture: &mut Fixture, label: &str) {
    let target = fixture.by_label(label).unwrap_or_else(|| panic!("{label:?} is not shown in:\n{}", texts(fixture)));
    fixture.click(&target).settle();
}

/// The middle of `text` where it is painted first.
fn place(fixture: &Fixture, text: &str) -> egui::Pos2 {
    let painted = fixture.texts().iter().find(|painted| painted.text == text);
    painted.unwrap_or_else(|| panic!("{text:?} is not shown in:\n{}", texts(fixture))).rect.center()
}

fn double_click(fixture: &mut Fixture, text: &str) {
    let at = place(fixture, text);
    fixture.click_at(at);
    fixture.click_at(at).settle();
}

fn read(app: &App) -> bool {
    app.snapshot().items.iter().all(|item| item.info.is_some())
}

/// Every word the window can show has a German row; those that read the same in German are named here.
#[test]
fn german_has_every_word() {
    const SAME: &[&str] = &[
        "Format",
        "Link",
        "Stereo",
        "Mono",
        "Name",
        "H.264, 4K",
        "H.264, Full HD",
        "ProRes 422 Proxy",
        "H.265, 4K",
        "Video",
        "Audio",
        "Status",
        "Menu",
        "Auto",
        "…",
        "Downloads",
    ];
    let german = I18N.from_code("de").expect("German is offered");
    let mut english: Vec<String> = encodecraft_app::word_lists().into_iter().flatten().map(|word| word.english.to_owned()).collect();
    // Counts are plural rows, which `check_all` below reads.
    let elsewhere = |word: &str| word.starts_with("{n} ") || word.starts_with("Show {n} ");
    let library = [
        craft::ui::docking::DockWords::WORDS,
        craft::ui::menu::MenuWords::WORDS,
        craft::ui::patterns::form_dialogs::PathRowWords::WORDS,
        craft::ui::text::TextWords::WORDS,
        PlacesWords::WORDS,
    ];
    english.extend(library.into_iter().flatten().map(|word| word.english.to_owned()));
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
    assert!(texts(&fixture).contains("Add sources, or drop files on this window."), "{}", texts(&fixture));
    app.borrow_mut().add(vec![tone(folder.path(), "tone.wav")]);
    wait(&app, &mut fixture, "the source is read", read);

    // A new file is selected, so a preset is for it.
    app.borrow_mut().choose_preset("MP3, high quality");
    fixture.settle();
    assert_eq!(app.borrow().snapshot().items[0].output, folder.path().join("tone.mp3"));

    app.borrow_mut().fire(AppCommand::ExportSettings);
    fixture.settle();
    let shown = texts(&fixture);
    assert!(shown.contains("Export Settings") && shown.contains("48 kHz, Stereo") && shown.contains("MP3, 320 kbit/s"), "{shown}");
    click(&mut fixture, "OK");
    assert!(app.borrow().snapshot().items[0].preset.is_some(), "OK without a change keeps the preset");

    click(&mut fixture, "Start Queue");
    wait(&app, &mut fixture, "the queue ends", |app| !app.snapshot().running);
    let status = app.borrow().snapshot().items[0].status.clone();
    assert!(matches!(status, Status::Done(_)), "{status:?}");
    assert!(texts(&fixture).contains("Done"), "{}", texts(&fixture));
    assert!(std::fs::metadata(folder.path().join("tone.mp3")).expect("the output is there").len() > 10_000);
}

#[test]
fn sources_hold_several_outputs_and_change_their_order() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let (app, mut fixture) = open("en");
    app.borrow_mut().add(vec![tone(folder.path(), "one.wav"), tone(folder.path(), "two.wav")]);
    wait(&app, &mut fixture, "the sources are read", read);

    // A preset for a source is another output of it, for an output it takes the place of the one before.
    let at = place(&fixture, "one.wav");
    fixture.click_at(at).settle();
    double_click(&mut fixture, "MP3, speech");
    let names = |app: &Shown| -> Vec<String> {
        let name = |path: &Path| path.file_name().and_then(|name| name.to_str()).unwrap_or_default().to_owned();
        app.borrow().snapshot().items.iter().map(|item| name(&item.output)).collect()
    };
    assert_eq!(names(&app), ["one.mp4", "one.mp3", "two.mp4"]);

    let (from, to) = (place(&fixture, "two.wav"), place(&fixture, "one.wav"));
    fixture.drag_at(from, to - from - egui::vec2(0.0, 9.0)).settle();
    assert_eq!(names(&app), ["two.mp4", "one.mp4", "one.mp3"]);

    double_click(&mut fixture, "two.wav");
    assert!(craft::ui::testing::snapshot::modal_open(fixture.ctx()), "{}", texts(&fixture));
}

#[test]
fn a_folder_shows_its_media_to_add() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    tone(folder.path(), "one.wav");
    std::fs::write(folder.path().join("notes.txt"), "no media").expect("a writable folder");
    let (app, mut fixture) = open("en");
    app.borrow_mut().browse(folder.path().to_owned());
    wait_shown(&mut fixture, "one.wav");
    assert!(!texts(&fixture).contains("notes.txt"), "{}", texts(&fixture));
    double_click(&mut fixture, "one.wav");
    assert_eq!(app.borrow().snapshot().items.len(), 1);
}

#[test]
fn a_preset_is_dragged_onto_an_output() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let (app, mut fixture) = open("en");
    app.borrow_mut().add(vec![tone(folder.path(), "one.wav")]);
    wait(&app, &mut fixture, "the source is read", read);
    let (from, to) = (place(&fixture, "MP3, speech"), place(&fixture, "Ready"));
    fixture.drag_at(from, to - from).settle();
    assert_eq!(app.borrow().snapshot().items[0].preset.as_deref(), Some("MP3, speech"));
}

#[test]
fn panels_are_hidden_and_come_back() {
    let (app, mut fixture) = open("en");
    app.borrow_mut().fire(AppCommand::ShowMedia);
    fixture.settle();
    assert!(!texts(&fixture).contains("Choose a folder to see"), "{}", texts(&fixture));
    app.borrow_mut().fire(AppCommand::ResetWorkspace);
    fixture.settle();
    assert!(texts(&fixture).contains("Choose a folder to see"), "{}", texts(&fixture));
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

/// A stand-in for yt-dlp whose every page is the sound file beside it, and one for Deno.
#[cfg(unix)]
fn stand_ins(folder: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    tone(folder, "tone.wav");
    let script = r#"#!/bin/sh
here=$(dirname "$0")
case "$*" in
  *--load-info-json*)
    while [ $# -gt 0 ]; do
      case "$1" in -P) to="$2";; esac
      shift
    done
    cp "$here/tone.wav" "$to/whole.wav";;
  *slow*) sleep 60;;
  *) echo '{"title":"A song","formats":[{"format_id":"1","ext":"wav","vcodec":"none","acodec":"pcm"}]}';;
esac
"#;
    for name in ["yt-dlp", "deno"] {
        let path = folder.join(name);
        std::fs::write(&path, script).expect("a writable folder");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("a file of ours");
    }
}

#[cfg(unix)]
#[test]
fn a_link_is_downloaded_and_converted() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    stand_ins(folder.path());
    let (app, mut fixture) = open_with("en", folder.path());
    let output = folder.path().join("out");
    app.borrow_mut().save_to(output.clone());
    app.borrow_mut().fire(AppCommand::Download);
    fixture.settle();
    assert!(texts(&fixture).contains("Downloads go to “out”."), "{}", texts(&fixture));
    fixture.type_text("https://example.com/song").settle();
    fixture.key(egui::Key::Enter, egui::Modifiers::NONE).settle();
    wait(&app, &mut fixture, "the download is there", |_| output.join("A song.wav").metadata().is_ok_and(|file| file.len() > 44));
    wait(&app, &mut fixture, "the list says so", |app| app.snapshot().items.is_empty());
    fixture.settle();
    assert!(texts(&fixture).contains("A song"), "{}", texts(&fixture));

    app.borrow_mut().choose_new_preset("MP3, high quality");
    app.borrow_mut().download("https://example.com/song", true, true);
    wait(&app, &mut fixture, "the file is converted", |app| matches!(app.snapshot().items.first().map(|item| &item.status), Some(Status::Done(_))));
    assert!(output.join("A song 2.mp3").exists());

    app.borrow_mut().download("no link", false, false);
    fixture.settle();
    assert!(texts(&fixture).contains("This is not a link."), "{}", texts(&fixture));
}

#[test]
fn downloads_ask_before_getting_their_programs() {
    let (app, mut fixture) = open("de");
    app.borrow_mut().fire(AppCommand::Download);
    fixture.settle();
    assert!(texts(&fixture).contains("zwei kostenlose Programme"), "{}", texts(&fixture));
    fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();
    assert!(!craft::ui::testing::snapshot::modal_open(fixture.ctx()), "{}", texts(&fixture));
}

#[test]
fn a_watched_folder_converts_until_it_is_let_go() {
    let folder = tempfile::tempdir().expect("a temporary folder");
    let (app, mut fixture) = open("en");
    app.borrow_mut().choose_new_preset("FLAC, lossless");
    app.borrow_mut().watch(folder.path().into());
    tone(folder.path(), "tone.wav");
    wait(&app, &mut fixture, "the file is converted", |_| folder.path().join(WATCH_OUTPUT).join("tone.flac").exists());
    assert!(texts(&fixture).contains("1 folder watched"), "{}", texts(&fixture));
    click(&mut fixture, "Watched Folders");
    assert!(texts(&fixture).contains("FLAC, lossless"), "{}", texts(&fixture));
    let name = folder.path().file_name().and_then(|name| name.to_str()).expect("a name").to_owned();
    let at = place(&fixture, &name);
    fixture.click_at(at).settle();
    app.borrow_mut().fire(AppCommand::Unwatch);
    fixture.settle();
    assert!(!texts(&fixture).contains("1 folder watched"), "{}", texts(&fixture));
}

#[test]
fn the_language_changes_at_once() {
    let (app, mut fixture) = open("en");
    assert!(texts(&fixture).contains("Preset Browser"));
    app.borrow_mut().set_language("de");
    fixture.settle();
    let shown = texts(&fixture);
    assert!(shown.contains("Vorgabenbrowser") && !shown.contains("Preset Browser"), "{shown}");
}

/// Writes pictures of the window to `ENCODECRAFT_SHOTS`, from the files in `ENCODECRAFT_SHOT_FILES`.
#[cfg(unix)]
#[test]
#[ignore = "needs a graphics driver"]
fn pictures() {
    let to = PathBuf::from(std::env::var_os("ENCODECRAFT_SHOTS").expect("ENCODECRAFT_SHOTS names a folder"));
    let files: Vec<PathBuf> = std::env::var_os("ENCODECRAFT_SHOT_FILES").map(|files| std::env::split_paths(&files).collect()).unwrap_or_default();
    let mut renderer = Renderer::new();
    let only = std::env::var("ENCODECRAFT_SHOT_LANGUAGE").ok();
    for language in ["de", "en"].into_iter().filter(|language| only.as_deref().is_none_or(|only| only == *language)) {
        let tools = tempfile::tempdir().expect("a temporary folder");
        stand_ins(tools.path());
        let (app, mut fixture) = closed(language, tools.path());
        fixture.pixels_per_point(2.0).record_paint();
        let mut shoot = |fixture: &mut Fixture, name: &str| {
            fixture.settle();
            fixture.frame(Vec::new());
            let paint = fixture.take_paint().expect("a painted frame");
            println!("--- {language} {name}\n{}", texts(fixture));
            renderer.render(fixture.ctx(), paint).expect("a picture").save(to.join(format!("{language}-{name}.png"))).expect("a writable folder");
        };
        shoot(&mut fixture, "empty");
        app.borrow_mut().browse(files[0].parent().expect("a folder").to_owned());
        wait_shown(&mut fixture, "Trailer.mov");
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
        app.borrow_mut().fire(AppCommand::Duplicate);
        fixture.settle();
        app.borrow_mut().select(1);
        app.borrow_mut().choose_preset("H.264, small file");
        app.borrow_mut().select(0);
        app.borrow_mut().fire(AppCommand::ExportSettings);
        shoot(&mut fixture, "export");
        fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();
        app.borrow_mut().fire(AppCommand::Settings);
        shoot(&mut fixture, "settings");
        fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();
        app.borrow_mut().choose_preset("H.264, Full HD");
        app.borrow_mut().fire(AppCommand::Download);
        shoot(&mut fixture, "download");
        fixture.key(egui::Key::Escape, egui::Modifiers::NONE).settle();
        app.borrow_mut().watch(tools.path().join("Kamera"));
        click(&mut fixture, if language == "de" { "Überwachte Ordner" } else { "Watched Folders" });
        shoot(&mut fixture, "watched");
        click(&mut fixture, if language == "de" { "Warteschlange" } else { "Queue" });
        app.borrow_mut().save_to(tools.path().join("Filme"));
        app.borrow_mut().download("https://example.com/song", true, false);
        app.borrow_mut().download("https://example.com/slow", false, false);
        std::thread::sleep(Duration::from_secs(1));
        app.borrow_mut().fire(AppCommand::Start);
        wait(&app, &mut fixture, "the second file runs", |app| {
            app.snapshot().items.iter().skip(1).any(|item| matches!(item.status, Status::Encoding { progress, .. } if progress > 0.2))
        });
        shoot(&mut fixture, "running");
        app.borrow_mut().fire(AppCommand::SavePreset);
        shoot(&mut fixture, "dialog");
        app.borrow_mut().fire(AppCommand::Stop);
        wait(&app, &mut fixture, "the queue stops", |app| !app.snapshot().running);
    }
}
