use crate::key_gen_ir;
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::{interp, ir::Dir};
use recant_workloads::wavelet::{MAX_INT_INPUT, d4_forward_int, d4_inverse_int};

type Emit<'a> = &'a mut dyn FnMut(u32);

fn emit_i32(emit: Emit, values: impl IntoIterator<Item = i32>) {
    values.into_iter().for_each(|v| emit(v as u32));
}

fn emit_halves(emit: Emit, values: impl IntoIterator<Item = i16>) {
    let mut iter = values.into_iter();
    while let Some(lo) = iter.next() {
        let hi = iter.next().unwrap_or(0);
        emit(u32::from(lo as u16) | (u32::from(hi as u16) << 16));
    }
}

#[allow(dead_code)]
#[path = "../../../recant-baseline/firmware/src/suite/dsp.rs"]
mod dsp;

fn ir() -> &'static str {
    key_gen_ir::ir(env!("CARGO_MANIFEST_DIR"), env!("CARGO_TARGET_TMPDIR"))
}

fn symbol(ir: &str) -> String {
    key_gen_ir::symbol(ir, "recant_workloads", "wavelet", "d4_forward_int_inplace")
}

fn lift(ir: &str, capacity: u32) -> Lifted {
    recant_lift::lift_with(ir, &symbol(ir), &[("x.0", capacity)])
        .unwrap_or_else(|e| panic!("D4 at capacity {capacity}: {e}"))
}

fn interleaved(x: &[i32]) -> Vec<u32> {
    let (s, d) = d4_forward_int(x);
    assert_eq!(d4_inverse_int(&s, &d), x);
    s.into_iter()
        .zip(d)
        .flat_map(|(s, d)| [s as u32, d as u32])
        .collect()
}

#[test]
fn wavelet_real_rv32_runs_in_both_directions() {
    let l = lift(ir(), dsp::LEN as u32);
    let w = l.memory.as_ref().expect("wrapped D4 memory");
    assert_eq!(l.unrolled.len(), 3);
    let c = recant_mir::wf::check(&w.module).expect("well-formed R-MIR");
    recant_mir::park::check(&c).expect("park flags");
    let p = recant_backend::compile_mem(&c, w.msize()).expect("PISA-T");
    let baseline = dsp::SIGNAL.map(i32::from);
    let extremes: Vec<_> = (0..14)
        .map(|i| {
            if i % 3 == 0 {
                MAX_INT_INPUT
            } else {
                -MAX_INT_INPUT
            }
        })
        .collect();
    let vars = w.module.vars.len();
    for x in [
        &baseline[..],
        &baseline[..4],
        &baseline[..9],
        &baseline[..18],
        &extremes,
        &[],
    ] {
        let mut start = w.store(&l, &[x.len() as u32]);
        start.extend(x.iter().map(|&v| v as u32));
        start.resize(vars + dsp::LEN, 0x71b4_fe39);
        start.resize(vars + w.msize() as usize, 0);
        let mut end = start.clone();
        if x.len() >= 4 && x.len().is_multiple_of(2) {
            end[vars..vars + x.len()].copy_from_slice(&interleaved(x));
        }
        for (word, &slot) in w.memory.words.iter().zip(&w.inputs) {
            end[slot] = start[vars + w.memory.address(word) as usize];
        }
        assert_eq!(
            interp::run(&c, Dir::Forward, l.fuel(), 64, &start),
            Ok(end.clone())
        );
        assert_eq!(
            interp::run(&c, Dir::Backward, l.fuel(), 64, &end),
            Ok(start.clone())
        );
        for (from, to, dir) in [
            (&start, &end, EmuDir::Forward),
            (&end, &start, EmuDir::Backward),
        ] {
            match p.run(p.load(from, dir), 10_000_000) {
                Outcome::Done(got) => assert_eq!(&got, to, "{dir:?}, len {}", x.len()),
                outcome => panic!("{dir:?}, len {}: {outcome:?}", x.len()),
            }
        }
    }
}

#[test]
fn wavelet_refuses_a_write_to_a_readonly_slice() {
    let ir = ir();
    let sym = symbol(ir);
    let bad = key_gen_ir::edit(ir, &sym, "%x.0, i32 noundef range", |line| {
        line.replacen("nonnull align 4", "nonnull readonly align 4", 1)
    });
    let err = recant_lift::lift_with(&bad, &sym, &[("x.0", 64)]).unwrap_err();
    assert!(err.to_string().contains("store into slice"), "{err}");
}
