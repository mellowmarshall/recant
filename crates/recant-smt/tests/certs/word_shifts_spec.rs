use crate::word_shifts::{cex_word, decide_cold};
use recant_ast::contracts::{Side, Subject, Words};
use recant_backend::exec::Outcome as EmuOutcome;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::interp::run;
use recant_mir::ir::Dir;
use recant_mir::wf;
use recant_smt::cert::{Cex, Outcome};
use recant_smt::core_terms::{Bin, Exp, Op};
use recant_smt::core_word;
use recant_smt::smtlib::{Script, Sort, app, eq, lit, not};
use recant_smt::solver::{self, Z3};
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

fn replay_refutation_stop(
    sub: &Subject,
    fuel: Option<(u32, u32)>,
    cex: &Cex,
    expected_stop: &str,
) -> Vec<u32> {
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
    let stop = run(&checked, Dir::Forward, f, b, &words).expect_err("R-MIR must stop");
    assert_eq!(stop.name(), expected_stop);
    if expected_stop == "SAssert" {
        let compiled = recant_backend::compile(&checked).expect("PISA-T compiles");
        let pisa_fwd = compiled.run(compiled.load(&words, EmuDir::Forward), 10_000_000);
        assert!(
            !matches!(pisa_fwd, EmuOutcome::Done(_)),
            "PISA-T must also stop on SAssert: {pisa_fwd:?}"
        );
    }
    words
}

fn crc8_source(round_trip: bool, bad_ensures: bool) -> String {
    let (ensures, calls) = if bad_ensures {
        (
            "ensures crc_reg == (old(crc_reg) ^ in_byte)",
            "  cant crc8_smbus_byte(&mut crc_reg, &in_byte)\n",
        )
    } else if round_trip {
        (
            "ensures crc_reg == old(crc_reg)",
            "  cant crc8_smbus_byte(&mut crc_reg, &in_byte)\n  recant crc8_smbus_byte(&mut crc_reg, &in_byte)\n",
        )
    } else {
        (
            "ensures crc_reg <= 255",
            "  cant crc8_smbus_byte(&mut crc_reg, &in_byte)\n",
        )
    };
    format!(
        "edition \"2027\"\n\
         crc_reg: u8\n\
         in_byte: u8\n\
         #[budget(erased_bits <= 0)]\n\
         fn crc8_smbus_byte(crc: &mut u8, byte: &u8) {{\n\
           crc ^= byte\n\
           for i in 0..8 {{\n\
             local next: u8 = 0 {{\n\
               next ^= ((crc << 1) & 0xFF) ^ ((0 - ((crc >> 7) & 1)) & 0x07)\n\
               crc <=> next\n\
               next ^= ((crc ^ ((0 - (crc & 1)) & 0x07)) >> 1) | ((crc & 1) << 7)\n\
             }} delocal next = 0\n\
           }}\n\
         }}\n\
         #[budget(erased_bits <= 0)]\n\
         fn main()\n\
           requires crc_reg <= 255 && in_byte <= 255\n\
           {ensures}\n\
         {{\n\
         {calls}\
         }}\n"
    )
}

#[test]
fn dynamic_loop_queries_are_fuel_invariant_and_iterative_at_high_fuel() {
    let lit8 = spec(
        &subject("lit8", &perm_source(3, "literal")),
        "lit8",
        None,
        None,
    )
    .expect("lit8");
    let lit64 = spec(
        &subject("lit64", &perm_source(6, "literal")),
        "lit64",
        None,
        None,
    )
    .expect("lit64");

    let sub8 = subject("perm8_dyn", &perm_source(3, "dynamic"));
    let p8_64 = spec(&sub8, "perm8_dyn", Some((64, 64)), None).expect("perm8 fuel 64");
    let p8_512 = spec(&sub8, "perm8_dyn", Some((512, 512)), None).expect("perm8 fuel 512");
    let p8_8192 = spec(&sub8, "perm8_dyn", Some((8192, 8192)), None).expect("perm8 fuel 8192");
    assert_eq!(p8_64.query, p8_512.query);
    assert_eq!(p8_64.query, p8_8192.query);
    assert!(
        p8_8192.query.len() <= lit8.query.len() + 512,
        "perm8_dyn {} vs lit8 {}",
        p8_8192.query.len(),
        lit8.query.len()
    );

    let sub64 = subject("perm64_dyn", &perm_source(6, "dynamic"));
    let p64_16 = spec(&sub64, "perm64_dyn", Some((16, 16)), None).expect("perm64 fuel 16");
    for fuel in [64u32, 256, 512, 8192] {
        let cert = spec(&sub64, "perm64_dyn", Some((fuel, fuel)), None).expect("perm64");
        assert_eq!(p64_16.query, cert.query, "perm64 fuel {fuel}");
    }
    assert!(
        p64_16.query.len() <= lit64.query.len() + 512,
        "perm64_dyn {} vs lit64 {}",
        p64_16.query.len(),
        lit64.query.len()
    );

    let crc_sub = subject("crc8_rt", &crc8_source(true, false));
    let crc_16 = spec(&crc_sub, "crc8_rt", Some((16, 16)), None).expect("crc8 fuel 16");
    let crc_64 = spec(&crc_sub, "crc8_rt", Some((64, 64)), None).expect("crc8 fuel 64");
    let crc_256 = spec(&crc_sub, "crc8_rt", Some((256, 256)), None).expect("crc8 fuel 256");
    assert_eq!(crc_16.query, crc_64.query);
    assert_eq!(crc_16.query, crc_256.query);
    assert!(
        crc_256.query.len() < 150_000,
        "crc8_rt query should stay compact: {} bytes",
        crc_256.query.len()
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn folded_loops_prove_at_high_fuel_and_refute_soundness_controls() {
    let sub8 = subject("perm8_dyn_8192", &perm_source(3, "dynamic"));
    let cert8 = spec(&sub8, "perm8_dyn_8192", Some((8192, 8192)), None).expect("builds");
    assert_eq!(decide_cold("perm8_dyn_8192", &cert8), Outcome::Proved);

    let sub64 = subject("perm64_dyn_8192", &perm_source(6, "dynamic"));
    let cert64 = spec(&sub64, "perm64_dyn_8192", Some((8192, 8192)), None).expect("builds");
    assert_eq!(decide_cold("perm64_dyn_8192", &cert64), Outcome::Proved);

    let cert64_low = spec(&sub64, "perm64_dyn_fuel4", Some((4, 4)), None).expect("builds");
    let Outcome::Refuted(cex) = decide_cold("perm64_dyn_fuel4", &cert64_low) else {
        panic!("perm64_dyn at fuel 4 must be refuted via SFuel");
    };
    replay_refutation_stop(&sub64, Some((4, 4)), &cex, "SFuel");

    let bad_perm64_src = perm_source(6, "dynamic").replacen(
        "ensures j == (old(j) ^ ",
        "ensures j == (old(j) ^ 1 ^ ",
        1,
    );
    let bad_perm64 = subject("perm64_dyn_bad", &bad_perm64_src);
    let bad_perm64_cert =
        spec(&bad_perm64, "perm64_dyn_bad", Some((64, 64)), None).expect("builds");
    let Outcome::Refuted(cex) = decide_cold("perm64_dyn_bad", &bad_perm64_cert) else {
        panic!("wrong perm64_dyn postcondition must be refuted");
    };
    replay_refutation_both_machines(&bad_perm64, Some((64, 64)), &cex);

    let crc_one = subject("crc8_one", &crc8_source(false, false));
    let crc_one_cert = spec(&crc_one, "crc8_one", Some((256, 256)), None).expect("builds");
    assert_eq!(decide_cold("crc8_one", &crc_one_cert), Outcome::Proved);

    let crc_rt = subject("crc8_rt", &crc8_source(true, false));
    let crc_rt_cert = spec(&crc_rt, "crc8_rt", Some((256, 256)), None).expect("builds");
    assert_eq!(decide_cold("crc8_rt", &crc_rt_cert), Outcome::Proved);

    let crc_bad = subject("crc8_bad", &crc8_source(false, true));
    let crc_bad_cert = spec(&crc_bad, "crc8_bad", Some((256, 256)), None).expect("builds");
    let Outcome::Refuted(cex) = decide_cold("crc8_bad", &crc_bad_cert) else {
        panic!("wrong crc8 postcondition must be refuted");
    };
    replay_refutation_both_machines(&crc_bad, Some((256, 256)), &cex);

    let delocal_fail_src = "edition \"2027\"\n\
        x: u32\n\
        y: u32\n\
        #[budget(erased_bits <= 0)]\n\
        fn main()\n\
          requires x < 64\n\
          ensures y == old(y)\n\
        {\n\
          for b in 0..6 {\n\
            local tmp: u32 = 0 {\n\
              if (b as u32) == 4 && x == 42 {\n\
                tmp += 1\n\
              } fi (b as u32) == 4 && x == 42\n\
            } delocal tmp = 0\n\
          }\n\
        }\n";
    let delocal_sub = subject("delocal_iter5", delocal_fail_src);
    let delocal_cert = spec(&delocal_sub, "delocal_iter5", Some((64, 64)), None).expect("builds");
    let Outcome::Refuted(cex) = decide_cold("delocal_iter5", &delocal_cert) else {
        panic!("failing delocal on iteration 5 of 6 must be refuted");
    };
    let words = replay_refutation_stop(&delocal_sub, Some((64, 64)), &cex, "SAssert");
    let x_idx = delocal_sub
        .program
        .vars
        .iter()
        .position(|v| v.text == "x")
        .expect("x");
    assert_eq!(words[x_idx], 42);

    let sym_loop = |bound: u32, claim: &str| {
        format!(
            "edition \"2027\"\n\
             n: u32\n\
             acc: u32\n\
             #[budget(erased_bits <= 0)]\n\
             fn main()\n\
               requires n <= {bound}\n\
               {claim}\n\
             {{\n\
               local k: u32 = 0 {{\n\
                 for i in 0..n {{\n\
                   k += 1\n\
                   acc += 1\n\
                 }}\n\
                 k -= n\n\
               }} delocal k = 0\n\
             }}\n"
        )
    };

    let sym_ok = subject("sym_n4", &sym_loop(4, "ensures acc == old(acc) + n"));
    let sym_ok_cert = spec(&sym_ok, "sym_n4", Some((6, 6)), None).expect("builds");
    assert_eq!(decide_cold("sym_n4", &sym_ok_cert), Outcome::Proved);

    let sym_fuel = subject("sym_n8", &sym_loop(8, "ensures acc == old(acc) + n"));
    let sym_fuel_cert = spec(&sym_fuel, "sym_n8", Some((6, 6)), None).expect("builds");
    let Outcome::Refuted(cex) = decide_cold("sym_n8", &sym_fuel_cert) else {
        panic!("symbolic n <= 8 at fuel 6 must be refuted via SFuel");
    };
    replay_refutation_stop(&sym_fuel, Some((6, 6)), &cex, "SFuel");

    let sym_wrong = subject("sym_wrong", &sym_loop(4, "ensures acc == old(acc)"));
    let sym_wrong_cert = spec(&sym_wrong, "sym_wrong", Some((6, 6)), None).expect("builds");
    let Outcome::Refuted(cex) = decide_cold("sym_wrong", &sym_wrong_cert) else {
        panic!("wrong postcondition after symbolic loop must be refuted");
    };
    replay_refutation_both_machines(&sym_wrong, Some((6, 6)), &cex);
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

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn folded_concrete_shifts_and_rotations_equal_z3_bitvector_ops() {
    let z3 = Z3::from_env().expect("Z3");
    let mut s = Script::new();
    let x = s.declare("x", Sort::Bv(32));
    let store = vec![x.clone()];
    let mut checks = Vec::new();

    for count in [0u32, 1, 2, 15, 30, 31, 32, 33, 63, u32::MAX] {
        let c = lit(32, u64::from(count));
        for (bin, smt_op) in [
            (Bin::Shl, "bvshl"),
            (Bin::Shr, "bvlshr"),
            (Bin::Sar, "bvashr"),
        ] {
            let folded = core_word::eval(
                &Exp::Bin(bin, Box::new(Exp::Var(0)), Box::new(Exp::Lit(count))),
                &store,
            )
            .expect("evals");
            let exact = app(smt_op, &[&x, &c]);
            checks.push((format!("{smt_op} {count}"), folded, exact));
        }
    }

    for count in [0u32, 1, 7, 16, 31, 32, 33, u32::MAX] {
        let c = lit(32, u64::from(count));
        let r = count & 31;
        for (op, rot_op) in [(Op::Rotl, "rotate_left"), (Op::Rotr, "rotate_right")] {
            let folded = core_word::apply(op, &x, &c);
            let exact = format!("((_ {rot_op} {r}) {x})");
            checks.push((format!("{rot_op} {count}"), folded, exact));
        }
    }

    let mut q = s.text().to_string();
    for (_, folded, exact) in &checks {
        q.push_str(&format!(
            "(push 1)\n(assert {})\n(check-sat)\n(pop 1)\n",
            not(&eq(folded, exact))
        ));
    }
    let ans = z3.run_for(&q, solver::LONG_RLIMIT).expect("Z3 runs");
    let lines: Vec<&str> = ans.stdout.lines().collect();
    assert_eq!(lines.len(), checks.len(), "{}", ans.stdout);
    for ((label, folded, exact), status) in checks.iter().zip(lines) {
        assert_eq!(status, "unsat", "{label}: folded={folded} vs exact={exact}");
    }
}
