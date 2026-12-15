//! Regions that change more than 64 words (issue #2149): by slots once
//! kept the written slots in one `usize`, so a 65th changed slot
//! overflowed its shift. A record swap of 33, 64 and 100 words a side
//! optimizes, and the module runs equal to the original forward and
//! backward on R-MIR and `recant-emu`; by slots orders 70 changed slots
//! exactly.

use recant_backend::exec::Outcome;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;
use recant_opt::gf2::{Affine, Bits, Mat};
use recant_opt::pass;
use recant_opt::{cost, pipeline, serial, synth};

const EMU_LIMIT: u64 = 1_000_000;

/// The issue's program: a struct of `n` `u32` fields, and `a <=> b`.
fn swap_src(n: usize) -> String {
    let fields: Vec<String> = (0..n).map(|i| format!("w{i}: u32")).collect();
    format!(
        "edition \"2027\"\nstruct W {{ {} }}\na: W\nb: W\nfn main() {{\n  a <=> b\n}}\n",
        fields.join(", ")
    )
}

fn lower_rc(src: &str) -> Module {
    let p = recant_syntax::parse_checked(src).unwrap_or_else(|d| panic!("{d:?}"));
    recant_mir::lower::lower(&p).unwrap_or_else(|e| panic!("{e:?}"))
}

/// Start stores: all 0, a ramp, and a spread of bits.
fn starts(words: usize) -> Vec<Vec<u32>> {
    let ramp = (0..words as u32).map(|i| i + 1).collect();
    let spread = (0..words as u32)
        .map(|i| i.wrapping_mul(0x9E37_79B9) ^ 0xA5A5_0F0F)
        .collect();
    vec![vec![0; words], ramp, spread]
}

/// `opt` runs as `orig` does, forward and backward, on R-MIR and on
/// `recant-emu`, from every store of `starts`.
fn assert_same(orig: &Module, opt: &Module) {
    let ca = wf::check(orig).expect("original well formed");
    let cb = wf::check(opt).expect("optimized well formed");
    let ea = recant_backend::compile(&ca).expect("original compiles");
    let eb = recant_backend::compile(&cb).expect("optimized compiles");
    let fwd = ea.program.machine.dir;
    for st in starts(orig.vars.len()) {
        let want = run(&ca, Dir::Forward, 64, 64, &st).expect("original runs");
        assert_eq!(run(&cb, Dir::Forward, 64, 64, &st), Ok(want.clone()));
        assert_eq!(run(&cb, Dir::Backward, 64, 64, &want), Ok(st.clone()));
        let emu_a = ea.run(ea.load(&st, fwd), EMU_LIMIT);
        assert_eq!(emu_a, Outcome::Done(want.clone()));
        assert_eq!(eb.run(eb.load(&st, fwd), EMU_LIMIT), emu_a);
        let back = eb.run(eb.load(&want, fwd.flip()), EMU_LIMIT);
        assert_eq!(back, Outcome::Done(st.clone()));
    }
}

#[test]
fn record_swaps_wider_than_64_words_optimize_and_run_equal() {
    for n in [33, 64, 100] {
        let m = lower_rc(&swap_src(n));
        assert_eq!(m.vars.len(), 2 * n);
        let (p, log) = pass::optimize(&m);
        let wide = log
            .iter()
            .find(|w| w.region.slots.len() == 2 * n)
            .unwrap_or_else(|| panic!("{n}: one region on both records"));
        assert!(wide.aligned, "{n}: a swap is word-aligned");
        assert!(cost::rmir(&p) <= cost::rmir(&m));
        assert_same(&m, &p);
        let (o, _) = pipeline::optimize(&m);
        assert_same(&m, &o);
    }
}

/// The map on `m` slots `y_i = x_i ^ x_(i+1)` (below the last) and
/// `y_last = x_last ^ k`.
fn chain(m: usize, k: u32) -> Affine {
    let n = 32 * m;
    let mut rows = Vec::with_capacity(n);
    for i in 0..m {
        for r in 0..32 {
            let mut row = Bits::unit(n, 32 * i + r);
            if i + 1 < m {
                row.flip(32 * (i + 1) + r);
            }
            rows.push(row);
        }
    }
    let mut c = Bits::zero(n);
    c.set_word(m - 1, k);
    Affine { m: Mat { rows }, c }
}

#[test]
fn by_slots_orders_more_than_64_changed_slots_exactly() {
    let m = 70;
    let map = chain(m, 0xDEAD_BEEF);
    let steps = synth::by_slots(&map, m, &cost::estimate).expect("an order by slots");
    assert_eq!(steps.len(), m);
    assert!(serial::agrees(&steps, &map, &vec![0; m]));
}
