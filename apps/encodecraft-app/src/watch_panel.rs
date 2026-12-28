use crate::app::App;
use crate::commands::AppCommand;
use crate::queue_panel::icon;
use crate::text;
use crate::words::AppWords;
use craft::behavior::{ColumnKey, ColumnWidth, keyed};
use craft::ui::buttons::{IconButton, Link};
use craft::ui::contract::{Bind, CollectionEvent, ColumnSpec, Entry, Props as _, Show as _, ShowCollection as _, ShowContainer as _, Sizing};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::list::ListRow;
use craft::ui::pickers::Select;
use craft::ui::runtime::env::Env;
use craft::ui::table::Table;
use egui::Ui;
use encodecraft_queue::WATCH_OUTPUT;
use std::borrow::Cow;
use std::cell::RefCell;
use std::path::PathBuf;

const FOLDER: ColumnKey = ColumnKey::new("folder");
const FORMAT: ColumnKey = ColumnKey::new("format");
const PRESET: ColumnKey = ColumnKey::new("preset");
const OUTPUT: ColumnKey = ColumnKey::new("output");

enum Edit {
    Preset(PathBuf, String),
    Reveal(PathBuf),
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let words = Env::of(ui).words::<AppWords>();
    Stack::new().fill().show(ui, |ui, _| {
        Row::new().fill_width().show(ui, |ui, _| {
            IconButton::command(icon("plus"), AppCommand::Watch).show(ui);
            IconButton::command(icon("minus"), AppCommand::Unwatch).show(ui);
        });
        table(ui, app, &words);
    });
}

fn table(ui: &mut Ui, app: &mut App, words: &AppWords) {
    let watched = app.store.get().watched();
    let choices: Vec<Vec<Entry<String>>> = watched.iter().map(|entry| app.preset_entries(words, &entry.preset.name)).collect();
    let columns = vec![
        ColumnSpec::new(FOLDER, words.folder.clone(), ColumnWidth::fill(1.4)).resizable(),
        ColumnSpec::new(FORMAT, words.format.clone(), ColumnWidth::fill(0.8)).resizable(),
        ColumnSpec::new(PRESET, words.preset.clone(), ColumnWidth::fill(1.3)).resizable(),
        ColumnSpec::new(OUTPUT, words.output_folder.clone(), ColumnWidth::fill(1.0)).resizable(),
    ];
    let source = keyed(&watched, |entry| entry.folder.clone()).with_text(|entry| Cow::Owned(text::file_name(&entry.folder)));
    let edits = RefCell::new(Vec::new());
    let edits_in = &edits;
    let shown = Table::new(words.watched.clone(), columns)
        .empty(words.no_watched.clone())
        .selection(Bind::bound(&mut app.watch_selection))
        .deletable(true)
        .show_items(ui, &source, &mut |folder, icx| {
            let Some((entry, presets)) = watched.iter().zip(&choices).find(|(entry, _)| entry.folder == *folder) else { return ListRow::spacer() };
            let output = folder.join(WATCH_OUTPUT);
            let (preset_of, name) = (folder.clone(), entry.preset.name.clone());
            ListRow::new(text::file_name(folder))
                .cells(icx.cells())
                .icon(icon("folder"))
                .cell_tip(FOLDER, folder.display().to_string())
                .cell(FORMAT, text::format_name(entry.preset.settings.format))
                .cell_field(PRESET, Select::new(words.preset.clone(), Bind::given(name), presets).sizing(Sizing::FillWidth), move |out| {
                    if let Some(name) = out.value().cloned() {
                        edits_in.borrow_mut().push(Edit::Preset(preset_of, name));
                    }
                })
                .cell_field(OUTPUT, Link::new(WATCH_OUTPUT).tooltip(output.display().to_string()), move |out| {
                    if out.clicked() {
                        edits_in.borrow_mut().push(Edit::Reveal(output));
                    }
                })
        });
    for edit in edits.into_inner() {
        match edit {
            Edit::Preset(folder, name) => {
                app.store.update(|prefs| {
                    if let Some(entry) = prefs.watch.folders.iter_mut().find(|entry| entry.folder == folder) {
                        entry.preset = name.clone();
                    }
                });
            }
            // Before the first file came, there is no folder for the outputs yet.
            Edit::Reveal(output) if !output.exists() => app.reveal(output.parent().map(Into::into).unwrap_or(output)),
            Edit::Reveal(output) => app.reveal(output),
        }
    }
    if shown.events.iter().any(|event| matches!(event, CollectionEvent::Delete(_))) {
        app.fire(AppCommand::Unwatch);
    }
}
