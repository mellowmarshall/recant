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
