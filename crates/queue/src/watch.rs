use crate::{Action, Folder, Preset, Queue};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

/// The file types the queue is offered.
pub const MEDIA: &[&str] = &["mp3", "m4a", "aac", "wav", "flac", "aiff", "aif", "ogg", "oga", "opus", "caf", "mov", "mp4", "m4v", "mkv", "webm"];
/// How many of [`MEDIA`], from its start, hold sound alone.
const SOUND: usize = 11;
/// The folder inside a watched one that gets the outputs.
pub const WATCH_OUTPUT: &str = "EncodeCraft";

/// A folder whose files are converted as they arrive.
#[derive(Clone, Debug, PartialEq)]
pub struct Watched {
    pub folder: PathBuf,
    pub preset: Preset,
}

/// Puts the files that arrive in some folders in a queue. The outputs go to [`WATCH_OUTPUT`] in the
/// watched folder; what is in there already is not converted again after a restart. Folders inside a watched one are
/// left alone.
pub struct Watcher {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

struct Shared {
    wanted: Mutex<Wanted>,
    changed: Condvar,
}

#[derive(Default)]
struct Wanted {
    folders: Vec<Watched>,
    start: bool,
    closing: bool,
}

/// How a file looked: once it looks the same twice, whoever writes it is through.
type Look = (u64, Option<SystemTime>);

#[derive(Default)]
struct Seen {
    /// The files at the last look, and whether each went to the queue.
    files: HashMap<PathBuf, (Look, bool)>,
    read: bool,
}

impl Watcher {
    /// Looks into the folders again after each `every`.
    pub fn new(queue: Arc<Queue>, every: Duration) -> std::io::Result<Self> {
        let shared = Arc::new(Shared { wanted: Mutex::default(), changed: Condvar::new() });
        let thread = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new().name("watch-folders".into()).spawn(move || watch(&shared, &queue, every))?
        };
        Ok(Watcher { shared, thread: Some(thread) })
    }

    /// Watches these folders and no others. With `start`, a file that arrives starts the queue; without, it waits.
    pub fn set(&self, folders: Vec<Watched>, start: bool) {
        let mut wanted = self.shared.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        wanted.start = start;
        if wanted.folders != folders {
            wanted.folders = folders;
            self.shared.changed.notify_all();
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.shared.wanted.lock().unwrap_or_else(PoisonError::into_inner).closing = true;
        self.shared.changed.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn watch(shared: &Shared, queue: &Queue, every: Duration) {
    let mut seen: HashMap<PathBuf, Seen> = HashMap::new();
    let mut wanted = shared.wanted.lock().unwrap_or_else(PoisonError::into_inner);
    while !wanted.closing {
        if wanted.folders.is_empty() {
            seen.clear();
            wanted = shared.changed.wait(wanted).unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        let (folders, start) = (wanted.folders.clone(), wanted.start);
        drop(wanted);
        seen.retain(|folder, _| folders.iter().any(|watched| watched.folder == *folder));
        for watched in &folders {
            look(watched, seen.entry(watched.folder.clone()).or_default(), queue, start);
        }
        wanted = shared.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        if !wanted.closing && wanted.folders == folders {
            wanted = shared.changed.wait_timeout(wanted, every).unwrap_or_else(PoisonError::into_inner).0;
        }
    }
}

/// One look into a folder. One that cannot be read, such as a disk that is not plugged in, keeps what was seen.
fn look(watched: &Watched, seen: &mut Seen, queue: &Queue, start: bool) {
    let Ok(entries) = std::fs::read_dir(&watched.folder) else { return };
    let output = watched.folder.join(WATCH_OUTPUT);
    let converted = if seen.read { HashSet::new() } else { stems(&output) };
    let mut files = HashMap::new();
    let mut ready = Vec::new();
    for path in entries.flatten().map(|entry| entry.path()).filter(|path| is_media(path)) {
        let Some(now) = std::fs::metadata(&path).ok().filter(|data| data.is_file()).map(|data| (data.len(), data.modified().ok())) else { continue };
        let before = seen.files.get(&path);
        let same = before.is_some_and(|(look, _)| *look == now);
        let mut taken = before.is_some_and(|(_, taken)| *taken) && same;
        taken |= path.file_stem().is_some_and(|stem| converted.contains(stem));
        if same && !taken && now.0 > 0 {
            ready.push(path.clone());
            taken = true;
        }
        files.insert(path, (now, taken));
    }
    seen.files = files;
    seen.read = true;
    if ready.is_empty() || std::fs::create_dir_all(&output).is_err() {
        // Without a place for the outputs, the files wait for the next look.
        for path in ready {
            if let Some((_, taken)) = seen.files.get_mut(&path) {
                *taken = false;
            }
        }
        return;
    }
    ready.sort();
    let _ = queue.apply(Action::Add { files: ready, preset: watched.preset.clone(), folder: Folder::At(output) });
    if start {
        let _ = queue.apply(Action::Start);
    }
}

fn stems(folder: &Path) -> HashSet<OsString> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.filter_map(|entry| entry.path().file_stem().map(ToOwned::to_owned)).collect()
}

/// Whether the file's name says it is one the queue is offered.
pub fn is_media(path: &Path) -> bool {
    let hidden = path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
    !hidden && path.extension().is_some_and(|e| MEDIA.iter().any(|known| e.eq_ignore_ascii_case(known)))
}

/// Whether `path` is named like a file with sound alone.
pub fn is_sound(path: &Path) -> bool {
    path.extension().is_some_and(|e| MEDIA[..SOUND].iter().any(|known| e.eq_ignore_ascii_case(known)))
}
