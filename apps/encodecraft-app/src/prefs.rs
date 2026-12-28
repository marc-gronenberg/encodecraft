use crate::workspace::Pane;
use craft::behavior::dock::Workspace;
use craft::browse::places::PlacesSettings;
use craft::settings::Settings as Stored;
use encodecraft_core::OutputFormat;
use encodecraft_queue::{Folder, Preset, Watched, built_in};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// What the app keeps between runs, in its `config.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub general: General,
    pub output: Output,
    pub presets: Presets,
    pub formats: Formats,
    pub watch: Watch,
    /// The folders kept in the media browser.
    pub places: PlacesSettings,
    pub window: Window,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Window {
    /// How the user arranged the panels; none for the first arrangement.
    pub workspace: Option<Workspace<Pane>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct General {
    /// The code of the interface language; empty follows the system.
    pub language: String,
}

/// What newly added files get.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    /// The preset's name; an unknown one means the first.
    pub preset: String,
    pub folder: Folder,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Presets {
    /// The user's own.
    pub own: Vec<Preset>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Formats {
    /// The less common formats the user switched on.
    pub extra: Vec<OutputFormat>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Watch {
    pub folders: Vec<WatchedFolder>,
    /// Whether a file that arrives starts the queue.
    pub auto: bool,
}

impl Default for Watch {
    fn default() -> Self {
        Watch { folders: Vec::new(), auto: true }
    }
}

/// A folder whose new files are converted by themselves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchedFolder {
    pub folder: PathBuf,
    /// The preset's name.
    pub preset: String,
}

impl Stored for Prefs {
    const APP_ID: &'static str = crate::APP_ID;
    const SCHEMA_VERSION: u32 = 1;
}

impl Prefs {
    /// Every preset, the built-in ones first.
    pub fn all_presets(&self) -> Vec<Preset> {
        built_in().into_iter().chain(self.presets.own.iter().cloned()).collect()
    }

    /// Whether the app offers `format`.
    pub fn offers(&self, format: OutputFormat) -> bool {
        format.is_common() || self.formats.extra.contains(&format)
    }

    /// The preset newly added files get.
    pub fn preset(&self) -> Preset {
        self.preset_or_first(&self.output.preset)
    }

    fn preset_or_first(&self, name: &str) -> Preset {
        let mut all = self.all_presets();
        let at = all.iter().position(|preset| preset.name == name).unwrap_or(0);
        all.swap_remove(at)
    }

    /// The watched folders with their presets.
    pub fn watched(&self) -> Vec<Watched> {
        let watched = |entry: &WatchedFolder| Watched { folder: entry.folder.clone(), preset: self.preset_or_first(&entry.preset) };
        self.watch.folders.iter().map(watched).collect()
    }

    /// Watches `folder` with the preset for new files.
    pub fn watch(&mut self, folder: PathBuf) {
        let preset = self.preset().name;
        self.watch.folders.retain(|entry| entry.folder != folder);
        self.watch.folders.push(WatchedFolder { folder, preset });
    }

    pub fn is_own(&self, name: &str) -> bool {
        self.presets.own.iter().any(|preset| preset.name == name)
    }

    /// Keeps `preset`, in place of an own one of the same name. A built-in preset's name is refused.
    pub fn save_preset(&mut self, preset: Preset) -> bool {
        if preset.name.is_empty() || built_in().iter().any(|known| known.name == preset.name) {
            return false;
        }
        match self.presets.own.iter_mut().find(|own| own.name == preset.name) {
            Some(own) => *own = preset,
            None => self.presets.own.push(preset),
        }
        true
    }
}
