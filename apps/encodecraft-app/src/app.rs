use crate::commands::AppCommand;
use crate::export_dialog::{self, Export};
use crate::i18n::{I18N, language};
use crate::media_panel::Media;
use crate::menus::Menus;
use crate::prefs::Prefs;
use crate::presets_panel::{Group, PresetRow};
use crate::text;
use crate::words::AppWords;
use crate::workspace::{self, Pane, Panes, Specs};
use craft::behavior::Selection;
use craft::behavior::dock::{PanelState, Permissions, Workspace};
use craft::dialogs::service::{FilePanels, FileService};
use craft::host::{AppInfo, Host, PickId, PickRequest, Wake};
use craft::menu::{CommandRef, LanguageChoice, ThemeChoice};
use craft::platform::open::Intake;
use craft::settings::{LoadReport, Location, SaveStatus, SettingsStore};
use craft::ui::bars::{Bar, BarKind};
use craft::ui::contract::{Bind, BodyCx, CommandSet as _, Entry, Show as _, ShowContainer as _, Tracked};
use craft::ui::dialog::{DialogHost, DialogResult, PromptChoice, StandardPrompt};
use craft::ui::display::Text;
use craft::ui::docking::{DockConfig, DockEvent};
use craft::ui::layout_components::Stack;
use craft::ui::patterns::dock::DockArea;
use craft::ui::patterns::form_dialogs::{DialogFields, HostedParamDialog, Param, ParamDialog, ParamKind};
use craft::ui::popover::DropVeil;
use craft::ui::runtime::commands::{CommandInput, CommandState, CommandStates, resolve};
use craft::ui::runtime::env::{Env, RootEnv, WindowKey};
use craft::ui::runtime::frame::{FrameInput, FrameOutput};
use craft::ui::runtime::open::{OpenRequest, request_open};
use craft::ui::runtime::toast::{self, Toast};
use craft::ui::runtime::windows::{WindowAction, WindowHost};
use craft::ui::shell::app::ShellApp;
use craft::ui::shell::embed::CloseDecision;
use craft::ui::shell::{AppShell, SuiteFollow, Title, TitleBar};
use egui::{Context, Ui, ViewportId};
use encodecraft_core::{OutputFormat, Settings};
use encodecraft_fetch::{Download, DownloadId, Downloads, Program, Request, State, Tools};
use encodecraft_queue::{Action, Folder, Item, ItemId, MEDIA, Preset, Queue, Refused, Snapshot, Status, Watcher};
use raw_window_handle::{DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use web_time::Instant;

/// How often the window shows the progress of a running conversion.
const PROGRESS_EVERY: Duration = Duration::from_millis(200);
const SAVE_PRESET: &str = "encodecraft.savePreset";
const FORMATS: &str = "encodecraft.formats";
const DOWNLOAD: &str = "encodecraft.download";
/// How often the watched folders are looked at.
const WATCH_EVERY: Duration = Duration::from_secs(3);

/// What the app runs on besides its window.
pub struct Services {
    queue: Arc<Queue>,
    downloads: Downloads,
    watcher: Watcher,
    store: SettingsStore<Prefs>,
    /// Whether settings were lost on loading.
    settings_reset: bool,
    ctx: Arc<OnceLock<Context>>,
}

impl Services {
    /// The user's settings and an empty queue.
    pub fn open() -> std::io::Result<Self> {
        let own = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join(crate::APP_ID).join("tools");
        Services::at(Location::Auto, Tools::new(own))
    }

    /// The settings at `location` and an empty queue; downloads run `tools`.
    pub fn at(location: Location, tools: Tools) -> std::io::Result<Self> {
        let (store, report): (_, LoadReport) = SettingsStore::open(location);
        let ctx: Arc<OnceLock<Context>> = Arc::default();
        let shown = Arc::clone(&ctx);
        let wake = move || {
            if let Some(ctx) = shown.get() {
                ctx.request_repaint();
            }
        };
        let queue = Arc::new(Queue::new(wake.clone())?);
        let downloads = Downloads::new(tools, wake)?;
        let watcher = Watcher::new(Arc::clone(&queue), WATCH_EVERY)?;
        let settings_reset = report.broken_moved_to.is_some() || !report.section_errors.is_empty();
        Ok(Services { queue, downloads, watcher, store, settings_reset, ctx })
    }
}

/// A file or folder panel the app waits for.
enum Asked {
    Files,
    Folder,
    Watch,
    /// The place of an item's output.
    Output(ItemId),
}

/// A line of the queue.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum QueueRow {
    /// A source, with its outputs below it.
    Source(PathBuf),
    Output(ItemId),
    Download(DownloadId),
}

impl QueueRow {
    pub(crate) fn source(&self) -> Option<&PathBuf> {
        match self {
            QueueRow::Source(source) => Some(source),
            _ => None,
        }
    }
}

/// What a yes-or-no question is about.
enum Question {
    DeletePreset(String),
    GetTools,
    Quit,
}

/// The window's app.
pub struct App {
    pub(crate) queue: Arc<Queue>,
    pub(crate) downloads: Downloads,
    watcher: Watcher,
    /// The programs for downloads being fetched, and how that went.
    tools_coming: Option<Receiver<encodecraft_fetch::Result<()>>>,
    pub(crate) store: SettingsStore<Prefs>,
    pub(crate) snapshot: Snapshot,
    pub(crate) downloads_shown: Vec<Download>,
    pub(crate) selection: Selection<QueueRow>,
    /// The sources whose outputs are folded away.
    pub(crate) closed: HashSet<PathBuf>,
    pub(crate) media: Media,
    pub(crate) preset_filter: String,
    pub(crate) preset_selection: Selection<PresetRow>,
    pub(crate) closed_groups: HashSet<Group>,
    pub(crate) watch_selection: Selection<PathBuf>,
    /// The export settings while their dialog is open.
    pub(crate) export: Option<Export>,
    specs: Tracked<Specs>,
    /// The panel that fills the window for now.
    maximized: Option<Pane>,
    /// Files to show in the file manager.
    reveal: Vec<PathBuf>,
    host: Arc<Host>,
    panels: FilePanels,
    asked: Option<(PickId, Asked)>,
    follow: Option<SuiteFollow>,
    menus: Menus,
    states: Tracked<CommandStates>,
    /// Commands fired since the last pass; the body runs them, where it can open dialogs.
    fired: Vec<CommandRef>,
    question: Option<Question>,
    /// The window was asked to close while a file is converted.
    close_asked: bool,
    quit: bool,
    notes: Vec<Note>,
}

/// Something to tell the user once.
enum Note {
    SettingsReset,
    SettingsNotSaved(String),
    OutputTaken,
    PresetTaken,
    NoLink,
    ToolsFailed(String),
    Watching(PathBuf),
}

impl App {
    /// The app over `services`, showing the suite's appearance when it has a `follow`.
    pub fn new(ctx: &Context, services: Services, follow: Option<SuiteFollow>) -> Self {
        let Services { queue, downloads, watcher, store, settings_reset, ctx: shown } = services;
        let _ = shown.set(ctx.clone());
        let repaint = ctx.clone();
        let (files, panels) = FileService::new(Wake::new(move || repaint.request_repaint()));
        let repaint = ctx.clone();
        let wake = Wake::new(move || repaint.request_repaint());
        let info = AppInfo { id: crate::APP_ID, name: "EncodeCraft", version: env!("CARGO_PKG_VERSION") };
        let host = Host::builder(info).i18n(Arc::clone(&I18N)).lang(language(&store.get().general.language)).files(Arc::new(files)).build();
        App {
            snapshot: queue.snapshot(),
            downloads_shown: Vec::new(),
            queue,
            downloads,
            watcher,
            tools_coming: None,
            store,
            selection: Selection::default(),
            closed: HashSet::new(),
            media: Media::new(&host, wake),
            preset_filter: String::new(),
            preset_selection: Selection::default(),
            closed_groups: HashSet::new(),
            watch_selection: Selection::default(),
            export: None,
            specs: Tracked::default(),
            maximized: None,
            reveal: Vec::new(),
            host: Arc::new(host),
            panels,
            asked: None,
            follow,
            menus: Menus::default(),
            states: Tracked::default(),
            fired: Vec::new(),
            question: None,
            close_asked: false,
            quit: false,
            notes: if settings_reset { vec![Note::SettingsReset] } else { Vec::new() },
        }
    }

    /// Puts files in the queue with the preset and the folder for new files, and selects them.
    pub fn add(&mut self, files: Vec<PathBuf>) {
        let files: Vec<PathBuf> = files.into_iter().filter(|file| file.is_file()).collect();
        if files.is_empty() {
            return;
        }
        let known: HashSet<ItemId> = self.queue.snapshot().items.iter().map(|item| item.id).collect();
        let prefs = self.store.get();
        self.apply(Action::Add { files, preset: prefs.preset(), folder: prefs.output.folder.clone() });
        let added: Vec<QueueRow> =
            self.snapshot.items.iter().filter(|item| !known.contains(&item.id)).map(|item| QueueRow::Output(item.id)).collect();
        if let Some(first) = added.first().cloned() {
            self.selection = Selection::new(added, Some(first.clone()), Some(first));
        }
    }

    /// Shows the media of `folder` in the media browser.
    pub fn browse(&mut self, folder: PathBuf) {
        self.media.browse(folder);
    }

    /// Selects the item at `index` alone.
    pub fn select(&mut self, index: usize) {
        if let Some(item) = self.snapshot.items.get(index) {
            self.selection = Selection::single(QueueRow::Output(item.id));
        }
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// Runs a command as its menu row does.
    pub fn fire(&mut self, command: AppCommand) {
        self.fired.push(command.into());
    }

    /// Shows the window in the language `code`; empty follows the system.
    pub fn set_language(&mut self, code: &str) {
        self.store.update(|prefs| prefs.general.language = code.to_owned());
        self.host = Arc::new(self.host.with_lang(language(code)));
    }

    pub(crate) fn apply(&mut self, action: Action) {
        // The other refusals are clicks on a row that changed in the same moment.
        if let Err(Refused::OutputTaken) = self.queue.apply(action) {
            self.notes.push(Note::OutputTaken);
        }
        self.refresh();
    }

    fn refresh(&mut self) {
        self.snapshot = self.queue.snapshot();
        self.downloads_shown = self.downloads.snapshot();
        let sources: HashSet<&PathBuf> = self.snapshot.items.iter().map(|item| &item.source).collect();
        self.closed.retain(|source| sources.contains(source));
        let there = |key: &QueueRow| match key {
            QueueRow::Source(source) => sources.contains(source),
            QueueRow::Output(id) => self.snapshot.items.iter().any(|item| item.id == *id),
            QueueRow::Download(id) => self.downloads_shown.iter().any(|download| download.id == *id),
        };
        if !self.selection.items.iter().all(there) {
            let kept: Vec<QueueRow> = self.selection.items.iter().filter(|key| there(key)).cloned().collect();
            let lead = kept.first().cloned();
            self.selection = Selection::new(kept, lead.clone(), lead);
        }
    }

    /// The selected outputs in the queue's order, with every output of a selected source.
    pub(crate) fn selected(&self) -> Vec<Item> {
        let selected = |item: &&Item| {
            self.selection.items.iter().any(|key| match key {
                QueueRow::Source(source) => *source == item.source,
                QueueRow::Output(id) => *id == item.id,
                QueueRow::Download(_) => false,
            })
        };
        self.snapshot.items.iter().filter(selected).cloned().collect()
    }

    fn selected_downloads(&self) -> impl Iterator<Item = &Download> {
        self.downloads_shown.iter().filter(|download| self.selection.contains(&QueueRow::Download(download.id)))
    }

    /// Opens the export settings of these items.
    pub(crate) fn open_export(&mut self, ids: Vec<ItemId>) {
        if let Some(first) = self.snapshot.items.iter().find(|item| ids.contains(&item.id)) {
            self.export = Some(Export::new(ids, first));
        }
    }

    /// Gives an item another format, with the first preset that makes it.
    pub(crate) fn choose_format(&mut self, id: ItemId, format: OutputFormat) {
        let Some(item) = self.snapshot.items.iter().find(|item| item.id == id).filter(|item| item.settings.format != format) else { return };
        let action = match self.preset_for(format) {
            Some(preset) => Action::SetPreset { id, preset },
            None => Action::SetSettings { id, settings: Settings { format, ..item.settings.clone() } },
        };
        self.apply(action);
    }

    /// The first preset that makes `format`.
    pub(crate) fn preset_for(&self, format: OutputFormat) -> Option<Preset> {
        encodecraft_queue::built_in().into_iter().find(|preset| preset.settings.format == format)
    }

    /// The formats on offer; `current` is among them even when it was switched off since.
    pub(crate) fn format_entries(&self, current: Option<OutputFormat>) -> Vec<Entry<OutputFormat>> {
        let prefs = self.store.get();
        let offered = OutputFormat::ALL.into_iter().filter(|format| prefs.offers(*format) || Some(*format) == current);
        offered.map(|format| Entry::new(format, text::format_name(format))).collect()
    }

    /// A click on an output's name: shows the finished file, or asks for another place.
    pub(crate) fn output_clicked(&mut self, id: ItemId) {
        let Some(item) = self.snapshot.items.iter().find(|item| item.id == id) else { return };
        if matches!(item.status, Status::Done(_)) {
            self.reveal.push(item.output.clone());
            return;
        }
        let extension = item.settings.extension();
        let request = PickRequest::save("output")
            .filter(text::format_name(item.settings.format), &[extension])
            .directory(item.output.parent().unwrap_or(&item.output))
            .file_name(text::file_name(&item.output))
            .suggested_extension(extension);
        self.ask(request, Asked::Output(id));
    }

    /// Shows `path` in the file manager.
    pub(crate) fn reveal(&mut self, path: PathBuf) {
        self.reveal.push(path);
    }

    pub(crate) fn preset_named(&self, name: &str) -> Option<Preset> {
        self.store.get().all_presets().into_iter().find(|preset| preset.name == name)
    }

    /// A preset's name as the user reads it: built-in ones are translated.
    pub(crate) fn preset_label(&self, name: &str) -> String {
        if self.store.get().is_own(name) { name.to_owned() } else { I18N.t(self.host.lang(), name).to_string() }
    }

    /// The presets as rows of a select, the user's own under a heading.
    /// `current` is among them even when its format was switched off since.
    pub(crate) fn preset_entries(&self, words: &AppWords, current: &str) -> Vec<Entry<String>> {
        let prefs = self.store.get();
        let mut entries: Vec<Entry<String>> = encodecraft_queue::built_in()
            .into_iter()
            .filter(|preset| prefs.offers(preset.settings.format) || preset.name == current)
            .map(|preset| Entry::new(preset.name.clone(), self.preset_label(&preset.name)))
            .collect();
        if !prefs.presets.own.is_empty() {
            entries.push(Entry::separator());
            entries.push(Entry::heading(words.own_presets.clone()));
            entries.extend(prefs.presets.own.iter().map(|preset| Entry::new(preset.name.clone(), preset.name.clone())));
        }
        entries
    }

    /// The first selected output that is there, converted or downloaded.
    fn selected_file(&self) -> Option<PathBuf> {
        let converted = self.selected().into_iter().filter(|item| matches!(item.status, Status::Done(_))).map(|item| item.output);
        let downloaded = self.selected_downloads().filter_map(|download| match &download.state {
            State::Done(file) => Some(file.clone()),
            _ => None,
        });
        converted.chain(downloaded).next()
    }

    /// Whether something is being converted or downloaded.
    fn is_busy(&self) -> bool {
        self.snapshot.running || self.downloading().is_some()
    }

    pub(crate) fn downloading(&self) -> Option<&Download> {
        self.downloads_shown.iter().find(|download| matches!(download.state, State::Reading | State::Loading { .. }))
    }

    /// Where downloads go: the folder for outputs, or the system's folder for downloads.
    fn download_folder(&self) -> PathBuf {
        match &self.store.get().output.folder {
            Folder::At(folder) => folder.clone(),
            Folder::BesideSource => dirs::download_dir().or_else(dirs::home_dir).unwrap_or_else(std::env::temp_dir),
        }
    }

    /// Downloads what `link` leads to; with `convert`, its files go on to the queue and are converted.
    pub fn download(&mut self, link: &str, sound_only: bool, convert: bool) {
        let prefs = self.store.get();
        let target = convert.then(|| (Arc::clone(&self.queue), prefs.preset(), prefs.output.folder.clone()));
        let request = Request { link: link.to_owned(), sound_only, folder: self.download_folder(), hand_over: convert };
        let added = self.downloads.add(request, move |file| {
            if let Some((queue, preset, folder)) = &target {
                let _ = queue.apply(Action::Add { files: vec![file], preset: preset.clone(), folder: folder.clone() });
                let _ = queue.apply(Action::Start);
            }
        });
        if added.is_err() {
            self.notes.push(Note::NoLink);
        }
        self.refresh();
    }

    /// Converts new files in `folder` by themselves, with the preset for new files.
    pub fn watch(&mut self, folder: PathBuf) {
        self.store.update(|prefs| prefs.watch(folder.clone()));
        self.notes.push(Note::Watching(folder));
    }

    /// Gets the programs that are missing for downloads, on a thread of its own.
    fn get_tools(&mut self, ctx: &Context) {
        let (send, receive) = channel();
        let (tools, ctx) = (self.downloads.tools().clone(), ctx.clone());
        std::thread::spawn(move || {
            let missing: Vec<Program> = tools.missing();
            let _ = send.send(missing.into_iter().try_for_each(|program| tools.install(program)));
            ctx.request_repaint();
        });
        self.tools_coming = Some(receive);
    }

    fn open_download(&self, ui: &Ui, dialogs: &mut DialogHost) {
        let words = Env::of(ui).words::<AppWords>();
        let preset = self.preset_label(&self.store.get().preset().name);
        let what = vec![("video".to_owned(), words.with_picture.clone()), ("sound".to_owned(), words.sound_only.clone())];
        let then = vec![("keep".to_owned(), words.keep.clone()), ("convert".to_owned(), words.convert_with.fill(&[("preset", &preset)]).into())];
        let rows = vec![
            Param::new("link", words.link.clone(), ParamKind::text("")),
            Param::new("what", words.download_what.clone(), ParamKind::choice(what, None)),
            Param::new("then", words.afterwards.clone(), ParamKind::choice(then, None)),
        ];
        let note = words.downloads_go.fill(&[("folder", &text::file_name(&self.download_folder()))]);
        let title = words.download.clone();
        let mut dialog = HostedParamDialog::new(ui.ctx(), DOWNLOAD, DialogFields::new(), move |fields| {
            ParamDialog::new(DOWNLOAD, title.clone(), rows.clone()).values(Bind::bound(fields))
        });
        dialog.set_notes(vec![note.into()]);
        dialogs.open(dialog);
    }

    fn command_states(&self) -> CommandStates {
        let selected = self.selected();
        let items = &self.snapshot.items;
        let on = |enabled| CommandState::new().enabled(enabled);
        let mut states = CommandStates::new();
        let waiting = items.iter().any(|item| matches!(item.status, Status::Ready));
        states.set(AppCommand::Start, on(!self.snapshot.running && waiting));
        states.set(AppCommand::Stop, on(self.snapshot.running));
        states.set(AppCommand::Duplicate, on(!selected.is_empty()));
        states.set(AppCommand::Reveal, on(self.selected_file().is_some()));
        let downloaded = self.downloads_shown.iter().any(|download| matches!(download.state, State::Done(_)));
        states.set(AppCommand::ClearFinished, on(downloaded || items.iter().any(|item| matches!(item.status, Status::Done(_)))));
        states.set(AppCommand::Download, on(self.tools_coming.is_none()));
        states.set(AppCommand::Unwatch, on(!self.watch_selection.items.is_empty()));
        states.set(AppCommand::Remove, on(!self.selection.items.is_empty()));
        states.set(AppCommand::ExportSettings, on(!selected.is_empty()));
        let over = selected.iter().any(|item| item.status.is_over());
        states.set(AppCommand::Reset, on(over || self.selected_downloads().any(|download| matches!(download.state, State::Failed(_)))));
        let ahead = selected.iter().any(|item| !item.status.is_over());
        let loading = self.selected_downloads().any(|download| !matches!(download.state, State::Done(_) | State::Failed(_)));
        states.set(AppCommand::Skip, on(ahead || loading));
        let picked = self.picked_preset();
        states.set(AppCommand::ApplyPreset, on(picked.is_some() && !selected.is_empty()));
        states.set(AppCommand::SavePreset, on(!selected.is_empty()));
        states.set(AppCommand::DeletePreset, on(picked.is_some_and(|name| self.store.get().is_own(name))));
        states.set(AppCommand::BesideSource, on(self.store.get().output.folder != Folder::BesideSource));
        for (command, pane) in AppCommand::PANES {
            states.set(command, CommandState::new().checked(self.shows(pane)));
        }
        states
    }

    /// The preset picked in the preset browser.
    fn picked_preset(&self) -> Option<&str> {
        self.preset_selection.items.iter().find_map(|key| match key {
            PresetRow::Preset(name) => Some(name.as_str()),
            PresetRow::Group(_) => None,
        })
    }

    fn workspace(&self) -> Workspace<Pane> {
        self.store.get().window.workspace.clone().unwrap_or_else(workspace::standard)
    }

    /// Whether a panel is in the window, in front or behind another one.
    pub(crate) fn shows(&self, pane: Pane) -> bool {
        self.workspace().layout().panel_state(&pane) != PanelState::Hidden
    }

    /// Runs what was fired since the last pass.
    fn run_fired(&mut self, ui: &Ui, dialogs: &mut DialogHost) {
        for command in std::mem::take(&mut self.fired) {
            if let Some(command) = AppCommand::from_ref(&command) {
                self.run(ui, dialogs, command);
            } else if let Some(choice) = LanguageChoice::from_command(&command) {
                match choice {
                    LanguageChoice::Code(code) => self.set_language(&code),
                    _ => self.set_language(""),
                }
            } else if let Some(choice) = ThemeChoice::from_command(&command)
                && let Some(follow) = &mut self.follow
            {
                match choice {
                    ThemeChoice::Import => follow.run(craft::theme_store::AppearanceAction::Import),
                    choice => {
                        if let Some(change) = choice.change(follow.selection()) {
                            follow.choose(change);
                        }
                    }
                }
            }
        }
    }

    fn run(&mut self, ui: &Ui, dialogs: &mut DialogHost, command: AppCommand) {
        let words = Env::of(ui).words::<AppWords>();
        let selected = self.selected();
        match command {
            AppCommand::AddFiles => {
                self.ask(PickRequest::open_many("source").title(title(ui, command)).filter(words.media.as_str(), MEDIA), Asked::Files);
            }
            AppCommand::ChooseFolder => {
                self.ask(PickRequest::folder("output-folder").title(title(ui, command)), Asked::Folder);
            }
            AppCommand::BesideSource => {
                self.store.update(|prefs| prefs.output.folder = Folder::BesideSource);
            }
            AppCommand::Start => self.apply(Action::Start),
            AppCommand::Stop => self.apply(Action::Stop),
            AppCommand::Duplicate => {
                for item in selected {
                    self.apply(Action::Duplicate(item.id));
                }
            }
            AppCommand::Reveal => {
                self.reveal.extend(self.selected_file());
            }
            AppCommand::ClearFinished => {
                self.downloads.clear_finished();
                self.apply(Action::ClearFinished);
            }
            AppCommand::Download if self.downloads.tools().missing().is_empty() => self.open_download(ui, dialogs),
            AppCommand::Download => {
                dialogs.open(
                    StandardPrompt::custom(words.tools_missing.clone())
                        .paragraph(words.tools_offer.clone())
                        .button(PromptChoice::Proceed, words.tools_get.clone())
                        .button(PromptChoice::Cancel, I18N.t(self.host.lang(), "Cancel").to_string()),
                );
                self.question = Some(Question::GetTools);
            }
            AppCommand::Watch => self.ask(PickRequest::folder("watched-folder").title(title(ui, command)), Asked::Watch),
            AppCommand::Unwatch => {
                let gone = std::mem::take(&mut self.watch_selection).items;
                self.store.update(|prefs| prefs.watch.folders.retain(|entry| !gone.contains(&entry.folder)));
            }
            AppCommand::Remove => {
                for download in self.selected_downloads().map(|download| download.id).collect::<Vec<_>>() {
                    self.downloads.remove(download);
                }
                for item in selected {
                    self.apply(Action::Remove(item.id));
                }
                self.refresh();
            }
            AppCommand::ExportSettings => self.open_export(selected.iter().map(|item| item.id).collect()),
            AppCommand::Reset => {
                let failed = self.selected_downloads().filter(|download| matches!(download.state, State::Failed(_)));
                for download in failed.map(|download| download.id).collect::<Vec<_>>() {
                    self.downloads.retry(download);
                }
                for item in selected.iter().filter(|item| item.status.is_over()) {
                    self.apply(Action::Retry(item.id));
                }
            }
            AppCommand::Skip => {
                for download in self.selected_downloads().map(|download| download.id).collect::<Vec<_>>() {
                    self.downloads.cancel(download);
                }
                for item in selected.iter().filter(|item| !item.status.is_over()) {
                    self.apply(Action::Cancel(item.id));
                }
            }
            AppCommand::ApplyPreset => {
                if let Some(name) = self.picked_preset().map(str::to_owned) {
                    self.choose_preset(&name);
                }
            }
            AppCommand::ResetWorkspace => {
                self.maximized = None;
                self.store.update(|prefs| prefs.window.workspace = None);
            }
            AppCommand::ShowMedia | AppCommand::ShowPresets | AppCommand::ShowQueue | AppCommand::ShowWatch | AppCommand::ShowEncoding => {
                if let Some((_, pane)) = AppCommand::PANES.into_iter().find(|(known, _)| *known == command) {
                    let show = !self.shows(pane);
                    self.maximized = None;
                    let mut workspace = self.workspace();
                    let _ = workspace.set_visible(pane, show, None, false, |_| Permissions::ALL);
                    self.store.update(|prefs| prefs.window.workspace = Some(workspace.clone()));
                }
            }
            AppCommand::SavePreset => {
                let name = selected.first().and_then(|item| item.preset.clone()).filter(|name| self.store.get().is_own(name)).unwrap_or_default();
                let (title, label) = (words.save_preset.clone(), words.preset_name.clone());
                dialogs.open(HostedParamDialog::new(ui.ctx(), SAVE_PRESET, DialogFields::new(), move |fields| {
                    let name = Param::new("name", label.clone(), ParamKind::text(name.clone()));
                    ParamDialog::new(SAVE_PRESET, title.clone(), vec![name]).values(Bind::bound(fields))
                }));
            }
            AppCommand::Settings => {
                let prefs = self.store.get();
                let mut rows = Vec::new();
                for (heading, video) in [(&words.more_video, true), (&words.more_sound, false)] {
                    rows.push(Param::section(heading.clone()));
                    let formats = OutputFormat::ALL.into_iter().filter(|format| !format.is_common() && format.has_video() == video);
                    rows.extend(
                        formats
                            .map(|format| (format, prefs.offers(format)))
                            .map(|(format, on)| Param::new(format_key(format), text::format_name(format), ParamKind::bool(on))),
                    );
                }
                let title = words.settings.clone();
                dialogs.open(HostedParamDialog::new(ui.ctx(), FORMATS, DialogFields::new(), move |fields| {
                    ParamDialog::new(FORMATS, title.clone(), rows.clone()).values(Bind::bound(fields))
                }));
            }
            AppCommand::DeletePreset => {
                let name = self.picked_preset().filter(|name| self.store.get().is_own(name)).map(str::to_owned);
                if let Some(name) = name {
                    dialogs.open(
                        StandardPrompt::custom(words.delete_preset.fill(&[("name", &name)]))
                            .button(PromptChoice::Proceed, words.delete.clone())
                            .button(PromptChoice::Cancel, I18N.t(self.host.lang(), "Cancel").to_string()),
                    );
                    self.question = Some(Question::DeletePreset(name));
                }
            }
        }
    }

    fn ask(&mut self, request: PickRequest, what: Asked) {
        if self.asked.is_none() {
            self.asked = Some((self.host.files().pick(request), what));
        }
    }

    fn take_answers(&mut self, ui: &Ui, dialogs: &mut DialogHost) {
        if let Some(result) = self.tools_coming.as_ref().and_then(|coming| coming.try_recv().ok()) {
            self.tools_coming = None;
            match result {
                Ok(()) => self.open_download(ui, dialogs),
                Err(error) => self.notes.push(Note::ToolsFailed(error.to_string())),
            }
        }
        if let Some((id, what)) = self.asked.take() {
            match (self.host.files().take_answer(id), what) {
                (None, what) => self.asked = Some((id, what)),
                (Some(picked), Asked::Files) => self.add(picked.paths()),
                (Some(picked), Asked::Folder) => {
                    if let Some(folder) = picked.first_path() {
                        self.save_to(folder);
                    }
                }
                (Some(picked), Asked::Watch) => {
                    if let Some(folder) = picked.first_path() {
                        self.watch(folder);
                    }
                }
                (Some(picked), Asked::Output(id)) => {
                    // The panel asked before it answered a file that is there.
                    if let Some(output) = picked.first_path() {
                        self.apply(Action::SetOutput { id, output, overwrite: true });
                    }
                }
            }
        }
        if let Some((DialogResult::Ok(result), key)) = dialogs.take_keyed::<HostedParamDialog>() {
            let text = |key: &str| result.fields.text(key).unwrap_or_default().trim().to_owned();
            if key.as_deref() == Some(DOWNLOAD) {
                self.download(&text("link"), text("what") == "sound", text("then") == "convert");
            } else if key.as_deref() == Some(FORMATS) {
                let extra = OutputFormat::ALL.into_iter().filter(|format| result.fields.bool(&format_key(*format)) == Some(true)).collect();
                self.offer(extra);
            } else {
                self.save_preset(text("name"));
            }
        }
        if let Some(result) = dialogs.take::<StandardPrompt>() {
            let proceed = result.ok().is_some_and(|answer| answer.choice == PromptChoice::Proceed);
            match self.question.take().filter(|_| proceed) {
                Some(Question::DeletePreset(name)) => self.delete_preset(&name),
                Some(Question::GetTools) => self.get_tools(ui.ctx()),
                Some(Question::Quit) => self.quit = true,
                None => {}
            }
        }
    }

    /// The formats on offer besides the common ones.
    pub fn extra_formats(&self) -> Vec<OutputFormat> {
        self.store.get().formats.extra.clone()
    }

    /// Offers these formats besides the common ones.
    pub fn offer(&mut self, extra: Vec<OutputFormat>) {
        self.store.update(|prefs| prefs.formats.extra = extra);
    }

    /// Keeps the first selected item's settings as the preset `name`.
    pub fn save_preset(&mut self, name: String) {
        let Some(item) = self.selected().into_iter().next() else { return };
        let preset = Preset { name, settings: item.settings.clone() };
        let mut saved = false;
        self.store.update(|prefs| saved = prefs.save_preset(preset.clone()));
        if saved {
            if !item.status.is_encoding() && !matches!(item.status, Status::Done(_)) {
                self.apply(Action::SetPreset { id: item.id, preset });
            }
        } else if !preset.name.is_empty() {
            self.notes.push(Note::PresetTaken);
        }
    }

    /// Gives new files, downloads and watched folders the preset `name`.
    pub fn choose_new_preset(&mut self, name: &str) {
        self.store.update(|prefs| prefs.output.preset = name.to_owned());
    }

    /// Puts new outputs in `folder`.
    pub fn save_to(&mut self, folder: PathBuf) {
        self.store.update(|prefs| prefs.output.folder = Folder::At(folder));
    }

    /// Gives every selected output the preset `name`, and every selected source another output with it.
    pub fn choose_preset(&mut self, name: &str) {
        let rows: Vec<QueueRow> = self.selection.items.to_vec();
        self.apply_preset(name, &rows);
    }

    /// Gives outputs the preset `name`, and sources another output with it. New files get it from now on, too.
    pub(crate) fn apply_preset(&mut self, name: &str, rows: &[QueueRow]) {
        let Some(preset) = self.preset_named(name) else { return };
        for row in rows {
            match row {
                QueueRow::Output(id) => self.apply(Action::SetPreset { id: *id, preset: preset.clone() }),
                QueueRow::Source(source) => {
                    let folder = self.store.get().output.folder.clone();
                    self.apply(Action::Add { files: vec![source.clone()], preset: preset.clone(), folder });
                }
                QueueRow::Download(_) => {}
            }
        }
        self.choose_new_preset(name);
    }

    fn delete_preset(&mut self, name: &str) {
        self.store.update(|prefs| prefs.presets.own.retain(|preset| preset.name != name));
        self.preset_selection = Selection::default();
    }

    fn tell(&mut self, ui: &Ui) {
        let words = Env::of(ui).words::<AppWords>();
        for note in self.notes.drain(..) {
            let text = match note {
                Note::SettingsReset => words.settings_reset.as_str().to_owned(),
                Note::SettingsNotSaved(error) => words.settings_kept.fill(&[("error", &error)]),
                Note::OutputTaken => words.output_taken.as_str().to_owned(),
                Note::PresetTaken => words.preset_taken.as_str().to_owned(),
                Note::NoLink => words.no_link.as_str().to_owned(),
                Note::ToolsFailed(error) => words.tools_failed.fill(&[("error", &error)]),
                Note::Watching(folder) => words.watch_added.fill(&[("name", &text::file_name(&folder))]),
            };
            toast::post(ui.ctx(), &WindowKey::main(), Toast::new(text));
        }
    }
}

/// The files a request to open names.
fn paths(request: Intake) -> Vec<PathBuf> {
    match request {
        Intake::Open(paths) | Intake::OpenFor { paths, .. } => paths,
        Intake::Dropped { files } => files.into_iter().filter_map(|file| file.path).collect(),
        _ => Vec::new(),
    }
}

/// The name of a format's check box in the settings.
fn format_key(format: OutputFormat) -> String {
    format!("format.{format:?}")
}

/// A command's name as the title of the panel it opens.
fn title(ui: &Ui, command: AppCommand) -> String {
    resolve(ui.ctx(), command).label.trim_end_matches('…').to_owned()
}

/// The file panels stand on their own instead of hanging from the window.
enum NoWindow {}

impl HasWindowHandle for NoWindow {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        match *self {}
    }
}

impl HasDisplayHandle for NoWindow {
    fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
        match *self {}
    }
}

impl ShellApp for App {
    fn frame_input(&mut self) -> FrameInput {
        self.refresh();
        self.watcher.set(self.store.get().watched(), self.store.get().watch.auto);
        let states = self.command_states();
        if *self.states != states {
            self.states = Tracked::new(states);
        }
        // The suite's own look; `follow` puts the user's choice over it.
        let look = crate::defaults();
        let root = RootEnv::new().theme(look.theme.dark).mode(look.mode).density(look.size).set(look.set);
        FrameInput::new(root).host(Arc::clone(&self.host)).commands(CommandInput::new().states(&self.states))
    }

    fn output(&mut self, output: FrameOutput) {
        self.fired.extend(output.fired.into_iter().map(|fired| fired.command));
    }

    fn logic(&mut self, ctx: &Context) {
        self.fired.extend(self.menus.native_clicks(ctx));
    }

    fn tick(&mut self, now: Instant) -> Option<Instant> {
        let tick = self.store.tick(now);
        if let SaveStatus::Failed(error) = tick.status {
            self.notes.push(Note::SettingsNotSaved(error.to_string()));
        }
        let progress = self.is_busy().then(|| now + PROGRESS_EVERY);
        [tick.next_deadline, progress].into_iter().flatten().min()
    }

    fn close_requested(&mut self) -> CloseDecision {
        if self.is_busy() && !self.quit {
            self.close_asked = true;
            return CloseDecision::Hold;
        }
        if let Err(error) = self.store.flush() {
            log::warn!("the settings could not be saved: {error}");
        }
        CloseDecision::Close
    }

    fn suite_follow(&mut self) -> Option<&mut SuiteFollow> {
        self.follow.as_mut()
    }

    fn opened(&mut self, ctx: &Context, requests: Vec<Intake>) {
        if requests.iter().any(|request| matches!(request, Intake::Quit)) {
            let _ = WindowHost::of(ctx).act(ViewportId::ROOT, WindowAction::Close);
        }
        self.add(requests.into_iter().flat_map(paths).collect());
    }

    fn ui(&mut self, ui: &mut Ui) {
        self.menus.update(ui, &self.host, &self.store.get().general.language, self.follow.as_ref(), &self.states);
        AppShell::new(WindowKey::main())
            .title_bar_if(true, |_| None, |ui, _, app: &mut App| title_bar(ui, app))
            .status(true, |_| None, |ui, _, app: &mut App| status_bar(ui, app))
            .body_label("EncodeCraft")
            .body(body)
            .show(ui, self);
        if std::mem::take(&mut self.quit) {
            // The question is answered: the conversion ends with the window.
            let _ = self.queue.apply(Action::Stop);
            self.refresh();
            self.snapshot.running = false;
            for download in std::mem::take(&mut self.downloads_shown) {
                self.downloads.cancel(download.id);
            }
            let _ = WindowHost::of(ui.ctx()).act(ViewportId::ROOT, WindowAction::Close);
        }
        for path in self.reveal.drain(..) {
            request_open(ui.ctx(), OpenRequest::Reveal(path));
        }
        self.tell(ui);
    }
}

fn title_bar(ui: &mut Ui, app: &mut App) {
    TitleBar::new().show_titled(ui, Title::new("EncodeCraft"), |ui, _| app.menus.show(ui), |_, _| {});
}

fn status_bar(ui: &mut Ui, app: &mut App) {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    let items = &app.snapshot.items;
    let count = |holds: fn(&Status) -> bool| items.iter().filter(|item| holds(&item.status)).count() as u64;
    let waiting = count(|status| matches!(status, Status::Ready));
    let failed = count(|status| matches!(status, Status::Failed { .. }));
    let mut parts = Vec::new();
    if let Some(item) = items.iter().find(|item| item.status.is_encoding()) {
        parts.push(words.converting.fill(&[("name", &text::file_name(&item.source))]));
    }
    if let Some(download) = app.downloading() {
        parts.push(words.downloading.fill(&[("name", &download.title)]));
    }
    if app.tools_coming.is_some() {
        parts.push(words.tools_coming.as_str().to_owned());
    }
    if waiting > 0 {
        parts.push(words.waiting.text(waiting, &env.format().integer(waiting)));
    } else if !items.is_empty() && !app.snapshot.running {
        parts.push(words.finished.as_str().to_owned());
    }
    if failed > 0 {
        parts.push(words.failures.text(failed, &env.format().integer(failed)));
    }
    let watched = app.store.get().watch.folders.len() as u64;
    if watched > 0 {
        parts.push(words.watching.text(watched, &env.format().integer(watched)));
    }
    let _ = Bar::new("Status", BarKind::Status).show(ui, |ui, _| {
        Text::new(parts.join("   ")).show(ui);
    });
}

/// The panels as the user arranged them, and the export settings over them.
fn body(ui: &mut Ui, cx: &mut BodyCx<'_>, app: &mut App) {
    if let Some(host) = craft::ui::shell::ShellDialogsCx::dialogs(cx) {
        host.with(|dialogs| {
            app.run_fired(ui, dialogs);
            app.panels.pump_with(dialogs, None::<&NoWindow>);
            app.take_answers(ui, dialogs);
            if std::mem::take(&mut app.close_asked) {
                let words = Env::of(ui).words::<AppWords>();
                app.question = Some(Question::Quit);
                dialogs.open(
                    StandardPrompt::custom(words.quit_running.clone())
                        .paragraph(words.quit_lost.clone())
                        .button(PromptChoice::Proceed, words.quit.clone())
                        .button(PromptChoice::Cancel, words.keep_converting.clone()),
                );
            }
        });
    }
    let words = Env::of(ui).words::<AppWords>();
    let dropped = DropVeil::new(words.drop.clone())
        .show_with_files(ui, |ui, files| {
            Stack::new().fill().show(ui, |ui, _| panels(ui, app));
            files.map(|files| files.files.iter().filter_map(|file| file.path.clone()).collect::<Vec<_>>())
        })
        .inner;
    if let Some(files) = dropped.flatten() {
        app.add(files);
    }
    export_dialog::show(ui, app);
}

fn panels(ui: &mut Ui, app: &mut App) {
    Specs::update(&mut app.specs, &Env::of(ui).words::<AppWords>());
    let (before, specs, maximized) = (app.workspace(), app.specs.clone(), app.maximized);
    let mut arranged = Arc::new(before.clone());
    let mut panes = Panes(app);
    let mut dock = DockArea::new("EncodeCraft", Bind::bound(&mut arranged), &specs, &mut panes, DockConfig::default());
    if let Some(pane) = maximized {
        dock = dock.maximized(pane);
    }
    for event in dock.show(ui).events {
        if let DockEvent::ToggleMaximize { panel, .. } = event {
            app.maximized = if app.maximized == Some(panel) { None } else { Some(panel) };
        }
    }
    if *arranged != before {
        let arranged = Arc::unwrap_or_clone(arranged);
        app.store.update(|prefs| prefs.window.workspace = Some(arranged.clone()));
    }
}
