//! The CRC-32 workload: its inputs, its golden results from
//! recant-workloads, and the firmware build (crates/recant-baseline/firmware).

use crate::{design, elf};
use recant_workloads::crc32;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The inputs the firmware checksums, in order: the published check
/// inputs of `crates/recant-workloads/tests/standard_vectors.rs`. The
/// firmware's `INPUTS` must be the same (checked by a test below).
pub const INPUTS: [&[u8]; 2] = [b"123456789", b"The quick brown fox jumps over the lazy dog"];

/// The golden results: `recant_workloads::crc32::checksum` of each input.
pub fn golden() -> Vec<u32> {
    INPUTS.iter().map(|i| crc32::checksum(i)).collect()
}

/// The firmware crate's directory.
pub fn firmware_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("firmware")
}

/// Build the firmware (release, `riscv32im-unknown-none-elf`) into
/// `target`, and write its memory image as `$readmemh` text to `hex`.
/// Returns the ELF's path.
pub fn build(target: &Path, hex: &Path) -> Result<PathBuf, String> {
    let status = Command::new("cargo")
        .args(["build", "--release", "--locked"])
        .current_dir(firmware_dir())
        .env("CARGO_TARGET_DIR", target)
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err(format!("firmware build failed: {status}"));
    }
    let elf_path = target.join("riscv32im-unknown-none-elf/release/crc32");
    let bytes = std::fs::read(&elf_path).map_err(|e| format!("{}: {e}", elf_path.display()))?;
    let image = elf::memory_image(&bytes, design::MEMORY_BYTES).map_err(|e| e.to_string())?;
    std::fs::write(hex, elf::readmemh(&image)).map_err(|e| format!("{}: {e}", hex.display()))?;
    Ok(elf_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_checksums_the_same_inputs() {
        let src = std::fs::read_to_string(firmware_dir().join("src/main.rs")).unwrap();
        let line = src.lines().find(|l| l.starts_with("const INPUTS")).unwrap();
        let quoted: Vec<&str> = line.split('"').skip(1).step_by(2).collect();
        let host: Vec<&str> = INPUTS
            .iter()
            .map(|i| std::str::from_utf8(i).unwrap())
            .collect();
        assert_eq!(quoted, host);
    }

    #[test]
    fn golden_values_are_the_published_ones() {
        // zlib.crc32 of the same strings (standard_vectors.rs)
        assert_eq!(golden(), [0xCBF4_3926, 0x414F_A339]);
    }
}
