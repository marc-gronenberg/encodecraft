//! Downloads videos and sound from web pages.
//!
//! The work is done by [yt-dlp](https://github.com/yt-dlp/yt-dlp), a program of its own that EncodeCraft neither
//! contains nor links: [`Tools::find`] looks for the user's copy, and [`Tools::install`] gets the official one once the
//! user agreed. yt-dlp in turn runs Deno for the pages that need JavaScript, such as YouTube.
//!
//! yt-dlp joins picture and sound with FFmpeg, which is not here either. So the two are fetched as separate files, and
//! [`encodecraft_core::join`] puts them together without coding them again.

mod choose;
mod downloads;
mod tools;

pub use downloads::{Download, DownloadId, Downloads, Request, State};
pub use tools::{Program, Tools};

/// Why a download failed.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("the link does not start with http:// or https://")]
    NoLink,
    #[error("yt-dlp is not there")]
    NoTool,
    #[error("the page holds nothing that can be downloaded")]
    Nothing,
    #[error("the video is a live stream")]
    Live,
    /// What yt-dlp says, or the system.
    #[error("{0}")]
    Failed(String),
    #[error("cancelled")]
    Cancelled,
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Failed(e.to_string())
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
