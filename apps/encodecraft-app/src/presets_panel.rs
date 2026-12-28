use crate::app::App;
use crate::commands::AppCommand;
use crate::queue_panel::icon;
use crate::rows::{Row as Line, Rows};
use crate::text;
use crate::words::AppWords;
use craft::behavior::{ColumnKey, ColumnWidth};
use craft::ui::buttons::{Button, IconButton};
use craft::ui::contract::{
    Bind, CollectionEvent, ColumnSpec, DragPayload, ListDrag, Props as _, RowAlign, SelectMode, Show as _, ShowCollection as _, ShowContainer as _,
    Sizing,
};
use craft::ui::layout_components::{Row, Stack};
use craft::ui::list::ListRow;
use craft::ui::runtime::env::Env;
use craft::ui::table::Table;
use craft::ui::text::TextField;
use egui::Ui;

const NAME: ColumnKey = ColumnKey::new("name");
const FORMAT: ColumnKey = ColumnKey::new("format");
const SIZE: ColumnKey = ColumnKey::new("size");

/// The headings the presets stand under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Own,
    Video,
    Sound,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PresetRow {
    Group(Group),
    Preset(String),
}

/// A preset on its way to a file in the queue.
#[derive(Clone, Debug, PartialEq)]
pub struct PresetDrag(pub String);

pub fn show(ui: &mut Ui, app: &mut App) {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    let mut filter = app.preset_filter.clone();
    Stack::new().fill().show(ui, |ui, _| {
        TextField::search(words.search_presets.clone(), Bind::bound(&mut filter)).sizing(Sizing::FillWidth).show(ui);
        Row::new().fill_width().align(RowAlign::SpaceBetween).show(ui, |ui, _| {
            Row::new().show(ui, |ui, _| {
                IconButton::command(icon("plus"), AppCommand::SavePreset).show(ui);
                IconButton::command(icon("trash"), AppCommand::DeletePreset).show(ui);
            });
            Button::command(AppCommand::ApplyPreset).show(ui);
        });
        table(ui, app, &env, &words);
    });
    app.preset_filter = filter;
}

fn table(ui: &mut Ui, app: &mut App, env: &Env, words: &AppWords) {
    let wanted = app.preset_filter.trim().to_lowercase();
    let prefs = app.store.get();
    let presets = prefs.all_presets();
    let mut lines = Vec::new();
    for (group, name) in [(Group::Own, &words.own_presets), (Group::Video, &words.video_presets), (Group::Sound, &words.sound_presets)] {
        let members = presets.iter().filter(|preset| match group {
            Group::Own => prefs.is_own(&preset.name),
            _ => !prefs.is_own(&preset.name) && prefs.offers(preset.settings.format) && preset.settings.format.has_video() == (group == Group::Video),
        });
        let named = members.map(|preset| (preset, app.preset_label(&preset.name)));
        let found: Vec<_> = named
            .filter(|(preset, label)| {
                label.to_lowercase().contains(&wanted) || text::format_name(preset.settings.format).to_lowercase().contains(&wanted)
            })
            .collect();
        if found.is_empty() {
            continue;
        }
        // A search shows what it found, also in a group that is closed.
        let open = !wanted.is_empty() || !app.closed_groups.contains(&group);
        lines.push(Line { key: PresetRow::Group(group), text: name.as_str().to_owned(), depth: 0, open: Some(open), heading: false });
        if open {
            lines.extend(found.into_iter().map(|(preset, label)| Line {
                key: PresetRow::Preset(preset.name.clone()),
                text: label,
                depth: 1,
                open: None,
                heading: false,
            }));
        }
    }
    let rows = Rows(lines);
    let columns = vec![
        ColumnSpec::new(NAME, words.preset_name_column.clone(), ColumnWidth::fill(1.8)).resizable(),
        ColumnSpec::new(FORMAT, words.format.clone(), ColumnWidth::fill(1.0)).resizable(),
        ColumnSpec::new(SIZE, words.frame_size.clone(), ColumnWidth::fill(1.15)).resizable(),
    ];
    let mut selection = app.preset_selection.clone();
    let shown = Table::new(words.preset_browser.clone(), columns)
        .tree(true)
        .select(SelectMode::Single)
        .empty(words.no_presets.clone())
        .selection(Bind::bound(&mut selection))
        .carry(DragPayload::new(|drag: &ListDrag<PresetRow>| match &drag.grabbed {
            PresetRow::Preset(name) => Some(PresetDrag(name.clone())),
            PresetRow::Group(_) => None,
        }))
        .show_items(ui, &rows, &mut |key, icx| {
            let Some(line) = rows.0.iter().find(|line| line.key == *key) else { return ListRow::spacer() };
            let row = ListRow::new(line.text.clone()).cells(icx.cells()).depth(line.depth);
            let name = match key {
                PresetRow::Group(_) => return row.group(line.open == Some(true)).strong(true),
                PresetRow::Preset(name) => name,
            };
            let Some(preset) = presets.iter().find(|preset| preset.name == *name) else { return row };
            let size = match preset.settings.max_size {
                _ if !preset.settings.format.has_video() => "–".to_owned(),
                Some((w, h)) => format!("{w} × {h}"),
                None => words.like_source.as_str().to_owned(),
            };
            let row = row.cell(FORMAT, text::format_name(preset.settings.format)).cell(SIZE, size).cell_muted(FORMAT).cell_muted(SIZE);
            row.cell_tip(NAME, text::settings(env, &preset.settings))
        });
    app.preset_selection = selection;
    for event in shown.events {
        match event {
            CollectionEvent::Open(change) => {
                let groups = if change.all { vec![Group::Own, Group::Video, Group::Sound] } else { rows_group(&change.key).into_iter().collect() };
                for group in groups {
                    if change.open {
                        app.closed_groups.remove(&group)
                    } else {
                        app.closed_groups.insert(group)
                    };
                }
            }
            CollectionEvent::Activate(PresetRow::Preset(_)) => app.fire(AppCommand::ApplyPreset),
            _ => {}
        }
    }
}

fn rows_group(key: &PresetRow) -> Option<Group> {
    match key {
        PresetRow::Group(group) => Some(*group),
        PresetRow::Preset(_) => None,
    }
}
