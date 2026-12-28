//! The window's panels and how they are arranged at first: the media and the presets at the left, the queue with the
//! watched folders behind it at the right, and what is being encoded below them.

use crate::app::App;
use crate::words::AppWords;
use crate::{encoding_panel, media_panel, presets_panel, queue_panel, watch_panel};
use craft::behavior::dock::{Layout, Node, SplitSize, Workspace};
use craft::behavior::flow::Axis;
use craft::ui::contract::{BodyCx, PlainData, Tracked};
use craft::ui::docking::{DockPanels, PanelSpec, PanelSpecs};
use egui::Ui;
use serde::{Deserialize, Serialize};

const LEFT_WIDTH: f32 = 400.0;
const MEDIA_SHARE: f32 = 0.46;
const QUEUE_SHARE: f32 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pane {
    Media,
    Presets,
    Queue,
    Watch,
    Encoding,
}

impl Pane {
    pub const ALL: [Pane; 5] = [Pane::Media, Pane::Presets, Pane::Queue, Pane::Watch, Pane::Encoding];
}

pub fn standard() -> Workspace<Pane> {
    let tabs = |panes: &[Pane]| Node::tabs(panes.to_vec(), 0);
    let left = Node::split(Axis::Y, SplitSize::Ratio(MEDIA_SHARE), tabs(&[Pane::Media]), tabs(&[Pane::Presets]));
    let right = Node::split(Axis::Y, SplitSize::Ratio(QUEUE_SHARE), tabs(&[Pane::Queue, Pane::Watch]), tabs(&[Pane::Encoding]));
    Workspace::new(Layout::new(Some(Node::split(Axis::X, SplitSize::FixedFirst(LEFT_WIDTH), left, right)), Vec::new()))
}

/// The panels' names in the window's language.
#[derive(Clone, Debug, Default, PartialEq, PlainData)]
pub struct Specs {
    names: [String; Pane::ALL.len()],
}

impl Specs {
    pub fn update(specs: &mut Tracked<Specs>, words: &AppWords) {
        let names = [&words.media_browser, &words.preset_browser, &words.queue, &words.watched, &words.encoding].map(|word| word.as_str().to_owned());
        if specs.names != names {
            *specs = Tracked::new(Specs { names });
        }
    }
}

impl PanelSpecs<Pane> for Specs {
    fn spec(&self, pane: &Pane) -> PanelSpec {
        PanelSpec::new(self.names[*pane as usize].clone())
    }
}

/// The panels over the app's state.
pub struct Panes<'a>(pub &'a mut App);

impl DockPanels<Pane> for Panes<'_> {
    fn body(&mut self, pane: &Pane, ui: &mut Ui, _: &mut BodyCx<'_>) {
        match pane {
            Pane::Media => media_panel::show(ui, self.0),
            Pane::Presets => presets_panel::show(ui, self.0),
            Pane::Queue => queue_panel::show(ui, self.0),
            Pane::Watch => watch_panel::show(ui, self.0),
            Pane::Encoding => encoding_panel::show(ui, self.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::{Prefs, Window};

    #[test]
    fn the_arrangement_is_kept_in_the_settings() {
        let mut workspace = standard();
        let _ = workspace.set_visible(Pane::Watch, false, None, false, |_| craft::behavior::dock::Permissions::ALL);
        let prefs = Prefs { window: Window { workspace: Some(workspace) }, ..Prefs::default() };
        let written = toml::to_string(&prefs).expect("settings are TOML");
        assert_eq!(toml::from_str::<Prefs>(&written).expect("the same settings"), prefs);
    }
}
