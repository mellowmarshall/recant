use crate::fir_filter_ir::{UMIN_ARGS, edit, standalone, symbol, whole};
use recant_backend::exec::Outcome;
use recant_emu::machine::Dir as EmuDir;
use recant_lift::Lifted;
use recant_mir::{interp, ir::Dir};
use recant_workloads::fir::{filter, filter_into};

const CAPS: [(&str, u32); 3] = [("taps.0", 4), ("x.0", 8), ("y.0", 8)];

const SCAN: [(&str, u32); 3] = [("taps.0", 8), ("x.0", 8), ("y.0", 8)];

const LOWPASS: [i16; 4] = [-300, -200, 0, 500];

const SIGNAL: [i16; 8] = [-11400, -8100, -6600, 4200, -2400, 600, 9600, -3000];

pub(crate) fn lift(ir: &str, caps: &[(&str, u32)]) -> Lifted {
    recant_lift::lift_with(ir, &symbol(ir), caps).unwrap_or_else(|e| panic!("filter_into: {e}"))
}

fn junk(k: usize) -> i16 {
    (0x5A17u16.wrapping_mul(k as u16 + 3) ^ 0x8001) as i16
}

pub(crate) fn run_case(l: &Lifted, taps: &[i16], x: &[i16], y_len: usize) {
    let w = l.memory.as_ref().expect("wrapped FIR memory");
    let c = recant_mir::wf::check(&w.module).expect("well-formed R-MIR");
    let p = recant_backend::compile_mem(&c, w.msize()).expect("PISA-T");
    let vars = w.module.vars.len();
    let [ta, xa, ya] = &w.memory.arrays[..] else {
        panic!("three slice arrays");
    };
    let budget = ta.len().max(xa.len()).max(ya.len());
    let mut start = w.store(l, &[taps.len() as u32, x.len() as u32, y_len as u32]);
    start.resize(vars + w.msize() as usize, 0);
    for (a, v) in [(ta, taps), (xa, x)] {
        for (k, &s) in v.iter().enumerate() {
            start[vars + a.base as usize + k] = u32::from(s as u16);
        }
    }
    let mut y: Vec<i16> = (0..ya.len() as usize).map(junk).collect();
    for (k, &s) in y.iter().enumerate() {
        start[vars + ya.base as usize + k] = u32::from(s as u16);
    }
    let shadow = ya.shadow.expect("a written slice has a shadow") as usize;
    for region in [Some(shadow), ya.history.map(|h| h as usize)]
        .into_iter()
        .flatten()
    {
        for k in 0..ya.len() as usize {
            start[vars + region + k] = 0x2468_ACE1u32.wrapping_add((region + k) as u32);
        }
    }
    let mut end = start.clone();
    filter_into(taps, x, &mut y[..y_len]);
    for (k, &s) in y.iter().enumerate() {
        end[vars + ya.base as usize + k] = u32::from(s as u16);
    }
    for (word, &slot) in w.memory.words.iter().zip(&w.inputs) {
        end[slot] = start[vars + w.memory.address(word) as usize];
    }
    let what = format!("taps {}, x {}, y {y_len}", taps.len(), x.len());
    assert_eq!(
        interp::run(&c, Dir::Forward, l.fuel(), budget, &start),
        Ok(end.clone()),
        "{what}"
    );
    assert_eq!(
        interp::run(&c, Dir::Backward, l.fuel(), budget, &end),
        Ok(start.clone()),
        "{what}"
    );
    for (from, to, dir) in [
        (&start, &end, EmuDir::Forward),
        (&end, &start, EmuDir::Backward),
    ] {
        match p.run(p.load(from, dir), 20_000_000) {
            Outcome::Done(got) => assert_eq!(&got, to, "{what}, {dir:?}"),
            outcome => panic!("{what}, {dir:?}: {outcome:?}"),
        }
    }
    if y_len == x.len() && !taps.is_empty() {
        assert_eq!(&y[..y_len], filter(taps, x), "{what}");
    }
}

#[test]
fn fir_filter_into_real_rv32_runs_in_both_directions() {
    let l = lift(whole(), &CAPS);
    assert_eq!(l.slices.len(), 3);
    assert_eq!(l.panics.len(), 2);
    assert_eq!(l.unrolled.len(), 9);
    let saturating = [i16::MIN; 4];
    let cases: [(&[i16], &[i16], usize); 7] = [
        (&LOWPASS, &SIGNAL, 8),
        (&saturating, &saturating, 4),
        (&[i16::MAX, i16::MIN, i16::MAX, i16::MIN], &SIGNAL, 8),
        (&LOWPASS[..1], &SIGNAL, 3),
        (&LOWPASS, &SIGNAL[..2], 8),
        (&[], &SIGNAL, 5),
        (&LOWPASS, &[], 0),
    ];
    for (taps, x, y_len) in cases {
        run_case(&l, taps, x, y_len);
    }
}

#[test]
fn fir_filter_into_standalone_crate_lifts_at_the_scan_capacity() {
    let ir = standalone();
    assert_eq!(ir.matches(UMIN_ARGS).count(), 1);
    let l = lift(ir, &SCAN);
    assert_eq!(l.unrolled.len(), 9);
    run_case(&l, &LOWPASS, &SIGNAL, 8);
    run_case(&l, &[i16::MIN; 8], &[i16::MIN; 8], 8);
}

fn refusal(ir: &str, needle: &str, f: impl FnOnce(&str) -> String) -> String {
    let bad = edit(ir, needle, f);
    recant_lift::lift_with(&bad, &symbol(&bad), &CAPS)
        .map(|_| ())
        .unwrap_err()
        .to_string()
}

#[test]
fn fir_filter_into_refuses_its_near_misses_by_name() {
    let y = "%y.0, i32 noundef range";
    let aliased = refusal(whole(), y, |line| {
        line.replacen(
            "ptr noalias nofree noundef nonnull writeonly",
            "ptr nofree noundef nonnull writeonly",
            1,
        )
    });
    assert!(
        aliased.contains("`%y.0` that is not `noalias`"),
        "{aliased}"
    );
    let bytes = refusal(whole(), y, |line| {
        let (head, tail) = line.split_once("%y.0, ").expect("the y pair");
        format!(
            "{head}%y.0, {}",
            tail.replacen("range(i32 0, 1073741824)", "range(i32 0, -2147483648)", 1)
        )
    });
    assert!(
        bytes.contains("a mutable slice parameter `%y.0`"),
        "{bytes}"
    );
    let uncapped = recant_lift::lift_with(whole(), &symbol(whole()), &CAPS[..2])
        .unwrap_err()
        .to_string();
    assert!(uncapped.contains("`%y.0` of run-time length"), "{uncapped}");
    for (what, to) in [
        (
            "a 64-bit argument range",
            "@llvm.umin.i32(i32 range(i64 0, 1073741824) %x.1",
        ),
        (
            "an argument range on umax",
            "@llvm.umax.i32(i32 range(i32 0, 1073741824) %x.1",
        ),
    ] {
        let e = refusal(standalone(), UMIN_ARGS, |line| {
            line.replacen(UMIN_ARGS, to, 1)
        });
        assert!(e.contains("a line of no allowed shape"), "{what}: {e}");
    }
}
