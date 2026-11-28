//! Core registry, git, vendoring and symlink logic for agency-manager.

pub mod error;
pub mod git;
pub mod install;
pub mod kind;
pub mod ops;
pub mod paths;
pub mod registry;
pub mod repo;
pub mod skill;
pub mod status;
pub mod vendor;
pub mod wizard;

pub use error::{Error, Result};
pub use kind::Kind;
pub use paths::Paths;
