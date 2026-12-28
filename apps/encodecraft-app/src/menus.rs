use crate::commands::AppCommand;
use crate::i18n::I18N;
use crate::words::AppWords;
use craft::host::Host;
use craft::menu::{
    CommandRef, Gate, Item, ItemRole, LanguageChoice, LanguageLabels, LanguageMenu, LayoutOptions, Menu, MenuBar, MenuBarUi, MenuRole, NativeMenu,
    Node, Target, ThemeChoice, ThemeLabels, ThemeMenu,
};
use craft::ui::contract::Tracked;
use craft::ui::runtime::commands::{CommandStates, holder, resolve};
use craft::ui::runtime::env::Env;
use craft::ui::shell::SuiteFollow;
use egui::{Context, Ui};

/// The menu bar: the system's on macOS, the window's elsewhere.
#[derive(Default)]
pub struct Menus {
    bar: Tracked<MenuBar>,
    native: Option<NativeMenu>,
    install_tried: bool,
}

impl Menus {
    /// The commands chosen in the system's menu bar since the last frame.
    pub fn native_clicks(&mut self, ctx: &Context) -> Vec<CommandRef> {
        let Some(native) = &mut self.native else { return Vec::new() };
        native.poll(ctx);
        native.set_gate(
            Gate::default().modal(craft::ui::runtime::overlay::running_dialog(ctx).is_some()).text_editing(ctx.egui_wants_keyboard_input()),
        );
        native.take_clicks(ctx)
    }

    /// Brings the menus up to date with the language, the appearance and what can run now.
    pub fn update(&mut self, ui: &Ui, host: &Host, language: &str, follow: Option<&SuiteFollow>, states: &CommandStates) {
        let bar = build(ui, host, language, follow, states);
        if *self.bar != bar {
            self.bar = Tracked::new(bar);
        }
        let label = |english: &'static str| I18N.t(host.lang(), english).to_string();
        let ctx = ui.ctx();
        let keys = |chord: &craft::menu::Chord| holder(ctx, chord);
        let options = LayoutOptions::new("EncodeCraft").label(&label).keys(&keys);
        if !std::mem::replace(&mut self.install_tried, true) {
            self.native = craft::menu::mac::install(ctx, &craft::menu::mac_layout(&self.bar, &options).bar);
        }
        if let Some(native) = &mut self.native {
            let _ = native.sync_with(&self.bar, || craft::menu::mac_layout(&self.bar, &options));
        }
    }

    /// The menus in the window, where the system has no menu bar of its own.
    pub fn show(&self, ui: &mut Ui) {
        if self.native.is_none() {
            let _ = MenuBarUi::new(&self.bar).show(ui);
        }
    }
}

fn build(ui: &Ui, host: &Host, language: &str, follow: Option<&SuiteFollow>, states: &CommandStates) -> MenuBar {
    let env = Env::of(ui);
    let words = env.words::<AppWords>();
    let t = |english: &str| I18N.t(host.lang(), english).to_string();
    let entry = |command: AppCommand| {
        let command = CommandRef::from(command);
        let shown = resolve(ui.ctx(), command.clone());
        let mut item = Item::new(command.clone(), shown.label.to_string());
        if let Some(chord) = shown.chord {
            item = item.shortcut(chord);
        }
        item.enabled(states.get(&command).is_none_or(|state| state.is_enabled()))
    };
    let item = |command| Node::Item(entry(command));
    // macOS shows it in the app's own menu.
    let settings = Node::Item(entry(AppCommand::Settings).role(ItemRole::Settings));
    let file = Menu::new(
        t("File"),
        vec![
            item(AppCommand::AddFiles),
            item(AppCommand::Download),
            item(AppCommand::Watch),
            Node::Separator,
            item(AppCommand::Start),
            item(AppCommand::Stop),
            Node::Separator,
            item(AppCommand::ChooseFolder),
            item(AppCommand::BesideSource),
            Node::Separator,
            settings,
        ],
    )
    .role(MenuRole::File);
    let edit = Menu::new(
        t("Edit"),
        vec![
            item(AppCommand::Duplicate),
            item(AppCommand::Remove),
            item(AppCommand::ClearFinished),
            Node::Separator,
            item(AppCommand::ExportSettings),
            item(AppCommand::Reveal),
            Node::Separator,
            item(AppCommand::Reset),
            item(AppCommand::Skip),
        ],
    )
    .role(MenuRole::Edit);
    let preset = Menu::new(
        words.preset.as_str(),
        vec![item(AppCommand::ApplyPreset), Node::Separator, item(AppCommand::SavePreset), item(AppCommand::DeletePreset)],
    );
    let mut panes: Vec<Node> = AppCommand::PANES
        .into_iter()
        .map(|(command, _)| Node::Item(entry(command).check(states.get(&command.into()).and_then(|state| state.is_checked()) == Some(true))))
        .collect();
    panes.extend([Node::Separator, item(AppCommand::ResetWorkspace)]);
    let window = Menu::new(t("Window"), panes).role(MenuRole::Window);
    let current = if language.is_empty() { LanguageChoice::Automatic } else { LanguageChoice::Code(language.to_owned()) };
    let mut view = vec![LanguageMenu::from_i18n(&I18N, current).submenu(&env.words::<LanguageLabels>())];
    if let Some(follow) = follow {
        let mut rows = ThemeMenu::of(&follow.themes(), follow.selection()).items(&env.words::<ThemeLabels>());
        // The app has no page of appearance settings; the menu holds every choice it offers.
        rows.retain(|node| !matches!(node, Node::Item(item) if item.command == ThemeChoice::Settings.command()));
        view.push(Node::submenu(env.words::<ThemeLabels>().theme.as_str(), rows).role(ItemRole::Appearance));
    }
    let view = Menu::new(words.view.as_str(), view).role(MenuRole::View);
    let bar = MenuBar::new(vec![file, edit, preset, view, window]);
    if Target::of_shell(env.view().shell()) == Target::Mac {
        return bar;
    }
    craft::menu::desktop_layout(&bar, Target::of_shell(env.view().shell()), &LayoutOptions::new("EncodeCraft").label(&|english| t(english))).bar
}
