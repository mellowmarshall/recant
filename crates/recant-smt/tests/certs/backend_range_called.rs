//! Asserted accesses of called procedures (#1063): with no partial mask,
//! every code `main` reaches, in either direction, leaves out the bounds
//! guard of each access its own assertions keep in bounds both ways
//! (`recant_backend::ranges::assertion`). `frame_struct`'s `xor_fold`
//! reads `buf[i]` at `m[2 + i]`; `array_mix_proc`'s `mix` is called,
//! uncalled (its inverse, whose `i < n` is a tail's test: `if (i < n)
//! skip skip fi 1`) and called again on swapped arrays.
//!
//! Tier 1: the called codes' lists are the tracker's, pinned; the
//! programs pass the structural check with no fallback either way, and
//! their backward form is refused. The near misses keep their guard:
//! `b + n > msize` (`frame_struct` at `msize` 5; `array_mix_proc` at 7,
//! where only the accesses at base 4 keep theirs), and an assertion of
//! `xor_fold` removed before the access, weakened to `i < 5`, or removed
//! after it. Forged into the lists, `b + n > msize` and a dropped fact at
//! the access are refused by the structural check, and so is each
//! malformed list: `main` or a code named twice, a code the program does
//! not have, unsorted or empty accesses, a statement that is not an
//! access, a fact list per block missing, a fact the tracker never makes,
//! a malformed bound, `Dead` at `begin`, and a called list under a
//! partial mask.
//! Tier 3 (both programs' `backend-sim` and `backend-back-sim` prove in
//! `backend_range`; the monolithic forms refuse their loops): Z3 refutes
//! both simulation forms of `xor_fold`'s forged lists over the assertion
//! before the access removed or weakened to `i < 5`, of a false
//! `Below(i, 3)`, of its access's block forged as one no run reaches
//! (`Dead`), and of a false `Below(i, 3)` in `mix`'s inverse.

use super::backend_range::{both, edited, guarded, native_module};
use recant_backend::ranges::{self, Called, Fact};
use recant_backend::{Compiled, Target, compile_mem};
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;
use recant_smt::backend_struct;
use recant_smt::cert::Outcome;
use recant_smt::sim_backend::{self, Fallbacks};

const FRAME: &str = include_str!("../../../../spec/lang/examples/scoped/frame_struct.rc");
const MIX: &str = include_str!("../../../../spec/lang/examples/scoped/array_mix_proc.rc");
/// `frame_struct`'s `xor_fold`, procedure 0.
const FOLD: Target = Target::Proc(0, Dir::Forward);
/// `xor_fold`'s assertion before its access, and after it.
const BEFORE: &str = "(%54 < 4)";
const AFTER: &str = "(%76 < 4)";

/// `m` compiled with `msize` words.
fn compiled(m: &Module, msize: u32) -> Compiled {
    compile_mem(&wf::check(m).expect("checked"), msize).expect("compiles")
}

/// Each called code's target and its accesses' count.
fn counts(p: &Compiled) -> Vec<(Target, usize)> {
    p.called
        .iter()
        .map(|c| (c.target, c.unmasked.len()))
        .collect()
}

#[test]
fn called_procedures_leave_out_their_asserted_guards() {
    let frame = native_module(FRAME);
    let p = compiled(&frame, 6);
    // `buf[i]` at block 7 (`i` is variable 4); block 6 is `if 1`'s arm
    // no run takes
    let mut facts = vec![Vec::new(); 16];
    facts[6].push(Fact::Dead);
    facts[7].push(Fact::Below(4, 4));
    let want = Called {
        target: FOLD,
        facts,
        unmasked: vec![(7, 0)],
        expr_facts: Vec::new(),
    };
    assert_eq!(p.called, [want]);
    assert!(p.unmasked.is_empty() && guarded(&p) == 0);
    let mix = native_module(MIX);
    let q = compiled(&mix, 8);
    let fwd = |i| Target::Proc(i, Dir::Forward);
    let want = vec![
        (fwd(0), 6),
        (Target::Proc(0, Dir::Backward), 6),
        (fwd(1), 6),
    ];
    assert_eq!(counts(&q), want, "array_mix_proc");
    for (name, m, p) in [("frame_struct", &frame, &p), ("array_mix_proc", &mix, &q)] {
        let c = wf::check(m).expect("checked");
        backend_struct::check(&c, p).expect("the structural check passes");
        for back in [false, true] {
            let f = sim_backend::fallbacks(&c, p, back).expect("fallbacks");
            assert_eq!(f, Fallbacks::default(), "{name} back {back}");
        }
        let b = sim_backend::backend_backward(&c, p, name);
        assert!(b.is_err(), "{name}: the backward form is refused");
    }
    // `b + n > msize`: `buf` at m[2..6] past msize 5
    let small = compiled(&frame, 5);
    assert!(small.called.is_empty() && guarded(&small) == 1);
    // msize 7: the accesses at base 4 (`mix(a, b)`'s `src`, 2 in each
    // direction; `mix(b, a)`'s `dst`, 4) keep their guard
    let q = compiled(&mix, 7);
    let want = vec![
        (fwd(0), 4),
        (Target::Proc(0, Dir::Backward), 4),
        (fwd(1), 2),
    ];
    assert_eq!((counts(&q), guarded(&q)), (want, 8));
}

#[test]
fn called_assertion_mutants_keep_their_guard() {
    for (what, to) in [
        ("before removed", (BEFORE, "(0 < 1)")),
        ("before weakened", (BEFORE, "(%54 < 5)")),
        ("after removed", (AFTER, "(0 < 1)")),
    ] {
        let four = compiled(&edited(FRAME, &[to]), 6);
        assert_eq!(guarded(&four), 0, "{what}: four iterations fit");
        let five = FRAME.replace("const LAST_WORD = 3", "const LAST_WORD = 4");
        let m = edited(&five, &[to]);
        let p = compiled(&m, 6);
        assert!(p.called.is_empty() && guarded(&p) == 1, "{what}");
    }
}

#[test]
fn called_near_misses_are_refused() {
    let frame = native_module(FRAME);
    let c = wf::check(&frame).expect("checked");
    let p = compile_mem(&c, 6).expect("compiles");
    let at = p.called[0].unmasked[0];
    let refused = |msize: u32, called: Vec<Called>, want: &str| {
        let q = ranges::forged(&c, msize, &[], (Vec::new(), Vec::new()), called);
        let e = backend_struct::check(&c, &q.expect("compiles")).expect_err("refused");
        assert!(e.contains(want), "{e}");
    };
    // `b + n > msize`, forged unguarded
    refused(5, p.called.clone(), "not proven below msize");
    // the access's fact dropped
    let mut bare = p.called.clone();
    bare[0].facts[at.0].retain(|f| !matches!(f, Fact::Below(..)));
    refused(6, bare, "not proven below msize");
    // malformed lists
    let refuse = |f: &dyn Fn(&mut Vec<Called>), want: &str| {
        let mut q = p.clone();
        f(&mut q.called);
        let e = backend_struct::check(&c, &q).expect_err("refused");
        assert!(e.contains(want), "{want}: {e}");
    };
    refuse(&|k| k[0].target = Target::Main, "main, or named twice");
    refuse(&|k| k.push(k[0].clone()), "main, or named twice");
    refuse(&|k| k[0].target = Target::Proc(1, Dir::Backward), "no code");
    refuse(&|k| k[0].unmasked.push(at), "not sorted");
    refuse(&|k| k[0].unmasked.clear(), "not empty");
    refuse(&|k| k[0].unmasked = vec![(at.0, at.1 + 1)], "not an access");
    refuse(&|k| k[0].facts.truncate(3), "fact lists");
    refuse(
        &|k| k[0].facts[at.0].push(Fact::NonZero(4)),
        "not an asserted one",
    );
    refuse(&|k| k[0].facts[at.0].push(Fact::Below(4, 0)), "malformed");
    refuse(&|k| k[0].facts[at.0].push(Fact::Below(99, 4)), "malformed");
    refuse(
        &|k| k[0].facts[0].push(Fact::Dead),
        "Dead at the begin block",
    );
    let mut q = p.clone();
    q.bits = vec![(4, 3)];
    let e = backend_struct::check(&c, &q).expect_err("refused");
    assert!(e.contains("under a partial mask"), "{e}");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn forged_called_lists_are_refuted() {
    let frame = native_module(FRAME);
    let p = compiled(&frame, 6);
    let at = p.called[0].unmasked[0];
    // every `Below(x, 4)` of entry `j` of `called` as `Below(x, 3)`
    let lower = |mut called: Vec<Called>, j: usize| {
        for f in called[j].facts.iter_mut().flatten() {
            if let Fact::Below(x, 4) = *f {
                *f = Fact::Below(x, 3);
            }
        }
        called
    };
    let mut dead = p.called.clone();
    dead[0].facts[at.0].push(Fact::Dead);
    let mix = native_module(MIX);
    let q = compiled(&mix, 8);
    let inverse = q
        .called
        .iter()
        .position(|k| k.target == Target::Proc(0, Dir::Backward));
    let cases = [
        (
            "before removed",
            edited(FRAME, &[(BEFORE, "(0 < 1)")]),
            6,
            p.called.clone(),
        ),
        (
            "before i < 5",
            edited(FRAME, &[(BEFORE, "(%54 < 5)")]),
            6,
            p.called.clone(),
        ),
        ("Below(i, 3)", frame.clone(), 6, lower(p.called.clone(), 0)),
        ("Dead", frame, 6, dead),
        (
            "mix inverse Below(i, 3)",
            mix,
            8,
            lower(q.called.clone(), inverse.expect("mix_inv")),
        ),
    ];
    for (what, m, msize, called) in cases {
        let c = wf::check(&m).expect("checked");
        let none = (Vec::new(), Vec::new());
        let q = ranges::forged(&c, msize, &[], none, called).expect("compiles");
        backend_struct::check(&c, &q).expect("the structural check takes it");
        for (name, o) in both(&c, &q, what) {
            println!("{what} {name}: {o:?}");
            assert!(matches!(o, Outcome::Refuted(_)), "{what} {name}: {o:?}");
        }
    }
}
