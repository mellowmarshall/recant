use super::*;

/// The access of `main` whose result is `%dst`: `(block, statement)`.
fn access_of(m: &Module, dst: u32) -> (usize, usize) {
    for (b, blk) in m.main.blocks.iter().enumerate() {
        for (j, i) in blk.body.iter().enumerate() {
            if matches!(i, Instr::Mem { dst: d, .. } if d.0 == dst) {
                return (b, j);
            }
        }
    }
    panic!("no access %{dst}")
}

#[test]
fn native_array_kernels_leave_out_asserted_guards() {
    // listed accesses of main, of the called codes (#1063) and the
    // guarded ones left; array_mix_proc's `mix` (6 accesses) is called, uncalled
    // (its inverse, 6) and called again on swapped arrays (6)
    let want = [(5, 0, 0), (9, 0, 0), (2, 0, 0), (1, 18, 0), (0, 1, 0)];
    for ((name, src, msize), want) in KERNELS.into_iter().zip(want) {
        let m = native_module(src);
        let c = wf::check(&m).expect("checked");
        let p = compile_mem(&c, msize).expect("compiles");
        let plain = plain(&c, msize);
        assert!(
            p.bits.is_empty() && p.zero.is_empty(),
            "{name}: no contract"
        );
        let called: usize = p.called.iter().map(|k| k.unmasked.len()).sum();
        assert_eq!((p.unmasked.len(), called, guarded(&p)), want, "{name}");
        let left_out = want.0 + want.1;
        assert_eq!(guarded(&plain), left_out + want.2, "{name}: plain");
        let words = (p.program.lines.len(), plain.program.lines.len());
        println!("{name}: {left_out} accesses unguarded, {words:?} words");
        let per_guard = if msize.is_power_of_two() { 6 } else { 14 };
        assert_eq!(
            words.0 + per_guard * left_out,
            words.1,
            "{name}: {per_guard} words each"
        );
        backend_struct::check(&c, &p).expect("the structural check passes");
        for back in [false, true] {
            let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
            assert_eq!(f, Fallbacks::default(), "{name} back {back}");
        }
        let b = sim_backend::backend_backward(&c, &p, name);
        assert!(b.is_err(), "{name}: the backward form is refused");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn native_array_kernels_with_asserted_guards_left_out_are_certified() {
    let z3 = z3();
    for (name, src, msize) in KERNELS {
        let m = native_module(src);
        let c = wf::check(&m).expect("checked");
        let p = compile_mem(&c, msize).expect("compiles");
        let plain = plain(&c, msize);
        for (what, q) in [("asserted", &p), ("plain", &plain)] {
            let fwd = sim_backend::backend(&c, q, name).expect("backend-sim");
            let back = sim_backend::backend_back(&c, q, name).expect("backend-back-sim");
            for cert in [fwd, back] {
                let v = prove(&z3, &cert).unwrap_or_else(|e| panic!("{name}: {e}"));
                println!(
                    "{name} {what} {:?}: {:?} in {:.2} s, rlimit {}",
                    cert.claim, v.outcome, v.secs, v.rlimit
                );
                // every premise is satisfiable: a block that only stops
                // (`array_mix_proc`'s inverse, `frame_struct`'s constant
                // indices) runs to its stop (#1063, `sim_range::stuck`)
                let o = &v.outcome;
                assert!(
                    matches!(o, Outcome::Proved),
                    "{name} {what} {:?}: {o:?}",
                    cert.claim
                );
            }
        }
    }
}

const FIR: &str = KERNELS[0].1;
/// `fir_array`'s first `sx ^= x[i]` and its tail, `i` its `%65`.
const X_ACCESS: &str = "  %68 := %66 ^= mem %65\n  if 1 -> L16 L17 (%62, %63, %64, %65,";
/// The same with `i + 1` read and `i` restored after.
const X_WRITTEN: &str = "  %900 := %65 += 1\n  %68 := %66 ^= mem %900\n  %901 := %900 -= 1\n  if 1 -> L16 L17 (%62, %63, %64, %901,";

#[test]
fn near_misses_keep_their_guard() {
    let fir = native_module(FIR);
    let c = wf::check(&fir).expect("checked");
    let p = compile_mem(&c, 8).expect("compiles");
    let (x, h) = (access_of(&fir, 68), access_of(&fir, 124));
    assert!(p.unmasked.contains(&x) && p.unmasked.contains(&h));
    // (a) a write of `i` between the assertion and the access
    let written = edited(FIR, &[(X_ACCESS, X_WRITTEN)]);
    let c = wf::check(&written).expect("checked");
    let q = compile_mem(&c, 8).expect("compiles");
    let wx = access_of(&written, 68);
    assert!(!q.unmasked.contains(&wx) && q.unmasked.len() == 4);
    // (b) `4 + i` with `i < 4` past msize 7; `x[i]` still fits
    let c = wf::check(&fir).expect("checked");
    let q = compile_mem(&c, 7).expect("compiles");
    assert!(q.unmasked.contains(&x) && !q.unmasked.contains(&h));
    // (b) a base that wraps: `0xFFFFFFFD + i`, in 32 bits `<= 1` past i = 3
    let wrap = edited(FIR, &[("mem (4 + %121)", "mem (4294967293 + %121)")]);
    let c = wf::check(&wrap).expect("checked");
    let q = compile_mem(&c, 8).expect("compiles");
    assert!(!q.unmasked.contains(&access_of(&wrap, 124)));
    // forged into the lists, the structural check refuses both (b)s
    let forged = (p.facts.clone(), p.unmasked.clone());
    let c = wf::check(&fir).expect("checked");
    let q = ranges::forged(&c, 7, &[], forged.clone(), p.called.clone()).expect("compiles");
    let e = backend_struct::check(&c, &q).expect_err("refused");
    assert!(e.contains("not proven below msize"), "{e}");
    refused(&wrap, 8, &[], forged.clone(), "not proven below msize");
    // with no fact for its block, a listed access is refused
    let mut bare = forged;
    bare.0[h.0].clear();
    refused(&fir, 8, &[], bare, "not proven below msize");
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn a_forged_guard_with_no_dominating_assertion_is_refuted() {
    let fir = native_module(FIR);
    let p = compile_mem(&wf::check(&fir).expect("checked"), 8).expect("compiles");
    let forged = (p.facts.clone(), p.unmasked.clone());
    // (a) forged: the access reads `i + 1` (up to 4 at `x[i]`'s m[0..4]:
    // in memory, but past the asserted bound the span claims)
    let written = edited(FIR, &[(X_ACCESS, X_WRITTEN)]);
    // the assertion of `h[i]` weakened to `i < 5`: `4 + i` reaches 8
    let weak = edited(FIR, &[("<- if (%121 < 4)", "<- if (%121 < 5)")]);
    let x = access_of(&fir, 68);
    for (m, what) in [(written, "i written"), (weak, "i < 5")] {
        // the access moved by the statements put before it
        let moved = access_of(&m, 68);
        let mut listed: Vec<_> = forged
            .1
            .iter()
            .map(|a| if *a == x { moved } else { *a })
            .collect();
        listed.sort_unstable();
        let c = wf::check(&m).expect("checked");
        let q = ranges::forged(
            &c,
            8,
            &[],
            (forged.0.clone(), listed.clone()),
            p.called.clone(),
        )
        .expect("compiles");
        assert_eq!(q.unmasked, listed, "{what}: forged");
        backend_struct::check(&c, &q).expect("the structural check takes it");
        for (name, o) in both(&c, &q, what) {
            assert!(matches!(o, Outcome::Refuted(_)), "{what} {name}: {o:?}");
        }
    }
    // a block a run reaches forged as one no run reaches: the claim
    // `false` at its edges fails where the run does reach it
    let (h, _) = access_of(&fir, 124);
    let mut lie = forged.0.clone();
    lie[h].push(Fact::Dead);
    let c = wf::check(&fir).expect("checked");
    let q =
        ranges::forged(&c, 8, &[], (lie, forged.1.clone()), p.called.clone()).expect("compiles");
    backend_struct::check(&c, &q).expect("the structural check takes it");
    for (name, o) in both(&c, &q, "dead") {
        assert!(matches!(o, Outcome::Refuted(_)), "dead {name}: {o:?}");
    }
}
