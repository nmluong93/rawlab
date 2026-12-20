//! XMP sidecars: a `.xmp` file beside a photo's original (`DSC01.ARW` -> `DSC01.xmp`) that
//! carries its star rating, color label, pick or reject flag, keywords and rawlab edits. Other
//! photo apps read the rating, label and keywords from it, and the edits travel with the
//! original.
//!
//! A sidecar is written only when the user asks, as a separate file next to the original,
//! which is never opened for writing. rawlab replaces only a sidecar it wrote itself and that
//! nothing has changed since (it is sealed with a digest of its contents). Any other `.xmp`,
//! from Lightroom or another app, or one of rawlab's that another app added to, is left alone
//! and reported. The edits are stored as the recipe's own versioned JSON in rawlab's namespace,
//! so they read back exactly. No Camera Raw (`crs:`) settings are written, so other apps do
//! not take rawlab's edits for their own.
//!
//! - `document`: building the document, sealing it, and reading it back.
//! - `write`: writing one sidecar, and the sidecars of a list of catalog photos.

mod document;
mod write;

pub use document::{SidecarData, sidecar_recipe};
pub use write::{SidecarError, SidecarReport, SidecarWrite, sidecar_path, write_for_photos, write_sidecar};

#[cfg(test)]
mod tests;
