use std::path::PathBuf;

pub type Result<T> = std::result::Result<T, Error>;

/// Why a file could not be read or converted.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("cannot open {path}: {source}")]
    Open { path: PathBuf, source: std::io::Error },
    #[error("{0} already exists")]
    OutputExists(PathBuf),
    #[error("the output would overwrite its own source")]
    OutputIsInput,
    #[error("the file type is not recognised")]
    UnknownContainer,
    #[error("the file has no picture")]
    NoVideo,
    #[error("the file has no sound")]
    NoAudio,
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("HDR video cannot be converted to this format yet, because tone mapping is missing; H.265, AV1, ProRes and APV keep HDR")]
    HdrNeedsToneMapping,
    #[error("the file is damaged: {0}")]
    Damaged(String),
    #[error("invalid setting: {0}")]
    Setting(String),
    #[error("encoding failed: {0}")]
    Encode(String),
    #[error("cancelled")]
    Cancelled,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl From<craft_audio::AudioError> for Error {
    fn from(e: craft_audio::AudioError) -> Self {
        match e {
            craft_audio::AudioError::Unsupported(what) => Error::Unsupported(what),
            other => Error::Damaged(other.to_string()),
        }
    }
}
