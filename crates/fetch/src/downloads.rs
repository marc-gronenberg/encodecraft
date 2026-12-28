//! The list of downloads and the thread that works through it.

use crate::choose::{Choice, choose};
use crate::tools::{Program, Tools};
use crate::{Error, Result};
use encodecraft_core::{Control, join, sound_of};
use serde_json::Value;
use std::io::{BufRead as _, BufReader, Read as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How deep lists of lists are followed: a channel holds lists that hold videos.
const DEPTH: u8 = 2;
/// The longest name a file gets, in bytes. File systems stop at 255, and the converted file adds to it.
const NAME: usize = 180;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DownloadId(pub u64);

/// What to download and where to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub link: String,
    pub sound_only: bool,
    pub folder: PathBuf,
    /// Takes the download off the list once it is there, because its file goes on to another list.
    pub hand_over: bool,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum State {
    Waiting,
    /// The page is being read; its files come after that.
    Reading,
    Loading {
        progress: f32,
        remaining: Option<Duration>,
    },
    /// The file.
    Done(PathBuf),
    Failed(Error),
}

/// One video or sound on its way.
#[derive(Clone, Debug)]
pub struct Download {
    pub id: DownloadId,
    pub request: Request,
    /// The link until the page is read.
    pub title: String,
    pub state: State,
}

struct Entry {
    shown: Download,
    /// What a list's page said about it already.
    info: Option<Value>,
    depth: u8,
    done: Arc<dyn Fn(PathBuf) + Send + Sync>,
}

#[derive(Default)]
struct List {
    entries: Vec<Entry>,
    current: Option<Running>,
    next_id: u64,
    closing: bool,
}

/// The download being worked on.
#[derive(Clone)]
struct Running {
    id: DownloadId,
    control: Arc<Control>,
    /// The process group of yt-dlp, while it runs.
    process: Arc<Mutex<Option<u32>>>,
}

impl Running {
    fn stop(&self) {
        self.control.cancel();
        if let Some(group) = *self.process.lock().unwrap_or_else(PoisonError::into_inner) {
            end(group);
        }
    }
}

/// Ends yt-dlp and what it started; its official file is a wrapper around the program itself.
fn end(group: u32) {
    let _ = Command::new("kill").args(["-TERM", "--", &format!("-{group}")]).stdin(Stdio::null()).stderr(Stdio::null()).status();
}

struct Shared {
    list: Mutex<List>,
    changed: Condvar,
    wake: Box<dyn Fn() + Send + Sync>,
    tools: Tools,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes what is shown of a download, if it is still in the list.
    fn show(&self, id: DownloadId, change: impl FnOnce(&mut Download)) {
        if let Some(entry) = self.lock().entries.iter_mut().find(|entry| entry.shown.id == id) {
            change(&mut entry.shown);
        }
        (self.wake)();
    }
}

/// The downloads. Dropping them ends the running one.
pub struct Downloads {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl Downloads {
    /// No downloads yet. `wake` runs, on another thread, when there is something new to show.
    pub fn new(tools: Tools, wake: impl Fn() + Send + Sync + 'static) -> std::io::Result<Self> {
        let shared = Arc::new(Shared { list: Mutex::default(), changed: Condvar::new(), wake: Box::new(wake), tools });
        let worker = {
            let shared = Arc::clone(&shared);
            std::thread::Builder::new().name("downloads".into()).spawn(move || work(&shared))?
        };
        Ok(Downloads { shared, worker: Some(worker) })
    }

    pub fn tools(&self) -> &Tools {
        &self.shared.tools
    }

    pub fn snapshot(&self) -> Vec<Download> {
        self.shared.lock().entries.iter().map(|entry| entry.shown.clone()).collect()
    }

    /// Adds a download. `done` gets each file, on another thread; a link to a list gives several.
    pub fn add(&self, request: Request, done: impl Fn(PathBuf) + Send + Sync + 'static) -> Result<()> {
        let link = request.link.trim().to_owned();
        if !is_link(&link) {
            return Err(Error::NoLink);
        }
        let request = Request { link, ..request };
        self.shared.lock().add(request.link.clone(), request, None, 0, Arc::new(done));
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Stops a download, or takes a waiting one back.
    pub fn cancel(&self, id: DownloadId) {
        let running = {
            let mut list = self.shared.lock();
            let running = list.current.clone().filter(|running| running.id == id);
            if running.is_none()
                && let Some(entry) = list.entries.iter_mut().find(|entry| entry.shown.id == id && entry.shown.state == State::Waiting)
            {
                entry.shown.state = State::Failed(Error::Cancelled);
            }
            running
        };
        if let Some(running) = running {
            running.stop();
        }
    }

    /// Runs a download that is over again. A file it wrote stays; the next one gets a name of its own.
    pub fn retry(&self, id: DownloadId) {
        for entry in &mut self.shared.lock().entries {
            if entry.shown.id == id && matches!(entry.shown.state, State::Failed(_) | State::Done(_)) {
                entry.shown.state = State::Waiting;
                // What the page said grows old.
                entry.info = None;
            }
        }
        self.shared.changed.notify_all();
    }

    /// Takes a download that is not running off the list. Its file stays.
    pub fn remove(&self, id: DownloadId) {
        let mut list = self.shared.lock();
        if list.current.as_ref().is_none_or(|running| running.id != id) {
            list.entries.retain(|entry| entry.shown.id != id);
        }
    }

    pub fn clear_finished(&self) {
        self.shared.lock().entries.retain(|entry| !matches!(entry.shown.state, State::Done(_)));
    }
}

impl Drop for Downloads {
    fn drop(&mut self) {
        let running = {
            let mut list = self.shared.lock();
            list.closing = true;
            list.current.clone()
        };
        if let Some(running) = running {
            running.stop();
        }
        self.shared.changed.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl List {
    fn add(&mut self, title: String, request: Request, info: Option<Value>, depth: u8, done: Arc<dyn Fn(PathBuf) + Send + Sync>) {
        let id = DownloadId(self.next_id);
        self.next_id += 1;
        self.entries.push(Entry { shown: Download { id, request, title, state: State::Waiting }, info, depth, done });
    }
}

fn is_link(link: &str) -> bool {
    let rest = link.strip_prefix("https://").or_else(|| link.strip_prefix("http://"));
    rest.is_some_and(|rest| !rest.is_empty() && !link.chars().any(|c| c.is_whitespace() || c.is_control()))
}

/// What came of a download.
enum Got {
    File(PathBuf),
    /// The link was a list; these are its entries, as title, link and description.
    List(Vec<(String, String, Option<Value>)>),
}

fn work(shared: &Shared) {
    loop {
        let (running, request, info, depth, done) = {
            let mut list = shared.lock();
            loop {
                if list.closing {
                    return;
                }
                if let Some(entry) = list.entries.iter_mut().find(|entry| entry.shown.state == State::Waiting) {
                    entry.shown.state = State::Reading;
                    let running = Running { id: entry.shown.id, control: Arc::default(), process: Arc::default() };
                    let job = (running.clone(), entry.shown.request.clone(), entry.info.take(), entry.depth, Arc::clone(&entry.done));
                    list.current = Some(running);
                    break job;
                }
                list = shared.changed.wait(list).unwrap_or_else(PoisonError::into_inner);
            }
        };
        (shared.wake)();
        let one = One { shared, running: &running, request: &request, depth };
        let result = one.run(info);
        let result = if running.control.check().is_err() { Err(Error::Cancelled) } else { result };
        let mut list = shared.lock();
        list.current = None;
        let file = match result {
            Ok(Got::List(found)) => {
                list.entries.retain(|entry| entry.shown.id != running.id);
                for (title, link, info) in found {
                    list.add(title, Request { link, ..request.clone() }, info, depth + 1, Arc::clone(&done));
                }
                None
            }
            Ok(Got::File(file)) => Some(Ok(file)),
            Err(error) => Some(Err(error)),
        };
        if let Some(file) = file {
            if request.hand_over && file.is_ok() {
                list.entries.retain(|entry| entry.shown.id != running.id);
            } else if let Some(entry) = list.entries.iter_mut().find(|entry| entry.shown.id == running.id) {
                entry.shown.state = match &file {
                    Ok(file) => State::Done(file.clone()),
                    Err(error) => State::Failed(error.clone()),
                };
            }
            drop(list);
            if let Ok(file) = file {
                done(file);
            }
        } else {
            drop(list);
        }
        (shared.wake)();
    }
}

struct One<'a> {
    shared: &'a Shared,
    running: &'a Running,
    request: &'a Request,
    depth: u8,
}

impl One<'_> {
    fn run(&self, info: Option<Value>) -> Result<Got> {
        self.shared.tools.refresh();
        let info = match info {
            Some(info) => info,
            None => {
                let mut text = String::new();
                self.yt_dlp(&["--no-playlist", "--flat-playlist", "-J", "--", &self.request.link], |line| text.push_str(line))?;
                serde_json::from_str(&text).map_err(|e| Error::Failed(e.to_string()))?
            }
        };
        if let Some(entries) = info["entries"].as_array() {
            return self.entries(entries);
        }
        if info["is_live"].as_bool() == Some(true) || info["live_status"].as_str() == Some("is_upcoming") {
            return Err(Error::Live);
        }
        let title = info["title"].as_str().filter(|title| !title.trim().is_empty()).unwrap_or(&self.request.link).to_owned();
        self.shared.show(self.running.id, |shown| shown.title.clone_from(&title));
        let choice = choose(&info, self.request.sound_only).ok_or(Error::Nothing)?;

        std::fs::create_dir_all(&self.request.folder)?;
        let folder = tempfile::Builder::new().prefix(".encodecraft-").tempdir_in(&self.request.folder)?;
        let page = folder.path().join("page.json");
        std::fs::write(&page, info.to_string())?;
        let whole = match choice {
            Choice::One(id) => self.load(&page, &id, folder.path(), "whole", 0.0, 0.99)?,
            Choice::SoundOf(id) => {
                let film = self.load(&page, &id, folder.path(), "film", 0.0, 0.97)?;
                let extension = match film.extension().and_then(|e| e.to_str()) {
                    Some("mp4" | "m4v" | "mov") => "m4a",
                    Some("webm") => "webm",
                    // Already sound, or a type whose sound cannot be taken out as it is.
                    _ => return self.put(&film, &title),
                };
                let whole = folder.path().join("whole").with_extension(extension);
                sound_of(&film, &whole, &self.running.control).map_err(|e| Error::Failed(e.to_string()))?;
                whole
            }
            Choice::Pair { video, audio } => {
                // Sound is small beside its picture.
                let video = self.load(&page, &video, folder.path(), "video", 0.0, 0.9)?;
                let audio = self.load(&page, &audio, folder.path(), "audio", 0.9, 0.07)?;
                let whole = folder.path().join("whole").with_extension(video.extension().unwrap_or_default());
                join(&video, &audio, &whole, &self.running.control).map_err(|e| Error::Failed(e.to_string()))?;
                whole
            }
        };
        self.put(&whole, &title)
    }

    /// Moves the finished file to its place.
    fn put(&self, file: &Path, title: &str) -> Result<Got> {
        let extension = file.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Got::File(place(file, &self.request.folder, &file_name(title), &extension)?))
    }

    fn entries(&self, entries: &[Value]) -> Result<Got> {
        if self.depth >= DEPTH {
            return Err(Error::Nothing);
        }
        let found: Vec<_> = entries
            .iter()
            .filter_map(|entry| {
                let link = entry["url"].as_str().filter(|link| is_link(link)).or_else(|| entry["webpage_url"].as_str())?.to_owned();
                let title = entry["title"].as_str().unwrap_or(&link).to_owned();
                // Several videos in one page come described in full, and their link is the page's again.
                let info = entry["formats"].is_array().then(|| entry.clone());
                Some((title, link, info))
            })
            .collect();
        if found.is_empty() { Err(Error::Nothing) } else { Ok(Got::List(found)) }
    }

    /// Downloads one version to a file called `name` in `folder`; its share of the progress is `share`, from `start`.
    fn load(&self, page: &Path, id: &str, folder: &Path, name: &str, start: f32, share: f32) -> Result<PathBuf> {
        let began = Instant::now();
        let show = |line: &str| {
            let mut numbers = line.strip_prefix("EC ")?.split_whitespace().map(|n| n.parse::<f64>().ok());
            let (done, all) = (numbers.next()??, numbers.next()??);
            let part = (done / all.max(1.0)).clamp(0.0, 1.0) as f32;
            let took = began.elapsed();
            let remaining = (part > 0.01 && took > Duration::from_secs(2)).then(|| took.mul_f32((1.0 - part) / part));
            self.shared.show(self.running.id, |shown| shown.state = State::Loading { progress: start + share * part, remaining });
            Some(())
        };
        let output = format!("{name}.%(ext)s");
        let folder_text = folder.display().to_string();
        let arguments = [
            "--quiet",
            "--progress",
            "--newline",
            "--progress-template",
            "download:EC %(progress.downloaded_bytes)s %(progress.total_bytes,progress.total_bytes_estimate)s",
            "--no-part",
            "--fixup",
            "never",
            "--load-info-json",
            &page.display().to_string(),
            "-f",
            id,
            "-P",
            &folder_text,
            "-o",
            &output,
        ];
        self.yt_dlp(&arguments, |line| {
            let _ = show(line);
        })?;
        let files = std::fs::read_dir(folder)?.flatten().map(|entry| entry.path());
        files.into_iter().find(|path| path.file_stem().is_some_and(|stem| stem == name)).ok_or(Error::Nothing)
    }

    /// Runs yt-dlp to its end and hands on each line it writes.
    fn yt_dlp(&self, arguments: &[&str], mut line: impl FnMut(&str)) -> Result<()> {
        let tools = &self.shared.tools;
        let mut command = Command::new(tools.find(Program::YtDlp).ok_or(Error::NoTool)?);
        command.args(["--ignore-config", "--no-warnings", "--socket-timeout", "30"]);
        if let Some(deno) = tools.find(Program::Deno) {
            command.arg("--js-runtimes").arg(format!("deno:{}", deno.display()));
        }
        command.args(arguments).env("PATH", tools.path()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let mut child: Child = command.spawn()?;
        {
            let mut process = self.running.process.lock().unwrap_or_else(PoisonError::into_inner);
            *process = Some(child.id());
        }
        // Cancelled before the process was known.
        if self.running.control.check().is_err() {
            end(child.id());
        }
        let complaints = child.stderr.take().map(|mut stderr| {
            std::thread::spawn(move || {
                let mut text = Vec::new();
                let _ = stderr.read_to_end(&mut text);
                String::from_utf8_lossy(&text).into_owned()
            })
        });
        if let Some(stdout) = child.stdout.take() {
            for text in BufReader::new(stdout).split(b'\n') {
                line(String::from_utf8_lossy(&text?).trim_end());
            }
        }
        // From here on the number could become another program's.
        *self.running.process.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let status = child.wait()?;
        let complaints = complaints.and_then(|thread| thread.join().ok()).unwrap_or_default();
        if status.success() {
            return Ok(());
        }
        let said = complaints.lines().rev().find_map(|line| line.strip_prefix("ERROR: ")).or_else(|| complaints.lines().last());
        Err(Error::Failed(said.unwrap_or("yt-dlp stopped").to_owned()))
    }
}

/// A title as a file's name.
fn file_name(title: &str) -> String {
    let safe: String = title.chars().map(|c| if c.is_control() || r#"/\:*?"<>|"#.contains(c) { ' ' } else { c }).collect();
    let mut name = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    while name.len() > NAME {
        name.pop();
    }
    let name = name.trim_matches(|c: char| c == '.' || c == ' ');
    if name.is_empty() { "Video".into() } else { name.into() }
}

/// Moves `file` into `folder` under a name nothing has yet.
fn place(file: &Path, folder: &Path, name: &str, extension: &str) -> Result<PathBuf> {
    for n in 1u32.. {
        let path = folder.join(if n == 1 { format!("{name}.{extension}") } else { format!("{name} {n}.{extension}") });
        // Taking the name first keeps two programs from meeting there.
        match std::fs::File::create_new(&path) {
            Ok(_) => {
                std::fs::rename(file, &path)?;
                return Ok(path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e.into()),
        }
    }
    Err(Error::Nothing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_become_safe_names() {
        assert_eq!(file_name("AC/DC: Live?  \n Part 1..."), "AC DC Live Part 1");
        assert_eq!(file_name("../../etc"), "etc");
        assert_eq!(file_name(" ... "), "Video");
        assert!(file_name(&"ü".repeat(500)).len() <= NAME);
    }

    #[test]
    fn only_web_links_pass() {
        assert!(is_link("https://example.com/watch?v=1"));
        for bad in ["", "example.com", "file:///etc/passwd", "https://", "--exec=rm", "https://a b"] {
            assert!(!is_link(bad), "{bad}");
        }
    }
}
