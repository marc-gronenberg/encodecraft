//! The queue on sound files the tests make themselves.
#![allow(clippy::unwrap_used)]

use encodecraft_core::{Error, OutputFormat, Settings};
use encodecraft_queue::{Action, Folder, Item, ItemId, Preset, Queue, Refused, Status, WATCH_OUTPUT, Watched, Watcher, built_in};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// `seconds` of quiet noise as a 48 kHz mono WAV.
fn wav(folder: &Path, name: &str, seconds: u32) -> PathBuf {
    let count = 48_000 * seconds;
    let mut bytes = Vec::with_capacity(44 + 2 * count as usize);
    bytes.extend(b"RIFF");
    bytes.extend((36 + 2 * count).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend([1_u16, 1].map(u16::to_le_bytes).as_flattened());
    bytes.extend([48_000_u32, 96_000].map(u32::to_le_bytes).as_flattened());
    bytes.extend([2_u16, 16].map(u16::to_le_bytes).as_flattened());
    bytes.extend(b"data");
    bytes.extend((2 * count).to_le_bytes());
    bytes.extend((0..count).flat_map(|n| ((n.wrapping_mul(2_654_435_761) >> 20) as i16).to_le_bytes()));
    let path = folder.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

fn preset(format: OutputFormat) -> Preset {
    Preset { name: "test".into(), settings: Settings::new(format) }
}

fn queue_of(files: &[PathBuf], format: OutputFormat) -> Queue {
    let queue = Queue::new(|| {}).unwrap();
    queue.apply(Action::Add { files: files.to_vec(), preset: preset(format), folder: Folder::BesideSource }).unwrap();
    queue
}

/// Waits until `holds` of the items, and returns them.
fn wait(queue: &Queue, holds: impl Fn(&[Item]) -> bool) -> Vec<Item> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let items = queue.snapshot().items;
        if holds(&items) {
            return items;
        }
        assert!(Instant::now() < deadline, "still waiting: {items:#?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn names(items: &[Item]) -> Vec<String> {
    items.iter().map(|item| item.output.file_name().unwrap().to_string_lossy().into_owned()).collect()
}

#[test]
fn converts_in_order_and_goes_on_after_a_bad_file() {
    let dir = tempfile::tempdir().unwrap();
    let bad = dir.path().join("bad.wav");
    std::fs::write(&bad, b"not a sound file").unwrap();
    let queue = queue_of(&[wav(dir.path(), "a.wav", 1), bad, wav(dir.path(), "c.wav", 1)], OutputFormat::Flac);
    let probed = wait(&queue, |items| items.iter().all(|item| item.info.is_some()));
    assert!((probed[0].info.as_ref().unwrap().as_ref().unwrap().seconds - 1.0).abs() < 0.01);
    assert!(probed[1].info.as_ref().unwrap().is_err());

    queue.apply(Action::Start).unwrap();
    let items = wait(&queue, |items| items.iter().all(|item| item.status.is_over()));
    assert!(matches!(items[0].status, Status::Done(_)));
    assert!(matches!(items[1].status, Status::Failed { .. }));
    assert!(matches!(items[2].status, Status::Done(_)));
    assert!(items[2].output.exists());

    queue.apply(Action::ClearFinished).unwrap();
    assert_eq!(names(&queue.snapshot().items), ["bad.flac"], "a failure stays to be read");
}

#[test]
fn outputs_never_share_a_name() {
    let dir = tempfile::tempdir().unwrap();
    let source = wav(dir.path(), "a.wav", 1);
    std::fs::write(dir.path().join("a.flac"), b"mine").unwrap();
    let queue = queue_of(&[source.clone(), source.clone()], OutputFormat::Flac);
    assert_eq!(names(&queue.snapshot().items), ["a 2.flac", "a 3.flac"]);

    let first = queue.snapshot().items[0].id;
    queue.apply(Action::SetSettings { id: first, settings: Settings::new(OutputFormat::Wav) }).unwrap();
    queue.apply(Action::Duplicate(first)).unwrap();
    let items = queue.snapshot().items;
    assert_eq!(names(&items), ["a 2.wav", "a 3.flac", "a 2 2.wav"]);
    assert_eq!(items[0].preset, None, "changed settings are no preset's");
    let onto = |output| queue.apply(Action::SetOutput { id: first, output, overwrite: true });
    assert_eq!(onto(source), Err(Refused::OutputTaken));
    assert_eq!(onto(items[1].output.clone()), Err(Refused::OutputTaken));
}

#[test]
fn an_item_done_once_writes_a_second_file() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue_of(&[wav(dir.path(), "a.wav", 1)], OutputFormat::Flac);
    let done = |items: &[Item]| matches!(items[0].status, Status::Done(_));
    queue.apply(Action::Start).unwrap();
    let id = wait(&queue, done)[0].id;
    queue.apply(Action::Retry(id)).unwrap();
    queue.apply(Action::Start).unwrap();
    assert_eq!(names(&wait(&queue, done)), ["a 2.flac"]);
    assert!(dir.path().join("a.flac").exists());
}

#[test]
fn a_replaced_output_needs_consent() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue_of(&[wav(dir.path(), "a.wav", 1)], OutputFormat::Flac);
    let id = queue.snapshot().items[0].id;
    let mine = dir.path().join("mine.flac");
    std::fs::write(&mine, b"mine").unwrap();
    let run = |overwrite| {
        queue.apply(Action::SetOutput { id, output: mine.clone(), overwrite }).unwrap();
        queue.apply(Action::Start).unwrap();
        wait(&queue, |items| items[0].status.is_over()).remove(0).status
    };
    let Status::Failed { error, .. } = run(false) else { panic!("it replaced the file") };
    assert!(matches!(*error, Error::OutputExists(_)));
    assert_eq!(std::fs::read(&mine).unwrap(), b"mine");
    assert!(matches!(run(true), Status::Done(_)));
    assert_ne!(std::fs::read(&mine).unwrap(), b"mine");
}

#[test]
fn stop_puts_the_item_back_and_cancel_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue_of(&[wav(dir.path(), "long.wav", 900), wav(dir.path(), "b.wav", 1)], OutputFormat::Mp3);
    let id = queue.snapshot().items[0].id;
    queue.apply(Action::Start).unwrap();
    wait(&queue, |items| items[0].status.is_encoding());
    assert_eq!(queue.apply(Action::Remove(id)), Err(Refused::Running));
    let settings = Settings::new(OutputFormat::Wav);
    assert_eq!(queue.apply(Action::SetSettings { id, settings }), Err(Refused::Running));

    queue.apply(Action::Stop).unwrap();
    let items = wait(&queue, |items| !items[0].status.is_encoding());
    assert!(items.iter().all(|item| matches!(item.status, Status::Ready)), "{items:?}");
    assert!(!queue.snapshot().running);

    queue.apply(Action::Start).unwrap();
    wait(&queue, |items| items[0].status.is_encoding());
    queue.apply(Action::Cancel(id)).unwrap();
    let items = wait(&queue, |items| items.iter().all(|item| item.status.is_over()));
    assert!(matches!(items[0].status, Status::Cancelled { .. }));
    assert!(matches!(items[1].status, Status::Done(_)), "the queue goes on");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3, "no half-written file is left");
}

#[test]
fn the_outputs_of_a_source_stay_together() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<PathBuf> = ["a.wav", "b.wav", "c.wav", "d.wav"].map(|name| dir.path().join(name)).to_vec();
    let queue = queue_of(&files, OutputFormat::Flac);
    let id = |at: usize| queue.snapshot().items[at].id;
    queue.apply(Action::Duplicate(id(0))).unwrap();
    assert_eq!(names(&queue.snapshot().items), ["a.flac", "a 2.flac", "b.flac", "c.flac", "d.flac"]);
    queue.apply(Action::MoveSources { sources: vec![files[0].clone(), files[2].clone()], to: 1 }).unwrap();
    assert_eq!(names(&queue.snapshot().items), ["b.flac", "a.flac", "a 2.flac", "c.flac", "d.flac"]);
    let snapshot = queue.snapshot();
    assert_eq!(snapshot.sources().map(<[Item]>::len).collect::<Vec<_>>(), [1, 2, 1, 1]);
    assert_eq!(queue.apply(Action::Remove(ItemId(99))), Err(Refused::NoSuchItem));
}

#[test]
fn built_in_presets_have_names_of_their_own() {
    let mut names: Vec<String> = built_in().into_iter().map(|preset| preset.name).collect();
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count);
}

#[test]
fn a_watched_folder_converts_what_arrives_once() {
    let dir = tempfile::tempdir().unwrap();
    let every = Duration::from_millis(250);
    let watched = || vec![Watched { folder: dir.path().into(), preset: preset(OutputFormat::Flac) }];
    std::fs::create_dir(dir.path().join(WATCH_OUTPUT)).unwrap();
    std::fs::write(dir.path().join(WATCH_OUTPUT).join("old.flac"), b"from the last time").unwrap();
    wav(dir.path(), "old.wav", 1);
    std::fs::write(dir.path().join("notes.txt"), b"no media").unwrap();
    std::fs::write(dir.path().join(".hidden.wav"), b"half").unwrap();

    let queue = Arc::new(Queue::new(|| {}).unwrap());
    let watcher = Watcher::new(Arc::clone(&queue), every).unwrap();
    watcher.set(watched(), true);
    std::thread::sleep(3 * every);
    assert!(queue.snapshot().items.is_empty());

    // A file that still grows waits.
    let growing = dir.path().join("growing.wav");
    let whole = std::fs::read(wav(dir.path(), "new.wav", 1)).unwrap();
    for end in (1..=20).map(|part| whole.len() * part / 20) {
        std::fs::write(&growing, &whole[..end]).unwrap();
        std::thread::sleep(every / 10);
    }
    let items = wait(&queue, |items| items.len() == 2 && items.iter().all(|item| matches!(item.status, Status::Done(_))));
    for item in &items {
        assert_eq!(item.output.parent(), Some(dir.path().join(WATCH_OUTPUT).as_path()));
        assert!(item.output.exists());
    }
    std::thread::sleep(3 * every);
    assert_eq!(queue.snapshot().items.len(), 2);

    // Not watched any more, and then again: nothing is converted twice.
    watcher.set(Vec::new(), true);
    wav(dir.path(), "late.wav", 1);
    std::thread::sleep(3 * every);
    assert_eq!(queue.snapshot().items.len(), 2);
    // Without a start of its own, the new file waits.
    watcher.set(watched(), false);
    let items = wait(&queue, |items| items.len() == 3);
    assert!(items[2].source.ends_with("late.wav"));
    std::thread::sleep(every);
    assert!(matches!(queue.snapshot().items[2].status, Status::Ready) && !queue.snapshot().running);
}

#[test]
fn a_waiting_item_can_be_held_back() {
    let dir = tempfile::tempdir().unwrap();
    let queue = queue_of(&[wav(dir.path(), "a.wav", 1), wav(dir.path(), "b.wav", 1)], OutputFormat::Flac);
    let first = queue.snapshot().items[0].id;
    queue.apply(Action::Cancel(first)).unwrap();
    queue.apply(Action::Start).unwrap();
    let items = wait(&queue, |items| matches!(items[1].status, Status::Done(_)));
    assert!(matches!(items[0].status, Status::Cancelled { .. }));
    assert!(!items[0].output.exists());
}
