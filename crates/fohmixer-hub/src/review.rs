//! The recording of the band's mix (#320, ROZHODNUTÉ of 25.12.2026): a file
//! a song. Here is its half that touches the disk; the half that decides
//! when a file starts and ends and writes the faders' history comes next.
//!
//! - The sound comes from the hub's Listen as Opus packets
//!   ([`crate::listen::Listen::start_review`]) and goes straight into the
//!   queue of the writer's thread (`writer.rs`), which alone touches the
//!   disk: nothing in the audio path or in a hub task waits for it.
//! - A file's time is wall time (`place.rs`), its sound Ogg Opus
//!   (`opus_file.rs`), its loudness a value a second (`wave.rs`); what is
//!   kept: `keep.rs`.
//!
//! The files' words are `fohmixer_proto::review`.

pub mod keep;
pub mod opus_file;
pub mod place;
pub mod wave;
pub mod writer;
