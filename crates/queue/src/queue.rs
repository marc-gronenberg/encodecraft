use crate::{Folder, Preset, names};
use encodecraft_core::{Control, Error, Job, MediaInfo, Preview, Report, Settings, convert, first_picture, probe};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ItemId(pub u64);

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Status {
    Ready,
    Encoding { progress: f32, elapsed: Duration, remaining: Option<Duration> },
    Done(Arc<Report>),
    Failed { error: Arc<Error>, reached: f32 },
    Cancelled { reached: f32 },
}

impl Status {
    pub fn is_encoding(&self) -> bool {
        matches!(self, Status::Encoding { .. })
    }

    /// Whether the item is through with its run, well or not.
    pub fn is_over(&self) -> bool {
        matches!(self, Status::Done(_) | Status::Failed { .. } | Status::Cancelled { .. })
    }
}

/// One output of one source.
#[derive(Clone, Debug)]
pub struct Item {
    pub id: ItemId,
    pub source: PathBuf,
    /// What the source holds; `None` until it has been read.
    pub info: Option<Result<MediaInfo, Arc<Error>>>,
    /// The source's first picture, once it has been read and if it has one.
    pub picture: Option<Arc<Preview>>,
    pub settings: Settings,
    /// The preset the settings come from, `None` once they were changed.
    pub preset: Option<String>,
    pub output: PathBuf,
    /// The user agreed to replace a file at `output`.
    pub overwrite: bool,
    pub status: Status,
}

/// A change to the queue.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum Action {
    /// Adds each file as one item, after the other outputs of the same source.
    Add {
        files: Vec<PathBuf>,
        preset: Preset,
        folder: Folder,
    },
    /// Adds another output of the item's source, with the same settings.
    Duplicate(ItemId),
    Remove(ItemId),
    /// Moves every output of these sources, in their order, before the source at `to` of the sources without them.
    MoveSources {
        sources: Vec<PathBuf>,
        to: usize,
    },
    SetPreset {
        id: ItemId,
        preset: Preset,
    },
    SetSettings {
        id: ItemId,
        settings: Settings,
    },
    SetOutput {
        id: ItemId,
        output: PathBuf,
        overwrite: bool,
    },
    /// Moves the item's output to another folder.
    SetFolder {
        id: ItemId,
        folder: Folder,
    },
    /// Makes a finished item wait again.
    Retry(ItemId),
    /// Stops converting the item, or keeps the queue from getting to it.
    Cancel(ItemId),
    ClearFinished,
    Start,
    /// Ends the queue. The item being converted goes back to waiting.
    Stop,
}

/// Why an action did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Refused {
    /// The item is gone.
    NoSuchItem,
    /// The item is being converted.
    Running,
    /// Another item writes this file, or it is a source.
    OutputTaken,
    /// Nothing waits.
    NothingToDo,
}

/// The queue at one moment. The outputs of a source stand together.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub items: Vec<Item>,
    pub running: bool,
    /// The picture the running conversion has reached.
    pub reached: Option<Arc<Preview>>,
}

impl Snapshot {
    /// The sources in the queue's order, each with its outputs.
    pub fn sources(&self) -> impl Iterator<Item = &[Item]> {
        self.items.chunk_by(|a, b| a.source == b.source)
    }
}

#[derive(Default)]
struct State {
    items: Vec<Item>,
    running: bool,
    /// The item being converted, its control and when it started.
    current: Option<(ItemId, Arc<Control>, Instant)>,
    /// The current item waits again once it has stopped, instead of counting as cancelled.
    putting_back: bool,
    next_id: u64,
    closing: bool,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
}

/// The queue and its worker threads. Dropping it cancels the running conversion and waits for it to clean up.
pub struct Queue {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        self.changed.wait(state).unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn find(&mut self, id: ItemId) -> Result<&mut Item, Refused> {
        self.items.iter_mut().find(|item| item.id == id).ok_or(Refused::NoSuchItem)
    }

    /// The item, unless it is being converted.
    fn idle(&mut self, id: ItemId) -> Result<&mut Item, Refused> {
        let item = self.find(id)?;
        if item.status.is_encoding() { Err(Refused::Running) } else { Ok(item) }
    }

    /// The paths no output but `except`'s may take: every source and every other output.
    fn reserved(&self, except: Option<ItemId>) -> HashSet<PathBuf> {
        let outputs = self.items.iter().filter(|item| Some(item.id) != except).map(|item| item.output.clone());
        outputs.chain(self.items.iter().map(|item| item.source.clone())).collect()
    }

    fn add(&mut self, item: Item) {
        let id = ItemId(self.next_id);
        self.next_id += 1;
        let at = self.items.iter().rposition(|other| other.source == item.source).map_or(self.items.len(), |last| last + 1);
        self.items.insert(at, Item { id, ..item });
    }

    /// Makes the item wait again. One that is done keeps the file it wrote: its next output gets a name of its own.
    fn reopen(item: &mut Item, reserved: &HashSet<PathBuf>) {
        if matches!(item.status, Status::Done(_)) && item.output.exists() && !item.overwrite {
            item.output = names::with_extension(&item.output, item.settings.extension(), taken(reserved));
        }
        item.status = Status::Ready;
    }
}

fn taken(reserved: &HashSet<PathBuf>) -> impl Fn(&Path) -> bool + '_ {
    |path| reserved.contains(path) || path.exists()
}

impl Queue {
    /// An empty queue. `wake` runs, on another thread, whenever a snapshot would differ for a reason other than
    /// [`apply`](Self::apply); it must not call back into the queue.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Self> {
        let shared = Arc::new(Shared { state: Mutex::default(), changed: Condvar::new(), wake: Box::new(wake) });
        let spawn = |name: &str, run: fn(&Shared)| {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new().name(name.into()).spawn(move || run(&shared))
        };
        let workers = vec![spawn("queue-convert", convert_items)?, spawn("queue-probe", probe_items)?];
        Ok(Queue { shared, workers })
    }

    pub fn snapshot(&self) -> Snapshot {
        let state = self.shared.lock();
        let mut items = state.items.clone();
        if let Some((id, control, started)) = &state.current
            && let Some(item) = items.iter_mut().find(|item| item.id == *id)
        {
            let progress = control.progress();
            let elapsed = started.elapsed();
            item.status = Status::Encoding { progress, elapsed, remaining: remaining(progress, elapsed) };
        }
        let reached = state.current.as_ref().and_then(|(_, control, _)| control.preview());
        Snapshot { items, running: state.running, reached }
    }

    pub fn apply(&self, action: Action) -> Result<(), Refused> {
        let mut state = self.shared.lock();
        let state = &mut *state;
        match action {
            Action::Add { files, preset, folder } => {
                for source in files {
                    let mut reserved = state.reserved(None);
                    reserved.insert(source.clone());
                    let output = folder.output_for(&source, preset.settings.extension(), taken(&reserved));
                    let known = state.items.iter().find(|item| item.source == source);
                    state.add(Item {
                        id: ItemId(0),
                        info: known.and_then(|item| item.info.clone()),
                        picture: known.and_then(|item| item.picture.clone()),
                        source,
                        settings: preset.settings.clone(),
                        preset: Some(preset.name.clone()),
                        output,
                        overwrite: false,
                        status: Status::Ready,
                    });
                }
            }
            Action::Duplicate(id) => {
                let mut item = state.find(id)?.clone();
                let reserved = state.reserved(None);
                item.output = names::with_extension(&item.output, item.settings.extension(), taken(&reserved));
                item.overwrite = false;
                item.status = Status::Ready;
                state.add(item);
            }
            Action::Remove(id) => {
                state.idle(id)?;
                state.items.retain(|item| item.id != id);
            }
            Action::MoveSources { sources, to } => {
                let (moved, mut rest): (Vec<Item>, Vec<Item>) =
                    std::mem::take(&mut state.items).into_iter().partition(|item| sources.contains(&item.source));
                let at = rest.chunk_by(|a, b| a.source == b.source).take(to).map(<[Item]>::len).sum::<usize>();
                rest.splice(at..at, moved);
                state.items = rest;
            }
            Action::SetPreset { id, preset } => state.set_settings(id, preset.settings, Some(preset.name))?,
            Action::SetSettings { id, settings } => state.set_settings(id, settings, None)?,
            Action::SetOutput { id, output, overwrite } => {
                let reserved = state.reserved(Some(id));
                let item = state.idle(id)?;
                if reserved.contains(&output) {
                    return Err(Refused::OutputTaken);
                }
                item.output = output;
                item.overwrite = overwrite;
                item.status = Status::Ready;
            }
            Action::SetFolder { id, folder } => {
                let reserved = state.reserved(Some(id));
                let item = state.idle(id)?;
                item.output = folder.output_for(&item.source, item.settings.extension(), taken(&reserved));
                item.overwrite = false;
                item.status = Status::Ready;
            }
            Action::Retry(id) => {
                let reserved = state.reserved(Some(id));
                State::reopen(state.idle(id)?, &reserved);
            }
            Action::Cancel(id) => {
                if let Some((current, control, _)) = &state.current
                    && *current == id
                {
                    state.putting_back = false;
                    control.cancel();
                } else if let Ok(item) = state.find(id)
                    && matches!(item.status, Status::Ready)
                {
                    item.status = Status::Cancelled { reached: 0.0 };
                }
            }
            Action::ClearFinished => state.items.retain(|item| !matches!(item.status, Status::Done(_))),
            Action::Start => {
                if !state.items.iter().any(|item| matches!(item.status, Status::Ready)) {
                    return Err(Refused::NothingToDo);
                }
                state.running = true;
            }
            Action::Stop => {
                state.running = false;
                if let Some((_, control, _)) = &state.current {
                    state.putting_back = true;
                    control.cancel();
                }
            }
        }
        self.shared.changed.notify_all();
        Ok(())
    }
}

impl State {
    fn set_settings(&mut self, id: ItemId, settings: Settings, preset: Option<String>) -> Result<(), Refused> {
        let reserved = self.reserved(Some(id));
        let item = self.idle(id)?;
        let extension = settings.extension();
        if item.output.extension().is_none_or(|now| now != extension) {
            item.output = names::with_extension(&item.output, extension, taken(&reserved));
            item.overwrite = false;
        }
        item.settings = settings;
        item.preset = preset;
        State::reopen(item, &reserved);
        Ok(())
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        {
            let mut state = self.shared.lock();
            state.closing = true;
            if let Some((_, control, _)) = &state.current {
                control.cancel();
            }
        }
        self.shared.changed.notify_all();
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

/// The time left at the pace so far, once there is enough of a run to tell.
fn remaining(progress: f32, elapsed: Duration) -> Option<Duration> {
    (progress > 0.02 && elapsed > Duration::from_secs(2)).then(|| elapsed.mul_f32((1.0 - progress).max(0.0) / progress))
}

/// Converts the first waiting item while the queue runs.
fn convert_items(shared: &Shared) {
    loop {
        let (id, job, control) = {
            let mut state = shared.lock();
            loop {
                if state.closing {
                    return;
                }
                if state.running {
                    let next = state.items.iter_mut().find(|item| matches!(item.status, Status::Ready));
                    if let Some(item) = next {
                        item.status = Status::Encoding { progress: 0.0, elapsed: Duration::ZERO, remaining: None };
                        let job = Job {
                            input: item.source.clone(),
                            output: item.output.clone(),
                            settings: item.settings.clone(),
                            overwrite: item.overwrite,
                        };
                        let (id, control) = (item.id, Arc::new(Control::default()));
                        state.current = Some((id, Arc::clone(&control), Instant::now()));
                        state.putting_back = false;
                        break (id, job, control);
                    }
                    state.running = false;
                    (shared.wake)();
                }
                state = shared.wait(state);
            }
        };
        (shared.wake)();
        // A decoder's panic on a broken file ends that item, not the queue.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| convert(&job, &control)))
            .unwrap_or_else(|_| Err(Error::Encode("the converter stopped unexpectedly".into())));
        let mut state = shared.lock();
        let reached = control.progress();
        let putting_back = state.putting_back;
        state.current = None;
        if let Ok(item) = state.find(id) {
            item.status = match result {
                Ok(report) => Status::Done(Arc::new(report)),
                Err(Error::Cancelled) if putting_back => Status::Ready,
                Err(Error::Cancelled) => Status::Cancelled { reached },
                Err(error) => Status::Failed { error: Arc::new(error), reached },
            };
        }
        drop(state);
        (shared.wake)();
    }
}

/// Reads what each new source holds.
fn probe_items(shared: &Shared) {
    loop {
        let source = {
            let mut state = shared.lock();
            loop {
                if state.closing {
                    return;
                }
                if let Some(item) = state.items.iter().find(|item| item.info.is_none()) {
                    break item.source.clone();
                }
                state = shared.wait(state);
            }
        };
        let info = std::panic::catch_unwind(|| probe(&source))
            .unwrap_or_else(|_| Err(Error::Damaged("the file could not be read".into())))
            .map_err(Arc::new);
        let has_picture = info.as_ref().is_ok_and(|info| info.video.is_some());
        for item in shared.lock().items.iter_mut().filter(|item| item.source == source) {
            item.info = Some(info.clone());
        }
        (shared.wake)();
        if !has_picture {
            continue;
        }
        // A picture that cannot be shown here fails the conversion with a reason; the queue does without it.
        let Ok(Ok(Some(picture))) = std::panic::catch_unwind(|| first_picture(&source)) else { continue };
        let picture = Arc::new(picture);
        for item in shared.lock().items.iter_mut().filter(|item| item.source == source) {
            item.picture = Some(Arc::clone(&picture));
        }
        (shared.wake)();
    }
}
