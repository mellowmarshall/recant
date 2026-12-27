//! What the core model's tests share: the programs, as machines.

#![allow(dead_code)] // each test binary uses part of it

pub mod arx256_reg;
/// ARX-256 (research-only, #1056) and the cipher provenance labels:
/// recant-engine's sources, std only.
#[path = "../../../recant-engine/src/arx256.rs"]
pub mod arx256_src;
pub mod chacha;
pub mod chacha_reg;
pub mod chacha_reg_src;
#[path = "../../../recant-engine/src/cipher.rs"]
pub mod cipher;
pub mod configs;
pub mod crc_table;
#[cfg(feature = "opt-in")]
pub mod dual;
pub mod kernels;
pub mod lane2;
pub mod lane2_pins;
#[cfg(feature = "opt-in")]
pub mod restated;
#[cfg(feature = "opt-in")]
pub mod restated_pins_crc32;
#[cfg(feature = "opt-in")]
pub mod restated_pins_dual;

/// rustc's LLVM IR of the lifter's fixtures, read by `chacha` and
/// `lifted.rs`: one copy of the module per test binary.
#[path = "../../../recant-lift/tests/support/ir.rs"]
pub mod ir;

use std::path::PathBuf;

use recant_core_model::energy::Baseline;
use recant_core_model::events::Bits;
use recant_core_model::pipeline::{Core, UnFetch};
use recant_core_model::timing::Timing;
use recant_emu::asm::assemble;
use recant_emu::machine::{Dir, Machine};

/// The default shape (the 10 MHz pick).
pub fn timing() -> Timing {
    Timing::at(10e6).expect("10 MHz pick gives a shape")
}

/// A core of shape `t` running `machines`, with dual issue if `dual`
/// (#404).
pub fn core(t: Timing, machines: Vec<Machine>, dual: bool) -> Core {
    let core = Core::new(t, UnFetch::Carried, machines);
    if dual { core.with_dual_issue() } else { core }
}

/// `b`, the bits of a run on a core of shape `t` with programs of `nregs`
/// registers, with the second lane's if `dual` (#404).
pub fn bits(t: &Timing, b: Bits, nregs: usize, dual: bool) -> Bits {
    if dual {
        b.with_second_lane(t, nregs)
    } else {
        b
    }
}

/// `named` in groups of at most `n`: names and machines.
pub fn groups(named: &[(String, Machine)], n: usize) -> Vec<(Vec<String>, Vec<Machine>)> {
    named.chunks(n).map(|c| c.iter().cloned().unzip()).collect()
}

/// Every `crates/recant-emu/programs/*.s`, assembled: its initial machine.
pub fn emu_programs() -> Vec<(String, Machine)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../recant-emu/programs");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("programs directory")
        .map(|e| e.expect("directory entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "s"))
        .collect();
    files.sort();
    files
        .into_iter()
        .map(|path| {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let src = std::fs::read_to_string(&path).expect("program source");
            let p = assemble(&src).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, p.machine)
        })
        .collect()
}

/// Every run line of spec/lang/examples, compiled by the backend: the
/// machine that runs `main` forward on the run's store.
pub fn examples() -> Vec<(String, Machine)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/lang/examples");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("spec/lang/examples")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.extension().is_some_and(|x| x == "rc"))
        .collect();
    files.sort();
    let mut out = Vec::new();
    for p in files {
        let file = p.file_name().unwrap().to_string_lossy().into_owned();
        let src = std::fs::read_to_string(&p).expect("readable");
        let runs = recant_ast::runs::runs(&src).unwrap_or_else(|e| panic!("{file}: {e}"));
        let parsed = recant_syntax::parse(&src).unwrap_or_else(|d| panic!("{file}: {d:?}"));
        let m = recant_mir::lower::lower(&parsed).unwrap_or_else(|d| panic!("{file}: {d:?}"));
        let checked = recant_mir::wf::check(&m).unwrap_or_else(|e| panic!("{file}: {e:?}"));
        let c = recant_backend::compile(&checked).unwrap_or_else(|e| panic!("{file}: {e}"));
        for (k, run) in runs.iter().enumerate() {
            out.push((format!("{file}#{k}"), c.load(&run.start, Dir::Forward)));
        }
    }
    out
}

/// The table-driven crc32's byte loop in RV32 instructions per byte: `lbu
/// xor zext.b slli add lw srli addi xor bne`, read from the firmware's
/// disassembly (the #341 review). Baseline A's report gives class shares,
/// not this count; it agrees with them: its 50 taken branches are the
/// loop's back edges (8 + 42 for the inputs' 9 and 43 bytes).
pub const TABLE_LOOP_PER_BYTE: f64 = 10.0;

/// Baseline A's table-driven crc32 row (#341, `Baseline::crc32_table`)
/// cut to its byte loop: [`TABLE_LOOP_PER_BYTE`] instructions per byte at
/// the run's mean energy and cycles per instruction (the loop's own share
/// of the run's energy is not measured apart).
pub fn table_loop(tb: &Baseline, bytes: f64) -> Baseline {
    let k = TABLE_LOOP_PER_BYTE * bytes / tb.retired;
    Baseline {
        energy: tb.energy * k,
        cycles: tb.cycles * k,
        retired: tb.retired * k,
        hz: tb.hz,
    }
}
