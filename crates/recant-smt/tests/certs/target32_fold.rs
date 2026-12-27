//! The trip fold on the trusted side (#540): RV32IM's
//! `huffman::count_lengths` keeps its 16-trip loop, which the checker
//! folds by its own code (`recant_smt::llvm_trip_fold`) before its
//! reading. The checker's fold and the lifter's (`recant_lift::trip_fold`,
//! no code shared) give the same text, line for line, on both copies, on
//! the exit compared with 15, on each near miss, and on every function of
//! the committed RV32IM fixtures (none of which they fold). The checker
//! reads the folded function with the host's signature, refuses each
//! near miss by name, and builds the structural certificate against the
//! lifter's lift. No solver but in the opt-in test.

use crate::grammar::symbol;
use crate::target32::target32_ir::{self, COUNT_LENGTHS, KERNELS32, OTHERS32};
use crate::target32_phi::deflate32;
use recant_smt::cert::{Claim, Outcome};
use recant_smt::cert_lift::{self, Io};
use recant_smt::{lift_mem, lift_struct, llvm_ir, llvm_trip_fold, sim_lift};

/// The arrays fixture's `huffman` module as a crate of its own
/// (`target32_ir::huffman_crate`), compiled now for RV32IM.
fn huffman32() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../recant-workloads/src");
        let src = std::path::Path::new(root)
            .canonicalize()
            .expect("the source");
        let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("smt-huffman-rv32-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("tmpdir");
        let lib = dir.join("lib.rs");
        let text = target32_ir::huffman_crate(src.to_str().expect("utf8"));
        std::fs::write(&lib, text).expect("write the crate root");
        let target = "riscv32im-unknown-none-elf";
        let ir =
            crate::support::ir::compile_crate_for(lib.to_str().expect("utf8"), "arrays", 0, target);
        std::fs::remove_dir_all(&dir).ok();
        ir
    })
}

/// The `define` line of the function of `ir` whose `define` line holds
/// `at`, and its numbered lines after it, to its `}`.
fn body(ir: &str, at: &str) -> (String, Vec<(usize, String)>) {
    let lines: Vec<&str> = ir.lines().collect();
    let d = lines
        .iter()
        .position(|l| l.starts_with("define ") && l.contains(at))
        .expect("the function");
    let end = d
        + 2
        + lines[d + 1..]
            .iter()
            .position(|l| l.starts_with('}'))
            .expect("}");
    let rest = (d + 2..).zip(lines[d + 1..end].iter().map(|l| l.to_string()));
    (lines[d].to_string(), rest.collect())
}

/// Both folds of a function (its `define` line and body), the lifter's
/// refusal written as the checker's.
type Folded = Result<Option<Vec<(usize, String)>>, String>;
fn folds((head, lines): (String, Vec<(usize, String)>)) -> (Folded, Folded) {
    let lifter =
        recant_lift::trip_fold::fold(&head, &lines).map_err(|(n, why)| format!("line {n}: {why}"));
    (lifter, llvm_trip_fold::fold(&head, &lines, false))
}

/// The two readers' folds agree: on both copies of `count_lengths` (16
/// copies), on the exit compared with 15 (15 copies), on each near miss,
/// and on every function of the committed RV32IM fixtures, of which they
/// fold none. The checker reads each copy with the host's signature (16
/// byte inputs, then the 16 words of `counts`), and builds the structural
/// certificate against the lifter's lift (since #545 the index of
/// `counts` is the `and`, as on the host: no `lift-rule zext` lemma is
/// left); it refuses the near misses by
/// name but the step that reads a load, which it reads as before (the
/// lifter refuses that one by the counter's bound).
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_both_readers_fold_count_lengths_alike() {
    for ir in [deflate32(), huffman32()] {
        let (l, c) = folds(body(ir, COUNT_LENGTHS));
        assert_eq!(l, c);
        let f = c.expect("folds").expect("a loop");
        assert_eq!(
            f.iter()
                .filter(|(_, x)| x.trim_start().starts_with("store "))
                .count(),
            16
        );
        let sym = symbol(ir, COUNT_LENGTHS);
        let (_, m) = target32_ir::small_modules(ir)
            .into_iter()
            .find(|(s, _)| *s == sym)
            .expect("the function");
        let read = llvm_ir::read(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
        let widths: Vec<u32> = read.params.iter().map(|p| p.width).collect();
        assert_eq!(widths, [[8; 16].as_slice(), &[16; 16]].concat());
        let lifted = recant_lift::lift(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
        let st = lift_struct::certificate(&read, &lifted, "huffman::count_lengths")
            .unwrap_or_else(|e| panic!("{e}"));
        let names: Vec<&str> = st.lemmas.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "lift-rule store bound",
                "lift-rule read-modify-write",
                "lift-rule and"
            ]
        );
        // the index of `counts` is the `and` (#545): no `zext` is left
        assert!(
            st.lemmas[0]
                .query
                .contains("store bound below 16 on its definition `and`\n")
        );
    }
    let ir = deflate32();
    let (l, c) = folds(body(&target32_ir::exit_at_15(ir), COUNT_LENGTHS));
    assert_eq!(l, c);
    let f = c.expect("folds").expect("a loop");
    assert_eq!(
        f.iter()
            .filter(|(_, x)| x.trim_start().starts_with("store "))
            .count(),
        15
    );
    let sym = symbol(ir, COUNT_LENGTHS);
    // the index of `counts` the counter: both take it (a constant index)
    let at_counter = target32_ir::counts_at_counter(ir);
    let (l, c) = folds(body(&at_counter, COUNT_LENGTHS));
    assert_eq!(l, c);
    assert!(llvm_ir::read(&at_counter, &sym).is_ok());
    assert!(recant_lift::lift(&at_counter, &sym).is_ok());
    // a loop with a constant trip count and no store: neither folds
    let none = folds(body(&target32_ir::no_store(ir), COUNT_LENGTHS));
    assert_eq!(none, (Ok(None), Ok(None)));
    let wants = [
        Some("an `i8` access at byte 16 of `%lengths` (16 bytes)"),
        Some("a constant trip count above 64"),
        Some("`samesign` that the constants violate"),
        Some("overlapping accesses at byte 0 (`i16`) and byte 0 (`i8`) of `%lengths`"),
        None,
    ];
    let misses = target32_ir::near_misses_fold32(ir);
    assert_eq!(misses.len(), wants.len());
    for (nm, want) in misses.iter().zip(wants) {
        let (l, c) = folds(body(&nm.ir, COUNT_LENGTHS));
        assert_eq!(l, c, "{}", nm.what);
        match (llvm_ir::read(&nm.ir, &sym), want) {
            (Err(e), Some(w)) => assert!(e.contains(w), "{}: {e}", nm.what),
            (Ok(_), None) => {}
            (r, _) => panic!("{}: {:?}", nm.what, r.err()),
        }
    }
    for ir in std::iter::once(KERNELS32).chain(OTHERS32.iter().map(|(_, ir)| *ir)) {
        for (sym, m) in target32_ir::small_modules(ir) {
            assert_eq!(
                folds(body(&m, &format!("@{sym}("))),
                (Ok(None), Ok(None)),
                "{sym}"
            );
        }
    }
}

/// Both copies are certified (#540): every `lift-struct` lemma, then
/// `lift-struct`, `lift-sim`, `lift-mem` and the whole-run `lift` prove,
/// as the host's lift of the same function.
#[test]
#[ignore = "audit: periodic kernel SMT proof"]
fn opt_in_the_rv32im_count_lengths_is_certified() {
    let z3 = crate::support::z3();
    for ir in [deflate32(), huffman32()] {
        let sym = symbol(ir, COUNT_LENGTHS);
        let (_, m) = target32_ir::small_modules(ir)
            .into_iter()
            .find(|(s, _)| *s == sym)
            .expect("the function");
        let l = recant_lift::lift(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
        let f = llvm_ir::read(&m, &sym).unwrap_or_else(|e| panic!("{e}"));
        let what = "huffman::count_lengths";
        let c = l.checked().expect("checked");
        let st = lift_struct::certificate(&f, &l, what).expect("lift-struct");
        for lemma in &st.lemmas {
            let v = crate::support::prove(&z3, lemma).unwrap_or_else(|e| panic!("{e}"));
            println!("{}: {:?} rlimit {}", lemma.name, v.outcome, v.rlimit);
            assert_eq!(v.outcome, Outcome::Proved, "{}", lemma.name);
        }
        let certs = [
            Ok(st),
            sim_lift::lift(&f, &l, what).map_err(|e| e.to_string()),
            lift_mem::wrapper(&f, &l, what).map_err(|e| e.to_string()),
            cert_lift::lift(&f, &c, &Io::of(&l), what).map_err(|e| e.to_string()),
        ];
        let mut claims = Vec::new();
        for c in certs {
            let c = c.unwrap_or_else(|e| panic!("{e}"));
            let v = crate::support::prove(&z3, &c).unwrap_or_else(|e| panic!("{e}"));
            println!("{:?}: {:?} rlimit {}", c.claim, v.outcome, v.rlimit);
            assert_eq!(v.outcome, Outcome::Proved, "{:?}", c.claim);
            claims.push(c.claim);
        }
        assert_eq!(
            claims,
            [
                Claim::LiftStruct,
                Claim::LiftSim,
                Claim::LiftMem,
                Claim::Lift
            ]
        );
    }
}
