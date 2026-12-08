//! A bounded byte buffer that keeps the most recent bytes: the agent's stderr.

use std::collections::VecDeque;

pub struct Ring {
    capacity: usize,
    bytes: VecDeque<u8>,
}

impl Ring {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            bytes: VecDeque::new(),
        }
    }

    pub fn push(&mut self, chunk: &[u8]) {
        // Only the last `capacity` bytes of an oversized chunk can survive.
        let keep = &chunk[chunk.len().saturating_sub(self.capacity)..];
        let overflow = (self.bytes.len() + keep.len()).saturating_sub(self.capacity);
        self.bytes.drain(..overflow);
        self.bytes.extend(keep);
    }

    pub fn to_vec(&self) -> Vec<u8> {
        self.bytes.iter().copied().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Ring;

    #[test]
    fn keeps_everything_below_the_capacity() {
        let mut ring = Ring::new(8);
        ring.push(b"abc");
        ring.push(b"de");
        assert_eq!(ring.to_vec(), b"abcde");
    }

    #[test]
    fn drops_the_oldest_bytes_beyond_the_capacity() {
        let mut ring = Ring::new(4);
        ring.push(b"abc");
        ring.push(b"def");
        assert_eq!(ring.to_vec(), b"cdef");
        ring.push(b"0123456789");
        assert_eq!(ring.to_vec(), b"6789");
    }
}
