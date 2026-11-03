//! The firmware's heap: a bump allocator over the RAM between the image
//! and the stack (`memory_map`), for the kernels' `Vec`s. It frees and
//! resizes in place only its most recent block, which is what a `Vec`
//! that grows while nothing else allocates needs; other frees leak. The
//! workloads are single runs, so the leak is bounded by what they
//! allocate. Only the bare-metal build installs it (`main.rs`); the logic
//! compiles and is linted on every target.
#![allow(unsafe_code)] // `GlobalAlloc` is an unsafe trait

use core::alloc::{GlobalAlloc, Layout};
use core::cell::Cell;

/// A bump allocator over `[start(), end)`.
pub struct Bump {
    /// The first free byte; 0 before the first allocation.
    next: Cell<usize>,
    /// The heap's first byte (a link-time address, so not a constant).
    start: fn() -> usize,
    /// One past the heap's last byte.
    end: usize,
}

// SAFETY: the firmware runs on one hart with no interrupts, so `next` is
// never accessed concurrently.
unsafe impl Sync for Bump {}

impl Bump {
    /// The heap `[start(), end)`.
    pub const fn new(start: fn() -> usize, end: usize) -> Self {
        Bump {
            next: Cell::new(0),
            start,
            end,
        }
    }

    /// The first free byte.
    fn top(&self) -> usize {
        match self.next.get() {
            0 => (self.start)(),
            n => n,
        }
    }

    /// Reserve a block for `layout`: its address, or `None` if the heap is
    /// full.
    fn take(&self, layout: Layout) -> Option<usize> {
        let at = self.top().checked_next_multiple_of(layout.align())?;
        let end = at.checked_add(layout.size())?;
        (end <= self.end).then(|| {
            self.next.set(end);
            at
        })
    }

    /// Whether the block at `at` of `size` bytes is the most recent one.
    fn is_last(&self, at: usize, size: usize) -> bool {
        at + size == self.next.get()
    }
}

// SAFETY: `take` hands out disjoint blocks inside the heap, aligned as
// asked; a block is only given back (`next` lowered) when it is the most
// recent one, so no live block is ever handed out twice.
unsafe impl GlobalAlloc for Bump {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        self.take(layout)
            .map_or(core::ptr::null_mut(), |at| at as *mut u8)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if self.is_last(ptr as usize, layout.size()) {
            self.next.set(ptr as usize);
        }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let at = ptr as usize;
        if self.is_last(at, layout.size())
            && at.checked_add(new_size).is_some_and(|e| e <= self.end)
        {
            self.next.set(at + new_size);
            return ptr;
        }
        // SAFETY: the caller's contract: `new_size` is nonzero and, rounded
        // up to the alignment, does not overflow.
        let new = unsafe { Layout::from_size_align_unchecked(new_size, layout.align()) };
        // SAFETY: `new` has a nonzero size.
        let to = unsafe { self.alloc(new) };
        if !to.is_null() {
            // SAFETY: both blocks are live and disjoint (the new one is
            // past the old one), each at least `min` bytes long.
            unsafe {
                core::ptr::copy_nonoverlapping(ptr, to, layout.size().min(new_size));
                self.dealloc(ptr, layout);
            }
        }
        to
    }
}

#[cfg(test)]
mod tests {
    use super::Bump;
    use core::alloc::{GlobalAlloc, Layout};
    use core::cell::UnsafeCell;

    /// A heap of 256 bytes, 16-aligned, for the allocator under test.
    #[repr(align(16))]
    struct Arena(UnsafeCell<[u8; 256]>);
    // SAFETY: the tests share it, each with its own allocator; only
    // `an_earlier_block_is_copied_when_it_grows` writes to it, the others
    // compare addresses
    unsafe impl Sync for Arena {}
    static ARENA: Arena = Arena(UnsafeCell::new([0; 256]));

    fn start() -> usize {
        ARENA.0.get() as usize
    }

    fn heap() -> Bump {
        Bump::new(start, start() + 256)
    }

    fn layout(size: usize, align: usize) -> Layout {
        Layout::from_size_align(size, align).unwrap()
    }

    #[test]
    fn blocks_are_aligned_disjoint_and_bounded() {
        let h = heap();
        // SAFETY: nonzero sizes; only addresses are compared
        unsafe {
            let a = h.alloc(layout(3, 1)) as usize;
            let b = h.alloc(layout(8, 8)) as usize;
            assert_eq!(a, start());
            // 3 bytes rounded up to the next multiple of 8
            assert_eq!(b, start() + 8);
            assert!(h.alloc(layout(256, 1)).is_null(), "the heap is full");
            // what fits still fits after a failed request
            assert_eq!(h.alloc(layout(240, 1)) as usize, start() + 16);
        }
    }

    #[test]
    fn the_last_block_grows_shrinks_and_frees_in_place() {
        let h = heap();
        // SAFETY: each pointer is a live block of the given layout
        unsafe {
            let a = h.alloc(layout(16, 4));
            let grown = h.realloc(a, layout(16, 4), 64);
            assert_eq!(grown, a, "grown in place");
            let b = h.alloc(layout(4, 4)) as usize;
            assert_eq!(b, a as usize + 64);
            h.dealloc(b as *mut u8, layout(4, 4));
            assert_eq!(h.alloc(layout(4, 4)) as usize, b, "freed and reused");
        }
    }

    #[test]
    fn an_earlier_block_is_copied_when_it_grows() {
        let h = heap();
        // SAFETY: each pointer is a live block of the given layout, and
        // the arena is written only through them
        unsafe {
            let a = h.alloc(layout(4, 4));
            a.copy_from_nonoverlapping([1u8, 2, 3, 4].as_ptr(), 4);
            let b = h.alloc(layout(4, 4));
            let moved = h.realloc(a, layout(4, 4), 8);
            assert_eq!(moved as usize, b as usize + 4, "after the last block");
            let mut got = [0u8; 4];
            got.as_mut_ptr().copy_from_nonoverlapping(moved, 4);
            assert_eq!(got, [1, 2, 3, 4]);
            assert!(h.realloc(b, layout(4, 4), 1024).is_null(), "too large");
        }
    }
}
