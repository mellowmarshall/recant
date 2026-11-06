//! `recant profile` (src/profile.rs) on real programs: every example's run
//! lines and lifted suite algorithms, each level's classes against the
//! engine's own step count (read here with `recant_meter::measure` around
//! a plain `interp::run` and `Compiled::run`, not through the profile),
//! #142's hand measurement of `dot_product.rc`, u = 0 of the in-place
//! quarter round, the JSON schema, and the usage errors.

use crate::support::{Temp, csv, examples, examples_dir, recant};
use recant_backend::compile;
use recant_cli::args::{Engine, RunOpts};
use recant_cli::exit::Exit;
use recant_cli::profile::{BURN_REASON, CLASSES, Class, Level, Profile, profile};
use recant_cli::profile_json::{SCHEMA, json};
use recant_emu::machine::Dir as EmuDir;
use recant_emu::step::DEFAULT_STEPS;
use recant_meter::{Unit, measure};
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;
use recant_syntax::render::string;
use recant_syntax::runs::Outcome;

/// The lift tests' IR compiler (one source: crates/recant-lift/tests).
#[allow(dead_code)] // only `compile_crate` is used here
#[path = "../../../recant-lift/tests/support/ir.rs"]
mod lift_ir;

/// The suite crate's root, compiled as the crate `suite` (the paths of
/// crates/recant-lift/tests/support/suite.rs).
const SUITE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../recant-lift-suite/src/lib.rs"
);

/// The iteration budget of a lifted run (crates/recant-lift/tests/suite.rs).
const LIFT_BUDGET: u32 = 1 << 12;

/// The suite's IR, compiled once per test binary.
fn suite_ir() -> &'static str {
    static IR: recant_meter::Once<String> = recant_meter::Once::new();
    IR.get_or_init(|| lift_ir::compile_crate(SUITE, "suite", 0))
}

/// The options of a forward profile from `store`.
fn opts(store: &[u32], fuel: u32, budget: u32) -> RunOpts {
    RunOpts {
        store: Some(store.to_vec()),
        backward: false,
        engine: Engine::Mir,
        fuel,
        budget,
        steps: DEFAULT_STEPS,
    }
}

/// The steps the interpreter and the emulator count for a forward run of
/// `m` from `store`, measured here.
fn engine_steps(m: &Module, store: &[u32], fuel: u32, budget: u32) -> (u64, u64) {
    let c = wf::check(m).expect("well formed");
    let (_, i) = measure(|| run(&c, Dir::Forward, fuel, budget, store));
    let b = compile(&c).expect("compiles");
    let (_, e) = measure(|| b.run(b.load(store, EmuDir::Forward), DEFAULT_STEPS));
    (i.get(Unit::Interp), e.get(Unit::Emu))
}

/// Each level's classes add up to its engine's count, and its per
/// operation counts to its classes.
fn adds_up(p: &Profile, (interp, emu): (u64, u64), what: &str) {
    for (name, l, want) in [("R-MIR", &p.rmir, interp), ("PISA-T", &p.pisa, emu)] {
        assert_eq!(l.total(), want, "{what}: {name} classes against the engine");
        assert_eq!(l.steps, want, "{what}: {name} steps against the engine");
        for (k, (c, _)) in CLASSES.iter().enumerate() {
            let by_op: u64 = l.ops.values().map(|cs| cs[k]).sum();
            assert_eq!(by_op, l.get(*c), "{what}: {name} {c:?} by operation");
        }
        assert_eq!(l.get(Class::Burn), 0, "{what}: {name}: no burn yet");
        assert_eq!(l.burn_fraction(), 0.0, "{what}: {name}");
    }
    for c in [Class::Burn, Class::Park, Class::Memory] {
        assert_eq!(p.rmir.get(c), 0, "{what}: R-MIR has no {c:?}");
    }
}

/// The module of an example, as `recant` lowers it.
fn lowered(src: &str) -> Module {
    let p = recant_syntax::parse(src).expect("parses");
    recant_mir::lower::lower(&p).expect("lowers")
}

/// Every run line of every example: the profile's classes add up to both
/// engines' own counts, and a finished run's outcome is the line's.
#[test]
fn every_example_adds_up_to_both_engines() {
    let mut rows = 0;
    for ex in examples() {
        let m = lowered(&ex.src);
        for r in &ex.runs {
            let what = format!("{} {:?}", ex.file, r.start);
            let file = ex.path.to_str().expect("UTF-8 path");
            let (p, _) = profile(file, None, &opts(&r.start, r.fuel, r.budget), false)
                .unwrap_or_else(|e| panic!("{what}: {e:?}"));
            adds_up(&p, engine_steps(&m, &r.start, r.fuel, r.budget), &what);
            assert_eq!(p.rmir.outcome, r.want.to_string(), "{what}");
            if let Outcome::Ok(_) = r.want {
                assert_eq!(p.pisa.outcome, r.want.to_string(), "{what}");
            }
            println!(
                "{what}: R-MIR {:?} u {:?}; PISA-T {:?} u {:?}",
                p.rmir.classes,
                p.rmir.u(),
                p.pisa.classes,
                p.pisa.u()
            );
            rows += 1;
        }
    }
    assert!(rows >= 15, "{rows} run lines");
}

/// The profile of an example's first run line.
fn first_line(name: &str) -> Profile {
    let ex = examples().into_iter().find(|e| e.file == name).expect(name);
    let r = &ex.runs[0];
    let file = ex.path.to_str().expect("UTF-8 path");
    profile(file, None, &opts(&r.start, r.fuel, r.budget), false)
        .expect(name)
        .0
}

/// The count of operation `op` in class `c`.
fn op(l: &Level, op: &str, c: Class) -> u64 {
    l.ops.get(op).map_or(0, |cs| cs[c as usize])
}

/// The quarter round is written in place: u = 0 at both levels.
#[test]
fn the_in_place_quarter_round_has_u_zero() {
    let p = first_line("chacha_quarter_round.rc");
    assert_eq!(p.rmir.u(), Some(0.0));
    assert_eq!(p.pisa.u(), Some(0.0));
    assert_eq!(p.pisa.get(Class::Forward), 12, "12 instructions (#142)");
}

/// #142's hand measurement of dot_product.rc (comment 6620056161), as
/// src/profile.rs states it.
#[test]
fn dot_product_has_the_hand_counts() {
    let p = first_line("dot_product.rc");
    let l = &p.pisa;
    assert_eq!(op(l, "MAC", Class::Forward), 3);
    assert_eq!(op(l, "XOR", Class::Forward), 1);
    assert_eq!(op(l, "MAC", Class::Uncompute), 3);
    assert_eq!(op(l, "NEG", Class::Uncompute), 6);
    assert_eq!(l.get(Class::Forward), 4);
    assert_eq!(l.get(Class::Uncompute), 9);
    assert_eq!(
        l.get(Class::Control),
        16 + 1,
        "16 call and control, and HALT"
    );
    assert_eq!(l.steps, 30);
    let mac = op(l, "MAC", Class::Uncompute) as f64 / op(l, "MAC", Class::Forward) as f64;
    assert_eq!(mac, 1.0);
    assert_eq!(p.rmir.get(Class::Forward), 4);
    assert_eq!(p.rmir.get(Class::Uncompute), 3);
    assert_eq!(p.rmir.u(), Some(0.75));
    assert_eq!(l.u(), Some(2.25));
}

/// A call inside inverted code: `uncall q` runs the inverse of q, whose
/// `call p` runs forward code, still under the `uncall`, so uncompute.
/// main computes b from x with q (call p, b += a, uncall p), copies b to
/// c and uncomputes with `uncall q`: forward a += x, b += a, c ^= b;
/// uncompute the `uncall p` of q and all three updates of inv(q).
const NESTED: &str = "x a b c

procedure p
  a += x

procedure q
  call p;
  b += a;
  uncall p

procedure main
  call q;
  c ^= b;
  uncall q
";

/// The nested program's classes, at both levels, add up to the engines'
/// counts; 3 forward and 4 uncompute at both.
#[test]
fn a_call_inside_inverted_code_is_uncompute() {
    let t = Temp::with("nested.rc", NESTED);
    let file = t.path().to_str().expect("UTF-8 path");
    let store = [5, 0, 0, 0];
    let (p, exit) = profile(file, None, &opts(&store, 4, 0), false).expect("nested");
    assert_eq!(exit, Exit::Ok);
    adds_up(&p, engine_steps(&lowered(NESTED), &store, 4, 0), "nested");
    for l in [&p.rmir, &p.pisa] {
        assert_eq!(l.outcome, "[5, 0, 0, 5]");
        assert_eq!((l.get(Class::Forward), l.get(Class::Uncompute)), (3, 4));
    }
}

/// The limit of u (src/profile.rs): a computation written as an `uncall`
/// counts as uncompute, with no forward operation and so no u.
#[test]
fn a_computation_written_as_uncall_has_no_u() {
    let src = "x y\n\nprocedure enc\n  y += x;\n  y rotl= 3\n\nprocedure main\n  uncall enc\n";
    let t = Temp::with("uncall_main.rc", src);
    let file = t.path().to_str().expect("UTF-8 path");
    let (p, _) = profile(file, None, &opts(&[1, 2], 4, 0), false).expect("uncall main");
    for l in [&p.rmir, &p.pisa] {
        assert_eq!((l.get(Class::Forward), l.get(Class::Uncompute)), (0, 2));
        assert_eq!(l.u(), None);
    }
}

/// Lifted suite algorithms (a straight line, a hash, branches, and a
/// spilled one): the classes add up to both engines, and at R-MIR the
/// uncompute half retraces the compute half, so forward is uncompute plus
/// the copy.
#[test]
fn lifted_algorithms_split_at_the_copy() {
    let ir = Temp::with("suite.ll", suite_ir());
    let file = ir.path().to_str().expect("UTF-8 path");
    let cases: [(&str, &[u32]); 5] = [
        ("suite::bits::pop", &[0xdead_beef]),
        ("suite::hash::xorshift32", &[12345]),
        ("suite::arith::gcd", &[12, 18]),
        ("suite::checksum::crc32c_byte", &[0, 97]),
        ("suite::arith::isqrt", &[1_000_000]),
    ];
    let mut spilled = false;
    for (func, args) in cases {
        let l = recant_lift::lift(suite_ir(), func).expect(func);
        let store = l.store(args);
        let fuel = recant_syntax::runs::DEFAULT_FUEL;
        let (p, exit) =
            profile(file, Some(func), &opts(args, fuel, LIFT_BUDGET), false).expect(func);
        assert_eq!(exit, Exit::Ok, "{func}");
        adds_up(&p, engine_steps(&l.module, &store, fuel, LIFT_BUDGET), func);
        let r = &p.rmir;
        assert_eq!(r.get(Class::Forward), r.get(Class::Uncompute) + 1, "{func}");
        assert!(p.pisa.get(Class::Uncompute) > 0, "{func}: PISA-T uncompute");
        assert_eq!(p.ancillas.store, Some(l.stats.ancillas), "{func}");
        spilled |= p.ancillas.spilled_vars > 0 && p.pisa.get(Class::Memory) > 0;
        println!("{func}: R-MIR {:?}; PISA-T {:?}", r.classes, p.pisa.classes);
    }
    assert!(spilled, "a spilled layout's moves are counted as memory");
    // the straight-line xor-shift: the halves are the same at PISA-T too
    let (p, _) = profile(
        file,
        Some("suite::hash::xorshift32"),
        &opts(&[12345], 4, 0),
        false,
    )
    .expect("xorshift32");
    assert_eq!(p.pisa.get(Class::Forward), p.pisa.get(Class::Uncompute) + 1);
    // and through the binary
    let r = recant(&[
        "profile",
        file,
        "--lift",
        "suite::bits::pop",
        "--store",
        "7",
        "--json",
    ]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(r.out.contains("\"lift\":\"suite::bits::pop\""), "{r:?}");
}

/// The JSON schema (src/profile_json.rs) of dot_product.rc, whole; and
/// for every example, the binary prints the library's profile.
#[test]
fn json_schema() {
    let file = examples_dir().join("dot_product.rc");
    let f = file.to_str().expect("UTF-8 path");
    let r = recant(&["profile", f, "--store", "1,2,3,4,5,6,0,0", "--json"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let out = "\"outcome\":\"[1, 2, 3, 4, 5, 6, 0, 32]\"";
    let want = format!(
        "{{\"schema\":\"recant-profile/1\",\"file\":{},\"lift\":null,
\"levels\":{{
\"rmir\":{{{out},\"steps\":12,\"classes\":{{\"forward\":4,\"uncompute\":3,\"burn\":0,\"park\":0,\"memory\":0,\"control\":5}},\"ops\":{{\"+=\":{{\"forward\":3}},\"-=\":{{\"uncompute\":3}},\"^=\":{{\"forward\":1}},\"call\":{{\"control\":1}},\"end\":{{\"control\":3}},\"uncall\":{{\"control\":1}}}},\"u\":0.75,\"burn_fraction\":0}},
\"pisa\":{{{out},\"steps\":30,\"classes\":{{\"forward\":4,\"uncompute\":9,\"burn\":0,\"park\":0,\"memory\":0,\"control\":17}},\"ops\":{{\"ADDI\":{{\"control\":6}},\"HALT\":{{\"control\":1}},\"MAC\":{{\"forward\":3,\"uncompute\":3}},\"NEG\":{{\"uncompute\":6,\"control\":2}},\"SWAPBR\":{{\"control\":8}},\"XOR\":{{\"forward\":1}}}},\"u\":2.25,\"burn_fraction\":0}}}},
\"model_level\":\"rmir\",
\"burn_reason\":{},
\"ancillas\":{{\"vars\":8,\"spilled_vars\":0,\"temp_slots\":0,\"registers\":0,\"store\":null}}}}
",
        string(f),
        string(BURN_REASON)
    );
    assert_eq!(r.out, want);
    assert!(want.starts_with(&format!("{{\"schema\":{}", string(SCHEMA))));
    for ex in examples() {
        let s = &ex.runs[0];
        let (fl, b) = (s.fuel.to_string(), s.budget.to_string());
        let file = ex.path.to_str().expect("UTF-8 path");
        let args = ["profile", file, "--store", &csv(&s.start), "--fuel", &fl];
        let r = recant(&[&args[..], &["--budget", &b, "--json"]].concat());
        let (p, exit) = profile(file, None, &opts(&s.start, s.fuel, s.budget), false).expect(file);
        assert_eq!((r.out, r.code), (json(&p), exit), "{}", ex.file);
    }
}

/// The table names every class and both levels.
#[test]
fn the_table_has_both_levels() {
    let file = examples_dir().join("chacha_quarter_round.rc");
    let r = recant(&["profile", file.to_str().expect("UTF-8 path")]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    for (_, name) in CLASSES {
        assert!(
            r.out.lines().nth(1).is_some_and(|h| h.contains(name)),
            "{name}: {r:?}"
        );
    }
    assert!(
        r.out.contains("\nR-MIR ") && r.out.contains("\nPISA-T "),
        "{r:?}"
    );
    assert!(r.out.contains(BURN_REASON), "{r:?}");
}

/// `profile` takes no engine or direction; `--lift` needs one word per
/// argument and a function that is in the file, and refuses `--opt`.
#[test]
fn profile_usage_errors() {
    let file = examples_dir().join("dot_product.rc");
    let f = file.to_str().expect("UTF-8 path");
    for bad in [&["--engine", "emu"][..], &["--backward"], &["-o", "x.s"]] {
        let r = recant(&[&["profile", f][..], bad].concat());
        assert_eq!(r.code, Exit::Usage, "{bad:?}: {r:?}");
    }
    let ir = Temp::with("usage.ll", suite_ir());
    let i = ir.path().to_str().expect("UTF-8 path");
    let r = recant(&["profile", i, "--lift", "suite::arith::gcd", "--store", "1"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    let r = recant(&["profile", i, "--lift", "suite::no_such"]);
    assert_eq!(r.code, Exit::Compile, "{r:?}");
    // the optimizer can rewrite the code around the copy (src/profile.rs)
    let r = recant(&["profile", i, "--lift", "suite::bits::pop", "--opt"]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert!(r.err.contains("`--lift` and `--opt` together"), "{r:?}");
}
