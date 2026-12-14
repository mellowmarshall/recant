//! Asserted accesses at closed offsets (#2048): an access to
//! `b[i + (N >> 1)]` in a generic code has the address
//! `Lit(base) + (Val(i) + (8 >> 1))` and the assertions test
//! `(i + (8 >> 1)) < 8`. The range tracker and the structural check add
//! the closed term `8 >> 1` to the base, as they add a literal, so the
//! accesses leave out their bounds guard as `b[i + 4]` would.
//!
//! Tier 1: `HALF` leaves out every guard of its called code and passes the
//! structural check with no fallback in either simulation form. The near
//! miss keeps its guard: at `msize` 15, `y[p + (8 >> 1)]` reaches word 15,
//! so its two accesses keep theirs and the other six still leave them out.
//! Forged into the list at `msize` 15, those accesses are refused by the
//! structural check, and so is the list with the closed-offset facts
//! dropped, and an access whose closed term alone passes `msize` is
//! refused at each `msize` it passes. One stage of `std/fft.rc` leaves
//! out the four guards of `b[hi + (N >> 1)]` that it kept before.
//! Spilled, the listed accesses
//! stay in their straight-line stretches with no flush and pass the same
//! checks.
//! Tier 3: Z3 proves `backend-sim` and `backend-back-sim` of both forms.

use super::backend_range::{both, guarded};
use recant_backend::ranges::{self, Called, Fact};
use recant_backend::{Compiled, compile_mem};
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_smt::backend_struct;
use recant_smt::cert::Outcome;
use recant_smt::sim_backend::{self, Fallbacks};
use std::path::PathBuf;

/// The lower half of `x` added to the upper half of `y` and the upper
/// half of `x` taken from the lower half of `y`.
const HALF: &str = "edition \"2027\"
x: [i32; 8]
y: [i32; 8]
fn half<const N: u32>(a: &[i32; N], b: &mut [i32; N]) {
  for p in 0..(N >> 1) {
    b[(p as u32) + (N >> 1)] += a[p]
    b[p] -= a[(p as u32) + (N >> 1)]
  }
}
fn main() {
  cant half::<8>(&x, &mut y)
}
";

/// One stage of `std/fft.rc` at N = 8, its two layers in `ar`/`ai` and
/// `br`/`bi` (16 words each).
const STAGE: &str = "edition \"2027\"
import \"std/fft.rc\" as fft
ar: [i32; 16]
ai: [i32; 16]
br: [i32; 16]
bi: [i32; 16]
twr: [i32; 4]
twi: [i32; 4]
sb: u32
db: u32
s: u32
fn main() {
  cant fft::fft_stage::<8, 16, 16>(&ar, &ai, &sb, &mut br, &mut bi, &db, &twr, &twi, &s)
}
";

/// `src` lowered, its `std/` imports read from the scoped examples.
fn module(src: &str) -> Module {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/examples/scoped/closed_offsets.rc");
    let prog = recant_syntax::parse_file_checked(&path, src).expect("parses");
    recant_mir::lower::lower(&prog).expect("lowers")
}

fn compiled(m: &Module, msize: u32) -> Compiled {
    compile_mem(&wf::check(m).expect("checked"), msize).expect("compiles")
}

/// The accesses the called codes leave out, in all.
fn listed(p: &Compiled) -> usize {
    p.called.iter().map(|c| c.unmasked.len()).sum()
}

/// Each closed-offset fact, `(code, block, fact)`.
fn offsets(p: &Compiled) -> Vec<(usize, usize, Fact)> {
    let mut out = Vec::new();
    for (k, c) in p.called.iter().enumerate() {
        for (b, fs) in c.facts.iter().enumerate() {
            for f in fs {
                if matches!(f, Fact::OffsetBelow(_, 4, 8)) {
                    out.push((k, b, *f));
                }
            }
        }
    }
    out
}

#[test]
fn closed_offsets_leave_out_their_asserted_guards() {
    let m = module(HALF);
    let c = wf::check(&m).expect("checked");
    let p = compiled(&m, 16);
    assert_eq!((listed(&p), guarded(&p)), (8, 0));
    assert!(!offsets(&p).is_empty(), "the `+ (8 >> 1)` facts");
    backend_struct::check(&c, &p).expect("the structural check passes");
    for back in [false, true] {
        let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
        assert_eq!(f, Fallbacks::default(), "back {back}");
    }
    let near = compiled(&m, 15);
    assert_eq!((listed(&near), guarded(&near)), (6, 2));
    backend_struct::check(&c, &near).expect("the near miss passes, guarded");
    let stage = compiled(&module(STAGE), 72);
    assert_eq!((listed(&stage), guarded(&stage)), (20, 0));
}

/// `HALF` over 26 more scalars, each read in the loop: its code spills.
fn spill() -> String {
    let n = 26;
    let globals: String = (0..n).map(|i| format!("g{i}: u32\n")).collect();
    let params: Vec<String> = (0..n).map(|i| format!("q{i}: &u32")).collect();
    let body: String = (0..n)
        .map(|i| {
            format!(
                "    y[(p as u32) + (N >> 1)] += (q{i} as i32)\n    y[p] -= (q{i} as i32) + x[p]\n"
            )
        })
        .collect();
    let args: Vec<String> = (0..n).map(|i| format!("&g{i}")).collect();
    let (params, args) = (params.join(", "), args.join(", "));
    format!(
        "edition \"2027\"\na: [i32; 8]\nb: [i32; 8]\n{globals}\
         fn half<const N: u32>(x: &[i32; N], y: &mut [i32; N], {params}) {{\n\
         \x20 for p in 0..(N >> 1) {{\n{body}  }}\n}}\n\
         fn main() {{\n  cant half::<8>(&a, &mut b, {args})\n}}\n"
    )
}

#[test]
fn spilled_stretches_take_the_listed_accesses() {
    let m = module(&spill());
    let c = wf::check(&m).expect("checked");
    let p = compiled(&m, 16);
    assert!(p.layout.is_spilled(), "the code spills");
    assert_eq!((listed(&p), guarded(&p)), (156, 0));
    // 10439 words when each listed access ends its stretch
    assert_eq!(p.program.lines.len(), 10023);
    backend_struct::check(&c, &p).expect("the structural check passes");
    for back in [false, true] {
        let f = sim_backend::fallbacks(&c, &p, back).expect("fallbacks");
        assert_eq!(f, Fallbacks::default(), "back {back}");
    }
}

#[test]
fn forged_closed_offsets_are_refused() {
    let m = module(HALF);
    let c = wf::check(&m).expect("checked");
    let p = compiled(&m, 16);
    let refused = |msize: u32, called: Vec<Called>, want: &str| {
        let none = (Vec::new(), Vec::new());
        let q = ranges::forged(&c, msize, &[], none, called).expect("compiles");
        let e = backend_struct::check(&c, &q).expect_err("refused");
        assert!(e.contains(want), "{want}: {e}");
    };
    // `b + n > msize`, forged unguarded
    refused(15, p.called.clone(), "exch: address");
    // the closed-offset facts dropped
    let mut bare = p.called.clone();
    for (k, b, f) in offsets(&p) {
        bare[k].facts[b].retain(|g| *g != f);
    }
    refused(16, bare, "exch: address");
}

/// One access, at a closed offset: `y[i + (8 >> 1)]` reaches word 15.
const ONE: &str = "edition \"2027\"
x: [i32; 8]
y: [i32; 8]
idx: u32
fn one<const N: u32>(b: &mut [i32; N], a: &[i32; N], i: &u32) {
  b[i + (N >> 1)] += a[3]
}
fn main() {
  cant one::<8>(&mut y, &x, &idx)
}
";

/// The closed term alone decides: listed at `msize` 16, its list forged at
/// 15, 14 and 13 is refused (a base short of the whole `8 >> 1` passes
/// some of them).
#[test]
fn a_closed_offset_alone_decides_the_forged_list() {
    let m = module(ONE);
    let c = wf::check(&m).expect("checked");
    let p = compiled(&m, 16);
    assert!(listed(&p) > 0 && !offsets(&p).is_empty(), "listed");
    backend_struct::check(&c, &p).expect("the structural check passes");
    for msize in [15, 14, 13] {
        let none = (Vec::new(), Vec::new());
        let q = ranges::forged(&c, msize, &[], none, p.called.clone()).expect("compiles");
        let e = backend_struct::check(&c, &q).expect_err("refused");
        assert!(e.contains("address"), "msize {msize}: {e}");
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn closed_offset_code_is_certified() {
    let m = module(HALF);
    let c = wf::check(&m).expect("checked");
    let p = compiled(&m, 16);
    for (name, o) in both(&c, &p, "half closed") {
        assert!(matches!(o, Outcome::Proved), "{name}: {o:?}");
    }
    let m = module(&spill());
    let c = wf::check(&m).expect("checked");
    let p = compiled(&m, 16);
    for (name, o) in both(&c, &p, "half closed spilled") {
        assert!(matches!(o, Outcome::Proved), "{name}: {o:?}");
    }
}
