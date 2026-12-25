//! The firmware's memory image: the loadable segments of a little-endian
//! ELF32 RISC-V executable, laid out as the 32-bit words that the
//! testbench loads with `$readmemh`; and its function symbols, where
//! the measured CMOS count finds a function's code ([`crate::kernel`]).

use std::fmt::Write as _;

/// Why an ELF file cannot become a memory image.
#[derive(Debug, PartialEq, Eq)]
pub enum ElfError {
    /// Not a little-endian ELF32 RISC-V executable.
    NotRv32,
    /// A header or segment runs past the end of the file.
    Truncated,
    /// A loadable segment does not fit in the memory of the given bytes.
    TooLarge {
        /// One past the segment's last byte.
        end: u64,
        /// The memory size.
        memory: usize,
    },
}

impl std::fmt::Display for ElfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ElfError::NotRv32 => write!(f, "not a little-endian ELF32 RISC-V executable"),
            ElfError::Truncated => write!(f, "ELF file is truncated"),
            ElfError::TooLarge { end, memory } => {
                write!(f, "segment ends at {end:#x}, past the {memory}-byte memory")
            }
        }
    }
}

impl std::error::Error for ElfError {}

fn u16_at(b: &[u8], at: usize) -> Result<u16, ElfError> {
    let end = at.checked_add(2).ok_or(ElfError::Truncated)?;
    let s = b.get(at..end).ok_or(ElfError::Truncated)?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, ElfError> {
    let end = at.checked_add(4).ok_or(ElfError::Truncated)?;
    let s = b.get(at..end).ok_or(ElfError::Truncated)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn field_u32(b: &[u8], base: usize, off: usize) -> Result<u32, ElfError> {
    let at = base.checked_add(off).ok_or(ElfError::Truncated)?;
    u32_at(b, at)
}

const PT_LOAD: u32 = 1;
const EM_RISCV: u16 = 243;

/// The memory contents, `memory` bytes from address 0, with every
/// `PT_LOAD` segment's file bytes at its physical address and zeros
/// elsewhere (which also covers a segment's zero-filled tail).
pub fn memory_image(elf: &[u8], memory: usize) -> Result<Vec<u8>, ElfError> {
    if elf.get(0..6) != Some(&[0x7f, b'E', b'L', b'F', 1, 1][..]) || u16_at(elf, 18)? != EM_RISCV {
        return Err(ElfError::NotRv32);
    }
    let phoff = u32_at(elf, 28)? as usize;
    let phentsize = u16_at(elf, 42)? as usize;
    let phnum = u16_at(elf, 44)? as usize;
    let mut image = vec![0u8; memory];
    for i in 0..phnum {
        let ph = i
            .checked_mul(phentsize)
            .and_then(|off| phoff.checked_add(off))
            .ok_or(ElfError::Truncated)?;
        if u32_at(elf, ph)? != PT_LOAD {
            continue;
        }
        let offset = field_u32(elf, ph, 4)? as usize;
        let paddr = field_u32(elf, ph, 12)? as usize;
        let filesz = field_u32(elf, ph, 16)? as usize;
        let memsz = field_u32(elf, ph, 20)? as u64;
        let end = (paddr as u64)
            .checked_add(memsz.max(filesz as u64))
            .ok_or(ElfError::Truncated)?;
        if end > memory as u64 {
            return Err(ElfError::TooLarge { end, memory });
        }
        let file_end = offset.checked_add(filesz).ok_or(ElfError::Truncated)?;
        let bytes = elf.get(offset..file_end).ok_or(ElfError::Truncated)?;
        let dst_end = paddr.checked_add(filesz).ok_or(ElfError::Truncated)?;
        image[paddr..dst_end].copy_from_slice(bytes);
    }
    Ok(image)
}

/// The image as `$readmemh` text: one little-endian 32-bit word per line.
pub fn readmemh(image: &[u8]) -> String {
    let mut out = String::with_capacity(image.len().div_ceil(4) * 9);
    for word in image.chunks(4) {
        let mut w = [0u8; 4];
        w[..word.len()].copy_from_slice(word);
        let _ = writeln!(out, "{:08x}", u32::from_le_bytes(w));
    }
    out
}

/// A function symbol of an ELF: its name, address and size in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuncSym {
    /// The symbol's name, as the linker wrote it (mangled).
    pub name: String,
    /// Its first byte's address.
    pub addr: u32,
    /// Its size in bytes.
    pub size: u32,
}

const SHT_SYMTAB: u32 = 2;
const STT_FUNC: u8 = 2;

/// The function symbols (`STT_FUNC`) of the RV32 ELF's symbol table.
pub fn functions(elf: &[u8]) -> Result<Vec<FuncSym>, ElfError> {
    if elf.get(0..6) != Some(&[0x7f, b'E', b'L', b'F', 1, 1][..]) || u16_at(elf, 18)? != EM_RISCV {
        return Err(ElfError::NotRv32);
    }
    let shoff = u32_at(elf, 32)? as usize;
    let shentsize = u16_at(elf, 46)? as usize;
    let shnum = u16_at(elf, 48)? as usize;
    let section = |i: usize| {
        i.checked_mul(shentsize)
            .and_then(|off| shoff.checked_add(off))
            .ok_or(ElfError::Truncated)
    };
    let mut out = Vec::new();
    for i in 0..shnum {
        let sh = section(i)?;
        if field_u32(elf, sh, 4)? != SHT_SYMTAB {
            continue;
        }
        let off = field_u32(elf, sh, 16)? as usize;
        let size = field_u32(elf, sh, 20)? as usize;
        let link = field_u32(elf, sh, 24)? as usize;
        let end = off.checked_add(size).ok_or(ElfError::Truncated)?;
        if end > elf.len() || link >= shnum {
            return Err(ElfError::Truncated);
        }
        let strtab = section(link)?;
        let str_off = field_u32(elf, strtab, 16)? as usize;
        let str_size = field_u32(elf, strtab, 20)? as usize;
        let str_end = str_off.checked_add(str_size).ok_or(ElfError::Truncated)?;
        if str_end > elf.len() {
            return Err(ElfError::Truncated);
        }
        let mut e = off;
        while e.checked_add(16).is_some_and(|next| next <= end) {
            let info = *elf.get(e + 12).ok_or(ElfError::Truncated)?;
            if info & 0xf == STT_FUNC {
                let name_off = u32_at(elf, e)? as usize;
                let at = str_off.checked_add(name_off).ok_or(ElfError::Truncated)?;
                let tail = elf.get(at..str_end).ok_or(ElfError::Truncated)?;
                let nul = tail
                    .iter()
                    .position(|b| *b == 0)
                    .ok_or(ElfError::Truncated)?;
                out.push(FuncSym {
                    name: String::from_utf8_lossy(&tail[..nul]).into_owned(),
                    addr: u32_at(elf, e + 4)?,
                    size: u32_at(elf, e + 8)?,
                });
            }
            e += 16;
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_u16(buf: &mut [u8], at: usize, v: u16) {
        buf[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn put_u32(buf: &mut [u8], at: usize, v: u32) {
        buf[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn blank_rv32_elf(len: usize) -> Vec<u8> {
        let mut buf = vec![0u8; len];
        buf[0..6].copy_from_slice(&[0x7f, b'E', b'L', b'F', 1, 1]);
        put_u16(&mut buf, 18, EM_RISCV);
        buf
    }

    #[test]
    fn checked_reads_and_program_headers_reject_overflow_and_truncation() {
        assert_eq!(u16_at(&[], usize::MAX), Err(ElfError::Truncated));
        assert_eq!(u32_at(&[], usize::MAX - 1), Err(ElfError::Truncated));
        assert_eq!(readmemh(&[1, 2, 3]), "00030201\n");

        let mut bad_ph = blank_rv32_elf(64);
        put_u32(&mut bad_ph, 28, u32::MAX);
        put_u16(&mut bad_ph, 42, 32);
        put_u16(&mut bad_ph, 44, 2);
        assert_eq!(memory_image(&bad_ph, 64), Err(ElfError::Truncated));

        let mut bad_seg = blank_rv32_elf(96);
        put_u32(&mut bad_seg, 28, 52);
        put_u16(&mut bad_seg, 42, 32);
        put_u16(&mut bad_seg, 44, 1);
        put_u32(&mut bad_seg, 52, PT_LOAD);
        put_u32(&mut bad_seg, 56, u32::MAX);
        put_u32(&mut bad_seg, 64, 0);
        put_u32(&mut bad_seg, 68, 16);
        put_u32(&mut bad_seg, 72, 16);
        assert_eq!(memory_image(&bad_seg, 64), Err(ElfError::Truncated));
    }

    #[test]
    fn functions_bounds_symtab_entries_and_rejects_bad_ranges() {
        let mut elf = blank_rv32_elf(176);
        put_u32(&mut elf, 32, 52);
        put_u16(&mut elf, 46, 40);
        put_u16(&mut elf, 48, 2);

        put_u32(&mut elf, 56, SHT_SYMTAB);
        put_u32(&mut elf, 68, 132);
        put_u32(&mut elf, 72, 20);
        put_u32(&mut elf, 76, 1);

        put_u32(&mut elf, 108, 168);
        put_u32(&mut elf, 112, 8);

        put_u32(&mut elf, 132, 1);
        put_u32(&mut elf, 136, 0x100);
        put_u32(&mut elf, 140, 8);
        elf[144] = STT_FUNC;

        put_u32(&mut elf, 148, 1);
        put_u32(&mut elf, 152, 0x200);
        put_u32(&mut elf, 156, 4);
        elf[160] = STT_FUNC;

        elf[168..176].copy_from_slice(b"\0foo\0bar");

        let syms = functions(&elf).expect("bounded symtab");
        let want = vec![FuncSym {
            name: "foo".to_string(),
            addr: 0x100,
            size: 8,
        }];
        assert_eq!(syms, want);

        let mut past_eof = elf.clone();
        put_u32(&mut past_eof, 72, 64);
        assert_eq!(functions(&past_eof), Err(ElfError::Truncated));

        let mut short_strtab = elf.clone();
        put_u32(&mut short_strtab, 112, 4);
        assert_eq!(functions(&short_strtab), Err(ElfError::Truncated));

        let mut strtab_past_eof = elf.clone();
        put_u32(&mut strtab_past_eof, 112, 16);
        assert_eq!(functions(&strtab_past_eof), Err(ElfError::Truncated));

        let mut bad_link = elf;
        put_u32(&mut bad_link, 76, u32::MAX);
        assert_eq!(functions(&bad_link), Err(ElfError::Truncated));
    }
}
