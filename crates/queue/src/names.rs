use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where new outputs go.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Folder {
    /// The folder each source is in.
    #[default]
    BesideSource,
    At(PathBuf),
}

impl Folder {
    fn of(&self, source: &Path) -> PathBuf {
        match self {
            Folder::BesideSource => source.parent().unwrap_or(Path::new("")).to_owned(),
            Folder::At(folder) => folder.clone(),
        }
    }

    /// A path for `source` converted to `extension`: the source's name, numbered until `taken` refuses no more.
    pub(crate) fn output_for(&self, source: &Path, extension: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
        let folder = self.of(source);
        let stem = source.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        numbered(&folder, &stem, extension, taken)
    }
}

/// `path` with another extension, numbered when that name is taken.
pub(crate) fn with_extension(path: &Path, extension: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let stem = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    numbered(path.parent().unwrap_or(Path::new("")), &stem, extension, taken)
}

fn numbered(folder: &Path, stem: &str, extension: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let plain = folder.join(format!("{stem}.{extension}"));
    if !taken(&plain) {
        return plain;
    }
    (2_u64..).map(|n| folder.join(format!("{stem} {n}.{extension}"))).find(|path| !taken(path)).unwrap_or(plain)
}
