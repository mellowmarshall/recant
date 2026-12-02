//! The hand-written programs of `programs/`: every one runs to its stop,
//! back-runs to the stop its `.expect` states while retracing the run step
//! for step (checked by `recant_emu::check`), and the set covers every
//! opcode and every trap.

use std::collections::BTreeSet;
use std::path::PathBuf;

use recant_emu::asm::{Program, assemble};
use recant_emu::check::{Expect, Report, check};
use recant_emu::isa::MNEMONICS;
use recant_emu::machine::Trap;

/// Every `programs/*.s` file: name (without `.s`), program, report.
fn programs() -> Vec<(String, Program, Report)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("programs");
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
            let r = check(&p, 100_000).unwrap_or_else(|e| panic!("{name}: {e}"));
            (name, p, r)
        })
        .collect()
}

#[test]
fn every_program_states_and_meets_its_stops() {
    let all = programs();
    assert!(all.len() >= 33 + 12 + 3, "only {} programs", all.len());
    for (name, p, _) in &all {
        let has = |f: fn(&Expect) -> bool| p.expects.iter().any(f);
        assert!(
            has(|e| matches!(e, Expect::Run(..))),
            "{name}: no `.expect run`"
        );
        assert!(
            has(|e| matches!(e, Expect::Back(..))),
            "{name}: no `.expect back`"
        );
    }
}

/// One `op_<mnemonic>.s` per opcode; each runs forward to its HALT and back
/// to the exact initial machine, except that a horizon's back run stops on
/// the horizon.
#[test]
fn one_program_per_opcode_runs_forward_and_back() {
    let all = programs();
    let ops: BTreeSet<String> = all
        .iter()
        .filter_map(|(n, ..)| n.strip_prefix("op_").map(str::to_uppercase))
        .collect();
    let want: BTreeSet<String> = MNEMONICS.iter().map(|m| m.to_string()).collect();
    assert_eq!(ops, want, "op_*.s files and opcodes differ");
    for (name, p, r) in all.iter().filter(|(n, ..)| n.starts_with("op_")) {
        let horizon = ["op_burn", "op_in_exch", "op_out_commit"].contains(&name.as_str());
        assert_eq!(r.run.0, Trap::THalt, "{name}: the run must end on HALT");
        if horizon {
            assert_eq!(r.back.0, Trap::THorizon, "{name}");
            assert!(r.back.1 < r.run.1, "{name}: stopped before the start");
        } else {
            assert_eq!(r.back, (Trap::TPc, r.run.1), "{name}");
            assert_eq!(
                r.end.with_dir(p.machine.dir),
                p.machine,
                "{name}: not the initial machine"
            );
        }
    }
}

/// Every opcode completes a step in some program; HALT stops one.
#[test]
fn programs_execute_every_opcode() {
    let all = programs();
    let done: BTreeSet<u32> = all.iter().flat_map(|(.., r)| r.executed.clone()).collect();
    let want: BTreeSet<u32> = (1..33).collect();
    assert_eq!(done, want);
    assert!(all.iter().any(|(.., r)| r.run.0 == Trap::THalt));
}

/// One `trap_<name>.s` per trap fires it; THorizon fires on the back run.
/// The stopping step leaving the machine unchanged is checked by `check`
/// for every stop of every program.
#[test]
fn one_program_per_trap_fires_it() {
    let all = programs();
    for t in Trap::ALL {
        let file = format!("trap_{}", t.to_string()[1..].to_lowercase());
        let (_, _, r) = all
            .iter()
            .find(|(n, ..)| *n == file)
            .unwrap_or_else(|| panic!("no {file}.s"));
        let fired = if t == Trap::THorizon {
            r.back.0
        } else {
            r.run.0
        };
        assert_eq!(fired, t, "{file}");
    }
    let stops: BTreeSet<String> = all
        .iter()
        .filter(|(n, ..)| n.starts_with("trap_"))
        .flat_map(|(.., r)| [r.run.0.to_string(), r.back.0.to_string()])
        .collect();
    assert_eq!(
        stops.len(),
        Trap::ALL.len(),
        "trap programs stop with {stops:?}"
    );
}

/// The binary on a real file: `--trace` prints one line per step and the
/// stop; `--check` agrees with the library.
#[test]
fn binary_traces_and_checks() {
    let exe = env!("CARGO_BIN_EXE_recant-emu");
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("programs/ex_loop.s");
    let out = std::process::Command::new(exe)
        .arg("--trace")
        .arg(&file)
        .output()
        .expect("run recant-emu");
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(
        lines[0].split_whitespace().collect::<Vec<_>>(),
        ["1", "F", "0", "ADDI", "r1,", "5", "r1:", "0", "->", "5"]
    );
    assert!(
        lines[21].ends_with("HALT                     stop THalt"),
        "{}",
        lines[21]
    );
    assert_eq!(lines[22], "stopped: THalt at step 22 (21 steps ran)");
    assert_eq!(lines[23], "pc=5 br=0 dir=fwd");
    assert_eq!(lines[24], "regs: r2=15");

    let back = std::process::Command::new(exe)
        .args(["--backward", "--steps", "3", "--trace"])
        .arg(&file)
        .output()
        .expect("run recant-emu");
    let text = String::from_utf8(back.stdout).unwrap();
    assert!(text.lines().next().unwrap().ends_with("stop TPc"), "{text}");

    let chk = std::process::Command::new(exe)
        .arg("--check")
        .arg(&file)
        .output()
        .expect("run recant-emu");
    assert_eq!(
        String::from_utf8(chk.stdout).unwrap().trim(),
        "ok: run stops with THalt after 21 steps; back run stops with TPc after 21 steps"
    );

    let back_chk = std::process::Command::new(exe)
        .args(["--backward", "--check"])
        .arg(&file)
        .output()
        .expect("run recant-emu");
    assert!(
        !back_chk.status.success(),
        "--backward --check must fail expectations for forward program"
    );
    let err = String::from_utf8(back_chk.stderr).unwrap();
    assert!(err.contains("at the run's stop"), "{err}");
}

/// The disassembly listing of every program assembles back to its words.
#[test]
fn listings_assemble_back() {
    for (name, p, _) in programs() {
        let text = recant_emu::disasm::disassemble(&p.machine.prog);
        let q = assemble(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(q.machine.prog, p.machine.prog, "{name}");
    }
}
