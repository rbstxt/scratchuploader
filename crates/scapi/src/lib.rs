//! Rust port of [scapi](https://github.com/kakeruzoku/scapi) — Scratch API client.

pub mod client;
pub mod error;
pub mod project;
pub mod sb3;
pub mod session;

pub use client::{ScratchClient, ScratchEndpoints};
pub use error::{Result, ScapiError};
pub use project::{MetadataPatch, Project, ProjectKind};
pub use session::{AccountSession, SessionInfo};
