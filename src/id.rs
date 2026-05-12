use core::fmt;

use crate::{Error, Result};

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
pub struct YtId([u8; Self::LEN]);

impl YtId {
    pub const LEN: usize = 11;

    #[inline]
    pub fn parse(value: &str) -> Result<Self> {
        let bytes = value.as_bytes();
        if bytes.len() != Self::LEN {
            return Err(Error::InvalidId);
        }

        let mut out = [0; Self::LEN];
        let mut i = 0;
        while i < Self::LEN {
            let byte = bytes[i];
            if !is_valid_id_byte(byte) {
                return Err(Error::InvalidId);
            }
            out[i] = byte;
            i += 1;
        }
        Ok(Self(out))
    }

    #[inline]
    pub const fn as_bytes(&self) -> &[u8; Self::LEN] {
        &self.0
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.0).expect("YtId only stores ascii id bytes")
    }
}

#[inline]
const fn is_valid_id_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'
}

impl fmt::Debug for YtId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("YtId").field(&self.as_str()).finish()
    }
}

impl fmt::Display for YtId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_valid_id() {
        let id = YtId::parse("dQw4w9WgXcQ").unwrap();
        assert_eq!(id.as_str(), "dQw4w9WgXcQ");
    }

    #[test]
    fn rejects_bad_length_and_chars() {
        assert_eq!(YtId::parse("short"), Err(Error::InvalidId));
        assert_eq!(YtId::parse("dQw4w9WgXc!"), Err(Error::InvalidId));
    }
}
