//! A loader for 32-bit little-endian RISC-V ELF executables: the loadable
//! segments, the entry point and the symbol table.

pub struct Segment {
    pub addr: u32,
    pub data: Vec<u8>,
    /// Bytes of zeros after the data (.bss).
    pub zero: u32,
}

pub struct Elf {
    pub entry: u32,
    pub segments: Vec<Segment>,
    pub symbols: Vec<(String, u32)>,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?))
}

impl Elf {
    pub fn parse(b: &[u8]) -> Result<Elf, String> {
        if b.get(0..4) != Some(b"\x7fELF") {
            return Err("not an ELF file".into());
        }
        if b.get(4..6) != Some(&[1, 1]) {
            return Err("not a 32-bit little-endian ELF file".into());
        }
        let bad = || "the ELF file is truncated".to_string();
        if u16_at(b, 18).ok_or_else(bad)? != 243 {
            return Err("not a RISC-V ELF file".into());
        }
        let entry = u32_at(b, 24).ok_or_else(bad)?;
        let phoff = u32_at(b, 28).ok_or_else(bad)? as usize;
        let shoff = u32_at(b, 32).ok_or_else(bad)? as usize;
        let phentsize = u16_at(b, 42).ok_or_else(bad)? as usize;
        let phnum = u16_at(b, 44).ok_or_else(bad)? as usize;
        let shentsize = u16_at(b, 46).ok_or_else(bad)? as usize;
        let shnum = u16_at(b, 48).ok_or_else(bad)? as usize;
        // Entries smaller than an ELF32 header entry would make every index
        // read the same bytes again: 65,535 copies of one big segment were
        // enough to run a browser tab out of memory.
        if phnum > 0 && phentsize < 32 {
            return Err(format!("the ELF file's program header entries are {phentsize} bytes (at least 32 expected)"));
        }
        if shnum > 0 && shentsize < 40 {
            return Err(format!("the ELF file's section header entries are {shentsize} bytes (at least 40 expected)"));
        }
        let mut segments = Vec::new();
        for i in 0..phnum {
            let p = phoff.checked_add(i * phentsize).ok_or_else(bad)?;
            if u32_at(b, p).ok_or_else(bad)? != 1 {
                continue; // PT_LOAD only
            }
            let off = u32_at(b, p + 4).ok_or_else(bad)? as usize;
            let paddr = u32_at(b, p + 12).ok_or_else(bad)?;
            let filesz = u32_at(b, p + 16).ok_or_else(bad)? as usize;
            let memsz = u32_at(b, p + 20).ok_or_else(bad)?;
            let data = b
                .get(off..off.checked_add(filesz).ok_or_else(bad)?)
                .ok_or_else(bad)?
                .to_vec();
            segments.push(Segment {
                addr: paddr,
                data,
                zero: memsz.saturating_sub(filesz as u32),
            });
        }
        // The symbol table, for tohost and for the page's labels.
        let mut symbols = Vec::new();
        for i in 0..shnum {
            let s = shoff.checked_add(i * shentsize).ok_or_else(bad)?;
            if u32_at(b, s + 4) != Some(2) {
                continue; // SHT_SYMTAB
            }
            let off = u32_at(b, s + 16).ok_or_else(bad)? as usize;
            let size = u32_at(b, s + 20).ok_or_else(bad)? as usize;
            let link = u32_at(b, s + 24).ok_or_else(bad)? as usize;
            let strtab = link
                .checked_mul(shentsize)
                .and_then(|x| x.checked_add(shoff))
                .ok_or_else(bad)?;
            let stroff = u32_at(b, strtab + 16).ok_or_else(bad)? as usize;
            for k in 0..size / 16 {
                let e = off.checked_add(k * 16).ok_or_else(bad)?;
                let name_at = stroff
                    .checked_add(u32_at(b, e).ok_or_else(bad)? as usize)
                    .ok_or_else(bad)?;
                let value = u32_at(b, e + 4).ok_or_else(bad)?;
                let end = b
                    .get(name_at..)
                    .and_then(|r| r.iter().position(|&c| c == 0))
                    .map(|n| name_at + n)
                    .ok_or_else(bad)?;
                let name = String::from_utf8_lossy(&b[name_at..end]).into_owned();
                if !name.is_empty() {
                    symbols.push((name, value));
                }
            }
        }
        Ok(Elf {
            entry,
            segments,
            symbols,
        })
    }

    pub fn symbol(&self, name: &str) -> Option<u32> {
        self.symbols
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| *v)
    }
}

#[cfg(test)]
pub mod tests {
    use super::Elf;

    /// A minimal ELF: one loadable segment of `code` at `addr`, entry at `addr`, no symbols.
    pub fn elf_with(addr: u32, code: &[u8]) -> Vec<u8> {
        let mut b = vec![0u8; 84];
        b[0..4].copy_from_slice(b"\x7fELF");
        b[4] = 1;
        b[5] = 1;
        b[6] = 1;
        b[16..18].copy_from_slice(&2u16.to_le_bytes());
        b[18..20].copy_from_slice(&243u16.to_le_bytes());
        b[24..28].copy_from_slice(&addr.to_le_bytes());
        b[28..32].copy_from_slice(&52u32.to_le_bytes());
        b[42..44].copy_from_slice(&32u16.to_le_bytes());
        b[44..46].copy_from_slice(&1u16.to_le_bytes());
        let ph = [
            1u32,
            84,
            addr,
            addr,
            code.len() as u32,
            code.len() as u32 + 16,
            7,
            4,
        ];
        for (k, w) in ph.iter().enumerate() {
            b[52 + 4 * k..56 + 4 * k].copy_from_slice(&w.to_le_bytes());
        }
        b.extend_from_slice(code);
        b
    }

    #[test]
    fn parses_and_rejects() {
        let e = Elf::parse(&elf_with(0x8000_0000, &[1, 2, 3, 4])).unwrap();
        assert_eq!(
            (e.entry, e.segments.len(), e.segments[0].zero),
            (0x8000_0000, 1, 16)
        );
        assert!(Elf::parse(b"\x7fELF").is_err());
        assert!(Elf::parse(&[0; 3]).is_err());
        let mut short = elf_with(0x8000_0000, &[1, 2, 3, 4]);
        short.truncate(60);
        assert!(Elf::parse(&short).is_err());
    }

    /// A program header entry size of 0 made all 65,535 entries read the same
    /// loadable segment, one copy each (gigabytes for a big segment).
    #[test]
    fn rejects_entry_sizes_too_small_to_be_real() {
        let mut b = elf_with(0x8000_0000, &[0; 1024]);
        b[42..44].copy_from_slice(&0u16.to_le_bytes());
        b[44..46].copy_from_slice(&u16::MAX.to_le_bytes());
        let err = Elf::parse(&b).err().expect("must be refused");
        assert!(err.contains("program header entries are 0 bytes"), "{err}");

        let mut b = elf_with(0x8000_0000, &[1, 2, 3, 4]);
        b[46..48].copy_from_slice(&0u16.to_le_bytes()); // section entry size
        b[48..50].copy_from_slice(&1000u16.to_le_bytes()); // section count
        assert!(Elf::parse(&b).is_err());
    }

    /// Offsets near 4 GiB must not wrap (usize is 32 bits in the browser).
    #[test]
    fn offsets_near_the_top_are_truncated_not_wrapped() {
        let mut b = elf_with(0x8000_0000, &[1, 2, 3, 4]);
        b[52 + 4..56 + 4].copy_from_slice(&u32::MAX.to_le_bytes()); // segment's file offset
        assert!(Elf::parse(&b).is_err());
        let mut b = elf_with(0x8000_0000, &[1, 2, 3, 4]);
        b[28..32].copy_from_slice(&(u32::MAX - 8).to_le_bytes()); // program header offset
        assert!(Elf::parse(&b).is_err());
    }
}
