//! Expression-indexed asserted bounds (Pattern 1: `m[base + e]` and Pattern 2:
//! wide `m[(base + lane) + (e + e)]`, both under `assert e < limit`).
//!
//! Tier 1: verifies guard elision, structural acceptance, default fallbacks,
//! zero-regression empty `expr_facts` on simple-offset programs, near-miss
//! retention (overflow wrap, clobbered free variable, mismatched `e + e'`),
//! and malformed `expr_facts` refusal.
//! Tier 3: Z3 proves `backend-sim` and `backend-back-sim` for Pattern 1
//! (same-block, `Update` across `slot == 0`, called code forward/inverse) and
//! Pattern 2 (`e + e` and compound `(a + b) + (a + b)`), and refutes forged
//! weakened assertions and clobbered variables.

use super::backend_range::{both, guarded, native_module};
use recant_backend::ranges::{self, Called, Fact};
use recant_backend::{Compiled, compile_mem};
use recant_mir::ir::{BinOp, Expr, Module, Value};
use recant_mir::wf;
use recant_smt::backend_struct;
use recant_smt::cert::Outcome;
use recant_smt::sim_backend::{self, Fallbacks};
use std::path::PathBuf;

const SAME_BLOCK: &str = "edition \"2027\"
a: [u32; 8]
i: u32
out: u32
fn main() {
  out ^= a[(i << 1) + 1]
}
";

const BASE_ZERO: &str = "edition \"2027\"
a: [u32; 8]
n: u32
k: u32
out: u32
fn main() {
  out ^= a[n - k]
}
";

const UPDATE_ACROSS_SLOT: &str = "edition \"2027\"
a: [u32; 8]
i: u32
v: u32
fn main() {
  a[(i << 1) + 1] += v
}
";

const WIDE_SIMPLE: &str = "edition \"2027\"
w: [u64; 4]
i: u32
lo: u32
fn main() {
  lo ^= w[i] as u32
}
";

const WIDE_COMPOUND: &str = "edition \"2027\"
pad: u32
w: [u64; 4]
a: u32
b: u32
lo: u32
fn main() {
  lo ^= w[a + b] as u32
}
";

const CALLED_UPDATE: &str = "edition \"2027\"
x: [u32; 8]
i: u32
v: u32
fn bump<const N: u32>(arr: &mut [u32; N], idx: &u32, val: &u32) {
  arr[(idx << 1) + 1] += val
}
fn main() {
  cant bump::<8>(&mut x, &i, &v)
  recant bump::<8>(&mut x, &i, &v)
}
";

const MISMATCHED_WIDE: &str = "vars i j x

proc main
begin(%0, %1, %2)
  if 1 -> L0 L1 (%0, %1, %2)
L0(%3, %4, %5) <-
  -> L2(%3, %4, %5)
L1(%6, %7, %8) <-
  -> L3(%6, %7, %8)
L2 L3 (%9, %10, %11) <- if ((%9 << 1) < 4)
  %12 := %11 ^= mem ((%9 << 1) + (%10 << 1))
  if 1 -> L4 L5 (%9, %10, %12)
L4(%13, %14, %15) <-
  -> L6(%13, %14, %15)
L5(%16, %17, %18) <-
  -> L7(%16, %17, %18)
L6 L7 (%19, %20, %21) <- if ((%19 << 1) < 4)
  end(%19, %20, %21)
";

fn module_2027(src: &str) -> Module {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples/scoped/closed_offsets.rc");
    let prog = recant_syntax::parse_file_checked(&path, src).expect("parses");
    recant_mir::lower::lower(&prog).expect("lowers")
}

fn check_ok(name: &str, m: &Module, msize: u32) -> Compiled {
    let c = wf::check(m).expect("checked");
    let p = compile_mem(&c, msize).expect("compiles");
    backend_struct::check(&c, &p).unwrap_or_else(|e| panic!("{name}: {e}"));
    for back in [false, true] {
        let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
        assert_eq!(f, Fallbacks::default(), "{name} back {back}");
    }
    p
}

fn clobbered_module() -> Module {
    let base = module_2027(SAME_BLOCK);
    let text = recant_mir::print::print(&base);
    let needle = "  %8 := %7 ^= mem ((%6 << 1) + 1)\n  if 1 -> ";
    assert!(text.contains(needle), "{text}");
    let edited = text.replace(
        needle,
        "  %900 := %6 += 1\n  %8 := %7 ^= mem ((%900 << 1) + 1)\n  %901 := %900 -= 1\n  if 1 -> ",
    );
    let edited = edited.replace("L4 L5 (%6, %8)", "L4 L5 (%901, %8)");
    recant_mir::parse::parse(&edited).expect("parses edited MIR")
}

fn replace_bound(m: &Module, from: &str, to: &str) -> Module {
    let text = recant_mir::print::print(m);
    assert!(text.contains(from), "{from} not in {text}");
    recant_mir::parse::parse(&text.replace(from, to)).expect("parses edited MIR")
}

fn wrap_module(m: &Module, marker: &str, add_base: u32) -> Module {
    let text = recant_mir::print::print(m);
    assert!(text.contains(marker), "{marker} not in {text}");
    let edited = text
        .lines()
        .map(|line| {
            if let Some((pre, rest)) = line.split_once("mem ")
                && rest.contains(marker)
            {
                format!("{pre}mem ({add_base} + {rest})")
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert_ne!(edited, text, "{text}");
    recant_mir::parse::parse(&edited).expect("parses wrap MIR")
}

#[test]
fn expr_bounds_elide_guards_and_preserve_simple_programs() {
    for (name, src, msize, want_unmasked, has_called) in [
        ("same_block", SAME_BLOCK, 8, 1, false),
        ("base_zero", BASE_ZERO, 8, 1, false),
        ("update_across_slot", UPDATE_ACROSS_SLOT, 8, 2, false),
        ("wide_simple", WIDE_SIMPLE, 8, 4, false),
        ("wide_compound", WIDE_COMPOUND, 9, 4, false),
        ("called_update", CALLED_UPDATE, 8, 0, true),
    ] {
        let m = module_2027(src);
        let p = check_ok(name, &m, msize);
        assert_eq!(guarded(&p), 0, "{name}: guarded left");
        if has_called {
            assert_eq!(p.called.len(), 2, "{name}: fwd + inv called");
            for c in &p.called {
                assert_eq!(c.unmasked.len(), 2, "{name}: {:?}", c.target);
                assert!(!c.expr_facts.is_empty(), "{name}: {:?}", c.target);
            }
        } else {
            assert_eq!(p.unmasked.len(), want_unmasked, "{name}: unmasked");
            assert!(!p.expr_facts.is_empty(), "{name}: expr_facts");
        }
        let cert = sim_backend::backend(&wf::check(&m).expect("wf"), &p, name).expect("cert");
        assert!(
            cert.query
                .contains("Expression bounds use 32-bit R-MIR evaluation"),
            "{name}: {}",
            cert.query.lines().take(3).collect::<Vec<_>>().join("\n")
        );
    }
    let fir = native_module(include_str!(
        "../../../../spec/lang/examples/scoped/fir_array.rc"
    ));
    let fp = check_ok("fir_array", &fir, 8);
    assert!(
        fp.expr_facts.is_empty(),
        "simple program keeps expr_facts empty"
    );
    let cert = sim_backend::backend(&wf::check(&fir).expect("wf"), &fp, "fir").expect("cert");
    assert!(!cert.query.contains("Expression bounds"));
    let mix = native_module(include_str!(
        "../../../../spec/lang/examples/scoped/array_mix_proc.rc"
    ));
    let mp = check_ok("array_mix_proc", &mix, 8);
    assert!(mp.expr_facts.is_empty());
    assert!(mp.called.iter().all(|c| c.expr_facts.is_empty()));
    let mcert = sim_backend::backend(&wf::check(&mix).expect("wf"), &mp, "mix").expect("cert");
    assert!(!mcert.query.contains("Expression bounds"));
    assert!(!mcert.query.contains("expr_facts"));
}

#[test]
fn near_misses_keep_guards_and_forged_expr_facts_are_refused() {
    let base = module_2027(SAME_BLOCK);
    let bp = check_ok("base", &base, 8);
    let small = compile_mem(&wf::check(&base).expect("wf"), 7).expect("compiles");
    assert_eq!((small.unmasked.len(), guarded(&small)), (0, 1));
    let c_base = wf::check(&base).expect("wf");
    let forged_small = ranges::forged_expr(
        &c_base,
        7,
        &[],
        (bp.facts.clone(), bp.unmasked.clone()),
        bp.expr_facts.clone(),
        Vec::new(),
    )
    .expect("compiles");
    assert!(
        backend_struct::check(&c_base, &forged_small)
            .expect_err("small msize refused")
            .contains("not proven below msize")
    );
    let wrap1 = wrap_module(&base, "<< 1) + 1)", 4294967293);
    let cw1 = wf::check(&wrap1).expect("wf");
    let wp1 = compile_mem(&cw1, 8).expect("compiles");
    assert_eq!((wp1.unmasked.len(), guarded(&wp1)), (0, 1));
    let forged_w1 = ranges::forged_expr(
        &cw1,
        8,
        &[],
        (bp.facts.clone(), bp.unmasked.clone()),
        bp.expr_facts.clone(),
        Vec::new(),
    )
    .expect("compiles");
    assert!(backend_struct::check(&cw1, &forged_w1).is_err());

    let wide = module_2027(WIDE_SIMPLE);
    let wp = check_ok("wide", &wide, 8);
    let cw = wf::check(&wide).expect("wf");
    let wide_tight = compile_mem(&cw, 7).expect("compiles");
    assert_eq!(guarded(&wide_tight), 2, "lane 1 reaches word 7 >= msize 7");
    let forged_w2 = ranges::forged_expr(
        &cw,
        7,
        &[],
        (wp.facts.clone(), wp.unmasked.clone()),
        wp.expr_facts.clone(),
        Vec::new(),
    )
    .expect("compiles");
    assert!(backend_struct::check(&cw, &forged_w2).is_err());
    let wide_wrap = wrap_module(&wide, "+ %", 4294967294);
    let cww = wf::check(&wide_wrap).expect("wf");
    assert_eq!(guarded(&compile_mem(&cww, 8).expect("compiles")), 4);
    let forged_ww = ranges::forged_expr(
        &cww,
        8,
        &[],
        (wp.facts.clone(), wp.unmasked.clone()),
        wp.expr_facts.clone(),
        Vec::new(),
    )
    .expect("compiles");
    assert!(backend_struct::check(&cww, &forged_ww).is_err());

    let clob = clobbered_module();
    assert_eq!(
        guarded(&compile_mem(&wf::check(&clob).expect("wf"), 8).expect("compiles")),
        1
    );

    let mis = recant_mir::parse::parse(MISMATCHED_WIDE).expect("parses mismatched MIR");
    let cmis = wf::check(&mis).expect("wf");
    let mp = compile_mem(&cmis, 8).expect("compiles");
    assert_eq!((mp.unmasked.len(), guarded(&mp)), (0, 1));
    let mut mis_ef = vec![Vec::new(); mis.main.blocks.len()];
    mis_ef[3] = vec![(
        Expr::Shift(
            recant_mir::ir::ShiftOp::Left,
            Box::new(Expr::Val(Value(0))),
            1,
        ),
        4,
    )];
    let forged_mis = ranges::forged_expr(
        &cmis,
        8,
        &[],
        (vec![Vec::new(); mis.main.blocks.len()], vec![(3, 0)]),
        mis_ef,
        Vec::new(),
    )
    .expect("compiles");
    assert!(backend_struct::check(&cmis, &forged_mis).is_err());
}

#[test]
fn malformed_expr_facts_are_refused() {
    let base = module_2027(SAME_BLOCK);
    let c = wf::check(&base).expect("wf");
    let p = check_ok("base", &base, 8);
    let valid_e = Expr::Shift(
        recant_mir::ir::ShiftOp::Left,
        Box::new(Expr::Val(Value(1))),
        1,
    );
    let bad_div = Expr::Bin(
        BinOp::Div,
        Box::new(Expr::Val(Value(1))),
        Box::new(Expr::Lit(2)),
    );
    let cases: Vec<(&str, Compiled)> = vec![
        (
            "pos >= n",
            Compiled {
                expr_facts: vec![vec![(Expr::Val(Value(99)), 4)]; base.main.blocks.len()],
                ..p.clone()
            },
        ),
        (
            "limit == 0",
            Compiled {
                expr_facts: vec![vec![(valid_e.clone(), 0)]; base.main.blocks.len()],
                ..p.clone()
            },
        ),
        (
            "closed expr",
            Compiled {
                expr_facts: vec![vec![(Expr::Lit(1), 4)]; base.main.blocks.len()],
                ..p.clone()
            },
        ),
        (
            "can_assert expr",
            Compiled {
                expr_facts: vec![vec![(bad_div, 4)]; base.main.blocks.len()],
                ..p.clone()
            },
        ),
        (
            "len mismatch",
            Compiled {
                expr_facts: vec![Vec::new()],
                ..p.clone()
            },
        ),
        (
            "empty unmasked with expr_facts",
            Compiled {
                unmasked: Vec::new(),
                facts: Vec::new(),
                expr_facts: p.expr_facts.clone(),
                ..p.clone()
            },
        ),
        (
            "partial mask with expr_facts",
            Compiled {
                bits: vec![(1, 1)],
                ..p.clone()
            },
        ),
        (
            "dead at begin",
            Compiled {
                facts: {
                    let mut fs = p.facts.clone();
                    fs[0].push(Fact::Dead);
                    fs
                },
                ..p.clone()
            },
        ),
        (
            "missing expr fact for site",
            Compiled {
                expr_facts: vec![Vec::new(); base.main.blocks.len()],
                ..p.clone()
            },
        ),
        ("called malformed expr_facts", {
            let cm = module_2027(CALLED_UPDATE);
            let cp = check_ok("called", &cm, 8);
            let mut bad = cp.called[0].clone();
            bad.expr_facts = vec![vec![(valid_e, 0)]; cm.procs[0].blocks.len()];
            Compiled {
                called: vec![bad, cp.called[1].clone()],
                ..cp
            }
        }),
    ];
    let called_mod = module_2027(CALLED_UPDATE);
    for (name, bad) in cases {
        let chk = if name == "called malformed expr_facts" {
            wf::check(&called_mod).expect("wf")
        } else {
            c.clone()
        };
        assert!(
            backend_struct::check(&chk, &bad).is_err(),
            "{name}: should be refused"
        );
    }
    let _ = Called {
        target: recant_backend::Target::Proc(0, recant_mir::ir::Dir::Forward),
        facts: Vec::new(),
        unmasked: Vec::new(),
        expr_facts: Vec::new(),
    };
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn expr_bounded_accesses_are_certified_and_weak_forgeries_refuted() {
    for (name, src, msize) in [
        ("same_block", SAME_BLOCK, 8),
        ("base_zero", BASE_ZERO, 8),
        ("update_across_slot", UPDATE_ACROSS_SLOT, 8),
        ("wide_simple", WIDE_SIMPLE, 8),
        ("wide_compound", WIDE_COMPOUND, 9),
        ("called_update", CALLED_UPDATE, 8),
    ] {
        let m = module_2027(src);
        let c = wf::check(&m).expect("wf");
        let p = compile_mem(&c, msize).expect("compiles");
        backend_struct::check(&c, &p).expect("structural");
        for (cert_name, o) in both(&c, &p, name) {
            assert!(matches!(o, Outcome::Proved), "{name} {cert_name}: {o:?}");
        }
    }

    let base = module_2027(SAME_BLOCK);
    let bp = compile_mem(&wf::check(&base).expect("wf"), 8).expect("compiles");
    let weak = replace_bound(&base, "< 8)", "< 9)");
    let cw = wf::check(&weak).expect("wf");
    let fq = ranges::forged_expr(
        &cw,
        8,
        &[],
        (bp.facts.clone(), bp.unmasked.clone()),
        bp.expr_facts.clone(),
        Vec::new(),
    )
    .expect("compiles");
    backend_struct::check(&cw, &fq).expect("structural accepts weakened assertion");
    for (cert_name, o) in both(&cw, &fq, "weak_expr") {
        assert!(
            matches!(o, Outcome::Refuted(_)),
            "weak_expr {cert_name}: {o:?}"
        );
    }

    let wide = module_2027(WIDE_SIMPLE);
    let wp = compile_mem(&wf::check(&wide).expect("wf"), 8).expect("compiles");
    let weak_w = replace_bound(&wide, "< 4)", "< 5)");
    let cww = wf::check(&weak_w).expect("wf");
    let fwq = ranges::forged_expr(
        &cww,
        8,
        &[],
        (wp.facts.clone(), wp.unmasked.clone()),
        wp.expr_facts.clone(),
        Vec::new(),
    )
    .expect("compiles");
    backend_struct::check(&cww, &fwq).expect("structural accepts weakened wide assertion");
    for (cert_name, o) in both(&cww, &fwq, "weak_wide") {
        assert!(
            matches!(o, Outcome::Refuted(_)),
            "weak_wide {cert_name}: {o:?}"
        );
    }

    let clob = clobbered_module();
    let cc = wf::check(&clob).expect("wf");
    let fcq = ranges::forged_expr(
        &cc,
        8,
        &[],
        (
            bp.facts.clone(),
            vec![(bp.unmasked[0].0, bp.unmasked[0].1 + 1)],
        ),
        bp.expr_facts.clone(),
        Vec::new(),
    )
    .expect("compiles");
    backend_struct::check(&cc, &fcq).expect("structural accepts clobbered");
    for (cert_name, o) in both(&cc, &fcq, "clobbered_expr") {
        assert!(
            matches!(o, Outcome::Refuted(_)),
            "clobbered_expr {cert_name}: {o:?}"
        );
    }
}
