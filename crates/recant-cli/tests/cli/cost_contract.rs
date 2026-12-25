//! The counts under the lifter's entry contract (#440, #447, #452, #749):
//! energy.lock's second column holds the `main` of `chacha20::rounds` and
//! of `block` and `block_words`, which inline it (#766), of `ops_loops`,
//! of `gcd` and of `crc32c_word` (the locked programs whose
//! loops have counts the lifter states), the
//! ratchet reads the general count only, and `recant cost` shows both. The
//! lock's programs are the default target's (RV32IM, #543). The counts,
//! their runs and their near misses, on the host's lifts:
//! crates/recant-lift/tests/trips.rs, trips_odd.rs and trips_rem.rs; their
//! certificates: crates/recant-smt/tests/certs/lift_trips.rs (Z3).

use crate::analyze_lifted::kernels_ir;
use crate::energy_lock::root;
use crate::profile::suite_ir;
use crate::support::{Temp, recant};
use recant_cli::energy_lock::{Entry, judge, parse, parse_under, raises, render};
use recant_cli::energy_programs::{Costed, functions, native};
use recant_cli::exit::Exit;
use recant_mir::cost::Events;

const ROUNDS: &str = "crates/recant-lift-kernels/src/lib.rs@kernels::chacha20::rounds";

/// `rounds`' `main` under the contract (crates/recant-lift/tests/trips.rs
/// meets it with runs).
const UNDER: Events = Events([2008, 0, 1328, 0, 32, 41, 0]);

const BLOCK: &str = "crates/recant-lift-kernels/src/lib.rs@kernels::chacha20::block";
const BLOCK_WORDS: &str = "crates/recant-lift-kernels/src/lib.rs@kernels::chacha20::block_words";

/// `block`'s and `block_words`' `main` under the contract (#766): `rounds`'
/// loop inlined, with the initial state's addition after it.
const BLOCK_UNDER: Events = Events([2008, 0, 1332, 0, 11, 41, 0]);

const OPS: &str = "crates/recant-lift-kernels/src/lib.rs@kernels::ops_loops";

/// `ops_loops`' `main` under the contract, of the default target's lift
/// (RV32IM, #543): its third loop (`bb22`, whose trip count is a word `& 7`)
/// at 7 passes, its two other loops at their general bound. (The host's
/// lift, which crates/recant-lift/tests/trips_rem.rs runs, has four
/// remainder copies at 7 passes each; it was
/// `[86973087873, 0, 38654705765, 0, 0, 9663676491]` here.)
const OPS_UNDER: Events = Events([34359738451, 0, 8589934633, 0, 0, 17179869225, 0]);

const GCD: &str = "crates/recant-lift-suite/src/lib.rs@suite::arith::gcd";

/// `gcd`'s `main` under the contract (crates/recant-lift/tests/
/// trips_odd.rs runs within it).
const GCD_UNDER: Events = Events([981, 0, 993, 0, 0, 649, 0]);

const CRC32C: &str = "crates/recant-lift-suite/src/lib.rs@suite::checksum::crc32c_word";

/// `crc32c_word`'s `main` under the contract (#749: its 32-pass reflected
/// CRC loop lifts in place instead of unrolled; #762: a closed-form erase
/// in place of the loop's mirror).
const CRC32C_UNDER: Events = Events([199, 0, 103, 0, 0, 65, 0]);

fn committed() -> String {
    std::fs::read_to_string(root().join("energy.lock")).expect("energy.lock")
}

/// The committed lock's second column: the `main` of `block`,
/// `block_words`, `rounds`, `ops_loops`, `gcd` and `crc32c_word` only, each
/// below its general count.
#[test]
fn the_second_column_holds_the_stated_loop_programs_alone() {
    let text = committed();
    let under = parse_under(&text).expect("it parses");
    let key = |p: &str| (p.to_string(), "main".to_string());
    assert_eq!(
        under.into_iter().collect::<Vec<_>>(),
        [
            (key(BLOCK), BLOCK_UNDER),
            (key(BLOCK_WORDS), BLOCK_UNDER),
            (key(ROUNDS), UNDER),
            (key(OPS), OPS_UNDER),
            (key(GCD), GCD_UNDER),
            (key(CRC32C), CRC32C_UNDER)
        ]
    );
    let mut lock = parse(&text).expect("it parses");
    for (p, u) in [
        (BLOCK, BLOCK_UNDER),
        (BLOCK_WORDS, BLOCK_UNDER),
        (ROUNDS, UNDER),
        (OPS, OPS_UNDER),
        (GCD, GCD_UNDER),
        (CRC32C, CRC32C_UNDER),
    ] {
        let Some(Entry::Bounded(general)) = lock.remove(&key(p)) else {
            panic!("{p}'s main is bounded");
        };
        assert!(u.within(general) && u != general, "{p}: {general:?}");
    }
}

/// The ratchet reads the general count only: a second column that is
/// new, or goes up, or is dropped, is no raise; the same lines with a
/// general count up are.
#[test]
fn the_ratchet_reads_the_general_count_only() {
    let text = committed();
    let (lock, under) = (
        parse(&text).expect("lock"),
        parse_under(&text).expect("under"),
    );
    let mut up = under.clone();
    for e in up.values_mut() {
        e.0[0] += 1_000_000;
    }
    for head in [render(&lock, &up), render(&lock, &Default::default())] {
        let head = parse(&head).expect("it parses");
        assert_eq!(raises(&lock, &head), [], "the second column moved");
        assert_eq!(judge(&raises(&lock, &head), ""), Vec::<String>::new());
    }
    // the column's word in the general count's place is no count
    let line = text
        .lines()
        .find(|l| !l.starts_with('#') && l.contains(" contract "))
        .expect("a line");
    let bad = line.replacen(" contract ", " ", 1);
    assert!(parse(&text.replace(line, &bad)).is_err(), "twelve counts");
    let short = line.rsplit_once(' ').expect("a count").0;
    assert!(
        parse(&text.replace(line, short)).is_err(),
        "five in the column"
    );
}

/// `recant cost` shows both counts of `rounds`' `main`, in the table and
/// in the JSON form; a lifted program with no stated count shows none.
#[test]
fn recant_cost_shows_both_counts() {
    let ir = Temp::with("kernels.ll", kernels_ir(0));
    let file = ir.path().to_str().expect("UTF-8 path");
    let r = recant(&["cost", file, "--lift", "kernels::chacha20::rounds"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    let general = "  main  data=841813590064 erased_bits=0 fanouts=549755813936 parks=0 memory=32 control=17179869185 io=0  aJ";
    assert!(r.out.contains(general), "{}", r.out);
    let under = "  main  under the entry contract: data=2008 erased_bits=0 fanouts=1328 parks=0 memory=32 control=41 io=0\n";
    assert!(r.out.contains(under), "{}", r.out);
    let r = recant(&[
        "cost",
        file,
        "--lift",
        "kernels::chacha20::rounds",
        "--json",
    ]);
    let json = "\"contract\":{\"data\":2008,\"erased_bits\":0,\"fanouts\":1328,\"parks\":0,\"memory\":32,\"control\":41,\"io\":0},\"contract_unbounded\":null}";
    assert!(r.out.contains(json), "{}", r.out);
    assert_eq!(
        r.out.matches("\"contract\":null").count(),
        0,
        "load and store moves are inlined into main"
    );
    let r = recant(&["cost", file, "--lift", "kernels::ops_loop", "--json"]);
    assert!(
        r.out.contains("\"contract\":null") && !r.out.contains("under"),
        "{}",
        r.out
    );
}

/// A worst case under the contract that is unbounded is reported with its
/// place and reason, as a general one is: here `fibonacci.rc`'s own
/// reason (recursion) stands in the contract's place, since no locked
/// program with a stated count has one.
#[test]
fn an_unbounded_contract_figure_shows_its_reason() {
    let file = "spec/lang/examples/fibonacci.rc";
    let mut c = native(file, &root().join(file))
        .expect("readable")
        .expect("it checks");
    assert_eq!(c.under_contract(None), None, "no stated count");
    let Some(Entry::Unbounded(why)) = c.entries().remove(&(file.to_string(), "main".to_string()))
    else {
        panic!("fibonacci's main is unbounded");
    };
    c.contract = Some(c.costs.main.clone());
    assert_eq!(c.under_contract(None), Some(Err(why)));
    assert_eq!(c.under_contract(Some(0)), None, "main only");
}

/// On `gcd`, `Plan::capped_joint` matches `GCD_UNDER`, and for every event
/// class `0..6`, both `Plan::heaviest` step events and `Plan::passes`
/// weighted by block events sum to `Plan::worst` (#470).
fn check_gcd_under_contract(c: &Costed) {
    assert_eq!(c.under_contract(None), Some(Ok(GCD_UNDER)));
}

#[test]
fn gcd_joint_plan_heaviest_and_passes_match_worst_single() {
    let l = recant_lift::lift(suite_ir(), "suite::arith::gcd").expect("gcd lifts");
    let gcd = Costed::lifted(GCD.to_string(), l);
    check_gcd_under_contract(&gcd);
}

#[test]
#[ignore = "tier2"]
fn tier2_gcd_joint_plan_heaviest_and_passes_match_worst() {
    let _budget = recant_meter_budgets::budget!();
    let mut entries = Vec::new();
    for (source, name, ir) in [
        ("crates/recant-lift-suite/src/lib.rs", "suite", suite_ir()),
        (
            "crates/recant-lift-kernels/src/lib.rs",
            "kernels",
            kernels_ir(0),
        ),
    ] {
        let Ok(gated) = recant_lift::gate(ir) else {
            continue;
        };
        let funcs = functions(ir, name);
        let lifted_items = recant_meter::par::each(&funcs, |f| {
            recant_lift::lift_gated(&gated, f)
                .ok()
                .map(|l| Costed::lifted(format!("{source}@{f}"), l))
        });
        entries.extend(lifted_items.into_iter().flatten());
    }
    let gcd = entries
        .iter()
        .find(|p| p.id == GCD)
        .expect("suite::arith::gcd is in lifted energy programs");
    check_gcd_under_contract(gcd);
}
