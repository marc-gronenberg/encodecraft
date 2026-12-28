use crate::app::App;
use crate::queue_panel::media_icon;
use crate::text;
use crate::words::AppWords;
use craft::behavior::{Selection, keyed};
use craft::browse::places::{Entries, FolderCache, PlaceGroupKind, Places, PlacesInput, SystemDirectories};
use craft::browse::ui::places::{PlacesEvent, PlacesTree};
use craft::host::{Host, Wake};
use craft::ui::contract::{Bind, CollectionEvent, DragPayload, ListDrag, Props as _, Show as _, ShowCollection as _, ShowContainer as _};
use craft::ui::display::{Shade, Text};
use craft::ui::layout_components::Stack;
use craft::ui::list::{List, ListRow};
use craft::ui::runtime::env::Env;
use egui::{Rect, Ui, pos2};
use encodecraft_queue::is_media;
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

/// The most entries of a folder that are looked at.
const MOST: usize = 5000;
/// The share of the panel the folders take.
const FOLDERS_SHARE: f32 = 0.55;

/// The folders of this computer and the media in the one that was picked. A folder is read only once it is opened or
/// picked, as the system asks the user for some of them.
pub struct Media {
    cache: FolderCache,
    folder: Option<PathBuf>,
    selection: Selection<PathBuf>,
}

/// Media files on their way to the queue.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaDrag(pub Vec<PathBuf>);

impl Media {
    pub fn new(host: &Host, wake: Wake) -> Self {
        let cache = FolderCache::new(Arc::new(SystemDirectories), Arc::clone(host.jobs_shared()), wake);
        Media { cache, folder: None, selection: Selection::default() }
    }

    pub fn browse(&mut self, folder: PathBuf) {
        self.folder = Some(folder);
        self.selection = Selection::default();
    }
}

pub fn show(ui: &mut Ui, app: &mut App) {
    let words = Env::of(ui).words::<AppWords>();
    let mut settings = app.store.get().places.clone();
    settings.session_root = app.media.folder.clone();
    let mut events = Vec::new();
    let mut picked = Vec::new();
    Stack::new().fill().show(ui, |ui, _| {
        let room = ui.max_rect();
        let middle = room.top() + room.height() * FOLDERS_SHARE;
        let gap = Env::of(ui).tokens.size.control.md * 0.5;
        let media = &mut app.media;
        // The files come first: showing the folders ends the pass of their common cache.
        let found = media.folder.clone().map(|folder| match media.cache.entries(&folder, MOST) {
            Entries::Loading => Err(words.reading_folder.clone()),
            Entries::Failed(_) => Err(words.folder_closed.clone()),
            Entries::Ready { entries, .. } => {
                Ok(entries.iter().filter(|entry| !entry.folder && is_media(&entry.path)).map(|entry| entry.path.clone()).collect::<Vec<_>>())
            }
        });
        Stack::new().id_salt("folders").fill().show_at(ui, Rect::from_min_max(room.min, pos2(room.right(), middle)), |ui, _| {
            let unlisted = media.folder.as_ref().and_then(|folder| media.cache.unlisted(folder)).map(<[PathBuf]>::to_vec).unwrap_or_default();
            let roots = media.cache.roots().cloned().unwrap_or_default();
            let places = Places::resolve(&PlacesInput {
                standard: &roots.standard,
                volumes: &roots.volumes,
                settings: &settings,
                browsing: media.folder.as_deref(),
                unlisted: &unlisted,
                groups: &[PlaceGroupKind::Places, PlaceGroupKind::Volumes],
            });
            let mut tree = PlacesTree::new(words.folders.clone(), &places, &mut media.cache);
            if let Some(folder) = &media.folder {
                tree = tree.current(folder.as_path());
            }
            events = tree.show(ui).events;
        });
        Stack::new().id_salt("files").fill().show_at(ui, Rect::from_min_max(pos2(room.left(), middle + gap), room.max), |ui, _| {
            let files = match &found {
                Some(Ok(files)) => files,
                other => {
                    let note = other.as_ref().and_then(|found| found.as_ref().err()).unwrap_or(&words.choose_folder);
                    Text::new(note.clone()).shade(Shade::Muted).show(ui);
                    return;
                }
            };
            let source = keyed(files, PathBuf::clone).with_text(|file| Cow::Owned(text::file_name(file)));
            let shown = List::new(words.files.clone())
                .empty(words.no_media.clone())
                .selection(Bind::bound(&mut media.selection))
                .carry(DragPayload::new(|drag: &ListDrag<PathBuf>| Some(MediaDrag(drag.keys.clone()))))
                .show_items(ui, &source, &mut |file, _| ListRow::new(text::file_name(file)).icon(media_icon(file)));
            picked.extend(shown.events.into_iter().filter_map(|event| match event {
                CollectionEvent::Activate(file) => Some(file),
                _ => None,
            }));
        });
    });
    for event in events {
        match event {
            PlacesEvent::Open(folder) => app.media.browse(folder),
            PlacesEvent::Reveal(folder) => app.reveal(folder),
            event => {
                app.store.update(|prefs| {
                    prefs.places.apply(&event);
                });
            }
        }
    }
    if !picked.is_empty() {
        app.add(picked);
    }
}
