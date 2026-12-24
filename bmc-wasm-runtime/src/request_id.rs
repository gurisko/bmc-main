//! Ids for the requests a widget sends the host, where 0 means refused.

/// Per-guest monotonic allocator. 0 is reserved; the counter wraps
/// to 1 after `u32::MAX` so the emitted value is always non-zero.
#[derive(Debug)]
pub struct RequestIdAllocator {
    next: u32,
}

impl Default for RequestIdAllocator {
    fn default() -> Self {
        Self::new()
    }
}

impl RequestIdAllocator {
    #[must_use]
    pub const fn new() -> Self {
        Self { next: 1 }
    }

    #[must_use]
    pub fn alloc(&mut self) -> u32 {
        let id = self.next;
        // Wrap straight back to 1 so the reserved 0 is never emitted.
        self.next = self.next.checked_add(1).unwrap_or(1);
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocator_starts_at_one() {
        let mut a = RequestIdAllocator::new();
        assert_eq!(a.alloc(), 1);
        assert_eq!(a.alloc(), 2);
    }

    #[test]
    fn allocator_skips_zero_on_wrap() {
        let mut a = RequestIdAllocator::new();
        a.next = u32::MAX;
        assert_eq!(a.alloc(), u32::MAX);
        // wrapping_add gives 0; alloc must skip it
        assert_eq!(a.alloc(), 1);
    }
}
