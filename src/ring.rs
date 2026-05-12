use core::cell::UnsafeCell;
use core::fmt;
use core::marker::PhantomData;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use crate::{CapacityKind, Error, Result};

#[repr(align(64))]
#[derive(Debug)]
struct CachePadded<T>(T);

#[derive(Debug)]
struct Slot<const CHUNK: usize> {
    len: AtomicUsize,
    buf: UnsafeCell<[u8; CHUNK]>,
}

impl<const CHUNK: usize> Slot<CHUNK> {
    #[inline]
    fn new() -> Self {
        Self {
            len: AtomicUsize::new(0),
            buf: UnsafeCell::new([0; CHUNK]),
        }
    }
}

// each slot is written only after the producer claims capacity and read only
// after release-published length is visible to the consumer.
unsafe impl<const CHUNK: usize> Sync for Slot<CHUNK> {}

/// bounded single-producer single-consumer ring of fixed-size byte chunks.
///
/// the ring deliberately keeps one slot empty to distinguish full from empty,
/// so usable capacity is `SLOTS - 1`. `SLOTS` must be at least `2` and `CHUNK`
/// must be non-zero.
#[derive(Debug)]
pub struct SpscRing<const SLOTS: usize, const CHUNK: usize> {
    head: CachePadded<AtomicUsize>,
    tail: CachePadded<AtomicUsize>,
    producer_claimed: AtomicBool,
    consumer_claimed: AtomicBool,
    slots: [Slot<CHUNK>; SLOTS],
}

impl<const SLOTS: usize, const CHUNK: usize> SpscRing<SLOTS, CHUNK> {
    #[inline]
    pub fn try_new() -> Result<Self> {
        if SLOTS < 2 || CHUNK == 0 {
            return Err(Error::Capacity(CapacityKind::Ring));
        }
        Ok(Self {
            head: CachePadded(AtomicUsize::new(0)),
            tail: CachePadded(AtomicUsize::new(0)),
            producer_claimed: AtomicBool::new(false),
            consumer_claimed: AtomicBool::new(false),
            slots: core::array::from_fn(|_| Slot::new()),
        })
    }

    #[inline]
    pub const fn slot_count(&self) -> usize {
        SLOTS
    }

    #[inline]
    pub const fn usable_slots(&self) -> usize {
        SLOTS - 1
    }

    #[inline]
    pub const fn chunk_capacity(&self) -> usize {
        CHUNK
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.head.0.load(Ordering::Acquire) == self.tail.0.load(Ordering::Acquire)
    }

    #[inline]
    pub fn is_full(&self) -> bool {
        let head = self.head.0.load(Ordering::Acquire);
        let tail = self.tail.0.load(Ordering::Acquire);
        self.next(head) == tail
    }

    #[inline]
    pub fn try_claim(&self) -> Option<ProducerClaim<'_, SLOTS, CHUNK>> {
        if self.producer_claimed.swap(true, Ordering::AcqRel) {
            return None;
        }

        let head = self.head.0.load(Ordering::Relaxed);
        let tail = self.tail.0.load(Ordering::Acquire);
        let next = self.next(head);
        if next == tail {
            self.producer_claimed.store(false, Ordering::Release);
            return None;
        }

        Some(ProducerClaim {
            ring: self,
            index: head,
            committed: false,
        })
    }

    #[inline]
    pub fn try_pop(&self) -> Option<ChunkRef<'_, SLOTS, CHUNK>> {
        if self.consumer_claimed.swap(true, Ordering::AcqRel) {
            return None;
        }

        let tail = self.tail.0.load(Ordering::Relaxed);
        let head = self.head.0.load(Ordering::Acquire);
        if tail == head {
            self.consumer_claimed.store(false, Ordering::Release);
            return None;
        }

        let len = self.slots[tail].len.load(Ordering::Acquire);
        Some(ChunkRef {
            ring: self,
            index: tail,
            len,
            released: false,
            _not_send: PhantomData,
        })
    }

    #[inline]
    fn publish(&self, index: usize, len: usize) {
        self.slots[index].len.store(len, Ordering::Release);
        self.head.0.store(self.next(index), Ordering::Release);
        self.producer_claimed.store(false, Ordering::Release);
    }

    #[inline]
    fn abandon_claim(&self) {
        self.producer_claimed.store(false, Ordering::Release);
    }

    #[inline]
    fn release(&self, index: usize) {
        self.slots[index].len.store(0, Ordering::Release);
        self.tail.0.store(self.next(index), Ordering::Release);
        self.consumer_claimed.store(false, Ordering::Release);
    }

    #[inline]
    const fn next(&self, index: usize) -> usize {
        let next = index + 1;
        if next == SLOTS { 0 } else { next }
    }
}

/// exclusive producer-side claim for one ring slot.
///
/// dropping without [`ProducerClaim::commit`] abandons the claim and publishes
/// no bytes.
pub struct ProducerClaim<'a, const SLOTS: usize, const CHUNK: usize> {
    ring: &'a SpscRing<SLOTS, CHUNK>,
    index: usize,
    committed: bool,
}

impl<const SLOTS: usize, const CHUNK: usize> ProducerClaim<'_, SLOTS, CHUNK> {
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // safety: only one producer claim can exist at a time. the claimed slot
        // is not visible to the consumer until commit publishes `head`.
        unsafe { &mut *self.ring.slots[self.index].buf.get() }
    }

    #[inline]
    pub fn commit(mut self, len: usize) -> Result<()> {
        if len > CHUNK {
            self.ring.abandon_claim();
            self.committed = true;
            return Err(Error::Capacity(CapacityKind::Ring));
        }
        self.ring.publish(self.index, len);
        self.committed = true;
        Ok(())
    }
}

impl<const SLOTS: usize, const CHUNK: usize> Drop for ProducerClaim<'_, SLOTS, CHUNK> {
    #[inline]
    fn drop(&mut self) {
        if !self.committed {
            self.ring.abandon_claim();
        }
    }
}

impl<const SLOTS: usize, const CHUNK: usize> fmt::Debug for ProducerClaim<'_, SLOTS, CHUNK> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProducerClaim")
            .field("index", &self.index)
            .field("committed", &self.committed)
            .finish_non_exhaustive()
    }
}

/// borrowed consumer-side view of one published chunk.
///
/// dropping the guard releases the slot for reuse. Call [`ChunkRef::release`]
/// to make that explicit.
pub struct ChunkRef<'a, const SLOTS: usize, const CHUNK: usize> {
    ring: &'a SpscRing<SLOTS, CHUNK>,
    index: usize,
    len: usize,
    released: bool,
    _not_send: PhantomData<*const ()>,
}

impl<const SLOTS: usize, const CHUNK: usize> ChunkRef<'_, SLOTS, CHUNK> {
    #[inline]
    pub const fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        // safety: the producer cannot reuse this slot until this guard releases
        // it by advancing `tail`.
        unsafe {
            let slot = &*self.ring.slots[self.index].buf.get();
            &slot[..self.len]
        }
    }

    #[inline]
    pub fn release(mut self) {
        if !self.released {
            self.ring.release(self.index);
            self.released = true;
        }
    }
}

impl<const SLOTS: usize, const CHUNK: usize> Drop for ChunkRef<'_, SLOTS, CHUNK> {
    #[inline]
    fn drop(&mut self) {
        if !self.released {
            self.ring.release(self.index);
            self.released = true;
        }
    }
}

impl<const SLOTS: usize, const CHUNK: usize> AsRef<[u8]> for ChunkRef<'_, SLOTS, CHUNK> {
    #[inline]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl<const SLOTS: usize, const CHUNK: usize> fmt::Debug for ChunkRef<'_, SLOTS, CHUNK> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChunkRef")
            .field("index", &self.index)
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero_capacity() {
        assert_eq!(
            SpscRing::<1, 8>::try_new().map(|_| ()),
            Err(Error::Capacity(CapacityKind::Ring))
        );
        assert_eq!(
            SpscRing::<2, 0>::try_new().map(|_| ()),
            Err(Error::Capacity(CapacityKind::Ring))
        );
    }

    #[test]
    fn preserves_order_across_wraparound() {
        let ring = SpscRing::<3, 4>::try_new().unwrap();

        for value in [1, 2] {
            let mut claim = ring.try_claim().unwrap();
            claim.as_mut_slice()[0] = value;
            claim.commit(1).unwrap();
        }
        assert!(ring.try_claim().is_none());

        {
            let chunk = ring.try_pop().unwrap();
            assert_eq!(chunk.as_slice(), &[1]);
        }

        let mut claim = ring.try_claim().unwrap();
        claim.as_mut_slice()[0] = 3;
        claim.commit(1).unwrap();

        for value in [2, 3] {
            let chunk = ring.try_pop().unwrap();
            assert_eq!(chunk.as_slice(), &[value]);
        }
        assert!(ring.try_pop().is_none());
    }
}
