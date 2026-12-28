use craft::ui::contract::CommandSet;

/// What the menus, the bar and the shortcuts run.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, CommandSet)]
#[command(prefix = "encodecraft")]
#[non_exhaustive]
pub enum AppCommand {
    /// Asks for files and puts them in the queue.
    #[command(label = "Add Files…", icon = "plus", default = "Cmd+O")]
    AddFiles,
    /// Asks for the link of a video or sound and downloads it.
    #[command(label = "Download from Link…", icon = "download", default = "Cmd+L")]
    Download,
    /// Asks for a folder whose new files are converted by themselves.
    #[command(label = "Add Watched Folder…")]
    Watch,
    /// Asks what happens to the files in each watched folder.
    #[command(label = "Watched Folders…")]
    Watched,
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
    #[command(label = "Add Another Output", default = "Cmd+D")]
    Duplicate,
    /// Shows the first selected output in the file manager.
    #[command(label = "Show Output")]
    Reveal,
    /// Takes the finished files off the queue.
    #[command(label = "Clear Finished")]
    ClearFinished,
    /// Keeps the selected file's settings as a preset.
    #[command(label = "Save Preset…", default = "Cmd+S")]
    SavePreset,
    /// Deletes the selected file's preset, one of the user's own.
    #[command(label = "Delete Preset…")]
    DeletePreset,
}
