use crate::app::{App, row};
use crate::commands::AppCommand;
use crate::text;
use crate::words::AppWords;
use craft::behavior::{EditEvent, Mixed};
use craft::timeline::ui::{RenderItemId, RenderQueueEvent, RenderQueueItem, RenderQueueList, RenderQueueWords, RenderStatus};
use craft::ui::contract::{Bind, Pad, ShowContainer as _};
use craft::ui::layout_components::Stack;
use craft::ui::runtime::env::{Env, WordSet as _, WordsOverride, with_env};
use egui::Ui;
use encodecraft_queue::{Action, Item, ItemId, Status};

pub fn show(ui: &mut Ui, app: &mut App) {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    let items: Vec<RenderQueueItem> = app.snapshot.items.iter().map(|item| shown(&env, app, &words, item)).collect();
    let mut queue_words = (*env.words::<RenderQueueWords>()).clone();
    queue_words.empty = words.empty.clone();
    let empty = queue_words.rows();
    let mut events = Vec::new();
    Stack::new().pad(Pad::Regular).fill().show(ui, |ui, _| {
        with_env(
            ui,
            |overrides| overrides.words = Some(WordsOverride::Overlay(empty.clone())),
            |ui| {
                events = RenderQueueList::new(words.queue.clone(), &items, Bind::bound(&mut app.selection))
                    .running(app.snapshot.running)
                    .automation_key("queue")
                    .show(ui)
                    .events;
            },
        );
    });
    for event in events {
        let id = |key: RenderItemId| app.snapshot.items.iter().map(|item| item.id).find(|id| row(*id) == key);
        let action = match event {
            RenderQueueEvent::Reorder(
                EditEvent::Set { before: Mixed::Same(_), after, .. } | EditEvent::Commit { before: Mixed::Same(_), after, .. },
            ) => {
                let ids: Vec<ItemId> = after.keys.iter().filter_map(|key| id(*key)).collect();
                Some(Action::Move { ids, to: after.to })
            }
            RenderQueueEvent::Cancel(key) => id(key).map(Action::Cancel),
            RenderQueueEvent::Retry(key) => id(key).map(Action::Retry),
            RenderQueueEvent::Remove(key) => id(key).map(Action::Remove),
            RenderQueueEvent::Start => Some(Action::Start),
            RenderQueueEvent::Stop => Some(Action::Stop),
            RenderQueueEvent::ClearFinished => Some(Action::ClearFinished),
            RenderQueueEvent::Reveal(_) => {
                app.fire(AppCommand::Reveal);
                None
            }
            _ => None,
        };
        if let Some(action) = action {
            app.apply(action);
        }
    }
}

fn shown(env: &Env, app: &App, words: &AppWords, item: &Item) -> RenderQueueItem {
    let status = match &item.status {
        Status::Encoding { progress, remaining } => RenderStatus::encoding(*progress, *remaining),
        Status::Done(_) => RenderStatus::Done,
        Status::Failed { error, reached } => RenderStatus::failed(text::error(env, error), Some(*reached)),
        Status::Cancelled { reached } => RenderStatus::cancelled(Some(*reached)),
        _ => RenderStatus::Ready,
    };
    let preset = match &item.preset {
        Some(name) => app.preset_label(name),
        None => format!("{}, {}", words.custom.as_str(), text::format_name(item.settings.format)),
    };
    RenderQueueItem::new(row(item.id), text::file_name(&item.source), text::file_name(&item.output), preset, status)
}
