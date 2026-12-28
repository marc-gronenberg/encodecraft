//! EncodeCraft's conversion engine: one media file in, one media file out.
//!
//! [`probe`] says what a file holds and [`convert`] runs one [`Job`]. Neither knows about a user
//! interface: progress and cancelling go through a shared [`Control`], and every failure is an
//! [`Error`] whose kind an interface can translate.
//!
//! The codecs and containers are the ArtCraft suite's `craft-video`, `craft-audio` and `craft-media`.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unreachable))]

/// Whether this system's hardware encoder is used where it can be.
pub const KNOWS_HARDWARE: bool = cfg!(target_os = "macos");

mod error;
mod job;
mod join;
mod movie;
mod ogg;
mod picture;
mod settings;
mod sound;
mod source;
mod timing;
mod video_out;

pub use error::{Error, Result};
pub use job::{Control, Job, Report, Warning, convert, first_picture};
pub use join::{join, sound_of};
pub use picture::Preview;
pub use settings::{Channels, Container, DnxProfile, HapProfile, OutputFormat, ProResProfile, RateChoice, Settings, Speed, VideoRate};
pub use source::{AudioSummary, MediaInfo, VideoSummary, probe};
pub use timing::FrameRate;
