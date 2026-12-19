//! Errors reading Lightroom files.

/// Why a Lightroom preset or catalog could not be read.
#[derive(Debug, thiserror::Error)]
pub enum LightroomError {
    #[error("could not read the file: {0}")]
    Io(#[from] std::io::Error),
    #[error("not a Lightroom preset file (expected .xmp or .lrtemplate)")]
    UnknownKind,
    #[error("the file is too large to be a preset")]
    TooLarge,
    #[error("the file could not be read: {0}")]
    Malformed(String),
    #[error("this is a Lightroom profile, not a Develop preset")]
    Profile,
    #[error("this preset is not a Develop preset")]
    NotDevelop,
    #[error("the preset has no Develop settings")]
    Empty,
    #[error("not a Lightroom catalog (expected a .lrcat file)")]
    NotCatalog,
    #[error("Lightroom has this catalog open; quit Lightroom and import again")]
    InUse,
}
