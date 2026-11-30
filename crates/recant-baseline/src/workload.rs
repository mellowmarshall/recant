//! The workloads: their golden results from recant-workloads, and the
//! firmware build (crates/recant-baseline/firmware). Which kernel runs on
//! which inputs is [`crate::suite`], the files the firmware also includes.

use crate::{elf, memory_map, suite};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The golden results of workload `index` ([`suite::NAMES`]): the suite
/// run on the host with the recant-workloads crate's kernels.
pub fn golden(index: usize) -> Vec<u32> {
    let mut out = Vec::new();
    suite::run(index, |w| out.push(w));
    out
}

/// The index of the workload named `name`.
pub fn index(name: &str) -> Option<usize> {
    suite::NAMES.iter().position(|&n| n == name)
}

/// The firmware crate's directory.
pub fn firmware_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("firmware")
}

/// The firmware's build target, and the kernel harness's
/// (`crate::kernel_harness`): the lifter's default target
/// (`recant_lift::llvm::RUSTC_TARGET`, RV32IM, `riscv32im-unknown-none-elf`),
/// so a lifted program and its CMOS count come from IR of one target and
/// one set of flags (#543).
pub const TARGET: &str = recant_lift::llvm::RUSTC_TARGET;

/// Build the firmware (`firmware` profile of the root workspace, for
/// [`TARGET`]) with the Cargo `features` (the CORE-V image's `xcv`,
/// [`crate::core::SIMD`]) into `target`, and write its memory image as
/// `$readmemh` text to `hex`. Returns the ELF's path, as cargo reports it
/// (the firmware crate's one binary).
pub fn build(target: &Path, hex: &Path, features: &[&str]) -> Result<PathBuf, String> {
    let mut c = Command::new("cargo");
    c.args([
        "build",
        "--locked",
        "--profile",
        "firmware",
        "--target",
        TARGET,
        "--message-format=json-render-diagnostics",
    ]);
    if !features.is_empty() {
        c.args(["--features", &features.join(",")]);
    }
    let out = c
        .arg("--manifest-path")
        .arg(firmware_dir().join("Cargo.toml"))
        .current_dir(firmware_dir())
        .env("CARGO_TARGET_DIR", target)
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    if !out.status.success() {
        return Err(format!("firmware build failed: {}", out.status));
    }
    let elf_path = executables(&String::from_utf8_lossy(&out.stdout))
        .pop()
        .ok_or("the firmware build reported no executable")?;
    let bytes = std::fs::read(&elf_path).map_err(|e| format!("{}: {e}", elf_path.display()))?;
    let image = elf::memory_image(&bytes, memory_map::MEMORY_BYTES).map_err(|e| e.to_string())?;
    std::fs::write(hex, elf::readmemh(&image)).map_err(|e| format!("{}: {e}", hex.display()))?;
    Ok(elf_path)
}

/// The `"executable"` paths of cargo's JSON messages (`null` for
/// artifacts that are not executables); cargo escapes no character of a
/// plain path.
pub fn executables(messages: &str) -> Vec<PathBuf> {
    const KEY: &str = "\"executable\":\"";
    messages
        .lines()
        .filter_map(|l| {
            let rest = &l[l.find(KEY)? + KEY.len()..];
            Some(PathBuf::from(&rest[..rest.find('"')?]))
        })
        .collect()
}

/// The firmware's link script, `firmware/link.x`: generated from
/// [`memory_map::MEMORY_BYTES`] by `recant-link-script`
/// (`scripts/generate/all.sh`).
pub fn link_script() -> String {
    let bytes = memory_map::MEMORY_BYTES;
    format!(
        r#"/* GENERATED from crates/recant-baseline/firmware/src/memory_map.rs by crates/recant-baseline (recant-link-script); do not edit */
/* {kib} KiB of RAM at address 0, PicoRV32's PROGADDR_RESET. The testbench
   memory is the same size and starts zeroed, and it loads the image in
   place, so .data needs no startup copy and .bss no clearing. The heap
   runs from the end of the image to {stack_kib} KiB below the top, where
   the stack starts. */
MEMORY {{ RAM : ORIGIN = 0x00000000, LENGTH = {bytes} }}
ENTRY(_start)
SECTIONS {{
  .text : {{ KEEP(*(.text.start)) *(.text .text.*) }} > RAM
  .rodata : {{ *(.rodata .rodata.*) *(.srodata .srodata.*) }} > RAM
  .data : {{ *(.data .data.*) *(.sdata .sdata.*) }} > RAM
  .bss (NOLOAD) : {{ *(.bss .bss.*) *(.sbss .sbss.*) }} > RAM
  /DISCARD/ : {{ *(.comment) *(.eh_frame*) *(.riscv.attributes) }}
  _stack_top = ORIGIN(RAM) + LENGTH(RAM);
  _heap_start = ALIGN(16);
}}
ASSERT(_heap_start <= _stack_top - {stack}, "the image overlaps the stack")
"#,
        kib = bytes / 1024,
        stack = memory_map::STACK_BYTES,
        stack_kib = memory_map::STACK_BYTES / 1024,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::suite::{checksum, control};

    #[test]
    fn golden_values_are_the_kernels_on_the_inputs() {
        // the published values themselves are checked once, in
        // recant-workloads' tests; here the suite must be the kernels
        // applied to the inputs, in order
        use recant_workloads::{adler32, crc32};
        let crc: Vec<u32> = checksum::CRC32.iter().map(|i| crc32::checksum(i)).collect();
        let adler: Vec<u32> = checksum::ADLER32
            .iter()
            .map(|i| adler32::checksum(i))
            .collect();
        assert_eq!(golden(index("crc32").unwrap()), crc);
        // the table workload checksums the same inputs (#341)
        assert_eq!(golden(index("crc32_table").unwrap()), crc);
        assert_eq!(golden(index("adler32").unwrap()), adler);
    }

    #[test]
    fn pid_golden_starts_as_worked_by_hand() {
        let words = golden(index("pid").unwrap());
        assert_eq!(words.len(), control::PID_SAMPLES / 2);
        let u: Vec<i16> = words
            .iter()
            .flat_map(|w| [*w as u16 as i16, (*w >> 16) as u16 as i16])
            .collect();
        // u[0] = Kp e = 0.5 * 16384 (no integral yet, no derivative on the
        // first sample); u[1]: e = 16384 - 1024 (y[1] = 8192 / 8),
        // 0.5 e + I (0.125 * 16384) - 0.25 * 1024 = 9472
        assert_eq!(&u[..2], &[8192, 9472]);
        // after the step down at sample 16 the output goes negative
        assert!(u[16..].iter().any(|&v| v < 0), "{u:?}");
        assert!(golden(suite::NAMES.len()).is_empty());
    }

    #[test]
    fn results_fit_the_testbench() {
        for (w, name) in suite::NAMES.iter().enumerate() {
            let n = golden(w).len();
            assert!(
                n > 0 && n <= memory_map::RESULT_WORDS,
                "{name}: {n} results"
            );
        }
    }
}
