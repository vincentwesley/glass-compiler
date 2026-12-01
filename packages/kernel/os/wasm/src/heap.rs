//! The heap: memory from sbrk, handed out in size classes. Blocks of up to
//! 2 KiB come from one free list per power of two; bigger ones (the program's
//! WebAssembly memory) are whole pages, kept on one list and reused first-fit.
//! Nothing is ever given back to the kernel; a run is one program.

use core::alloc::{GlobalAlloc, Layout};
use core::cell::UnsafeCell;
use core::ptr::null_mut;

const CLASSES: usize = 8; // 16, 32, ... 2048 bytes
const PAGE: usize = 4096;

struct Free {
    next: *mut Free,
    size: usize, // big blocks only
}

pub struct Heap {
    lists: UnsafeCell<[*mut Free; CLASSES]>,
    big: UnsafeCell<*mut Free>,
}

unsafe impl Sync for Heap {} // one hart, one thread

impl Heap {
    pub const fn new() -> Heap {
        Heap {
            lists: UnsafeCell::new([null_mut(); CLASSES]),
            big: UnsafeCell::new(null_mut()),
        }
    }
}

fn class_of(size: usize) -> usize {
    let mut c = 0;
    while (16usize << c) < size {
        c += 1;
    }
    c
}

unsafe impl GlobalAlloc for Heap {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let size = l.size().max(l.align());
        if size <= 16 << (CLASSES - 1) {
            let c = class_of(size);
            let list = &mut (*self.lists.get())[c];
            if list.is_null() {
                // A page carved into blocks of this class (each aligned to its size).
                let Some(p) = crate::sys::sbrk(PAGE as u32) else {
                    return null_mut();
                };
                let bs = 16 << c;
                for k in (0..PAGE / bs).rev() {
                    let b = p.add(k * bs) as *mut Free;
                    (*b).next = *list;
                    *list = b;
                }
            }
            let b = *list;
            *list = (*b).next;
            return b as *mut u8;
        }
        let size = size.div_ceil(PAGE) * PAGE;
        let mut prev: *mut *mut Free = self.big.get();
        while !(*prev).is_null() {
            let b = *prev;
            if (*b).size >= size {
                *prev = (*b).next;
                return b as *mut u8;
            }
            prev = &mut (*b).next;
        }
        crate::sys::sbrk(size as u32).unwrap_or(null_mut())
    }

    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        let size = l.size().max(l.align());
        let b = p as *mut Free;
        if size <= 16 << (CLASSES - 1) {
            let list = &mut (*self.lists.get())[class_of(size)];
            (*b).next = *list;
            *list = b;
        } else {
            (*b).size = size.div_ceil(PAGE) * PAGE;
            (*b).next = *self.big.get();
            *self.big.get() = b;
        }
    }
}
