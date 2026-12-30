//! An allocator for small blocks. The sandbox charges for every instruction
//! in a function that is entered, and a script call makes two or three
//! allocations, so the general one would take most of an app's allowance.
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::UnsafeCell,
    ptr::null_mut,
};

/// Blocks of 16, 32, 64, 128, 256 and 512 bytes. Freed ones go on a list
/// for their size and are used again. Anything larger goes to `System`.
const SIZES: usize = 6;
const CHUNK: usize = 16 * 1024;

struct State {
    free: [*mut u8; SIZES],
    next: usize,
    end: usize,
}
struct Small(UnsafeCell<State>);

// A guest has one thread.
unsafe impl Sync for Small {}

#[global_allocator]
static SMALL: Small = Small(UnsafeCell::new(State {
    free: [null_mut(); SIZES],
    next: 0,
    end: 0,
}));

/// The list for a layout. `SIZES` or more means `System`.
fn class(layout: &Layout) -> usize {
    let size = layout.size().max(layout.align()).max(16);
    (usize::BITS - (size - 1).leading_zeros()) as usize - 4
}

#[inline(never)]
unsafe fn carve(s: &mut State, class: usize) -> *mut u8 {
    let size = 16 << class;
    if s.end - s.next < size {
        // The tail of the old chunk is lost, at most 496 bytes.
        let chunk = unsafe { System.alloc(Layout::from_size_align_unchecked(CHUNK, 512)) };
        if chunk.is_null() {
            return chunk;
        }
        s.next = chunk as usize;
        s.end = s.next + CHUNK;
    }
    // Blocks are aligned to 16, which covers every type a script needs.
    let p = s.next as *mut u8;
    s.next += size;
    p
}

#[inline(never)]
unsafe fn resize(p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
    unsafe {
        let new = Layout::from_size_align_unchecked(size, layout.align());
        let (from, to) = (class(&layout), class(&new));
        if from == to && from < SIZES {
            return p;
        }
        if from >= SIZES && to >= SIZES {
            return System.realloc(p, layout, size);
        }
        let q = SMALL.alloc(new);
        if !q.is_null() {
            q.copy_from_nonoverlapping(p, layout.size().min(size));
            SMALL.dealloc(p, layout);
        }
        q
    }
}

unsafe impl GlobalAlloc for Small {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        unsafe {
            let class = class(&layout);
            if class >= SIZES || layout.align() > 16 {
                return System.alloc(layout);
            }
            let s = &mut *self.0.get();
            let p = s.free[class];
            if p.is_null() {
                return carve(s, class);
            }
            s.free[class] = p.cast::<*mut u8>().read();
            p
        }
    }
    unsafe fn dealloc(&self, p: *mut u8, layout: Layout) {
        unsafe {
            let class = class(&layout);
            if class >= SIZES || layout.align() > 16 {
                return System.dealloc(p, layout);
            }
            let s = &mut *self.0.get();
            p.cast::<*mut u8>().write(s.free[class]);
            s.free[class] = p;
        }
    }
    unsafe fn realloc(&self, p: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        unsafe {
            if layout.align() > 16 {
                return System.realloc(p, layout, size);
            }
            resize(p, layout, size)
        }
    }
}
