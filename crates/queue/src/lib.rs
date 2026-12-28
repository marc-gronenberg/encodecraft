//! The conversion queue: what is waiting, running and finished, and the thread that works through it.
//!
//! Every change goes through [`Queue::apply`], so a window, a command line and a test drive the queue the same way.

mod names;
mod presets;
mod queue;
mod watch;

pub use names::Folder;
pub use presets::{Preset, built_in};
pub use queue::{Action, Item, ItemId, Queue, Refused, Snapshot, Status};
pub use watch::{MEDIA, WATCH_OUTPUT, Watched, Watcher, is_media, is_sound};
