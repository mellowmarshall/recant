//! The structural backend check (#170) on the real programs: every compiled
//! program (each example procedure as `main`, each lifted function, loops,
//! recursion and spilling included) passes against the steps its backend
//! recorded, and its near misses are refused; the rule lemmas it relies on
//! are proved by Z3 (needs Z3, scripts/smt/setup.sh).

use crate::proofs::prove_all;
use crate::support::{Built, compiled_examples, compiled_lifted};
use recant_backend::rules::{Inst, Meaning, RULES, Rule, rule};
use recant_backend::{At, Step};
use recant_mir::ir::{BinOp, Expr, ShiftOp, UpdateOp, Value};
use recant_mir::wf;
use recant_smt::backend_rules::{lemma, lemma_with};
use recant_smt::backend_struct::{Report, check, check_steps};
use recant_smt::cert::{self, Certificate, Outcome};
use std::collections::BTreeSet;
use std::time::Instant;

/// Every compiled program.
fn all() -> Vec<Built> {
    let mut all = compiled_examples();
    all.extend(compiled_lifted());
    all
}

/// The check of `b` against `steps`.
fn checked(b: &Built, steps: &[Step]) -> Result<Report, String> {
    let c = wf::check(&b.module).expect("checked");
    check_steps(&c, &b.compiled, steps)
}

/// Every compiled program passes, and the canonical instances it relies
/// on.
fn lemmas() -> BTreeSet<Inst> {
    let mut out = BTreeSet::new();
    let (mut steps, mut insts) = (0, 0);
    let t = Instant::now();
    let all = all();
    for b in &all {
        let c = wf::check(&b.module).expect("checked");
        let r = check(&c, &b.compiled).unwrap_or_else(|e| panic!("{}: {e}", b.name));
        steps += r.steps;
        insts += r.insts;
        out.extend(r.lemmas);
    }
    println!(
        "structural: {} programs, {steps} steps, {insts} rule instances, {} lemmas of {} rules, {:.2} s",
        all.len(),
        out.len(),
        RULES.len(),
        t.elapsed().as_secs_f64()
    );
    out
}

#[test]
fn every_compiled_program_passes_the_structural_check() {
    let l = lemmas();
    let rules: BTreeSet<&str> = l.iter().map(|i| i.rule.as_str()).collect();
    assert!(rules.len() >= 15, "rules in use: {rules:?}");
}

/// The first program with a step holding an instance of rule `name`, and
/// where.
fn with_rule(all: &[Built], name: &str) -> (usize, usize, usize) {
    for (p, b) in all.iter().enumerate() {
        for (s, st) in b.compiled.steps.iter().enumerate() {
            if let Some(i) = st.insts.iter().position(|i| i.rule == name) {
                return (p, s, i);
            }
        }
    }
    panic!("no instance of {name}");
}

/// Near misses on real programs: a step that cites the wrong rule, a rule
/// not in the table, wrong operand registers, a wrong immediate, a step
/// dropped, a step that is not the backend's, and a step moved to another
/// statement. Each is refused.
#[test]
fn near_misses_of_the_steps_are_refused() {
    let all = all();
    let mut misses: Vec<(&str, usize, Vec<Step>)> = Vec::new();
    let mut edit = |what, name: &str, f: &dyn Fn(&mut Inst)| {
        let (p, s, i) = with_rule(&all, name);
        let mut steps = all[p].compiled.steps.clone();
        f(&mut steps[s].insts[i]);
        misses.push((what, p, steps));
    };
    edit("andx cited as orx", "andx", &|i| i.rule = "orx".into());
    edit("add cited as sub", "add", &|i| i.rule = "sub".into());
    edit("rotlv cited as rotrv", "rotlv", &|i| {
        i.rule = "rotrv".into()
    });
    edit("cswap operands a and p swapped", "cswap", &|i| {
        i.regs.swap(0, 2)
    });
    edit("a rule not in the table", "xor", &|i| {
        i.rule = "xor2".into()
    });
    edit("andx operands a and b swapped", "andx", &|i| {
        i.regs.swap(1, 2)
    });
    edit("sltux operands a and b swapped", "sltux", &|i| {
        i.regs.swap(1, 2)
    });
    edit("xor target and source swapped", "xor", &|i| {
        i.regs.swap(0, 1)
    });
    edit("mac with its first operand as its second", "mac", &|i| {
        i.regs[2] = i.regs[1]
    });
    edit("addi with another immediate", "addi", &|i| i.k ^= 1);
    edit("not with its temporary as its target", "not", &|i| {
        i.regs[0] = i.regs[2]
    });
    let (p, _, _) = with_rule(&all, "xor");
    let mut dropped = all[p].compiled.steps.clone();
    dropped.retain(|s| !matches!(s.at, At::Stmt(_)) || s.insts.is_empty());
    misses.push(("statement steps dropped", p, dropped));
    let mut moved = all[p].compiled.steps.clone();
    let k = moved
        .iter()
        .position(|s| s.at == At::Stmt(0))
        .expect("a statement");
    moved[k].at = At::Stmt(1000);
    misses.push(("a step at a statement that is not there", p, moved));
    for (what, p, steps) in &misses {
        let b = &all[*p];
        assert!(
            checked(b, &b.compiled.steps).is_ok(),
            "{}: the program's own steps",
            b.name
        );
        match checked(b, steps) {
            Ok(_) => panic!("{what} ({}): passed", b.name),
            Err(e) => println!("refused: {what} ({}): {e}", b.name),
        }
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn backend_rule_lemmas_are_proved() {
    let l = lemmas();
    let certs: Vec<Certificate> = l
        .iter()
        .map(|i| lemma(i).unwrap_or_else(|e| panic!("{e}")))
        .collect();
    let n = prove_all("backend-rule", &certs, &|_, _| String::new());
    assert_eq!(n, l.len());
}

/// A wrong rule is refuted by its lemma:
/// `ANDX` code with `ORX`'s meaning, `ADD` code with `SUB`'s, `rotlv` code
/// (a rotation by a register) with a right rotation, `not` code that
/// also changes a data word, four general rules (a free `k`) with a
/// wrong meaning: `xori`, `xorhi`, and a shift and a rotation the other
/// way (#252), and `exch` code (a free address, #252) at the word above
/// its address, or that also changes that word.
#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn wrong_backend_rules_are_refuted() {
    let r = |n: u32| recant_emu::isa::Reg::from_bits(n);
    let lt = |_| {
        Expr::Bin(
            BinOp::Or,
            Box::new(Expr::Val(Value(0))),
            Box::new(Expr::Val(Value(1))),
        )
    };
    let sub = |_| Expr::Val(Value(0));
    let cases = [
        (
            "andx",
            vec![r(1), r(2), r(3)],
            Meaning::Update(UpdateOp::Xor, lt),
        ),
        ("add", vec![r(1), r(2)], Meaning::Update(UpdateOp::Sub, sub)),
        (
            "rotlv",
            vec![r(1), r(2), r(3)],
            Meaning::Update(UpdateOp::Rotr, sub),
        ),
        ("cswap", vec![r(1), r(2), r(3)], Meaning::Swap),
    ];
    let z3 = crate::support::z3();
    let mut wrongs: Vec<(&str, Vec<_>, Rule)> = Vec::new();
    for (name, regs, meaning) in cases {
        let mut wrong = *rule(name).expect("in the table");
        wrong.meaning = meaning;
        wrongs.push((name, regs, wrong));
    }
    // `not` code that also flips data word 1 and puts every register back
    // (#170 review): only the lemma's data words see it
    let mut flips = *rule("not").expect("in the table");
    flips.code = &[
        "XORI {w}, 1",
        "EXCH {d}, [{w}]",
        "XORI {d}, 1",
        "EXCH {d}, [{w}]",
        "SLTUX {d}, {a}, {w}",
        "XORI {w}, 1",
    ];
    wrongs.push(("not", vec![r(1), r(2), r(3)], flips));
    // general rules (#237): `xori` code with an add, `xorhi` code with
    // `k` not shifted
    let mut xori = *rule("xori").expect("in the table");
    xori.meaning = Meaning::Update(UpdateOp::Add, |k| k);
    wrongs.push(("xori", vec![r(1)], xori));
    let mut xorhi = *rule("xorhi").expect("in the table");
    xorhi.meaning = Meaning::Update(UpdateOp::Xor, |k| k);
    wrongs.push(("xorhi", vec![r(1)], xorhi));
    // a free shift amount (#252): `sllx` code with a right shift, `rotl`
    // code with a right rotation
    let mut sllx = *rule("sllx").expect("in the table");
    sllx.meaning = Meaning::Shift(ShiftOp::Right);
    wrongs.push(("sllx", vec![r(1), r(2)], sllx));
    let mut rotl = *rule("rotl").expect("in the table");
    rotl.meaning = Meaning::Update(UpdateOp::Rotr, |k| k);
    wrongs.push(("rotl", vec![r(1)], rotl));
    // `exch` at a free address (#252): code that swaps with the word above
    // its address, and code that also changes that word
    let mut exch = *rule("exch").expect("in the table");
    exch.code = &["ADDI {a}, 1", "EXCH {d}, [{a}]", "ADDI {a}, -1"];
    wrongs.push(("exch", vec![r(1), r(2)], exch));
    exch.code = &[
        "EXCH {d}, [{a}]",
        "ADDI {a}, 1",
        "EXCH {d}, [{a}]",
        "XORI {d}, 1",
        "EXCH {d}, [{a}]",
        "ADDI {a}, -1",
    ];
    wrongs.push(("exch", vec![r(1), r(2)], exch));
    for (name, regs, wrong) in wrongs {
        let i = Inst::of(name, regs, 0);
        let c = lemma_with(&wrong, &i).expect("built");
        let v = cert::prove(&z3, &c).expect("decided");
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{}: {:?}",
            c.name,
            v.outcome
        );
        println!("refuted: {} with a wrong meaning or code", c.name);
    }
}

/// The renaming check (#214, `backend_rename`): every real instance's
/// words are its canonical instance's, renamed; and words with a wrong
/// register, a wrong constant or a wrong rule, a renaming of two registers
/// onto one, or one onto r0, are refused.
#[test]
fn the_renaming_check_passes_real_instances_and_refuses_near_misses() {
    use recant_smt::backend_rename::{canonical, renamed};
    use recant_smt::backend_rules::words;
    use std::collections::BTreeMap;
    let all = all();
    let mut seen = BTreeSet::new();
    for b in &all {
        for i in b.compiled.steps.iter().flat_map(|s| &s.insts) {
            if seen.insert(i.clone()) {
                let (c, pi) = canonical(i);
                let (cw, iw) = (words(&c).expect("words"), words(i).expect("words"));
                renamed(&cw, &iw, &pi).unwrap_or_else(|e| panic!("{i:?}: {e}"));
            }
        }
    }
    println!("renamed: {} distinct instances pass", seen.len());
    let r = recant_emu::isa::Reg::from_bits;
    let inst = |name: &'static str, regs: &[u32], k| {
        Inst::of(name, regs.iter().map(|n| r(*n)).collect(), k)
    };
    let refused = |what: &str, canon: &Inst, got: &Inst, pi: &[(u32, u32)]| {
        let pi: BTreeMap<u32, u32> = pi.iter().copied().collect();
        let (cw, gw) = (words(canon).expect("words"), words(got).expect("words"));
        match renamed(&cw, &gw, &pi) {
            Ok(()) => panic!("{what}: passed"),
            Err(e) => println!("refused: {what}: {e}"),
        }
    };
    let pi = [(0, 0), (1, 5), (2, 7), (3, 9)];
    // the right renaming passes
    let (c, got) = (inst("srlx", &[1, 2], 3), inst("srlx", &[5, 7], 3));
    let map: BTreeMap<u32, u32> = pi.iter().copied().collect();
    renamed(
        &words(&c).expect("words"),
        &words(&got).expect("words"),
        &map,
    )
    .expect("renamed");
    refused("a wrong register", &c, &inst("srlx", &[5, 9], 3), &pi);
    refused("a wrong constant", &c, &inst("srlx", &[5, 7], 4), &pi);
    let c3 = inst("xori", &[1], 3);
    refused("a wrong immediate", &c3, &inst("xori", &[5], 2), &pi);
    let ca = inst("andx", &[1, 2, 3], 0);
    refused("a wrong rule", &ca, &inst("orx", &[5, 7, 9], 0), &pi);
    let cx = inst("xor", &[1, 2], 0);
    refused(
        "two registers onto one",
        &cx,
        &inst("xor", &[5, 5], 0),
        &[(0, 0), (1, 5), (2, 5)],
    );
    refused(
        "a register onto r0",
        &cx,
        &inst("xor", &[5, 0], 0),
        &[(0, 0), (1, 5), (2, 0)],
    );
    refused(
        "r0 not kept",
        &cx,
        &inst("xor", &[5, 7], 0),
        &[(0, 3), (1, 5), (2, 7)],
    );
    let cr = inst("exch-guarded", &[1, 2, 3, 4], 16);
    refused(
        "more words",
        &cx,
        &inst("rotlv", &[5, 7, 9], 0),
        &[(0, 0), (1, 5), (2, 7)],
    );
    // r4 has no image under `pi`: the instance keeps r4 there, so only the
    // missing image refuses it
    let (cw, gw) = (
        words(&cr).expect("words"),
        words(&inst("exch-guarded", &[5, 7, 9, 4], 16)).expect("words"),
    );
    let e = renamed(&cw, &gw, &map).expect_err("a register not renamed: passed");
    assert!(
        e.contains("r4 is not renamed"),
        "a register not renamed: {e}"
    );
    println!("refused: a register not renamed: {e}");
}

/// The immediate check (#237, #252, `backend_consts`): `xori`, `xorhi`,
/// `addi`, the shifts and the rotations are general (one lemma for every
/// `k`), `exch` is not (its address is free in its lemma, but is no
/// field: #252); every real instance passes; and a wrong immediate or
/// amount, one out of the range, an `exch` address out of its lemma's
/// range, and a wrong rule are refused.
#[test]
fn the_immediate_check_passes_real_instances_and_refuses_near_misses() {
    use recant_smt::backend_consts::{filled, holes, instance};
    use recant_smt::backend_rename::canonical;
    use recant_smt::backend_rules::words;
    let r = recant_emu::isa::Reg::from_bits;
    let inst = |name: &'static str, regs: &[u32], k| {
        Inst::of(name, regs.iter().map(|n| r(*n)).collect(), k)
    };
    let general = |name: &'static str, regs: &[u32]| {
        let rl = rule(name).expect("in the table");
        holes(rl, &inst(name, regs, 0)).expect("read").is_some()
    };
    for (name, regs) in [
        ("xori", &[1][..]),
        ("xorhi", &[1]),
        ("addi", &[1]),
        ("sllx", &[1, 2]),
        ("srlx", &[1, 2]),
        ("rotl", &[1]),
        ("rotr", &[1]),
    ] {
        assert!(general(name, regs), "{name}: not general");
    }
    for (name, regs) in [("exch", &[1, 2][..]), ("andx", &[1, 2, 3])] {
        assert!(!general(name, regs), "{name}: general");
    }
    // `k` in a field the encoder reads as a number (a branch offset): not
    // general
    let mut off = *rule("xori").expect("in the table");
    off.code = &["BNZ {d}, {k}"];
    let got = holes(&off, &inst("xori", &[1], 0));
    assert_eq!(got, Ok(None), "a k in a branch offset: general");
    let mut seen = BTreeSet::new();
    for b in &all() {
        for i in b.compiled.steps.iter().flat_map(|s| &s.insts) {
            let (c, _) = canonical(i);
            if i.rule != "exch" && seen.insert(c.clone()) {
                let rl = rule(&i.rule).expect("in the table");
                instance(rl, &c).unwrap_or_else(|e| panic!("{c:?}: {e}"));
            }
        }
    }
    println!(
        "immediates: {} distinct canonical instances pass",
        seen.len()
    );
    // the range's ends pass: unsigned for `xori`, signed for `addi`
    for (name, regs, k) in [
        ("xori", &[1][..], 0xffff),
        ("xorhi", &[1], 0x8000),
        ("addi", &[1], -32768i32 as u32),
        ("sllx", &[1, 2], 31),
        ("rotr", &[1], 31),
    ] {
        let c = inst(name, regs, k);
        let got = instance(rule(name).expect("in the table"), &c);
        assert_eq!(got, Ok(inst(name, regs, 0)), "{name} k={k}");
    }
    let refused = |what: &str, got: Result<(), String>| match got {
        Ok(()) => panic!("{what}: passed"),
        Err(e) => println!("refused: {what}: {e}"),
    };
    let xori = rule("xori").expect("in the table");
    let hs = holes(xori, &inst("xori", &[1], 0))
        .expect("read")
        .expect("general");
    let (w0, w5) = (words(&inst("xori", &[1], 0)), words(&inst("xori", &[1], 5)));
    let (w0, w5) = (w0.expect("words"), w5.expect("words"));
    refused("a wrong immediate", filled(&w0, &w5, &hs, 6, false));
    // `ADDI` immediates 32768 and 65535 assemble, but are not
    // sign-extended 16-bit words
    for k in [32768, 65535] {
        let c = inst("addi", &[1], k);
        let got = instance(rule("addi").expect("in the table"), &c).map(|_| ());
        refused(&format!("addi k={k}, out of the range"), got);
    }
    let wx = words(&inst("xori", &[1], 0x8000)).expect("words");
    // `XORI`'s field 0x8000 is k 0x8000, not its sign extension
    refused(
        "xori k sign-extended",
        filled(&w0, &wx, &hs, 0xffff_8000, false),
    );
    // a shift amount (#252): a wrong one, and one past the 5-bit field
    let sllx = rule("sllx").expect("in the table");
    let hs = holes(sllx, &inst("sllx", &[1, 2], 0))
        .expect("read")
        .expect("general");
    let w0 = words(&inst("sllx", &[1, 2], 0)).expect("words");
    let w3 = words(&inst("sllx", &[1, 2], 3)).expect("words");
    refused("a wrong amount", filled(&w0, &w3, &hs, 4, false));
    refused("an amount past the field", filled(&w0, &w3, &hs, 35, false));
    let got = instance(sllx, &inst("sllx", &[1, 2], 32)).map(|_| ());
    refused("sllx k=32, out of the range", got);
    // `exch`'s address: 1 .. 2^31 - 1 (#252)
    let exch = rule("exch").expect("in the table");
    for k in [1, (1 << 31) - 2] {
        let got = instance(exch, &inst("exch", &[1, 2], k));
        assert_eq!(got, Ok(inst("exch", &[1, 2], 0)), "exch k={k}");
    }
    for k in [0, (1 << 31) - 1] {
        let got = instance(exch, &inst("exch", &[1, 2], k)).map(|_| ());
        refused(&format!("exch k={k}, out of the range"), got);
    }
    let (wa, wo) = (
        words(&inst("andx", &[1, 2, 3], 0)).expect("words"),
        words(&inst("orx", &[1, 2, 3], 0)).expect("words"),
    );
    refused("a wrong rule", filled(&wa, &wo, &[], 0, false));
}
