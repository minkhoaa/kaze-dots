#![deny(clippy::unwrap_used)]

pub mod builtin_palettes;
pub mod builtin_templates;
pub mod checksum;
pub mod cli;
pub mod color;
pub mod community_palettes;
pub mod community_templates;
pub mod contrast;
pub mod custom_palettes;
pub mod custom_schemes;
pub mod firefox_theme;
pub mod fixed_palette;
pub mod fixed_palette_json;
pub mod gtk_extensions;
pub mod hook_runner;
pub mod ico_decoder;
pub mod image_loader;
pub mod json_output;
pub mod kde_color_scheme;
pub mod m3_schemes;
pub mod palette;
pub mod palette_generator;
pub mod palette_transform;
pub mod scheme;
pub mod template_apply_service;
pub mod template_engine;
pub mod theme_service;
pub mod tokens;

#[cfg(test)]
mod core_tests;
