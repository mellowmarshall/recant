//! Results written through `&mut` scalars (#51, `recant_lift::memory`,
//! `recant_lift::ptr_use`): the fixture `recant-lift-kernels/src/scalars.rs`
//! compiled by rustc for RV32IM, whose six algorithm steps write through
//! `&mut u32`, `&mut u16`, `&mut i16` and `&mut u8` (write-only
//! out-parameters with `ret void` and beside a returned word,
//! read-modify-writes, two `noalias` parameters at once). Each lifts with
//! its form, and runs with its data memory on the R-MIR interpreter and
//! as PISA-T on the backend, forward and backward, against native code
//! (`crate::arrays::check`: every variable and data word at its end, so
//! no ancilla is left dirty). The one-line near misses are refused by
//! name, and the IR mutants lift but run unlike native code. The
//! checker's twins are in recant-smt `tests/certs/mut_scalars.rs`.

use crate::arrays::{check, wrapped};
use crate::mut_scalars_ir::{KERNELS, MUTANTS, NEAR_MISSES, SOURCE, STEP_NEAR_MISSES, edit, sym};
use crate::support::words;
use recant_lift::wrap::FUEL;
use recant_lift::{Error, Lifted};
use recant_mir::interp::run;
use recant_mir::ir::Dir;

#[path = "../../../recant-lift-kernels/src/scalars.rs"]
mod native;

/// The fixture's RV32IM IR, compiled once per test binary.
fn ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| crate::ir::compile_crate_default(SOURCE, "scalars", 0))
}

fn lifted(ir: &str, name: &str) -> Lifted {
    recant_lift::lift(ir, &sym(ir, name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// One run of a kernel from the words `w`: its integer arguments, its
/// data memory (one zero-extended word per `&mut` scalar), and native
/// code's returned words and stored words.
type Case = (Vec<u32>, Vec<u32>, Vec<u32>, Vec<u32>);

fn case(name: &str, w: &[u32]) -> Case {
    match name {
        "divmod10" => {
            let (mut q, mut r) = (w[1], w[2]);
            native::divmod10(w[0], &mut q, &mut r);
            (vec![w[0]], vec![w[1], w[2]], vec![], vec![q, r])
        }
        "add_carry" => {
            let mut c = w[3];
            let s = native::add_carry(w[0], w[1], w[2], &mut c);
            (w[..3].to_vec(), vec![w[3]], vec![s], vec![c])
        }
        "xorshift32" => {
            let mut s = w[0];
            let x = native::xorshift32(&mut s);
            (vec![], vec![w[0]], vec![x], vec![s])
        }
        "fletcher16_byte" => {
            let (mut a, mut b, byte) = (w[0] as u16, w[1] as u16, w[2] as u8);
            let mem = vec![u32::from(a), u32::from(b)];
            native::fletcher16_byte(&mut a, &mut b, byte);
            (
                vec![u32::from(byte)],
                mem,
                vec![],
                vec![u32::from(a), u32::from(b)],
            )
        }
        "ema_q15" => {
            let (mut acc, x) = (w[0] as i16, w[1] as i16);
            let mem = vec![u32::from(acc as u16)];
            native::ema_q15(&mut acc, x);
            (
                vec![u32::from(x as u16)],
                mem,
                vec![],
                vec![u32::from(acc as u16)],
            )
        }
        "lfsr8" => {
            let mut s = w[0] as u8;
            let mem = vec![u32::from(s)];
            let out = native::lfsr8(&mut s);
            (vec![], mem, vec![u32::from(out)], vec![u32::from(s)])
        }
        _ => unreachable!("{name}"),
    }
}

/// The words of each run: the edges (zero, all ones, carries out, `i16`
/// signs) and a seeded sweep.
fn runs() -> Vec<[u32; 4]> {
    let mut out = vec![
        [0; 4],
        [u32::MAX; 4],
        [u32::MAX, 1, 0, 7],
        [u32::MAX, 0, 1, 0],
        [0x8000, 0x7fff, 254, 0],
        [0x7fff, 0x8000, 255, 1],
        [254, 254, 255, 2],
    ];
    out.extend(
        words(4 * 48, 51)
            .chunks(4)
            .map(|c| [c[0], c[1], c[2], c[3]]),
    );
    out
}

/// Each kernel's form on the real IR: the pointer parameters' attributes
/// (write-only parameters carry `writeonly`, read-modify-written ones do
/// not), the inputs' and results' widths, and the data words it touches
/// and stores.
#[test]
fn each_mut_scalar_form_lifts_with_its_shape() {
    let ir = ir();
    type Shape = (&'static str, bool, &'static [u32], &'static [u32], u32);
    let shapes: [Shape; 6] = [
        ("divmod10", true, &[32, 32, 32], &[32, 32], 2),
        ("add_carry", true, &[32, 32, 32, 32], &[32, 32], 1),
        ("xorshift32", false, &[32], &[32, 32], 1),
        ("fletcher16_byte", false, &[8, 16, 16], &[16, 16], 2),
        ("ema_q15", false, &[16, 16], &[16], 1),
        ("lfsr8", false, &[8], &[8, 8], 1),
    ];
    assert_eq!(shapes.map(|s| s.0), KERNELS);
    for (name, write_only, inputs, outs, words) in shapes {
        let s = format!("@{}(", sym(ir, name));
        let def = ir.lines().find(|l| l.contains(&s)).expect("define");
        let ptrs: Vec<&str> = def.split("ptr ").skip(1).collect();
        assert!(!ptrs.is_empty(), "{name}");
        for p in &ptrs {
            for a in ["noalias", "captures(none)", "dereferenceable("] {
                assert!(p.contains(a), "{name}: {a} in `{p}`");
            }
            assert_eq!(p.contains("writeonly"), write_only, "{name}: `{p}`");
        }
        let l = lifted(ir, name);
        assert_eq!((&l.inputs[..], &l.out_widths[..]), (inputs, outs), "{name}");
        let w = wrapped(&l);
        assert_eq!(
            (w.msize(), w.memory.words.len() as u32),
            (words, words),
            "{name}"
        );
        assert!(w.memory.words.iter().all(|x| x.stored), "{name}");
    }
}

/// Every kernel on every run gives native code's results on the
/// interpreter and the backend, both ways.
#[test]
fn mut_scalar_kernels_match_native_both_ways() {
    let ir = ir();
    for name in KERNELS {
        let l = lifted(ir, name);
        for w in runs() {
            let (args, mem, rets, stored) = case(name, &w);
            check(&l, &args, &mem, &rets, &stored);
        }
    }
}

/// Each near miss is refused by the lifter, naming the words given.
#[test]
fn mut_scalar_near_misses_are_refused_by_name() {
    let ir = ir();
    for (what, name, change, names) in NEAR_MISSES {
        let bad = edit(ir, name, change);
        let msg = match recant_lift::lift(&bad, &sym(ir, name)) {
            Err(Error::Unsupported { construct, .. }) => construct,
            Err(e) => panic!("{what}: not refused by name: {e}"),
            Ok(_) => panic!("{what}: lifted"),
        };
        for n in names {
            assert!(msg.contains(n), "{what}: `{n}` in `{msg}`");
        }
    }
}

/// A `readonly` or `writeonly` parameter reached through a
/// `getelementptr` step is refused by name; the step alone lifts.
#[test]
fn promises_are_kept_through_steps() {
    let ir = ir();
    for (name, step, promise, want) in STEP_NEAR_MISSES {
        let stepped = edit(ir, name, step);
        recant_lift::lift(&stepped, &sym(ir, name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        match recant_lift::lift(&edit(&stepped, name, promise), &sym(ir, name)) {
            Err(Error::Unsupported { construct, .. }) => {
                assert!(construct.contains(want), "`{want}` in `{construct}`");
            }
            Err(e) => panic!("{name}: not refused by name: {e}"),
            Ok(_) => panic!("{name}: lifted"),
        }
    }
}

/// The results of `l`'s forward run on the interpreter: the returned
/// words, then the data memory (the stored words). Two lifts' variable
/// layouts may differ; their results may not.
fn results(l: &Lifted, args: &[u32], mem: &[u32]) -> Vec<u32> {
    let w = wrapped(l);
    let c = recant_mir::wf::check(&w.module).expect("checked");
    let mut start = w.store(l, args);
    start.extend_from_slice(mem);
    let end = run(&c, Dir::Forward, FUEL, 64, &start).expect("runs");
    let rets = l.out_widths.len() - w.memory.words.len();
    let mut out: Vec<u32> = l.outputs[..rets].iter().map(|&o| end[o]).collect();
    out.extend_from_slice(&end[w.module.vars.len()..]);
    out
}

/// Each IR mutant lifts with the original's shape, but on some run its
/// results differ from native code's (which the original lift's match).
#[test]
fn mut_scalar_ir_mutants_run_unlike_native() {
    let ir = ir();
    for (name, change) in MUTANTS {
        let (good, bad) = (lifted(ir, name), lifted(&edit(ir, name, change), name));
        assert_eq!(
            (&bad.inputs, &bad.out_widths),
            (&good.inputs, &good.out_widths)
        );
        let differs = runs().iter().any(|w| {
            let (args, mem, rets, stored) = case(name, w);
            let want: Vec<u32> = rets.into_iter().chain(stored).collect();
            assert_eq!(results(&good, &args, &mem), want, "{name}");
            results(&bad, &args, &mem) != want
        });
        assert!(differs, "{name}: the mutant `{}` ran as native", change.1);
    }
}
