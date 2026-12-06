//! Coeur partagé NeoBelieve (PC + Android via UniFFI).
pub mod download;
pub mod error;
pub mod library;
pub mod model;
pub mod queue;
pub mod yt;

pub use error::{Error, Result};
pub use library::Library;
pub use model::{AudioPref, Stream, Track};
pub use queue::Queue;
pub use yt::Music;
