use crate::workspace::Pane;
use craft::ui::contract::CommandSet;

/// What the menus, the bar and the shortcuts run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, CommandSet)]
#[command(prefix = "encodecraft")]
#[non_exhaustive]
pub enum AppCommand {
    /// Asks for files and puts them in the queue.
    #[command(label = "Add Source…", icon = "plus", default = "Cmd+I")]
    AddFiles,
    /// Asks for the link of a video or sound and downloads it.
    #[command(label = "Download from Link…", icon = "import", default = "Cmd+L")]
    Download,
    /// Asks for a folder whose new files are converted by themselves.
    #[command(label = "Add Watched Folder…")]
    Watch,
    /// Lets the selected watched folders go.
    #[command(label = "Remove Watched Folder")]
    Unwatch,
    /// Asks which of the less common formats to offer.
    #[command(label = "Settings…", default = "Cmd+,")]
    Settings,
    /// Asks for the folder new outputs go to.
    #[command(label = "Choose Output Folder…")]
    ChooseFolder,
    /// Puts new outputs beside their sources again.
    #[command(label = "Save Beside the Source")]
    BesideSource,
    /// Starts converting.
    #[command(label = "Start Queue", default = "Cmd+Enter")]
    Start,
    /// Stops converting; the running file waits again.
    #[command(label = "Stop Queue", default = "Cmd+.")]
    Stop,
    /// Adds another output of each selected file.
    #[command(label = "Duplicate", default = "Cmd+D")]
    Duplicate,
    /// Takes the selected files off the queue.
    #[command(label = "Remove from Queue")]
    Remove,
    /// Opens the settings of the selected outputs.
    #[command(label = "Export Settings…", default = "Cmd+E")]
    ExportSettings,
    /// Makes the selected outputs wait again.
    #[command(label = "Reset Status")]
    Reset,
    /// Keeps the queue from getting to the selected outputs, or stops them.
    #[command(label = "Skip")]
    Skip,
    /// Shows the first selected output in the file manager.
    #[command(label = "Show Output")]
    Reveal,
    /// Takes the finished files off the queue.
    #[command(label = "Clear Finished")]
    ClearFinished,
    /// Keeps the selected file's settings as a preset.
    #[command(label = "Save Preset…", default = "Cmd+S")]
    SavePreset,
    /// Gives the selected files the preset picked in the preset browser.
    #[command(label = "Apply Preset")]
    ApplyPreset,
    /// Deletes the preset picked in the preset browser, one of the user's own.
    #[command(label = "Delete Preset…")]
    DeletePreset,
    #[command(label = "Media Browser")]
    ShowMedia,
    #[command(label = "Preset Browser")]
    ShowPresets,
    #[command(label = "Queue")]
    ShowQueue,
    #[command(label = "Watched Folders")]
    ShowWatch,
    #[command(label = "Encoding")]
    ShowEncoding,
    /// Puts the panels back where they were at first.
    #[command(label = "Reset Workspace")]
    ResetWorkspace,
}

impl AppCommand {
    /// The commands that show and hide the panels, each with its own.
    pub(crate) const PANES: [(AppCommand, Pane); 5] = [
        (AppCommand::ShowMedia, Pane::Media),
        (AppCommand::ShowPresets, Pane::Presets),
        (AppCommand::ShowQueue, Pane::Queue),
        (AppCommand::ShowWatch, Pane::Watch),
        (AppCommand::ShowEncoding, Pane::Encoding),
    ];
}
