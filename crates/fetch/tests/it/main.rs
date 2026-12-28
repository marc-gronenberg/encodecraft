//! Downloads with a stand-in for yt-dlp, so that the tests need no network.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use encodecraft_fetch::{Download, Downloads, Error, Request, State, Tools};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

/// Answers for links by their last letter: a video, a list of two, a page that fails, one that never answers.
const STAND_IN: &str = r#"#!/bin/sh
for last; do :; done
case "$*" in
  *--load-info-json*)
    while [ $# -gt 0 ]; do
      case "$1" in -P) to="$2";; -o) name="$2";; esac
      shift
    done
    echo "EC 512 1024"
    echo film > "$to/$(echo "$name" | sed 's/%(ext)s/mp4/')";;
  *)
    case "$last" in
      *video*) echo '{"title":"A/B","formats":[{"format_id":"1","ext":"mp4","vcodec":"avc1","acodec":"mp4a","height":720}]}';;
      *list) echo '{"_type":"playlist","entries":[{"title":"One","url":"https://example.com/video1"},{"title":"Two","url":"https://example.com/video2"}]}';;
      *hang) sleep 60;;
      *) echo "ERROR: [generic] no such page" >&2; exit 1;;
    esac;;
esac
"#;

fn downloads(folder: &Path) -> Downloads {
    let tool = folder.join("yt-dlp");
    std::fs::write(&tool, STAND_IN).unwrap();
    std::fs::set_permissions(&tool, std::fs::Permissions::from_mode(0o755)).unwrap();
    Downloads::new(Tools::only(folder.into()), || {}).unwrap()
}

fn request(folder: &Path, link: &str) -> Request {
    Request { link: format!("https://example.com/{link}"), sound_only: false, folder: folder.join("out"), hand_over: false }
}

fn wait(downloads: &Downloads, holds: impl Fn(&[Download]) -> bool) -> Vec<Download> {
    let start = Instant::now();
    loop {
        let now = downloads.snapshot();
        if holds(&now) {
            return now;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "{now:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder.join("out")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    names
}

#[test]
fn a_list_becomes_its_videos_and_names_stay_apart() {
    let dir = tempfile::tempdir().unwrap();
    let downloads = downloads(dir.path());
    let (send, files) = channel::<PathBuf>();
    downloads.add(request(dir.path(), "list"), move |file| send.send(file).unwrap()).unwrap();
    for name in ["A B.mp4", "A B 2.mp4"] {
        assert_eq!(files.recv_timeout(Duration::from_secs(20)).unwrap(), dir.path().join("out").join(name));
    }
    let shown = wait(&downloads, |now| now.iter().all(|d| matches!(d.state, State::Done(_))));
    assert_eq!(shown.len(), 2);
    assert_eq!(names(dir.path()), ["A B 2.mp4", "A B.mp4"]);
    downloads.clear_finished();
    assert!(downloads.snapshot().is_empty());
}

#[test]
fn failures_say_why_and_the_next_one_runs() {
    let dir = tempfile::tempdir().unwrap();
    let downloads = downloads(dir.path());
    downloads.add(request(dir.path(), "broken"), |_| {}).unwrap();
    downloads.add(request(dir.path(), "video"), |_| {}).unwrap();
    let shown = wait(&downloads, |now| matches!(now[1].state, State::Done(_)));
    assert_eq!(shown[0].state, State::Failed(Error::Failed("[generic] no such page".into())));
    assert_eq!(shown[1].title, "A/B");
    let bad = Request { link: "example".into(), ..request(dir.path(), "") };
    assert_eq!(downloads.add(bad, |_| {}), Err(Error::NoLink));
}

#[test]
fn cancelling_ends_the_program_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let downloads = downloads(dir.path());
    downloads.add(request(dir.path(), "hang"), |_| {}).unwrap();
    let id = wait(&downloads, |now| now[0].state == State::Reading)[0].id;
    std::thread::sleep(Duration::from_millis(100));
    downloads.cancel(id);
    wait(&downloads, |now| now[0].state == State::Failed(Error::Cancelled));
    // Closing while one runs does not wait for it either.
    downloads.retry(id);
    wait(&downloads, |now| now[0].state == State::Reading);
    let start = Instant::now();
    drop(downloads);
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// Gets the official programs into a new folder and downloads `ENCODECRAFT_LINKS`, separated by spaces, with them.
#[test]
#[ignore = "needs the network"]
fn the_real_programs_download() {
    let dir = tempfile::tempdir().unwrap();
    let tools = Tools::only(dir.path().join("tools"));
    for program in tools.missing() {
        tools.install(program).unwrap();
    }
    assert!(tools.missing().is_empty());
    let downloads = Downloads::new(tools, || {}).unwrap();
    let out = std::env::var_os("ENCODECRAFT_OUT").map_or_else(|| dir.path().join("out"), PathBuf::from);
    for link in std::env::var("ENCODECRAFT_LINKS").unwrap().split(' ') {
        for sound_only in [false, true] {
            downloads.add(Request { link: link.into(), sound_only, folder: out.clone(), hand_over: false }, |_| {}).unwrap();
        }
    }
    let start = Instant::now();
    while downloads.snapshot().iter().any(|d| !matches!(d.state, State::Done(_) | State::Failed(_))) {
        assert!(start.elapsed() < Duration::from_secs(300));
        std::thread::sleep(Duration::from_millis(100));
    }
    for download in downloads.snapshot() {
        println!("{}: {:?}", download.request.link, download.state);
        assert!(matches!(download.state, State::Done(_)), "{download:?}");
    }
}
