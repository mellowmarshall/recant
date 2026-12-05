//! Production `recant_workloads::harmonic::{power, exceeds, Detection::flags}`
//! (#1229) on RV32IM LLVM IR from the whole `recant-workloads` library
//! (`opt-level=1`, `debuginfo=0`) and standalone `harmonic.rs` + `fft.rs`
//! (`debuginfo=0` and `debuginfo=2`). Verifies forward and backward
//! bit-exact runs on BOTH R-MIR and compiled PISA-T against native Rust
//! across boundary inputs (`Cq15` extremes, `u64` extremes, exact ties of
//! `den·p = num·p1` and their neighbours, every IEEE 519 class, every
//! `thd` × `individual` pattern), clean ancilla recovery, zero `Burn`,
//! sound near-miss refusals by name, and semantic IR mutants that lift and
//! disagree with native Rust.

use crate::harmonic_ir::{self, Reading};
use crate::key_gen_ir;
use recant_backend::Compiled;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_lift::wrap::FUEL;
use recant_mir::interp::{Stop, run};
use recant_mir::ir::Dir;
use recant_mir::wf::Checked;
use recant_workloads::fft::Cq15;
use recant_workloads::harmonic::{self, Detection, IEEE519, Ratio};

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg0_ir() -> &'static str {
    harmonic_ir::standalone_dbg0(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_ir() -> &'static str {
    harmonic_ir::standalone_dbg2(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn dbg2_cut(sym: fn(&str) -> String) -> (String, String) {
    harmonic_ir::dbg2_cut(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"), sym)
}

fn lift_fn(ir: &str, sym: &str) -> Lifted {
    recant_lift::lift(ir, sym).unwrap_or_else(|e| panic!("{sym}: {e}"))
}

/// The data memory of a `Detection` (`crate::memory`'s fields of a
/// fixed-offset pointer: one data word per byte, each field whole in the
/// word of its first byte): `individual` at byte 20 and `thd` at byte 24,
/// as RV32IM lays them out; every other word a filler byte.
fn image(individual: u32, thd: bool) -> [u32; 32] {
    let mut m: [u32; 32] = std::array::from_fn(|i| u32::from(0xc3 ^ (i as u8).wrapping_mul(29)));
    m[20] = individual;
    m[24] = u32::from(thd);
    m
}

/// A lifted program ready to run: its checked R-MIR (the memory wrapper's
/// for `flags`) and, when asked, its PISA-T.
struct Prog<'l> {
    l: &'l Lifted,
    checked: Checked<'l>,
    pisa: Option<Compiled>,
}

fn prog(l: &Lifted, with_pisa: bool) -> Prog<'_> {
    let checked = match &l.memory {
        Some(w) => recant_mir::wf::check(&w.module).expect("wrapper checked"),
        None => l.checked().expect("checked"),
    };
    let pisa = with_pisa.then(|| match &l.memory {
        Some(w) => recant_backend::compile_mem(&checked, w.msize()).expect("compiles"),
        None => recant_backend::compile(&checked).expect("compiles"),
    });
    assert!(!format!("{:?}", l.module).contains("Burn"), "zero Burn");
    Prog { l, checked, pisa }
}

/// Run `p` forward on the integer inputs `args` and, for `flags`, the
/// `Detection` data words `mem`: its result words, after checking the backward
/// run gives the start back, the inputs and memory unchanged, every
/// ancilla 0, and PISA-T both ways the same as R-MIR. A stop is returned.
fn exec(p: &Prog<'_>, args: &[u32], mem: Option<&[u32; 32]>) -> Result<Vec<u32>, Stop> {
    let l = p.l;
    // each input variable and the word it ends with: an argument as it
    // started, a loaded word its field
    let (start, outs, ins): (Vec<u32>, Vec<usize>, Vec<(usize, u32)>) = match &l.memory {
        Some(w) => {
            let a = &w.memory.arrays[0];
            let fields = mem.expect("Detection data words");
            let mut start = w.store(l, args);
            let vars = start.len();
            start.resize(vars + w.msize() as usize, 0);
            start[vars + a.base as usize..][..32].copy_from_slice(fields);
            let outs = l
                .outputs
                .iter()
                .map(|&o| w.var(l, o).expect("out"))
                .collect();
            let loaded = w.memory.words.iter().map(|x| fields[x.index as usize]);
            (start, outs, w.inputs.iter().copied().zip(loaded).collect())
        }
        None => {
            let start = l.store(args);
            let ins = (0..args.len()).map(|k| (k, start[k])).collect();
            (start, l.outputs.clone(), ins)
        }
    };
    let end = run(&p.checked, Dir::Forward, FUEL, 64, &start)?;
    assert_eq!(
        run(&p.checked, Dir::Backward, FUEL, 64, &end),
        Ok(start.clone()),
        "R-MIR backward restores the start"
    );
    let vars = match &l.memory {
        Some(w) => w.module.vars.len(),
        None => end.len(),
    };
    assert_eq!(end[vars..], start[vars..], "memory unchanged");
    for (k, &v) in end[..vars].iter().enumerate() {
        match (ins.iter().find(|(i, _)| *i == k), outs.contains(&k)) {
            (Some(&(_, want)), _) => assert_eq!(v, want, "input {k}"),
            (None, false) => assert_eq!(v, 0, "clean ancilla at {k}"),
            _ => {}
        }
    }
    if let Some(pisa) = &p.pisa {
        for (from, to, dir) in [
            (&start[..], &end[..], EmuDir::Forward),
            (&end[..], &start[..], EmuDir::Backward),
        ] {
            match pisa.run(pisa.load(from, dir), 2_000_000) {
                Outcome::Done(got) => assert_eq!(got, to, "PISA-T {dir:?}"),
                other => panic!("PISA-T {dir:?}: {other:?}"),
            }
        }
    }
    Ok(outs.iter().map(|&o| end[o]).collect())
}

fn power_args(c: Cq15) -> [u32; 2] {
    [u32::from(c.re as u16), u32::from(c.im as u16)]
}

fn exceeds_args(p: u64, p1: u32, r: Ratio) -> [u32; 5] {
    [p as u32, (p >> 32) as u32, p1, r.num, r.den]
}

/// `exceeds` as the product build computes it (`overflow-checks=off`):
/// native `harmonic::exceeds` when `den·p` fits in `u64`, else its wrapped
/// product.
fn exceeds_ref(p: u64, p1: u32, r: Ratio) -> bool {
    match u64::from(r.den).checked_mul(p) {
        Some(_) => harmonic::exceeds(p, p1, r),
        None => u64::from(r.den).wrapping_mul(p) > u64::from(r.num) * u64::from(p1),
    }
}

/// `power`'s boundary inputs: every pair of `Cq15` extremes, then mixed signs.
fn power_cases() -> Vec<Cq15> {
    let parts = [-32768, -32767, -1, 0, 1, 32767];
    let mut out: Vec<Cq15> = parts
        .iter()
        .flat_map(|&re| parts.iter().map(move |&im| Cq15 { re, im }))
        .collect();
    out.extend(
        [(12345, -23456), (-181, 181), (-32768, 23170), (256, -256)]
            .map(|(re, im)| Cq15 { re, im }),
    );
    out
}

/// `exceeds`' boundary inputs: `u64` extremes, `p1 = 0`, every IEEE 519
/// ratio, and each exact tie `den·p = num·p1` with `p` one either side.
fn exceeds_cases() -> Vec<(u64, u32, Ratio)> {
    let mut ratios: Vec<Ratio> = IEEE519.iter().flat_map(|l| [l.individual, l.thd]).collect();
    ratios.extend(
        [
            (0, 0),
            (1, 1),
            (0, 1),
            (1, 0),
            (0xffff, 0xffff),
            (u32::MAX, u32::MAX),
        ]
        .map(|(num, den)| Ratio { num, den }),
    );
    let ps = [
        0,
        1,
        2,
        0x7fff_ffff,
        0x8000_0000,
        0xffff_ffff,
        1 << 32,
        (1 << 36) - 1,
        u64::MAX,
    ];
    let p1s = [0, 1, 400, 0x8000_0000, u32::MAX];
    let mut out = Vec::new();
    for &r in &ratios {
        for &p in &ps {
            for &p1 in &p1s {
                out.push((p, p1, r));
            }
        }
    }
    for l in IEEE519 {
        for r in [l.individual, l.thd] {
            for k in [1u32, 7, 1 << 10] {
                let (p, p1) = (u64::from(r.num) * u64::from(k), r.den * k);
                for p in [p - 1, p, p + 1] {
                    out.push((p, p1, r));
                }
            }
        }
    }
    out
}

const INDIVIDUAL: [u32; 4] = [0, 1 << 2, 0xffff_fffe, u32::MAX];

fn native_flags(individual: u32, thd: bool) -> u32 {
    Detection {
        powers: Vec::new(),
        harmonic_power: 0x0123_4567_89ab_cdef,
        individual,
        thd,
    }
    .flags()
}

#[test]
fn harmonic_functions_lift_and_run_bit_exact_on_both_engines() {
    let (ir, s0, s2) = (ir(), dbg0_ir(), dbg2_ir());
    type Sym = fn(&str) -> String;
    let syms: [(&str, Sym, usize, bool); 3] = [
        ("power", harmonic_ir::power, 2, false),
        ("exceeds", harmonic_ir::exceeds, 5, false),
        ("flags", harmonic_ir::flags, 2, true),
    ];
    for (name, sym, inputs, mem) in syms {
        let whole = recant_lift::lift(s2, &sym(s2)).expect_err(name).to_string();
        assert!(whole.contains(harmonic_ir::DBG2_SWITCH), "{name}: {whole}");
        let l = lift_fn(ir, &sym(ir));
        assert_eq!(l.inputs.len(), inputs, "{name} input words");
        assert_eq!(l.outputs.len(), 1, "{name} one result word");
        assert_eq!(l.memory.is_some(), mem, "{name} memory");
        let (cut, s2_sym) = dbg2_cut(sym);
        for (what, other, s) in [
            ("standalone dbg0", s0, sym(s0)),
            ("standalone dbg2", cut.as_str(), s2_sym),
        ] {
            let o = lift_fn(other, &s);
            assert_eq!(
                o.stats.llvm_instructions, l.stats.llvm_instructions,
                "{name}: whole crate vs {what}"
            );
            assert_eq!(o.inputs, l.inputs, "{name}: {what} inputs");
        }
    }

    let l_power = lift_fn(ir, &harmonic_ir::power(ir));
    let p_power = prog(&l_power, true);
    for c in power_cases() {
        let want = harmonic::power(c);
        assert!(want <= 1 << 31, "{c:?}: P within the wrapping return range");
        let got = exec(&p_power, &power_args(c), None).expect("power runs");
        assert_eq!(got, [want], "power({c:?})");
    }

    let l_exceeds = lift_fn(ir, &harmonic_ir::exceeds(ir));
    let p_exceeds = prog(&l_exceeds, true);
    let cases = exceeds_cases();
    assert_eq!(cases.len(), 702, "exceeds cases");
    let (mut native, mut ties) = (0, 0);
    for (p, p1, r) in cases {
        let want = exceeds_ref(p, p1, r);
        native += usize::from(u64::from(r.den).checked_mul(p).is_some());
        ties +=
            usize::from(u64::from(r.den).checked_mul(p) == Some(u64::from(r.num) * u64::from(p1)));
        let got = exec(&p_exceeds, &exceeds_args(p, p1, r), None).expect("exceeds runs");
        assert_eq!(got, [u32::from(want)], "exceeds({p:#x}, {p1:#x}, {r:?})");
    }
    assert!(native > 600 && ties > 24, "{native} native, {ties} ties");

    let l_flags = lift_fn(ir, &harmonic_ir::flags(ir));
    let w = l_flags.memory.as_ref().expect("flags reads %self");
    let named: Vec<(&str, u32, u32)> = w
        .memory
        .arrays
        .iter()
        .map(|a| (a.param.as_str(), a.bytes, a.width))
        .collect();
    assert_eq!(named, [("self", 32, 8)], "one 32-byte readonly struct");
    let read: Vec<(u32, u32)> = w.memory.words.iter().map(|x| (x.index, x.width)).collect();
    assert_eq!(read, [(20, 32), (24, 8)], "individual at 20, thd at 24");
    assert!(
        !format!("{:?}", w.module).contains("Burn"),
        "wrapper zero Burn"
    );
    let p_flags = prog(&l_flags, true);
    for thd in [false, true] {
        for individual in INDIVIDUAL {
            let got = exec(&p_flags, &[], Some(&image(individual, thd))).expect("flags runs");
            assert_eq!(
                got,
                [native_flags(individual, thd)],
                "flags({individual:#x}, {thd})"
            );
        }
    }
}

#[test]
fn harmonic_near_misses_are_refused_and_mutants_disagree() {
    let ir = ir();
    for m in harmonic_ir::near_misses(ir) {
        let whole = recant_lift::lift(&m.ir, &m.sym)
            .expect_err(m.what)
            .to_string();
        let named = match m.reading {
            Reading::Whole => whole,
            Reading::TwoWord => {
                assert!(whole.contains("type `i64`"), "{}: {whole}", m.what);
                recant_lift::two64::read(&m.ir, &m.sym)
                    .expect_err(m.what)
                    .to_string()
            }
        };
        assert!(named.contains(m.names(false)), "{}: {named}", m.what);
    }

    let mutants = harmonic_ir::mutants(ir);
    assert_eq!(mutants.len(), 7);
    for m in mutants {
        let l = lift_fn(&m.ir, &m.sym);
        let p = prog(&l, false);
        let (got, want) = match m.fn_name {
            "power" => {
                let c = Cq15 { re: -3, im: 5 };
                (exec(&p, &power_args(c), None), vec![harmonic::power(c)])
            }
            "exceeds" => {
                // den·p with bit 63 set tells `sgt` and swapped operands
                // apart; 7 > 3·3 but 7 > 3 + 3 tells `add` apart
                let (x, p1, r) = match m.what.contains("`add`") {
                    true => (7, 3, Ratio { num: 3, den: 1 }),
                    false => (u64::MAX, 1, Ratio { num: 2, den: 1 }),
                };
                let want = u32::from(harmonic::exceeds(x, p1, r));
                (exec(&p, &exceeds_args(x, p1, r), None), vec![want])
            }
            "flags" => {
                let mem = image(u32::MAX, true);
                (
                    exec(&p, &[], Some(&mem)),
                    vec![native_flags(u32::MAX, true)],
                )
            }
            other => panic!("unexpected mutant target {other}"),
        };
        assert!(
            matches!(got, Ok(ref s) if s != &want),
            "mutant `{}`: {got:?} vs {want:?}",
            m.what
        );
    }
}
