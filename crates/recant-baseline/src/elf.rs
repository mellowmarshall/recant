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
    let s = b.get(at..at + 2).ok_or(ElfError::Truncated)?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, ElfError> {
    let s = b.get(at..at + 4).ok_or(ElfError::Truncated)?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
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
        let ph = phoff + i * phentsize;
        if u32_at(elf, ph)? != PT_LOAD {
            continue;
        }
        let offset = u32_at(elf, ph + 4)? as usize;
        let paddr = u32_at(elf, ph + 12)? as usize;
        let filesz = u32_at(elf, ph + 16)? as usize;
        let memsz = u32_at(elf, ph + 20)? as u64;
        let end = paddr as u64 + memsz.max(filesz as u64);
        if end > memory as u64 {
            return Err(ElfError::TooLarge { end, memory });
        }
        let bytes = elf
            .get(offset..offset + filesz)
            .ok_or(ElfError::Truncated)?;
        image[paddr..paddr + filesz].copy_from_slice(bytes);
    }
    Ok(image)
}

/// The image as `$readmemh` text: one little-endian 32-bit word per line.
pub fn readmemh(image: &[u8]) -> String {
    let mut out = String::with_capacity(image.len() / 4 * 9);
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
    let section = |i: usize| shoff + i * shentsize;
    let mut out = Vec::new();
    for i in 0..shnum {
        let sh = section(i);
        if u32_at(elf, sh + 4)? != SHT_SYMTAB {
            continue;
        }
        let (off, size) = (
            u32_at(elf, sh + 16)? as usize,
            u32_at(elf, sh + 20)? as usize,
        );
        let strtab = section(u32_at(elf, sh + 24)? as usize);
        let str_off = u32_at(elf, strtab + 16)? as usize;
        for e in (off..off + size).step_by(16) {
            let info = *elf.get(e + 12).ok_or(ElfError::Truncated)?;
            if info & 0xf != STT_FUNC {
                continue;
            }
            let at = str_off + u32_at(elf, e)? as usize;
            let tail = elf.get(at..).ok_or(ElfError::Truncated)?;
            let end = tail
                .iter()
                .position(|b| *b == 0)
                .ok_or(ElfError::Truncated)?;
            out.push(FuncSym {
                name: String::from_utf8_lossy(&tail[..end]).into_owned(),
                addr: u32_at(elf, e + 4)?,
                size: u32_at(elf, e + 8)?,
            });
        }
    }
    Ok(out)
}
