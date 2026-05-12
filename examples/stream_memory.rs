use liber::{AudioStream, FillState, MediaTransport, ReadState, TransportError};

#[derive(Debug)]
struct MemoryMedia<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl MediaTransport for MemoryMedia<'_> {
    fn read_into(&mut self, dst: &mut [u8]) -> core::result::Result<ReadState, TransportError> {
        if self.offset == self.bytes.len() {
            return Ok(ReadState::Eof);
        }

        let available = self.bytes.len() - self.offset;
        let len = available.min(dst.len());
        dst[..len].copy_from_slice(&self.bytes[self.offset..self.offset + len]);
        self.offset += len;
        Ok(ReadState::Filled(len))
    }
}

fn main() -> Result<(), liber::Error> {
    let transport = MemoryMedia {
        bytes: b"encoded-audio-container-bytes",
        offset: 0,
    };
    let mut stream = AudioStream::<_, 4, 8>::new(transport)?;
    let mut total = 0usize;
    let mut eof = false;

    while !eof || !stream.is_empty() {
        match stream.poll_fill()? {
            FillState::Filled(_) | FillState::Pending | FillState::Backpressure => {}
            FillState::Eof => eof = true,
        }

        while let Some(chunk) = stream.pop_chunk() {
            total += chunk.len();
        }
    }

    println!("streamed {total} bytes");
    Ok(())
}
