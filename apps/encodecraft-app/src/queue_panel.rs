use crate::app::{App, QueueRow};
use crate::commands::AppCommand;
use crate::media_panel::MediaDrag;
use crate::presets_panel::PresetDrag;
use crate::rows::{Row as Line, Rows};
use crate::text;
use crate::words::AppWords;
use craft::behavior::{ColumnKey, ColumnWidth, EditEvent, IconId, Mixed};
use craft::theme::variant::Tone;
use craft::ui::buttons::{Button, IconButton, Link};
use craft::ui::choice::Checkbox;
use craft::ui::contract::{
    Bind, CollectionEvent, ColumnSpec, DropAt, DropKind, DropPlace, Entry, Props as _, ReorderRule, RowAlign, Show as _, ShowCollection as _,
    ShowContainer as _, Sizing,
};
use craft::ui::display::{Divider, Progress};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::list::{CellStatus, ListRow};
use craft::ui::menu::{Menu, MenuItem};
use craft::ui::pickers::Select;
use craft::ui::primitives::IconSpec;
use craft::ui::runtime::env::Env;
use craft::ui::table::Table;
use egui::Ui;
use encodecraft_core::OutputFormat;
use encodecraft_fetch::{Download, Error, State};
use encodecraft_queue::{Action, Item, ItemId, Status, is_sound};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

const FORMAT: ColumnKey = ColumnKey::new("format");
const PRESET: ColumnKey = ColumnKey::new("preset");
const OUTPUT: ColumnKey = ColumnKey::new("output");
const STATUS: ColumnKey = ColumnKey::new("status");
/// The last choice in a row's presets, which opens the settings instead; no preset can have this name.
const OPEN_SETTINGS: &str = "";

/// What the selects of an output offer.
type Choices = (ItemId, Vec<Entry<OutputFormat>>, Vec<Entry<String>>);

/// What the user did in a row's own controls.
enum Edit {
    Format(ItemId, OutputFormat),
    Preset(ItemId, String),
    /// The output's name was clicked.
    Output(ItemId),
    Downloaded(PathBuf),
}

pub fn show(ui: &mut Ui, app: &mut App) {
    Stack::new().fill().show(ui, |ui, _| {
        toolbar(ui, app);
        table(ui, app);
    });
}

pub fn icon(name: &'static str) -> IconSpec<'static> {
    IconSpec::svg(IconId::new(name))
}

/// A film for a file with a picture, a note for one with sound alone.
pub fn media_icon(path: &Path) -> IconSpec<'static> {
    icon(if is_sound(path) { "music_note" } else { "film" })
}

fn toolbar(ui: &mut Ui, app: &mut App) {
    let words = Env::of(ui).words::<AppWords>();
    let mut auto = app.store.get().watch.auto;
    let before = auto;
    Row::new().fill_width().align(RowAlign::SpaceBetween).show(ui, |ui, _| {
        Row::new().show(ui, |ui, _| {
            IconButton::command(icon("plus"), AppCommand::AddFiles).show(ui);
            IconButton::command(icon("minus"), AppCommand::Remove).show(ui);
            IconButton::command(icon("copy"), AppCommand::Duplicate).show(ui);
            IconButton::command(icon("import"), AppCommand::Download).show(ui);
        });
        Row::new().show(ui, |ui, _| {
            Checkbox::new(Bind::bound(&mut auto)).label(words.auto_encode.clone()).show(ui);
            let command = if app.snapshot.running { AppCommand::Stop } else { AppCommand::Start };
            Button::command(command).show(ui);
        });
    });
    if auto != before {
        app.store.update(|prefs| prefs.watch.auto = auto);
    }
}

fn table(ui: &mut Ui, app: &mut App) {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    let mut lines = Vec::new();
    for outputs in app.snapshot.sources() {
        let source = &outputs[0].source;
        let open = !app.closed.contains(source);
        lines.push(Line { key: QueueRow::Source(source.clone()), text: text::file_name(source), depth: 0, open: Some(open), heading: false });
        if open {
            let output = |item: &Item| Line { key: QueueRow::Output(item.id), text: String::new(), depth: 1, open: None, heading: false };
            lines.extend(outputs.iter().map(output));
        }
    }
    lines.extend(app.downloads_shown.iter().map(|download| Line {
        key: QueueRow::Download(download.id),
        text: download.title.clone(),
        depth: 0,
        open: None,
        heading: false,
    }));
    let rows = Rows(lines);
    let offered = app.format_entries(None);
    // Each row's own choices, as a format that was switched off stays with the file that has it.
    let choices: Vec<Choices> = app
        .snapshot
        .items
        .iter()
        .map(|item| {
            let format = item.settings.format;
            let formats = if app.store.get().offers(format) { offered.clone() } else { app.format_entries(Some(format)) };
            let mut presets = app.preset_entries(&words, item.preset.as_deref().unwrap_or_default());
            presets.push(Entry::separator());
            presets.push(Entry::new(OPEN_SETTINGS.to_owned(), words.export_settings_more.clone()));
            (item.id, formats, presets)
        })
        .collect();
    let columns = vec![
        ColumnSpec::new(FORMAT, words.format.clone(), ColumnWidth::fill(1.3)).resizable(),
        ColumnSpec::new(PRESET, words.preset.clone(), ColumnWidth::fill(1.2)).resizable(),
        ColumnSpec::new(OUTPUT, words.output_file.clone(), ColumnWidth::fill(1.3)).resizable(),
        ColumnSpec::new(STATUS, words.status.clone(), ColumnWidth::fill(0.9)).resizable(),
    ];
    let edits = RefCell::new(Vec::new());
    let mut selection = app.selection.clone();
    let shown = {
        let (app, env, words, edits, choices) = (&*app, &env, &words, &edits, &choices);
        let is_file = |at: &DropAt<QueueRow>| matches!(at, DropAt::Onto(QueueRow::Source(_) | QueueRow::Output(_)));
        Table::new(words.queue.clone(), columns)
            .tree(true)
            .empty(words.empty.clone())
            .selection(Bind::bound(&mut selection))
            .reorder(ReorderRule::new().siblings_only())
            .deletable(true)
            .can_drag(|key: &QueueRow| matches!(key, QueueRow::Source(_)))
            .takes_drop(DropKind::new::<PresetDrag>(DropPlace::Onto, move |_, at| is_file(at)))
            .takes_drop(DropKind::new::<MediaDrag>(DropPlace::Between, |_, _| true))
            .show_items(ui, &rows, &mut |key, icx| match key {
                QueueRow::Source(source) => {
                    let row = ListRow::new(text::file_name(source)).cells(icx.cells()).strong(true);
                    let row = row.group(!app.closed.contains(source)).icon(media_icon(source));
                    match app.snapshot.items.iter().find(|item| item.source == *source).map(|item| &item.info) {
                        Some(Some(Err(error))) => {
                            row.cell_status(STATUS, CellStatus::new(Tone::Bad, text::error(env, error)).tip(text::error(env, error)))
                        }
                        Some(Some(Ok(info))) => {
                            row.cell(STATUS, text::duration(env, info.seconds)).cell_muted(STATUS).cell_tip(STATUS, text::media(env, info).join("\n"))
                        }
                        _ => row.cell(STATUS, words.reading.clone()).cell_muted(STATUS),
                    }
                }
                QueueRow::Output(id) => {
                    let Some(item) = app.snapshot.items.iter().find(|item| item.id == *id) else { return ListRow::spacer() };
                    let Some((_, formats, presets)) = choices.iter().find(|(known, ..)| known == id) else { return ListRow::spacer() };
                    output_row(ListRow::new(text::file_name(&item.output)).cells(icx.cells()).depth(1), env, words, item, (formats, presets), edits)
                }
                QueueRow::Download(id) => {
                    let Some(download) = app.downloads_shown.iter().find(|download| download.id == *id) else { return ListRow::spacer() };
                    download_row(ListRow::new(download.title.clone()).cells(icx.cells()), env, words, download, edits)
                }
            })
    };
    app.selection = selection;
    for edit in edits.into_inner() {
        apply(app, edit);
    }
    if let Some(request) = &shown.menu {
        if !app.selection.contains(&request.key) {
            app.selection = craft::behavior::Selection::single(request.key.clone());
        }
        Menu::context(words.queue.clone(), &shown.response).show(ui, |ui, _| {
            for command in [AppCommand::ExportSettings, AppCommand::Duplicate, AppCommand::Reveal] {
                MenuItem::command(command).show(ui);
            }
            Divider::horizontal().show(ui);
            for command in [AppCommand::Reset, AppCommand::Skip, AppCommand::Remove] {
                MenuItem::command(command).show(ui);
            }
        });
    }
    for event in shown.events {
        match event {
            CollectionEvent::Open(change) => {
                let sources: Vec<PathBuf> = if change.all {
                    app.snapshot.items.iter().map(|item| item.source.clone()).collect()
                } else if let QueueRow::Source(source) = change.key {
                    vec![source]
                } else {
                    continue;
                };
                for source in sources {
                    if change.open {
                        app.closed.remove(&source)
                    } else {
                        app.closed.insert(source)
                    };
                }
            }
            CollectionEvent::Activate(QueueRow::Output(_) | QueueRow::Source(_)) => app.fire(AppCommand::ExportSettings),
            CollectionEvent::Activate(QueueRow::Download(_)) => app.fire(AppCommand::Reveal),
            CollectionEvent::Delete(_) => app.fire(AppCommand::Remove),
            CollectionEvent::Reorder(
                EditEvent::Set { before: Mixed::Same(_), after, .. } | EditEvent::Commit { before: Mixed::Same(_), after, .. },
            ) => {
                let moved = |key: &QueueRow| after.keys.contains(key);
                // The new place counts the lines, the queue counts the sources.
                let rest = rows.0.iter().filter(|line| !moved(&line.key));
                let sources: Vec<PathBuf> = after.keys.iter().filter_map(QueueRow::source).cloned().collect();
                let below = |line: &&Line<QueueRow>| match &line.key {
                    QueueRow::Output(id) => app.snapshot.items.iter().any(|item| item.id == *id && sources.contains(&item.source)),
                    _ => false,
                };
                let to = rest.filter(|line| !below(line)).take(after.to).filter(|line| line.key.source().is_some()).count();
                app.apply(Action::MoveSources { sources, to });
            }
            CollectionEvent::Dropped { at, payload, .. } => {
                if let Some(PresetDrag(name)) = payload.get::<PresetDrag>() {
                    if let Some(key) = at.key() {
                        app.apply_preset(name, std::slice::from_ref(key));
                    }
                } else if let Some(MediaDrag(files)) = payload.get::<MediaDrag>() {
                    app.add(files.clone());
                }
            }
            _ => {}
        }
    }
}

fn output_row<'a>(
    row: ListRow<'a>,
    env: &Env,
    words: &AppWords,
    item: &'a Item,
    (formats, presets): (&'a [Entry<OutputFormat>], &'a [Entry<String>]),
    edits: &'a RefCell<Vec<Edit>>,
) -> ListRow<'a> {
    let (id, free) = (item.id, !item.status.is_encoding());
    let format = Select::new(words.format.clone(), Bind::given(item.settings.format), formats).enabled(free).sizing(Sizing::FillWidth);
    let preset = Select::new(words.preset.clone(), Bind::given(item.preset.clone().unwrap_or_else(|| text::NO_PRESET.to_owned())), presets)
        .placeholder(words.custom.clone())
        .enabled(free)
        .sizing(Sizing::FillWidth);
    let row = row
        .cell_field(FORMAT, format, move |out| {
            if let Some(format) = out.value().copied() {
                edits.borrow_mut().push(Edit::Format(id, format));
            }
        })
        .cell_field(PRESET, preset, move |out| {
            if let Some(name) = out.value().cloned() {
                edits.borrow_mut().push(Edit::Preset(id, name));
            }
        })
        .cell_field(OUTPUT, Link::new(text::file_name(&item.output)).enabled(free).tooltip(item.output.display().to_string()), move |out| {
            if out.clicked() {
                edits.borrow_mut().push(Edit::Output(id));
            }
        });
    match &item.status {
        Status::Encoding { progress, .. } => row.cell_field(STATUS, Progress::new(*progress).label(words.encoding.clone()), |_| {}),
        Status::Done(report) if report.warnings.is_empty() => row.cell_status(STATUS, CellStatus::new(Tone::Good, words.done.clone())),
        Status::Done(report) => {
            let warnings: Vec<String> = report.warnings.iter().map(|warning| text::warning(env, *warning)).collect();
            row.cell_status(STATUS, CellStatus::new(Tone::Warn, words.done.clone()).tip(warnings.join("\n")))
        }
        Status::Failed { error, .. } => {
            let reason = text::error(env, error);
            row.cell_status(STATUS, CellStatus::new(Tone::Bad, reason.clone()).tip(reason))
        }
        Status::Cancelled { .. } => row.cell(STATUS, words.skipped.clone()).cell_muted(STATUS),
        _ => row.cell(STATUS, words.ready.clone()),
    }
}

fn download_row<'a>(row: ListRow<'a>, env: &Env, words: &AppWords, download: &'a Download, edits: &'a RefCell<Vec<Edit>>) -> ListRow<'a> {
    let what = if download.request.sound_only { &words.sound_only } else { &words.with_picture };
    let row = row.icon(icon("import")).strong(true).cell(PRESET, what.clone()).cell_muted(PRESET);
    let row = match &download.state {
        State::Done(file) => row.cell_field(OUTPUT, Link::new(text::file_name(file)).tooltip(file.display().to_string()), move |out| {
            if out.clicked() {
                edits.borrow_mut().push(Edit::Downloaded(file.clone()));
            }
        }),
        _ => row.cell(OUTPUT, text::file_name(&download.request.folder)).cell_muted(OUTPUT),
    };
    match &download.state {
        State::Reading => row.cell(STATUS, words.page.clone()),
        State::Loading { progress, .. } => row.cell_field(STATUS, Progress::new(*progress).label(words.loading.clone()), |_| {}),
        State::Done(_) => row.cell_status(STATUS, CellStatus::new(Tone::Good, words.done.clone())),
        State::Failed(Error::Cancelled) => row.cell(STATUS, words.skipped.clone()).cell_muted(STATUS),
        State::Failed(error) => {
            let reason = text::download_error(env, error);
            row.cell_status(STATUS, CellStatus::new(Tone::Bad, reason.clone()).tip(reason))
        }
        _ => row.cell(STATUS, words.ready.clone()),
    }
}

fn apply(app: &mut App, edit: Edit) {
    match edit {
        Edit::Format(id, format) => app.choose_format(id, format),
        Edit::Preset(id, name) if name == OPEN_SETTINGS => app.open_export(vec![id]),
        Edit::Preset(id, name) => app.apply_preset(&name, &[QueueRow::Output(id)]),
        Edit::Output(id) => app.output_clicked(id),
        Edit::Downloaded(file) => app.reveal(file),
    }
}
