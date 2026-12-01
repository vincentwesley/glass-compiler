//! Builds a Glass OS disk image: the file system laid out in
//! `packages/kernel/os/kernel/fs.h`, with one root directory holding the
//! console device and the given files.
//!
//! Block 0 is the superblock, block 1 the 64 inodes, block 2 the free-block
//! bitmap; files start at block 3. The image is written trimmed (its trailing
//! empty blocks left off); `expand` puts them back before the disk is used.

pub const BSIZE: usize = 4096;
pub const FSMAGIC: u32 = 0x5341_4C47; // "GLAS"
pub const NINODES: u32 = 64;
pub const NDIRECT: usize = 12;
pub const NINDIRECT: usize = BSIZE / 4;
pub const DIRSIZ: usize = 30;
pub const ROOTINO: u32 = 1;
pub const T_DIR: u16 = 1;
pub const T_FILE: u16 = 2;
pub const T_DEV: u16 = 3;
const INODE_SIZE: usize = 64;
const DIRENT_SIZE: usize = 32;

struct Image {
    data: Vec<u8>,
    next: u32,
    size: u32,
}

impl Image {
    fn block(&mut self, b: u32) -> &mut [u8] {
        &mut self.data[b as usize * BSIZE..(b as usize + 1) * BSIZE]
    }

    fn alloc(&mut self) -> Result<u32, String> {
        if self.next >= self.size {
            return Err("the disk is full".into());
        }
        let b = self.next;
        self.next += 1;
        self.block(2)[b as usize / 8] |= 1 << (b % 8);
        Ok(b)
    }

    fn put_u32(&mut self, at: usize, v: u32) {
        self.data[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// Writes inode `inum` with `contents`, allocating its blocks.
    fn inode(&mut self, inum: u32, ty: u16, contents: &[u8]) -> Result<(), String> {
        let blocks = contents.len().div_ceil(BSIZE);
        if blocks > NDIRECT + NINDIRECT {
            return Err("a file is too large".into());
        }
        let mut addrs = [0u32; NDIRECT + 1];
        let mut indirect = Vec::new();
        for (i, chunk) in contents.chunks(BSIZE).enumerate() {
            let b = self.alloc()?;
            self.block(b)[..chunk.len()].copy_from_slice(chunk);
            if i < NDIRECT {
                addrs[i] = b;
            } else {
                indirect.push(b);
            }
        }
        if !indirect.is_empty() {
            let ib = self.alloc()?;
            addrs[NDIRECT] = ib;
            for (k, b) in indirect.into_iter().enumerate() {
                self.put_u32(ib as usize * BSIZE + 4 * k, b);
            }
        }
        let at = BSIZE + inum as usize * INODE_SIZE;
        self.data[at..at + 2].copy_from_slice(&ty.to_le_bytes());
        self.data[at + 2..at + 4].copy_from_slice(&1u16.to_le_bytes()); // nlink
        self.put_u32(at + 4, contents.len() as u32);
        for (k, a) in addrs.iter().enumerate() {
            self.put_u32(at + 8 + 4 * k, *a);
        }
        Ok(())
    }
}

/// An image of `blocks` blocks holding `files` (name, contents), trimmed.
pub fn mkfs(files: &[(String, Vec<u8>)], blocks: u32) -> Result<Vec<u8>, String> {
    if files.len() + 2 >= NINODES as usize {
        return Err("too many files".into());
    }
    let mut img = Image {
        data: vec![0; blocks as usize * BSIZE],
        next: 3,
        size: blocks,
    };
    for b in 0..3 {
        img.block(2)[b / 8] |= 1 << (b % 8);
    }
    for (k, v) in [FSMAGIC, blocks, NINODES, 1, 2, 3].into_iter().enumerate() {
        img.put_u32(4 * k, v);
    }
    let mut dir = Vec::new();
    let mut entry = |inum: u32, name: &str| -> Result<(), String> {
        if name.is_empty() || name.len() > DIRSIZ || name.contains('/') {
            return Err(format!("bad file name {name:?}"));
        }
        let mut e = [0u8; DIRENT_SIZE];
        e[..2].copy_from_slice(&(inum as u16).to_le_bytes());
        e[2..2 + name.len()].copy_from_slice(name.as_bytes());
        dir.extend_from_slice(&e);
        Ok(())
    };
    entry(ROOTINO, ".")?;
    entry(2, "console")?;
    for (k, (name, _)) in files.iter().enumerate() {
        entry(3 + k as u32, name)?;
    }
    img.inode(2, T_DEV, &[])?;
    for (k, (_, contents)) in files.iter().enumerate() {
        img.inode(3 + k as u32, T_FILE, contents)?;
    }
    img.inode(ROOTINO, T_DIR, &dir)?;
    let used = img.next as usize * BSIZE;
    img.data.truncate(used);
    Ok(img.data)
}

/// A trimmed image back at its full size (from its superblock).
pub fn expand(mut img: Vec<u8>) -> Result<Vec<u8>, String> {
    let word = |k: usize| {
        img.get(4 * k..4 * k + 4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    };
    if word(0) != Some(FSMAGIC) {
        return Err("not a Glass OS disk image".into());
    }
    let size = word(1).unwrap() as usize * BSIZE;
    if size < img.len() || size > 64 << 20 {
        return Err("a bad disk size".into());
    }
    img.resize(size, 0);
    Ok(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout() {
        let big: Vec<u8> = (0..(NDIRECT + 3) * BSIZE).map(|i| i as u8).collect();
        let img = mkfs(
            &[("a".into(), b"hi".to_vec()), ("big".into(), big.clone())],
            256,
        )
        .unwrap();
        let img = expand(img).unwrap();
        assert_eq!(img.len(), 256 * BSIZE);
        // The root directory's entries: ".", "console", "a", "big".
        let root = BSIZE + INODE_SIZE;
        assert_eq!(u16::from_le_bytes([img[root], img[root + 1]]), T_DIR);
        let size = u32::from_le_bytes(img[root + 4..root + 8].try_into().unwrap());
        assert_eq!(size as usize, 4 * DIRENT_SIZE);
        // "big" uses its indirect block for the last three blocks.
        let ino = BSIZE + 4 * INODE_SIZE;
        let ind = u32::from_le_bytes(
            img[ino + 8 + 4 * NDIRECT..ino + 12 + 4 * NDIRECT]
                .try_into()
                .unwrap(),
        );
        assert_ne!(ind, 0);
        let last = u32::from_le_bytes(
            img[ind as usize * BSIZE + 8..ind as usize * BSIZE + 12]
                .try_into()
                .unwrap(),
        );
        assert_eq!(
            img[last as usize * BSIZE + 5],
            big[(NDIRECT + 2) * BSIZE + 5]
        );
    }
}
