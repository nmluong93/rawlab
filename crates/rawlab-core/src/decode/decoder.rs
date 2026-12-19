//! The decoder interface: [`RawDecoder`], its errors, which files count as RAW originals, and
//! the default backend.

use std::path::Path;

use super::{PhotoMetadata, PhotoSummary, RawFrame, RawlerDecoder};

/// Errors raised while turning a RAW file into a [`RawFrame`].
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("could not read the file: {0}")]
    Io(#[from] std::io::Error),
    #[error("this camera or file format is not supported yet: {0}")]
    Unsupported(String),
    #[error("the RAW file could not be decoded: {0}")]
    Corrupt(String),
}

/// File extensions (lowercase) of every RAW format we know of, decodable or not. The export
/// guard refuses to write over any of them. What can be opened is [`RawDecoder::extensions`].
pub const RAW_EXTENSIONS: &[&str] = &[
    "arw", "srf", "sr2", "cr2", "cr3", "crw", "nef", "nrw", "raf", "rw2", "orf", "pef", "dng", "rwl", "iiq",
    "3fr", "fff", "mos", "srw", "x3f", "erf", "kdc", "dcr", "mrw",
];

/// True if the path looks like a RAW original (any letter case). Exports must never write over one.
pub fn is_raw_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RAW_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Anything that can turn a RAW file into a [`RawFrame`].
pub trait RawDecoder: Send + Sync {
    fn name(&self) -> &'static str;
    /// File extensions (lowercase) this backend can open, for the Open dialog. Always a subset
    /// of [`RAW_EXTENSIONS`].
    fn extensions(&self) -> &'static [&'static str];
    fn decode_file(&self, path: &Path) -> Result<RawFrame, DecodeError>;
    /// Camera, lens, capture time and embedded preview, without decoding the sensor data.
    /// Used at import, so it must be much cheaper than [`RawDecoder::decode_file`].
    fn read_summary(&self, path: &Path) -> Result<PhotoSummary, DecodeError>;
    /// How the photo was taken, for the exported file's EXIF data. Without the sensor data or
    /// the preview. A backend that reads no more than the summary can keep this default.
    fn read_metadata(&self, path: &Path) -> Result<PhotoMetadata, DecodeError> {
        let s = self.read_summary(path)?;
        Ok(PhotoMetadata {
            make: s.make,
            model: s.model,
            lens: s.lens,
            captured: s.captured,
            ..Default::default()
        })
    }
}

/// The default decoder for this build.
pub fn default_decoder() -> Box<dyn RawDecoder> {
    Box::new(RawlerDecoder)
}

/// Decode a file with the default decoder.
pub fn decode_file(path: impl AsRef<Path>) -> Result<RawFrame, DecodeError> {
    default_decoder().decode_file(path.as_ref())
}
