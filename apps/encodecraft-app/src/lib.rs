//! EncodeCraft's window: the media and preset browsers, the queue, the watched folders and what is being encoded.

mod app;
mod commands;
mod edit;
mod encoding_panel;
mod export_dialog;
mod i18n;
mod media_panel;
mod menus;
mod prefs;
mod presets_panel;
mod queue_panel;
mod rows;
mod text;
mod watch_panel;
mod words;
mod workspace;

pub use app::{App, Services};
pub use commands::AppCommand;
pub use i18n::I18N;
pub use prefs::Prefs;

use craft::theme::{AppDefaults, AppId, ComponentSet, ModeChoice, Size, ThemeId, ThemePair};
use craft::ui::runtime::env::{Word, WordSet};
use craft::ui::shell::SuiteFollow;
use craft::ui::shell::app::AppSpec;

/// The app's id in settings folders and in the suite's appearance selection.
pub const APP_ID: &str = "encodecraft";
const WINDOW: [f32; 2] = [1280.0, 800.0];
const WINDOW_MIN: [f32; 2] = [860.0, 540.0];

/// Opens the window and runs until it is closed.
pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    // The threads start before the window, so a system that refuses them says so instead of showing a dead window.
    let services = Services::open()?;
    let spec = AppSpec::new(APP_ID, "EncodeCraft", craft::behavior::placement::Defaults::new(WINDOW, WINDOW_MIN));
    craft::ui::shell::app::run(spec, move |ctx| App::new(ctx, services, follow(ctx)))?;
    Ok(())
}

/// The look the suite starts with: ArtCraft's own theme in dark.
fn defaults() -> AppDefaults {
    AppDefaults {
        theme: ThemePair::same(ThemeId::parse("craft.artcraft").expect("a built-in theme's id")),
        mode: ModeChoice::Dark,
        size: Size::Compact,
        sizes: Default::default(),
        set: ComponentSet::Creative,
    }
}

/// The appearance picked in any of the suite's apps, else the suite's defaults.
fn follow(ctx: &egui::Context) -> Option<SuiteFollow> {
    Some(SuiteFollow::open(ctx, AppId::parse(APP_ID).ok()?, defaults()))
}

/// The English of the window's own words, for a check of the translations.
pub fn word_lists() -> [&'static [Word]; 2] {
    [<words::AppWords as WordSet>::WORDS, <words::ErrorWords as WordSet>::WORDS]
}
