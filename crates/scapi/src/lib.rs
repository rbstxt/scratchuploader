//! Rust port of [scapi](https://github.com/kakeruzoku/scapi) — Scratch API client.

pub mod cancel;
pub mod client;
pub mod download;
pub mod error;
pub mod limiter;
mod loose;
pub mod project;
pub mod sb3;
pub mod session;

pub use cancel::CancelToken;
pub use client::{AssetCache, CreateLimits, ScratchClient, ScratchEndpoints};
pub use download::{DownloadedProject, ProjectFormat};
pub use error::{Result, ScapiError};
pub use limiter::RateLimiter;
pub use project::{MetadataPatch, Project, ProjectKind};
pub use session::{AccountSession, SessionInfo};
