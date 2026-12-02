//! Tasks: reading, creating, editing and completing them.

pub mod edit;
pub(crate) mod read;

pub use read::{Todo, compare, todos};
