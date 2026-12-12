use crate::word_shifts::{cex_word, decide_cold};
use recant_ast::contracts::{Side, Subject, Words};
use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::cert::{Cex, Outcome};
use recant_smt::spec_cert::spec;
use recant_syntax::contracts;

fn subject(name: &str, src: &str) -> Subject {
    let parsed = contracts::parse(src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    let [contract] = &parsed.contracts[..] else {
        panic!("{name}: expected one contract");
    };
    parsed
        .subject(contract)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn replay_refutation_both_machines(sub: &Subject, fuel: Option<(u32, u32)>, cex: &Cex) {
    let names = &sub.program.vars;
    let words: Vec<u32> = (0..names.len())
        .map(|i| cex_word(cex, &format!("x{i}")))
        .collect();
    assert!(sub.zero.iter().all(|&i| words[i] == 0));
    let entry = Words {
        names,
        words: &words,
        mem: &[],
        arrays: &sub.arrays,
    };
    for clause in sub.clauses.iter().filter(|c| c.side == Side::Requires) {
        assert_eq!(clause.holds(&entry, &entry), Some(true), "{clause:?}");
    }
    let module = recant_mir::lower::lower(&sub.program).expect("R-MIR lowers");
    let checked = wf::check(&module).expect("R-MIR checked");
    let (f, b) = fuel.unwrap_or((64, 16));
    let rmir_end = run(&checked, Dir::Forward, f, b, &words).expect("R-MIR finishes");
    let compiled = recant_backend::compile(&checked).expect("PISA-T compiles");
    let pisa_fwd = compiled.run(compiled.load(&words, EmuDir::Forward), 10_000_000);
    assert_eq!(pisa_fwd, EmuOutcome::Done(rmir_end.clone()));
    let pisa_bwd = compiled.run(compiled.load(&rmir_end, EmuDir::Backward), 10_000_000);
    assert_eq!(pisa_bwd, EmuOutcome::Done(words.clone()));
    let exit = Words {
        names,
        words: &rmir_end,
        mem: &[],
        arrays: &sub.arrays,
    };
    assert!(
        sub.clauses
            .iter()
            .filter(|c| c.side == Side::Ensures)
            .any(|c| c.holds(&entry, &exit) != Some(true)),
        "counterexample must fail at least one ensures clause"
    );
}

fn perm_source(bits: u32, mode: &str) -> String {
    let n = 1u32 << bits;
    let body = match mode {
        "dynamic" => String::from(
            "  for b in 0..(N).next_power_of_two().ilog2() {\n\
               z ^= ((v >> (b as u32)) & 1) << ((N).next_power_of_two().ilog2() - 1 - (b as u32))\n\
             }\n",
        ),
        "fixed_expr" => (0..bits)
            .map(|b| format!("  z ^= ((v >> {b}) & 1) << ((N).ilog2() - {})\n", b + 1))
            .collect(),
        "literal" => (0..bits)
            .map(|b| format!("  z ^= ((v >> {b}) & 1) << {}\n", bits - 1 - b))
            .collect(),
        _ => panic!("unknown mode {mode}"),
    };
    let terms: Vec<String> = (0..bits)
        .map(|b| format!("(((i >> {b}) & 1) << {})", bits - 1 - b))
        .collect();
    format!(
        "edition \"2027\"\n\
         i: u32\n\
         j: u32\n\
         #[budget(erased_bits <= 0)]\n\
         fn perm<const N: u32>(v: &u32, z: &mut u32) {{\n\
           assert v < N\n\
         {body}\
         }}\n\
         #[budget(erased_bits <= 0)]\n\
         fn main()\n\
           requires i < {n}\n\
           ensures j == (old(j) ^ {})\n\
         {{\n\
           cant perm::<{n}>(&i, &mut j)\n\
         }}\n",
        terms.join(" ^ ")
    )
}

fn q15_source(claim_shift: u32) -> String {
    format!(
        "edition \"2027\"\n\
         acc: i32\n\
         scale: u32\n\
         y: i32\n\
         #[budget(erased_bits <= 0)]\n\
         fn main()\n\
           requires scale == 15\n\
           ensures y == old(y) + ((acc + 16384) >>$ {claim_shift})\n\
         {{\n\
           y += (acc + 16384) >>$ scale\n\
         }}\n"
    )
}

fn unpack_source(req_k: u32, claim_k: u32) -> String {
    format!(
        "edition \"2027\"\n\
         sample: word\n\
         k: u32\n\
         hi: word\n\
         lo: word\n\
         sgn: word\n\
         #[budget(erased_bits <= 0)]\n\
         fn main()\n\
           requires k == {req_k}\n\
           ensures hi == (old(hi) ^ (sample << {claim_k}))\n\
           ensures lo == (old(lo) ^ (sample >> {claim_k}))\n\
           ensures sgn == (old(sgn) ^ (sample >>$ {claim_k}))\n\
         {{\n\
           hi ^= sample << k\n\
           lo ^= sample >> k\n\
           sgn ^= sample >>$ k\n\
         }}\n"
    )
}

#[test]
fn spec_certificates_build_deterministically_and_refuse_division() {
    for (name, src, fuel) in [
        ("perm8_dyn", perm_source(3, "dynamic"), Some((64, 3))),
        ("perm8_expr", perm_source(3, "fixed_expr"), None),
        ("perm64_expr", perm_source(6, "fixed_expr"), None),
        ("q15", q15_source(15), None),
        ("unpack_max", unpack_source(u32::MAX, 32), None),
    ] {
        let sub = subject(name, &src);
        let a = spec(&sub, name, fuel, None).expect("builds");
        let b = spec(&sub, name, fuel, None).expect("builds again");
        assert_eq!(a.query, b.query, "{name}");
        assert!(a.query.starts_with("(set-logic QF_BV)"), "{name}");
    }

    let lit8 = spec(
        &subject("lit8", &perm_source(3, "literal")),
        "lit8",
        None,
        None,
    )
    .unwrap();
    let expr8 = spec(
        &subject("expr8", &perm_source(3, "fixed_expr")),
        "expr8",
        None,
        None,
    )
    .unwrap();
    assert!(
        expr8.query.len() <= lit8.query.len() + 256,
        "expr8 {} vs lit8 {}",
        expr8.query.len(),
        lit8.query.len()
    );

    let div_src = "edition \"2027\"\na: u32\nb: u32\ny: u32\nfn main()\n  requires b != 0\n  ensures y == old(y) + a\n{\n  y += a / b\n}\n";
    let div_sub = subject("div", div_src);
    let err = spec(&div_sub, "div", None, None).expect_err("division stays refused");
    assert!(
        err.to_string()
            .contains("the core.bend target does not support this word operator"),
        "{err}"
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn word_shift_bit_permutations_and_fixed_point_prove_cold_and_refute_with_replay() {
    for bits in [3, 6] {
        for mode in ["dynamic", "fixed_expr", "literal"] {
            let name = format!("perm{}_{mode}", 1u32 << bits);
            let fuel = (mode == "dynamic").then_some((64, bits));
            let sub = subject(&name, &perm_source(bits, mode));
            let cert = spec(&sub, &name, fuel, None).expect("cert builds");
            assert_eq!(decide_cold(&name, &cert), Outcome::Proved, "{name}");
        }
    }

    let q15_ok = subject("q15_ok", &q15_source(15));
    let q15_ok_cert = spec(&q15_ok, "q15_ok", None, None).expect("q15 ok builds");
    assert_eq!(decide_cold("q15_ok", &q15_ok_cert), Outcome::Proved);

    let q15_bad = subject("q15_bad", &q15_source(14));
    let q15_bad_cert = spec(&q15_bad, "q15_bad", None, None).expect("q15 bad builds");
    let Outcome::Refuted(cex) = decide_cold("q15_bad", &q15_bad_cert) else {
        panic!("q15_bad must be refuted");
    };
    replay_refutation_both_machines(&q15_bad, None, &cex);

    for (req_k, claim_k, expect_proved) in [
        (0, 0, true),
        (1, 1, true),
        (15, 15, true),
        (31, 31, true),
        (31, 30, false),
        (32, 32, true),
        (32, 0, false),
        (33, 32, true),
        (33, 1, false),
        (u32::MAX, 32, true),
        (u32::MAX, 31, false),
    ] {
        let name = format!("unpack_{req_k}_{claim_k}");
        let sub = subject(&name, &unpack_source(req_k, claim_k));
        let cert = spec(&sub, &name, None, None).expect("unpack cert builds");
        match (expect_proved, decide_cold(&name, &cert)) {
            (true, Outcome::Proved) => {}
            (false, Outcome::Refuted(cex)) => {
                replay_refutation_both_machines(&sub, None, &cex);
            }
            (_, other) => panic!("{name}: unexpected outcome {other:?}"),
        }
    }
}
