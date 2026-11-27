//! The program size recounted for one changed procedure
//! (`recant_backend::size`, issue #185): where the counts kept are the
//! whole compile's, the recount takes the local path, emits only the
//! blocks whose code may change, and gives the whole compile's count; in
//! each case where they may not be, it names the case ([`Whole`]) and
//! takes the whole compile. The real programs rarely make these cases
//! (`crates/recant-smt/tests/certs/costing.rs` compares the two on their
//! candidates), so these programs make each one.

use recant_backend::size::{Sizes, Whole};
use recant_backend::{Error, compile};
use recant_emu::encoding::decode;
use recant_emu::isa::Instr;
use recant_meter::Unit;
use recant_mir::ir::Module;
use recant_mir::{lower::lower, wf};

fn module(src: &str) -> Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

/// `n` variables `v0 ..`, procedures `p` and `q`, and `main`.
fn program(n: usize, p: &str, q: &str, main: &str) -> Module {
    let vars: Vec<String> = (0..n).map(|i| format!("v{i}")).collect();
    module(&format!(
        "{}\nprocedure p\n  {p}\nprocedure q\n  {q}\nprocedure main\n  {main}\n",
        vars.join(" ")
    ))
}

/// The whole compile's instruction count.
fn whole(m: &Module) -> Result<usize, Error> {
    compile(&wf::check(m).expect("checked")).map(|c| c.program.machine.prog.len())
}

fn sizes(m: &Module) -> Sizes {
    Sizes::of(&wf::check(m).expect("checked")).expect("compiles")
}

/// Procedure `proc` (`None`: `main`) changed from `a` to `b`: the local
/// recount's count, or why it takes the whole compile, with the
/// instructions it emitted; the recount (local or whole) checked against
/// the whole compile.
fn recount_in(a: &Module, b: &Module, proc: Option<usize>) -> (Result<usize, Whole>, u64) {
    let base = sizes(a);
    assert_eq!(Ok(base.len()), whole(a), "the base");
    let got = base.recount(&wf::check(b).expect("checked"), proc);
    assert_eq!(got.as_ref().map(Sizes::len).ok(), whole(b).ok(), "recount");
    let (local, work) = recant_meter::measure(|| base.local(b, proc).map(|s| s.len()));
    (local, work.get(Unit::Compile))
}

/// [`recount_in`] of procedure `p` (index 0), without the work.
fn recount(a: &Module, b: &Module) -> Result<usize, Whole> {
    recount_in(a, b, Some(0)).0
}

/// 27 variables fit the registers, but `main`'s product needs more
/// temporaries than are left, so the program is spilled from `main` on,
/// the first target. A change in `p`, after it, is recounted locally, with
/// `p`'s frame words read through the spilled layout.
#[test]
fn a_change_after_the_first_spilling_target_is_recounted_locally() {
    let main = "call p;\n  v0 += (v1 + v2) * (v3 + v4)";
    let a = program(27, "v25 += v26", "skip", main);
    let b = program(27, "v25 += v26 ^ v0;\n  v1 -= v26", "skip", main);
    assert!(
        compile(&wf::check(&a).expect("checked"))
            .expect("compiles")
            .layout
            .is_spilled()
    );
    assert_eq!(
        recount(&a, &b).ok().map(Ok),
        Some(whole(&b)),
        "the local path"
    );
}

/// A registers-only program stays one when the change fits: local.
#[test]
fn a_change_that_fits_the_registers_is_recounted_locally() {
    let a = program(27, "v5 += v6", "skip", "call p");
    let b = program(27, "v5 += v6 ^ v7", "skip", "call p");
    assert_eq!(recount(&a, &b).ok().map(Ok), Some(whole(&b)));
}

/// Each case where the counts kept may not be the whole compile's takes
/// the whole compile.
fn check_whole_compile_cases(links_body: String) {
    let spill = "call p;\n  v0 += (v1 + v2) * (v3 + v4)";
    let reads: Vec<String> = (1..20).map(|i| format!("v{i}")).collect();
    let hot = format!(
        "{spill};\n  from v20 == 0 do v20 += 1; v0 ^= {} loop skip until v20 == 4",
        reads.join(" ^ ")
    );
    let deep = (0..12).fold("v1".to_string(), |e, k| {
        format!("(({e} + v2) * (v3 + {k}))")
    });
    let cases: Vec<(Whole, Module, Module)> = vec![
        // the new target does not fit the registers: the layout changes
        (
            Whole::Emit,
            program(27, "v5 += v6", "skip", "call p"),
            program(27, "v0 += (v1 + v2) * (v3 + v4)", "skip", "call p"),
        ),
        // the first spilling block (`p`'s, after `main`) now fits the
        // registers: the next one is not known
        (
            Whole::Spill,
            program(
                27,
                "v0 += (v1 + v2) * (v3 + v4)",
                "skip",
                "call p;\n  v9 += 1",
            ),
            program(27, "v0 += v1 + v2", "skip", "call p;\n  v9 += 1"),
        ),
        // more temporary slots than any target had: the frame changes (a
        // hot loop over v0 ..= v20 keeps the resident variables, #731)
        (
            Whole::Slots,
            program(27, "v0 += v1", "skip", &hot),
            program(27, &format!("v0 += {deep}"), "skip", &hot),
        ),
        // a change that shifts which variables are resident takes the whole compile (#624)
        (
            Whole::Spill,
            program(27, "v25 += v26", "skip", spill),
            program(27, "v25 += v26 ^ v24;\n  v23 -= v26", "skip", spill),
        ),
        // the new target calls another target
        (
            Whole::Calls,
            program(27, "v5 += v6", "v7 += 1", "call p"),
            program(27, "v5 += v6;\n  call q", "v7 += 1", "call p"),
        ),
        // a call offset no longer fits its 16 bits
        (
            Whole::Links,
            program(2, "v1 += 1", "skip", "call p;\n  v0 += 1"),
            program(2, &links_body, "skip", "call p;\n  v0 += 1"),
        ),
        // the variables differ
        (
            Whole::Vars,
            program(27, "v5 += v6", "skip", "call p"),
            program(28, "v5 += v6 ^ v7", "skip", "call p"),
        ),
    ];
    for (why, a, b) in &cases {
        assert_eq!(recount(a, b), Err(*why), "the whole compile");
    }
    let offset = whole(&cases[5].2);
    assert!(matches!(offset, Err(Error::TooFar { .. })), "{offset:?}");
}

#[test]
fn each_case_that_may_change_the_rest_takes_the_whole_compile_dense() {
    check_whole_compile_cases(dense_fill(33_000));
}

#[test]
#[ignore = "tier2"]
fn tier2_each_case_that_may_change_the_rest_takes_the_whole_compile() {
    let _budget = recant_meter_budgets::budget!();
    check_whole_compile_cases(fill(33_000));
}

/// `main` of two variables: `if v0 == 0` with `then` and `else` code.
fn branch(then: &str, other: &str) -> Module {
    module(&format!(
        "v0 v1\nprocedure main\n  if v0 == 0 then\n  {then}\n  else {other} fi v0 == 0\n"
    ))
}

fn fill(n: usize) -> String {
    vec!["v1 += 1"; n].join(";\n  ")
}

fn dense_fill(n_ins: usize) -> String {
    let big = "v1 ^= ((v0 ^ 1) + (v0 ^ 2) + (v0 ^ 3) + (v0 ^ 4) + (v0 ^ 5) + (v0 ^ 6) + (v0 ^ 7) + (v0 ^ 8)) * 0";
    let base = compile(&wf::check(&module("v0 v1\nprocedure main\n  skip\n")).unwrap()).unwrap();
    let one = compile(&wf::check(&module(&format!("v0 v1\nprocedure main\n  {big}\n"))).unwrap())
        .unwrap();
    let stride = one.program.machine.prog.len() - base.program.machine.prog.len();
    let mut parts = vec![big; n_ins / stride];
    parts.extend(std::iter::repeat_n("v1 += 1", n_ins % stride));
    if parts.is_empty() {
        "skip".to_string()
    } else {
        parts.join(";\n  ")
    }
}

/// The largest forward BNZ offset in `m`'s compiled code: the near
/// branch over the long arm in the edge-of-reach tests. A branch is near
/// while its offset fits the BNZ's signed 16-bit field (`i16::MAX`).
fn max_bnz(m: &Module) -> i64 {
    let c = compile(&wf::check(m).expect("checked")).expect("compiles");
    c.program
        .machine
        .prog
        .iter()
        .map(|w| decode(*w))
        .filter_map(|i| match i {
            Instr::Bnz { off, .. } => Some(i64::from(off as i16)),
            _ => None,
        })
        .max()
        .expect("a BNZ")
}

/// A change in one block of `main`, a target of several blocks, emits
/// that block alone: local, with fewer instructions emitted than `main`
/// has.
#[test]
fn a_change_in_one_block_emits_that_block_alone() {
    let a = branch(&fill(200), "v1 += 7");
    let b = branch(&fill(200), "v1 += 7 ^ v0");
    let (local, work) = recount_in(&a, &b, None);
    assert_eq!(local.map(Ok), Ok(whole(&b)), "the local path");
    assert!(work > 0 && work < 20, "{work} instructions emitted again");
}

/// A statement removed from a block (here `main`'s only block, so no
/// other block's values change with it) is recounted: the block is
/// emitted again and counts fewer instructions.
#[test]
fn a_removed_statement_is_recounted() {
    let src = |body: &str| module(&format!("v0 v1\nprocedure main\n  {body}\n"));
    let (a, b) = (src("v1 += 1;\n  v1 += v0 * 3"), src("v1 += 1"));
    let (local, _) = recount_in(&a, &b, None);
    assert_eq!(local.map(Ok), Ok(whole(&b)), "the local path");
    assert!(
        whole(&b).expect("compiles") < whole(&a).expect("compiles"),
        "fewer instructions"
    );
}

/// A changed condition or assertion changes the code of the blocks at the
/// other end of its labels (a landing computes the jump's condition again,
/// a jump the entry's): they are emitted again too.
#[test]
fn a_changed_condition_emits_the_other_ends_again() {
    let src = |c: &str, d: &str| {
        module(&format!(
            "v0 v1 v2\nprocedure main\n  if {c} then\n  v1 += 1\n  else v1 += 2 fi {d}\n"
        ))
    };
    let (eq, big) = ("v0 == 0", "v0 + v2 == v2 * 3");
    let a = src(eq, eq);
    for (what, b) in [("condition", src(big, eq)), ("assertion", src(eq, big))] {
        let (local, _) = recount_in(&a, &b, None);
        assert_eq!(local.map(Ok), Ok(whole(&b)), "{what}: the local path");
        assert_ne!(whole(&a), whole(&b), "{what}: the other ends' code changes");
    }
}

/// A block after a call is emitted alone with the call sites before it
/// counted: its sites' labels are the whole compile's, so local.
#[test]
fn a_block_after_a_call_is_recounted_locally() {
    let src = |k: u32| {
        module(&format!(
            "v0 v1\nprocedure p\n  v1 += 1\nprocedure main\n  call p;\n  if v0 == 0 then\n  call p;\n  v1 += {k}\n  else skip fi v0 == 0\n"
        ))
    };
    let (a, b) = (src(1), src(5));
    assert_eq!(recount_in(&a, &b, None).0.map(Ok), Ok(whole(&b)));
}

/// A conditional pair past its 16-bit field takes the far form; a change
/// that keeps the far fixpoint's passes (each adds the labels it added
/// before) is recounted locally.
fn check_change_with_far_labels(make_fill: fn(usize) -> String) {
    let a = branch(&make_fill(33_000), "skip");
    let b = branch(&make_fill(33_001), "skip");
    let (local, work) = recount_in(&a, &b, None);
    assert_eq!(local.map(Ok), Ok(whole(&b)), "the local path");
    // the changed block once: its emission holds in the second pass too
    assert!(work < 33_100, "{work} instructions emitted again");
}

#[test]
fn a_change_with_far_labels_is_recounted_locally_dense() {
    check_change_with_far_labels(dense_fill);
}

#[test]
#[ignore = "tier2"]
fn tier2_a_change_with_far_labels_is_recounted_locally() {
    let _budget = recant_meter_budgets::budget!();
    check_change_with_far_labels(fill);
}

/// A change that puts a pair out of reach, or back in reach, makes the far
/// fixpoint take other passes: the recount takes them too, locally, and
/// emits again under the new far labels only the changed block and the
/// blocks whose far reads change (here the changed block, whose landing
/// reads its own label, is emitted twice, under each far set).
fn check_change_of_far_labels(make_fill: fn(usize) -> String) {
    let (near, far) = (
        branch(&make_fill(32_000), "skip"),
        branch(&make_fill(33_000), "skip"),
    );
    for (what, a, b) in [
        ("out of reach", &near, &far),
        ("back in reach", &far, &near),
    ] {
        let (local, work) = recount_in(a, b, None);
        assert_eq!(local.map(Ok), Ok(whole(b)), "{what}: the local path");
        assert!(
            work < 2 * 33_100,
            "{what}: {work} instructions emitted again"
        );
    }
}

#[test]
fn a_change_of_the_far_labels_is_recounted_locally_dense() {
    check_change_of_far_labels(dense_fill);
}

#[test]
#[ignore = "tier2"]
fn tier2_a_change_of_the_far_labels_is_recounted_locally() {
    let _budget = recant_meter_budgets::budget!();
    check_change_of_far_labels(fill);
}

/// A change of the blocks or their links, or of the calls a block makes,
/// takes the whole compile.
#[test]
fn a_change_of_the_shape_or_a_blocks_calls_takes_the_whole_compile() {
    let a = branch("v1 += 1", "skip");
    let b = module("v0 v1\nprocedure main\n  v1 += 1\n");
    assert_eq!(recount_in(&a, &b, None).0, Err(Whole::Shape), "shape");
    let calls = |then: &str, other: &str| {
        module(&format!(
            "v0 v1\nprocedure p\n  v1 += 1\nprocedure main\n  call p;\n  if v0 == 0 then\n  {then}\n  else {other} fi v0 == 0\n"
        ))
    };
    let (a, b) = (calls("call p", "skip"), calls("skip", "call p"));
    assert_eq!(
        recount_in(&a, &b, None).0,
        Err(Whole::Calls),
        "a block's calls"
    );
}

/// An edit that changes whether a loop defers its return part out-of-line
/// (a single-trip exit, #743, or a nonzero equality, #770) changes the
/// emission order, though every head's and tail's kind and labels stay:
/// the whole compile, never a recount on the old graph.
#[test]
fn a_change_of_a_loops_return_deferral_takes_the_whole_compile() {
    let src = |from: &str, until: &str| {
        module(&format!(
            "i n s\nprocedure main\n  from {from} do\n    i += 1;\n    s += i\n  loop\n    skip\n  until {until}\n"
        ))
    };
    for ((f1, u1), (f2, u2)) in [
        (("i == 0", "i == n"), ("i == 0", "i == 0")),
        (("i == 0", "1"), ("i == 0", "0")),
        (("1", "i == 0"), ("0", "i == 0")),
    ] {
        for (a, b) in [(src(f1, u1), src(f2, u2)), (src(f2, u2), src(f1, u1))] {
            let (got, _) = recount_in(&a, &b, None);
            assert_eq!(got, Err(Whole::Shape), "({f1}, {u1}) <-> ({f2}, {u2})");
        }
    }
}

/// In a spilled program, a change at, before or after the first block
/// that does not fit the registers is recounted locally (issue #226): the
/// changed blocks at or before it are emitted under the registers to find
/// it again. Where it now fits, the next one is not known: the whole
/// compile.
#[test]
fn a_spilled_target_finds_its_first_spilling_block_again() {
    let src = |first: &str, then: &str| {
        program(
            27,
            "skip",
            "skip",
            &format!("{first};\n  if v9 == 0 then\n  {then}\n  else skip fi v9 == 0"),
        )
    };
    let spill = "v0 += (v1 + v2) * (v3 + v4)";
    let a = src(spill, "v5 += 1");
    assert!(
        compile(&wf::check(&a).expect("checked"))
            .expect("compiles")
            .layout
            .is_spilled()
    );
    for (what, b) in [
        ("after it", src(spill, "v5 += 1 ^ v6")),
        ("at it", src("v0 += (v1 + v2) * (v3 ^ v4)", "v5 += 1")),
    ] {
        assert_eq!(recount_in(&a, &b, None).0.map(Ok), Ok(whole(&b)), "{what}");
    }
    let fits = src("v0 += v1 + v2", "v5 += 1");
    assert_eq!(recount_in(&a, &fits, None).0, Err(Whole::Spill), "it fits");
    // a block after it that does not fit either leaves it where it is: so
    // a later change that makes it fit takes the whole compile
    let later = src(spill, spill);
    let first = sizes(&a).local(&later, None).expect("local");
    assert_eq!(Ok(first.len()), whole(&later), "a later spill");
    let next = src("v0 += v1 + v2", spill);
    assert_eq!(first.local(&next, None).map(|s| s.len()), Err(Whole::Spill));
    // `main` changed before `p`, the first spilling target
    let before = |main: &str, p: &str| program(27, p, "skip", &format!("{main};\n  call p"));
    let (x, y) = (before("v9 += 1", spill), before("v9 += 2", spill));
    assert_eq!(
        recount_in(&x, &y, None).0.map(Ok),
        Ok(whole(&y)),
        "before it"
    );
    // a block before it that no longer fits is the new first one: so a
    // later change of `p`'s block, which now fits, is after it, and local
    let main_spills = before("v9 += (v1 + v2) * (v3 + v4)", spill);
    let moved = sizes(&x).local(&main_spills, None).expect("local");
    assert_eq!(Ok(moved.len()), whole(&main_spills), "moved");
    let p_fits = before("v9 += (v1 + v2) * (v3 + v4)", "v0 += v1 + v2");
    let got = moved.local(&p_fits, Some(0)).map(|s| s.len());
    assert_eq!(got.map(Ok), Ok(whole(&p_fits)), "after the new first one");
}

/// A change in the block whose own pair is far from the second pass on:
/// its first emission does not hold under the second pass's far labels
/// (`Reads::hold`), so the recount emits it again there and gives the
/// whole compile's count (a stale reuse keeps its near pair: not local).
fn check_own_label_becomes_far(arm: &str) {
    let src = |k: u32| {
        module(&format!(
            "v0 v1\nprocedure main\n  v1 += {k};\n  if v0 == 0 then\n  {arm}\n  else skip fi v0 == 0\n",
        ))
    };
    let (local, _) = recount_in(&src(3), &src(5), None);
    assert_eq!(local.map(Ok), Ok(whole(&src(5))), "the local path");
}

#[test]
fn a_block_whose_own_label_becomes_far_is_emitted_again_dense() {
    check_own_label_becomes_far(&dense_fill(33_000));
}

#[test]
#[ignore = "tier2"]
fn tier2_a_block_whose_own_label_becomes_far_is_emitted_again() {
    let _budget = recant_meter_budgets::budget!();
    check_own_label_becomes_far(&fill(33_000));
}

/// Each block's emission depends on the far labels and long calls only
/// through its reads: under long calls that answer them the same it is
/// the same code, and making its own call site long changes its code
/// and its reads do not hold (so a recount cannot reuse it).
#[test]
fn a_blocks_emission_is_the_same_where_its_reads_hold() {
    use recant_backend::Target;
    use recant_backend::far::Far;
    use recant_backend::flow::ProcCode;
    use recant_backend::long::{Long, NONE};
    use recant_backend::regs::Layout;
    let m = module(
        "v0 v1\nprocedure p\n  v1 += 1\nprocedure main\n  call p;\n  if v0 == 0 then\n  call p;\n  v1 += 2\n  else skip fi v0 == 0;\n  call p\n",
    );
    let (none, layout) = (Far::new(), Layout::registers(2).expect("fits"));
    let blocks = m.main.blocks.len();
    let base: Vec<_> = (0..blocks)
        .map(|k| {
            ProcCode::new(&m.main, Target::Main, layout, (&none, NONE))
                .block(k)
                .expect("emits")
        })
        .collect();
    let mut differs = 0;
    for site in 0..3 {
        let long: Long = Long::from([(Target::Main.site(site), 1 << 15)]);
        for (k, b) in base.iter().enumerate() {
            let e = ProcCode::new(&m.main, Target::Main, layout, (&none, &long))
                .block(k)
                .expect("emits");
            let hold = b.reads.hold(&none, &long);
            assert_eq!(hold, e.text == b.text, "site {site}, block {k}");
            differs += usize::from(!hold);
        }
    }
    assert_eq!(differs, 3, "each site's own block");
}

/// A recount's sizes are the base of the next recount (the optimizer
/// keeps them): the blocks it shares and the ones it changed are its own
/// module's, so a change back, or a further change, is recounted locally
/// to the whole compile's count.
#[test]
fn a_recount_of_a_recount_is_the_whole_compiles() {
    let (a, b, c) = (
        branch(&fill(200), "v1 += 7"),
        branch(&fill(200), "v1 += 7 ^ v0"),
        branch(&fill(200), "v1 += 9 ^ v0"),
    );
    let first = sizes(&a).local(&b, None).expect("local");
    assert_eq!(Ok(first.len()), whole(&b), "a to b");
    for (what, next) in [("back to a", &a), ("on to c", &c)] {
        let got = first.local(next, None).expect("local");
        assert_eq!(Ok(got.len()), whole(next), "{what}");
    }
}

/// A block that reads two far labels (the join of an `if` whose `then`
/// jumps over a long `else`, and the fork of a short `if`), changed: the
/// second pass makes the first far,
/// so its first emission does not hold there, and the recount emits it
/// again and stays local.
fn check_read_changed_emitted_again(arm: &str) {
    let src = |k: u32| {
        module(&format!(
            "v0 v1\nprocedure main\n  if v0 == 0 then\n  skip\n  else {arm} fi v0 == 0;\n  v1 += {k};\n  if v0 == 1 then\n  v1 += 1\n  else skip fi v0 == 1\n",
        ))
    };
    let (local, _) = recount_in(&src(3), &src(5), None);
    assert_eq!(local.map(Ok), Ok(whole(&src(5))), "the local path");
}

#[test]
fn a_block_with_one_of_its_reads_changed_is_emitted_again_dense() {
    check_read_changed_emitted_again(&dense_fill(33_000));
}

#[test]
#[ignore = "tier2"]
fn tier2_a_block_with_one_of_its_reads_changed_is_emitted_again() {
    let _budget = recant_meter_budgets::budget!();
    check_read_changed_emitted_again(&fill(33_000));
}

/// The count's own far fixpoint takes as many rounds as the whole
/// compile's (#230): a far label can push another pair out of reach. The
/// layout is that of `tests/far.rs`'s
/// `a_far_label_can_push_another_pair_out_of_reach`: the join's far form
/// lies inside the entry's span, and at `e` `else` statements the entry
/// is pushed past its field by it, so it takes the far form in a second
/// round.
fn laid_out_else(make_fill: fn(usize) -> String, e: usize) -> Module {
    let mut m = module(&format!(
        "v0 v1\nprocedure main\n  if v0 == 0 then v0 += 1 else {} fi v0 == 1\n",
        make_fill(e)
    ));
    let b = std::mem::take(&mut m.main.blocks);
    let [entry, then, other, join] = <[_; 4]>::try_from(b).expect("four blocks");
    m.main.blocks = vec![entry, join, other, then];
    m
}

fn check_far_label_pushes_another(make_fill: fn(usize) -> String, base_e: usize) {
    let entry = max_bnz(&laid_out_else(make_fill, base_e));
    let m = laid_out_else(
        make_fill,
        usize::try_from(i64::from(i16::MAX) - entry + (base_e as i64 - 1)).expect("a count"),
    );
    let c = compile(&wf::check(&m).expect("checked")).expect("compiles");
    let far = c.program.labels.keys().filter(|l| {
        l.strip_prefix("main_h")
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    });
    assert_eq!(far.count(), 2, "the join, then the entry");
    assert_eq!(Ok(sizes(&m).len()), whole(&m), "the count");
}

#[test]
fn a_far_label_that_pushes_another_pair_out_is_counted_as_compiled_dense() {
    check_far_label_pushes_another(dense_fill, 0);
}

#[test]
#[ignore = "tier2"]
fn tier2_a_far_label_that_pushes_another_pair_out_is_counted_as_compiled() {
    let _budget = recant_meter_budgets::budget!();
    check_far_label_pushes_another(fill, 1);
}

/// A block at the jump end of a near pair at the edge of reach grows
/// before its branch: the recount finds the pair's ends again in the
/// re-emitted block, so the pair's distance is unchanged (#185 review).
fn check_pairs_ends_in_grown_block(make_fill: fn(usize) -> String) {
    let src = |pre: &str, n: usize| {
        module(&format!(
            "v0 v1\nprocedure main\n  {pre};\n  if v0 == 0 then\n  {}\n  else v1 += 7 fi v0 == 0\n",
            make_fill(n)
        ))
    };
    let far = |m: &Module| {
        let c = compile(&wf::check(m).expect("checked")).expect("compiles");
        c.program.labels.keys().any(|l| {
            l.strip_prefix("main_h")
                .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        })
    };
    // the near branch's offset grows by one fill statement's code per
    // statement: the edge count follows from two small compiles, and two
    // compiles at the edge confirm it (a search took about 12 compiles)
    let off = |n: usize| max_bnz(&src("v1 += 2", n));
    let (o1, o2) = (off(1), off(2));
    // near while the offset fits the BNZ's signed 16-bit field
    let lo = usize::try_from(1 + (i64::from(i16::MAX) - o1) / (o2 - o1)).expect("a count");
    assert!(
        !far(&src("v1 += 2", lo)) && far(&src("v1 += 2", lo + 1)),
        "the edge"
    );
    let a = src("v1 += 2", lo);
    let b = src("v1 += 2;\n  v1 += 3;\n  v1 += 5 ^ v0", lo);
    let (local, _) = recount_in(&a, &b, None);
    assert_eq!(local.map(Ok), Ok(whole(&b)), "the local path");
}

#[test]
fn a_pairs_ends_are_found_again_in_a_grown_block_dense() {
    check_pairs_ends_in_grown_block(dense_fill);
}

#[test]
#[ignore = "tier2"]
fn tier2_a_pairs_ends_are_found_again_in_a_grown_block() {
    let _budget = recant_meter_budgets::budget!();
    check_pairs_ends_in_grown_block(fill);
}

/// A far label that pushes another pair out of reach: the recount itself
/// takes the cascade to its fixpoint, not one or two passes (#185 review).
fn check_recount_far_cascade(make_fill: fn(usize) -> String, base_e: usize) {
    let entry = max_bnz(&laid_out_else(make_fill, base_e));
    let m = laid_out_else(
        make_fill,
        usize::try_from(i64::from(i16::MAX) - entry + (base_e as i64 - 1)).expect("a count"),
    );
    let (local, _) = recount_in(&laid_out_else(make_fill, base_e), &m, None);
    assert_eq!(local.map(Ok), Ok(whole(&m)), "the local path");
}

#[test]
fn a_recount_takes_the_far_cascade_to_its_fixpoint_dense() {
    check_recount_far_cascade(dense_fill, 0);
}

#[test]
#[ignore = "tier2"]
fn tier2_a_recount_takes_the_far_cascade_to_its_fixpoint() {
    let _budget = recant_meter_budgets::budget!();
    check_recount_far_cascade(fill, 1);
}
