//! Memory that remembers which of its 4 KiB pages changed, so that snapshots
//! can share every page that did not. RAM and the disk are both kept this way:
//! a kernel that has booted touches a few hundred pages between snapshots, not
//! the whole of its 16 MiB.

use std::rc::Rc;

pub const PAGE: usize = 4096;

#[derive(Default, Clone)]
pub struct Paged {
    pub bytes: Vec<u8>,
    /// One bit per page: written since the last snapshot.
    dirty: Vec<u64>,
}

/// The pages of a `Paged` at one moment, shared with neighbouring snapshots
/// wherever they are the same.
pub type Pages = Vec<Rc<[u8]>>;

impl Paged {
    pub fn new(size: usize) -> Paged {
        let size = size.div_ceil(PAGE) * PAGE;
        let pages = size / PAGE;
        Paged {
            bytes: vec![0; size],
            dirty: vec![u64::MAX; pages.div_ceil(64)],
        }
    }

    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Records a write of `len` bytes at `at` (call it for every write).
    #[inline]
    pub fn mark(&mut self, at: usize, len: usize) {
        let (first, last) = (at / PAGE, (at + len.max(1) - 1) / PAGE);
        for p in first..=last {
            if let Some(w) = self.dirty.get_mut(p / 64) {
                *w |= 1 << (p % 64);
            }
        }
    }

    /// Writes `data` at `at`, marking the pages.
    pub fn write(&mut self, at: usize, data: &[u8]) {
        self.bytes[at..at + data.len()].copy_from_slice(data);
        self.mark(at, data.len());
    }

    /// Takes a snapshot, sharing the pages that did not change since `prev`
    /// (which must be the snapshot taken, or restored, last).
    pub fn snapshot(&mut self, prev: Option<&Pages>) -> Pages {
        let n = self.bytes.len() / PAGE;
        let mut out = Vec::with_capacity(n);
        for p in 0..n {
            let changed = self.dirty[p / 64] & (1 << (p % 64)) != 0;
            match prev {
                Some(prev) if !changed && prev.len() == n => out.push(prev[p].clone()),
                _ => out.push(Rc::from(&self.bytes[p * PAGE..(p + 1) * PAGE])),
            }
        }
        self.dirty.fill(0);
        out
    }

    /// Puts back a snapshot. `is_last` says it is the newest snapshot kept, so
    /// later snapshots can share with it; otherwise every page counts as changed.
    pub fn restore(&mut self, pages: &Pages, is_last: bool) {
        for (p, page) in pages.iter().enumerate() {
            self.bytes[p * PAGE..(p + 1) * PAGE].copy_from_slice(page);
        }
        self.dirty.fill(if is_last { 0 } else { u64::MAX });
    }

    /// How many distinct pages a list of snapshots holds (for the memory meter).
    pub fn distinct(snaps: &[&Pages]) -> usize {
        let mut seen = std::collections::HashSet::new();
        for s in snaps {
            for p in s.iter() {
                seen.insert(Rc::as_ptr(p) as *const u8 as usize);
            }
        }
        seen.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_share_unchanged_pages() {
        let mut m = Paged::new(4 * PAGE);
        let a = m.snapshot(None);
        m.write(PAGE + 5, &[7]);
        let b = m.snapshot(Some(&a));
        assert!(Rc::ptr_eq(&a[0], &b[0]));
        assert!(!Rc::ptr_eq(&a[1], &b[1]));
        assert_eq!(b[1][5], 7);
        m.write(PAGE + 5, &[9]);
        m.restore(&b, true);
        assert_eq!(m.bytes[PAGE + 5], 7);
        let c = m.snapshot(Some(&b));
        assert!(Rc::ptr_eq(&b[1], &c[1]));
        assert_eq!(Paged::distinct(&[&a, &b, &c]), 5);
    }
}
