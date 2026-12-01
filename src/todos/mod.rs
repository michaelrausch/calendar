//! Tasks: reading, creating, editing and completing them.

pub mod edit;
mod read;

pub use read::{Todo, compare, todos};
