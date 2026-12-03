//! MIT-licensed core runtime for `gamectl`.
//!
//! Provides native Epic Games Store & GOG Galaxy authentication, catalog
//! resolution, binary/JSON/v2 manifest parsing, and parallel chunk downloading.

pub mod api;
pub mod auth;
pub mod download;
pub mod error;
pub mod freebies;
pub mod gog;
pub mod manifest;
pub mod scan;

pub use error::{CoreError, Result};
