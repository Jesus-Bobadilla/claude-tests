//! Demo 3: placeholder until the interface is recorded.
use crate::kit::*;
use anyhow::Result;
use std::path::Path;
use ve_core::*;
pub fn build(media: &Path) -> Result<Editor> { Ok(Kit::new("Tutorial", media, SequenceSettings::default(), 88.0).ed) }
