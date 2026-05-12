use core::fmt;
use core::ops::{Deref, Index};

use crate::{CapacityKind, Error, ParseError, Result};

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct FixedStr<const N: usize> {
    buf: [u8; N],
    len: usize,
}

impl<const N: usize> FixedStr<N> {
    #[inline]
    pub const fn new() -> Self {
        Self {
            buf: [0; N],
            len: 0,
        }
    }

    #[inline]
    pub fn try_from_str(value: &str) -> Result<Self> {
        let mut out = Self::new();
        out.push_str(value)?;
        Ok(out)
    }

    #[inline]
    pub const fn capacity(&self) -> usize {
        N
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    #[inline]
    pub fn push_byte(&mut self, byte: u8) -> Result<()> {
        if self.len == N {
            return Err(Error::Capacity(CapacityKind::FixedStr));
        }
        self.buf[self.len] = byte;
        self.len += 1;
        Ok(())
    }

    #[inline]
    pub fn push_bytes(&mut self, bytes: &[u8]) -> Result<()> {
        if bytes.len() > N.saturating_sub(self.len) {
            return Err(Error::Capacity(CapacityKind::FixedStr));
        }
        let end = self.len + bytes.len();
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
        Ok(())
    }

    #[inline]
    pub fn push_str(&mut self, value: &str) -> Result<()> {
        self.push_bytes(value.as_bytes())
    }

    #[inline]
    pub fn set_from_bytes(&mut self, value: &[u8]) -> Result<()> {
        self.clear();
        self.push_bytes(value)
    }

    #[inline]
    pub fn set_from_str(&mut self, value: &str) -> Result<()> {
        self.clear();
        self.push_str(value)
    }

    #[inline]
    pub const fn as_bytes(&self) -> &[u8] {
        self.buf.as_slice().split_at(self.len).0
    }

    #[inline]
    pub fn as_str(&self) -> Result<&str> {
        core::str::from_utf8(self.as_bytes()).map_err(|_| Error::Parse(ParseError::InvalidUtf8))
    }
}

impl<const N: usize> Default for FixedStr<N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> fmt::Debug for FixedStr<N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.as_str() {
            Ok(s) => f.debug_tuple("FixedStr").field(&s).finish(),
            Err(_) => f.debug_tuple("FixedStr").field(&self.as_bytes()).finish(),
        }
    }
}

impl<const N: usize> Deref for FixedStr<N> {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &Self::Target {
        self.as_bytes()
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub struct FixedVec<T: Copy + Default, const N: usize> {
    buf: [T; N],
    len: usize,
}

impl<T: Copy + Default, const N: usize> FixedVec<T, N> {
    #[inline]
    pub fn new() -> Self {
        Self {
            buf: [T::default(); N],
            len: 0,
        }
    }

    #[inline]
    pub const fn capacity(&self) -> usize {
        N
    }

    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    #[inline]
    pub fn push(&mut self, item: T) -> Result<()> {
        if self.len == N {
            return Err(Error::Capacity(CapacityKind::FixedVec));
        }
        self.buf[self.len] = item;
        self.len += 1;
        Ok(())
    }

    #[inline]
    pub fn as_slice(&self) -> &[T] {
        &self.buf[..self.len]
    }

    #[inline]
    pub fn get(&self, index: usize) -> Option<&T> {
        self.as_slice().get(index)
    }
}

impl<T: Copy + Default, const N: usize> Default for FixedVec<T, N> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy + Default + fmt::Debug, const N: usize> fmt::Debug for FixedVec<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("FixedVec").field(&self.as_slice()).finish()
    }
}

impl<T: Copy + Default, const N: usize> Index<usize> for FixedVec<T, N> {
    type Output = T;

    #[inline]
    fn index(&self, index: usize) -> &Self::Output {
        &self.as_slice()[index]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_str_rejects_overflow() {
        let mut s = FixedStr::<3>::new();
        assert_eq!(s.push_str("abc"), Ok(()));
        assert_eq!(
            s.push_byte(b'd'),
            Err(Error::Capacity(CapacityKind::FixedStr))
        );
        assert_eq!(s.as_str(), Ok("abc"));
    }

    #[test]
    fn fixed_vec_preserves_order() {
        let mut v = FixedVec::<u8, 2>::new();
        assert_eq!(v.push(7), Ok(()));
        assert_eq!(v.push(9), Ok(()));
        assert_eq!(v.push(11), Err(Error::Capacity(CapacityKind::FixedVec)));
        assert_eq!(v.as_slice(), &[7, 9]);
    }
}
