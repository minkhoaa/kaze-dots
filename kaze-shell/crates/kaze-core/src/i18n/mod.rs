#[allow(clippy::module_inception)]
pub mod i18n;
pub mod i18n_service;
pub mod language_tag;

pub use i18n::{interpolate, key_segment, tr, tr_with, trp, Pair};
