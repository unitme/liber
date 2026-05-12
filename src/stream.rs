use crate::{ChunkRef, Error, MediaTransport, ReadState, Result, SpscRing, TransportError};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FillState {
    Filled(usize),
    Pending,
    Eof,
    Backpressure,
}

/// pull-based encoded-audio stream over a bounded SPSC ring.
///
/// hot path:
///
/// 1. [`AudioStream::poll_fill`] asks the caller-provided [`MediaTransport`] to
///    fill one free ring slot directly.
/// 2. [`AudioStream::pop_chunk`] returns a borrowed view of published bytes.
/// 3. dropping or releasing the chunk makes the slot reusable.
///
/// the crate performs no heap allocation, logging, formatting, hidden retry or
/// unbounded buffering in this path. if the consumer is slow, `poll_fill`
/// returns [`FillState::Backpressure`].
#[derive(Debug)]
pub struct AudioStream<T, const RING: usize, const CHUNK: usize> {
    transport: T,
    ring: SpscRing<RING, CHUNK>,
    eof: bool,
}

impl<T: MediaTransport, const RING: usize, const CHUNK: usize> AudioStream<T, RING, CHUNK> {
    #[inline]
    pub fn new(transport: T) -> Result<Self> {
        Ok(Self {
            transport,
            ring: SpscRing::try_new()?,
            eof: false,
        })
    }

    #[inline]
    pub fn transport(&self) -> &T {
        &self.transport
    }

    #[inline]
    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    #[inline]
    pub fn poll_fill(&mut self) -> Result<FillState> {
        if self.eof {
            return Ok(FillState::Eof);
        }

        let mut claim = match self.ring.try_claim() {
            Some(claim) => claim,
            None => return Ok(FillState::Backpressure),
        };

        match self.transport.read_into(claim.as_mut_slice()) {
            Ok(ReadState::Filled(0)) | Ok(ReadState::Eof) => {
                self.eof = true;
                Ok(FillState::Eof)
            }
            Ok(ReadState::Filled(len)) => {
                claim.commit(len)?;
                Ok(FillState::Filled(len))
            }
            Ok(ReadState::Pending) => Ok(FillState::Pending),
            Err(TransportError::Eof) => {
                self.eof = true;
                Ok(FillState::Eof)
            }
            Err(err) => Err(Error::Transport(err)),
        }
    }

    #[inline]
    pub fn pop_chunk(&self) -> Option<ChunkRef<'_, RING, CHUNK>> {
        self.ring.try_pop()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.ring.is_empty()
    }

    #[inline]
    pub fn is_full(&self) -> bool {
        self.ring.is_full()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug)]
    struct MemoryTransport<'a> {
        data: &'a [u8],
        pos: usize,
    }

    impl MediaTransport for MemoryTransport<'_> {
        fn read_into(&mut self, dst: &mut [u8]) -> core::result::Result<ReadState, TransportError> {
            if self.pos == self.data.len() {
                return Ok(ReadState::Eof);
            }
            let available = self.data.len() - self.pos;
            let n = available.min(dst.len());
            dst[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
            self.pos += n;
            Ok(ReadState::Filled(n))
        }
    }

    #[test]
    fn streams_exact_chunks_and_backpressure() {
        let transport = MemoryTransport {
            data: b"abcdefghijkl",
            pos: 0,
        };
        let mut stream = AudioStream::<_, 2, 4>::new(transport).unwrap();

        assert_eq!(stream.poll_fill(), Ok(FillState::Filled(4)));
        assert_eq!(stream.poll_fill(), Ok(FillState::Backpressure));

        {
            let chunk = stream.pop_chunk().unwrap();
            assert_eq!(chunk.as_slice(), b"abcd");
        }

        assert_eq!(stream.poll_fill(), Ok(FillState::Filled(4)));
        {
            let chunk = stream.pop_chunk().unwrap();
            assert_eq!(chunk.as_slice(), b"efgh");
        }
        assert_eq!(stream.poll_fill(), Ok(FillState::Filled(4)));
        {
            let chunk = stream.pop_chunk().unwrap();
            assert_eq!(chunk.as_slice(), b"ijkl");
        }
        assert_eq!(stream.poll_fill(), Ok(FillState::Eof));
    }
}
