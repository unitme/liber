use crate::{TransportError, YtId};

/// result of one bounded media read.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReadState {
    /// the transport wrote exactly this many bytes into the caller buffer.
    Filled(usize),
    /// no bytes are available yet; caller may retry later.
    Pending,
    /// no more bytes will be produced.
    Eof,
}

/// caller-provided byte source for the resolved media URL.
///
/// `read_into` must write into `dst` directly and return the exact number of
/// bytes written. it must not retain `dst` after returning.
pub trait MediaTransport {
    fn read_into(&mut self, dst: &mut [u8]) -> core::result::Result<ReadState, TransportError>;
}

/// caller-provided metadata transport.
///
/// this crate intentionally does not implement HTTPS/TLS.
/// apps should implement this trait with their preferred network stack
/// and write response bytes directly into `dst`.
pub trait YoutubeTransport {
    fn fetch_watch(
        &mut self,
        id: YtId,
        dst: &mut [u8],
    ) -> core::result::Result<usize, TransportError>;

    fn fetch_player(
        &mut self,
        player_path: &str,
        dst: &mut [u8],
    ) -> core::result::Result<usize, TransportError>;
}
