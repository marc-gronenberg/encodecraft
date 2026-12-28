use craft::settings::Settings as Stored;
use encodecraft_core::OutputFormat;
use encodecraft_queue::{Folder, Preset, built_in};
use serde::{Deserialize, Serialize};

/// What the app keeps between runs, in its `config.toml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub general: General,
    pub output: Output,
    pub presets: Presets,
    pub formats: Formats,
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
        let mut all = self.all_presets();
        let at = all.iter().position(|preset| preset.name == self.output.preset).unwrap_or(0);
        all.swap_remove(at)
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
