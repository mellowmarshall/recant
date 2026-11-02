//! The CRC-32 workload: its golden results from recant-workloads, and the
//! firmware build (crates/recant-baseline/firmware). The inputs are
//! [`crate::inputs`], the file the firmware also includes.

use crate::inputs::INPUTS;
use crate::{elf, memory_map};
use recant_workloads::crc32;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The golden results: `recant_workloads::crc32::checksum` of each input.
pub fn golden() -> Vec<u32> {
    INPUTS.iter().map(|i| crc32::checksum(i)).collect()
}

/// The firmware crate's directory.
pub fn firmware_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("firmware")
}

/// The firmware's build target.
pub const TARGET: &str = "riscv32im-unknown-none-elf";

/// Build the firmware (`firmware` profile of the root workspace, for
/// [`TARGET`]) into `target`, and write its memory image as `$readmemh`
/// text to `hex`. Returns the ELF's path.
pub fn build(target: &Path, hex: &Path) -> Result<PathBuf, String> {
    let status = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--profile",
            "firmware",
            "--target",
            TARGET,
        ])
        .arg("--manifest-path")
        .arg(firmware_dir().join("Cargo.toml"))
        .current_dir(firmware_dir())
        .env("CARGO_TARGET_DIR", target)
        .status()
        .map_err(|e| format!("cargo: {e}"))?;
    if !status.success() {
        return Err(format!("firmware build failed: {status}"));
    }
    let elf_path = target.join(TARGET).join("firmware/crc32");
    let bytes = std::fs::read(&elf_path).map_err(|e| format!("{}: {e}", elf_path.display()))?;
    let image = elf::memory_image(&bytes, memory_map::MEMORY_BYTES).map_err(|e| e.to_string())?;
    std::fs::write(hex, elf::readmemh(&image)).map_err(|e| format!("{}: {e}", hex.display()))?;
    Ok(elf_path)
}

/// The firmware's link script, `firmware/link.x`: generated from
/// [`memory_map::MEMORY_BYTES`] by `recant-link-script`
/// (`scripts/generate/all.sh`).
pub fn link_script() -> String {
    let bytes = memory_map::MEMORY_BYTES;
    format!(
        r#"/* GENERATED from crates/recant-baseline/firmware/src/memory_map.rs by crates/recant-baseline (recant-link-script); do not edit */
/* {kib} KiB of RAM at address 0, PicoRV32's PROGADDR_RESET. The testbench
   memory is the same size; the stack starts at its top. */
MEMORY {{ RAM : ORIGIN = 0x00000000, LENGTH = {bytes} }}
ENTRY(_start)
SECTIONS {{
  .text : {{ KEEP(*(.text.start)) *(.text .text.*) }} > RAM
  .rodata : {{ *(.rodata .rodata.*) *(.srodata .srodata.*) }} > RAM
  .data : {{ *(.data .data.*) *(.sdata .sdata.*) }} > RAM
  .bss (NOLOAD) : {{ *(.bss .bss.*) *(.sbss .sbss.*) }} > RAM
  /DISCARD/ : {{ *(.comment) *(.eh_frame*) *(.riscv.attributes) }}
  _stack_top = ORIGIN(RAM) + LENGTH(RAM);
}}
ASSERT(SIZEOF(.data) == 0 && SIZEOF(.bss) == 0, "the firmware has no startup copy for .data/.bss")
"#,
        kib = bytes / 1024
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn golden_values_are_the_published_ones() {
        // zlib.crc32 of the same strings (standard_vectors.rs)
        assert_eq!(golden(), [0xCBF4_3926, 0x414F_A339]);
    }
}
