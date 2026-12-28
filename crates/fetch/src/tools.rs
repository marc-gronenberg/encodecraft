//! Finding yt-dlp and Deno, and getting them.

use crate::{Error, Result};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

/// Pages change, and yt-dlp with them: a copy the app got itself is renewed after this time.
const STALE: Duration = Duration::from_secs(14 * 24 * 3600);

/// A program the downloads run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Program {
    YtDlp,
    Deno,
}

impl Program {
    fn name(self) -> &'static str {
        match self {
            Program::YtDlp => "yt-dlp",
            Program::Deno => "deno",
        }
    }

    fn page(self) -> &'static str {
        match self {
            Program::YtDlp => "https://github.com/yt-dlp/yt-dlp/releases/latest/download/",
            Program::Deno => "https://github.com/denoland/deno/releases/latest/download/",
        }
    }

    /// The official file for this machine and the list with its checksum.
    fn files(self) -> Option<(&'static str, &'static str)> {
        let arm = cfg!(target_arch = "aarch64");
        Some(match (self, std::env::consts::OS) {
            (Program::YtDlp, "macos") => ("yt-dlp_macos", "SHA2-256SUMS"),
            (Program::YtDlp, "linux") => (if arm { "yt-dlp_linux_aarch64" } else { "yt-dlp_linux" }, "SHA2-256SUMS"),
            (Program::Deno, "macos") if arm => ("deno-aarch64-apple-darwin.zip", "deno-aarch64-apple-darwin.zip.sha256sum"),
            (Program::Deno, "macos") => ("deno-x86_64-apple-darwin.zip", "deno-x86_64-apple-darwin.zip.sha256sum"),
            (Program::Deno, "linux") if arm => ("deno-aarch64-unknown-linux-gnu.zip", "deno-aarch64-unknown-linux-gnu.zip.sha256sum"),
            (Program::Deno, "linux") => ("deno-x86_64-unknown-linux-gnu.zip", "deno-x86_64-unknown-linux-gnu.zip.sha256sum"),
            _ => return None,
        })
    }
}

/// Where the programs are.
#[derive(Clone, Debug)]
pub struct Tools {
    /// The app's own folder for them.
    own: PathBuf,
    /// Where else to look, in this order.
    places: Vec<PathBuf>,
}

impl Tools {
    /// Looks for the user's programs in the usual places first, then in the app's folder `own`.
    pub fn new(own: PathBuf) -> Self {
        let mut places: Vec<PathBuf> = std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default();
        // An app started from the desktop gets a PATH without these.
        places.extend(["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"].map(PathBuf::from));
        if let Some(home) = std::env::home_dir() {
            places.extend([home.join(".local/bin"), home.join(".deno/bin")]);
        }
        Tools { own, places }
    }

    /// Only programs in `own`.
    pub fn only(own: PathBuf) -> Self {
        Tools { own, places: Vec::new() }
    }

    pub fn find(&self, program: Program) -> Option<PathBuf> {
        self.places.iter().chain([&self.own]).map(|place| place.join(program.name())).find(|path| path.is_file())
    }

    /// The programs that are not there.
    pub fn missing(&self) -> Vec<Program> {
        [Program::YtDlp, Program::Deno].into_iter().filter(|program| self.find(*program).is_none()).collect()
    }

    /// Whether the app knows an official file of every program for this machine.
    pub fn can_install() -> bool {
        Program::YtDlp.files().is_some() && Program::Deno.files().is_some()
    }

    /// The search path the programs get, with every place in it.
    pub(crate) fn path(&self) -> std::ffi::OsString {
        let given = std::env::var_os("PATH").unwrap_or_default();
        std::env::join_paths(std::env::split_paths(&given).chain(self.places.iter().cloned()).chain([self.own.clone()])).unwrap_or(given)
    }

    /// Gets a new copy of yt-dlp when the one in use is the app's own and old. The old one stays when that fails.
    pub(crate) fn refresh(&self) {
        let own = self.own.join(Program::YtDlp.name());
        let age = |path: &Path| path.metadata()?.modified()?.elapsed().map_err(std::io::Error::other);
        if self.find(Program::YtDlp).as_ref() == Some(&own) && age(&own).is_ok_and(|age| age > STALE) {
            let _ = self.install(Program::YtDlp);
        }
    }

    /// Gets the official file of `program` from its project's page into the app's folder and checks it against the
    /// checksum published there.
    pub fn install(&self, program: Program) -> Result<()> {
        let (file, sums) = program.files().ok_or(Error::NoTool)?;
        std::fs::create_dir_all(&self.own)?;
        let new = tempfile::tempdir_in(&self.own)?;
        let (got, list) = (new.path().join(file), new.path().join("sums"));
        fetch(&format!("{}{sums}", program.page()), &list)?;
        fetch(&format!("{}{file}", program.page()), &got)?;
        let bytes = std::fs::read(&got)?;
        if !listed(&std::fs::read_to_string(&list)?, file, &bytes) {
            return Err(Error::Failed(format!("{file} does not match its published checksum")));
        }
        let program_file = if file.ends_with(".zip") {
            run(Command::new("unzip").arg("-q").arg(&got).arg("-d").arg(new.path()))?;
            new.path().join(program.name())
        } else {
            got
        };
        make_runnable(&program_file)?;
        // The age counts from now, whatever the archive says.
        std::fs::File::options().write(true).open(&program_file)?.set_modified(SystemTime::now())?;
        std::fs::rename(&program_file, self.own.join(program.name()))?;
        Ok(())
    }
}

/// Whether `sums`, lines of checksum and name, has the checksum of `bytes` for `file`.
fn listed(sums: &str, file: &str, bytes: &[u8]) -> bool {
    let sum: String = Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect();
    sums.lines().any(|line| {
        let mut words = line.split_whitespace();
        words.next().is_some_and(|word| word.eq_ignore_ascii_case(&sum)) && words.next().is_some_and(|name| name.trim_start_matches('*') == file)
    })
}

/// `curl` comes with macOS and nearly every Linux.
fn fetch(from: &str, to: &Path) -> Result<()> {
    run(Command::new("curl").args(["-sSfL", "--proto", "=https", "--retry", "2", "--connect-timeout", "20", "-o"]).arg(to).arg(from))
}

fn run(command: &mut Command) -> Result<()> {
    let done = command.stdin(Stdio::null()).output()?;
    if done.status.success() { Ok(()) } else { Err(Error::Failed(String::from_utf8_lossy(&done.stderr).trim().to_owned())) }
}

#[cfg(unix)]
fn make_runnable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    Ok(std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?)
}

#[cfg(not(unix))]
fn make_runnable(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_published_file_passes() {
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(listed(&format!("00  other\n{sum}  tool\n"), "tool", b"abc"));
        assert!(!listed(&format!("{sum}  other\n"), "tool", b"abc"));
        assert!(!listed(&format!("{sum}  tool\n"), "tool", b"abd"));
        assert!(!listed("", "tool", b"abc"));
    }
}
