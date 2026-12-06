pub mod atlas;
pub mod loader;
pub mod renderer;
pub mod shaders;

use thiserror::Error;

pub use atlas::AtlasStats;
pub use loader::GlesApi;
pub use renderer::GlesPaintRenderer;

#[derive(Debug, Error)]
pub enum GpuRenderError {
    #[error("failed to load OpenGL ES library: {0}")]
    Load(String),
    #[error("shader compilation failed: {0}")]
    ShaderCompile(String),
    #[error("program link failed: {0}")]
    ProgramLink(String),
    #[error("invalid render dimensions")]
    InvalidDimensions,
    #[error("unsupported GPU paint op: {0}")]
    UnsupportedOp(&'static str),
    #[error("OpenGL ES error: 0x{0:04x}")]
    GlError(u32),
}
