#![forbid(unsafe_op_in_unsafe_fn)]
#![deny(missing_debug_implementations)]

//! core for resolving and streaming encoded audio bytes.
//!
//! the hot path is [`AudioStream::poll_fill`] plus [`AudioStream::pop_chunk`].
//! it uses caller-owned transport, fixed-size ring storage, atomics and borrowed
//! chunk views. 
//!
//! rusts standard library does not provide
//! a TLS client, so this crate exposes transport traits instead of hiding a
//! dependency or a subprocess.

mod error;
mod fixed;
mod id;
mod nsig;
mod resolve;
mod ring;
mod scan;
mod stream;
mod transport;

pub use error::{CapacityKind, Error, ParseError, Result, TransportError};
pub use fixed::{FixedStr, FixedVec};
pub use id::YtId;
pub use nsig::{NsigOp, extract_player_path, find_n_bounds, solve_n_challenge};
pub use resolve::{AudioMime, AudioSelector, ResolvedAudio, Resolver, ResolverConfig, Scratch};
pub use ring::{ChunkRef, SpscRing};
pub use stream::{AudioStream, FillState};
pub use transport::{MediaTransport, ReadState, YoutubeTransport};
