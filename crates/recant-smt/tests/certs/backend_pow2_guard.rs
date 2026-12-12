use crate::backend_memory_near::{changed, lines, module};
use crate::backend_memory_sim_near::{inst, parsed, restepped};
use crate::support::z3;
use recant_backend::regs::{DATA_WORDS, MAX_BASE};
use recant_backend::rules::{Inst, Meaning, Rule};
use recant_backend::{Compiled, compile_mem};
use recant_emu::isa::Reg;
use recant_mir::ir::MemOp;
use recant_mir::wf;
use recant_smt::backend_cert;
use recant_smt::backend_rules_mem::{lemma, lemma_with};
use recant_smt::backend_struct;
use recant_smt::cert::{Certificate, Outcome, Verdict, prove_in};
use recant_smt::cert_cache::Cache;
use recant_smt::sim_backend::{
    Fallbacks, backend, backend_back, backend_backward, backend_words, backward_fallbacks,
    fallbacks,
};
use recant_smt::solver;
use std::sync::atomic::{AtomicU64, Ordering};

const CRC32_TABLE: &str = include_str!("../../../recant-core-model/tests/programs/crc32_table.rc");

static COLD_ID: AtomicU64 = AtomicU64::new(0);

fn prove_cold(tag: &str, cert: &Certificate) -> Verdict {
    let id = COLD_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "recant-pow2-cold-{tag}-{}-{id}",
        std::process::id()
    ));
    let cache = Cache::at(&dir, &solver::pin());
    let res = prove_in(&z3(), &cache, cert, solver::ATTEMPT_RLIMIT);
    let _ = std::fs::remove_dir_all(&dir);
    let v = res.unwrap_or_else(|e| panic!("{tag} ({}): {e}", cert.name));
    assert!(
        v.rlimit > 0,
        "{tag} ({}): expected live cold Z3 run",
        cert.name
    );
    v
}

fn regs4(a: u32, b: u32, c: u32, d: u32) -> Vec<Reg> {
    vec![
        Reg::from_bits(a),
        Reg::from_bits(b),
        Reg::from_bits(c),
        Reg::from_bits(d),
    ]
}

fn pow2_inst(rule: &str, k: u32) -> Inst {
    Inst {
        rule: rule.into(),
        regs: regs4(1, 2, 3, 4),
        k,
    }
}

#[test]
fn pow2_guard_named_refusals_and_encoded_word_checks() {
    for rule_name in ["exch-pow2-guarded", "mxor-pow2-guarded"] {
        for bad_size in [0u32, 3, 5, 768, 32768] {
            let err = lemma(&pow2_inst(rule_name, bad_size)).expect_err("non-pow2 refused");
            assert!(
                err.contains("not a legal power of two"),
                "{rule_name} {bad_size}: {err}"
            );
        }
        let arity = Inst {
            rule: rule_name.into(),
            regs: vec![Reg::from_bits(1), Reg::from_bits(2), Reg::from_bits(3)],
            k: 4,
        };
        let err = lemma(&arity).expect_err("arity refused");
        assert!(err.contains("3 operands"), "{err}");

        for shared in [regs4(1, 2, 4, 4), regs4(1, 2, 2, 4), regs4(1, 2, 4, 1)] {
            let err = lemma(&Inst {
                rule: rule_name.into(),
                regs: shared,
                k: 4,
            })
            .expect_err("shared temp refused");
            assert!(err.contains("is shared"), "{err}");
        }
    }

    let wrong_acc = Rule {
        name: "exch-pow2-guarded",
        roles: &["d", "a", "t", "m"],
        meaning: Meaning::GuardedPow2(MemOp::Exch),
        code: &[
            "SRLX {t}, {a}, {k}\nNEG {t}\nORX {m}, {a}, {t}\nMXOR {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, {k}",
        ],
    };
    let err = lemma_with(&wrong_acc, &pow2_inst("exch-pow2-guarded", 4))
        .expect_err("wrong access opcode refused");
    assert!(err.contains("expected one guard trap site"), "{err}");

    let no_srlx = Rule {
        name: "exch-pow2-guarded",
        roles: &["d", "a", "t", "m"],
        meaning: Meaning::GuardedPow2(MemOp::Exch),
        code: &[
            "XORI {t}, 0\nNEG {t}\nORX {m}, {a}, {t}\nEXCH {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nXORI {t}, 0",
        ],
    };
    let err =
        lemma_with(&no_srlx, &pow2_inst("exch-pow2-guarded", 4)).expect_err("no ISrlx refused");
    assert!(err.contains("no ISrlx"), "{err}");

    let two_sites = Rule {
        name: "exch-pow2-guarded",
        roles: &["d", "a", "t", "m"],
        meaning: Meaning::GuardedPow2(MemOp::Exch),
        code: &[
            "SRLX {t}, {a}, {k}\nNEG {t}\nORX {m}, {a}, {t}\nEXCH {d}, [{m}]\nEXCH {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, {k}",
        ],
    };
    let err = lemma_with(&two_sites, &pow2_inst("exch-pow2-guarded", 4))
        .expect_err("two trap sites refused");
    assert!(err.contains("expected one guard trap site"), "{err}");

    let m = parsed("a b c\nprocedure main\n  a <=> m[b]");
    let c = wf::check(&m).expect("checked");
    let p4 = compile_mem(&c, 4).expect("compiles 4");
    let p8 = compile_mem(&c, 8).expect("compiles 8");
    let p3 = compile_mem(&c, 3).expect("compiles 3");

    let mismatch = Compiled {
        layout: p4.layout,
        ..p8
    };
    let err = backend_struct::check(&c, &mismatch).expect_err("k mismatch refused");
    assert!(err.contains("a guard against 8, not msize 4"), "{err}");

    let non_pow2_layout = Compiled {
        layout: p3.layout,
        ..p4.clone()
    };
    let err = backend_struct::check(&c, &non_pow2_layout).expect_err("non-pow2 layout refused");
    assert!(err.contains("a guard against 4, not msize 3"), "{err}");

    let mut big_mem = p4.clone();
    big_mem
        .program
        .machine
        .mem
        .resize(MAX_BASE as usize + DATA_WORDS + 1, 0);
    let err = backend_struct::check(&c, &big_mem).expect_err("oversized mem refused");
    assert!(err.contains("physical memory"), "{err}");

    let home_temp = restepped(
        &p4,
        0,
        vec![Inst {
            k: 4,
            ..inst("exch-pow2-guarded", &[1, 2, 3, 5])
        }],
    );
    let err = backend_struct::check(&c, &home_temp).expect_err("nonzero home temp refused");
    assert!(err.contains("is shared or not 0"), "{err}");

    let zero_home_temp = restepped(
        &p4,
        0,
        vec![
            inst("burn", &[3, 4]),
            Inst {
                k: 4,
                ..inst("exch-pow2-guarded", &[1, 2, 3, 5])
            },
        ],
    );
    let err = backend_struct::check(&c, &zero_home_temp).expect_err("zero home temp refused");
    assert!(err.contains("is a variable's home"), "{err}");

    let mut bad_word = p4.clone();
    let start_pc = *bad_word
        .program
        .labels
        .get("main_b0_s0")
        .expect("step label") as usize;
    bad_word.program.machine.prog[start_pc] ^= 1;
    let err = backend_struct::check(&c, &bad_word).expect_err("corrupted word refused");
    assert!(err.contains("not the instance's"), "{err}");

    let crc = parsed(CRC32_TABLE);
    let crc_c = wf::check(&crc).expect("crc checked");
    for msize in [1u32, 256, 512, 768, 1024] {
        let compiled = compile_mem(&crc_c, msize).expect("crc compiles");
        backend_struct::check(&crc_c, &compiled).unwrap_or_else(|e| panic!("crc {msize}: {e}"));
        for back in [false, true] {
            assert_eq!(
                fallbacks(&crc_c, &compiled, back).expect("fallbacks"),
                Fallbacks::default(),
                "crc {msize} back={back}"
            );
        }
        let bf = backward_fallbacks(&crc_c, &compiled).expect("backward fallbacks");
        assert_eq!(
            [bf.spans, bf.paths, bf.links, bf.transfers, bf.exchs],
            [0; 5],
            "crc {msize} backward fallbacks"
        );
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pow2_guard_all_15_sizes_prove_cold_z3() {
    for k in 0u32..=14 {
        let msize = 1u32 << k;
        for rule_name in ["exch-pow2-guarded", "mxor-pow2-guarded"] {
            let cert = lemma(&pow2_inst(rule_name, msize)).expect("lemma builds");
            let v = prove_cold(&format!("{rule_name}_{msize}"), &cert);
            assert_eq!(v.outcome, Outcome::Proved, "{rule_name} msize {msize}");
        }
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pow2_guard_rule_mutants_refuted_cold_z3() {
    let cases: Vec<(&str, MemOp, u32, &'static [&'static str])> = vec![
        (
            "exch_msize1_shift_plus1",
            MemOp::Exch,
            1,
            &[
                "SRLX {t}, {a}, 1\nNEG {t}\nORX {m}, {a}, {t}\nEXCH {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, 1",
            ],
        ),
        (
            "mxor_msize1_shift_plus1",
            MemOp::Xor,
            1,
            &[
                "SRLX {t}, {a}, 1\nNEG {t}\nORX {m}, {a}, {t}\nMXOR {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, 1",
            ],
        ),
        (
            "exch_msize4_shift_plus1",
            MemOp::Exch,
            4,
            &[
                "SRLX {t}, {a}, 3\nNEG {t}\nORX {m}, {a}, {t}\nEXCH {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, 3",
            ],
        ),
        (
            "mxor_msize4_shift_minus1",
            MemOp::Xor,
            4,
            &[
                "SRLX {t}, {a}, 1\nNEG {t}\nORX {m}, {a}, {t}\nMXOR {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, 1",
            ],
        ),
        (
            "exch_msize16384_shift_plus1",
            MemOp::Exch,
            16384,
            &[
                "SRLX {t}, {a}, 15\nNEG {t}\nORX {m}, {a}, {t}\nEXCH {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, 15",
            ],
        ),
        (
            "mxor_msize16384_shift_minus1",
            MemOp::Xor,
            16384,
            &[
                "SRLX {t}, {a}, 13\nNEG {t}\nORX {m}, {a}, {t}\nMXOR {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, 13",
            ],
        ),
        (
            "exch_andx_for_orx",
            MemOp::Exch,
            4,
            &[
                "SRLX {t}, {a}, {k}\nNEG {t}\nANDX {m}, {a}, {t}\nEXCH {d}, [{m}]\nANDX {m}, {a}, {t}\nNEG {t}\nSRLX {t}, {a}, {k}",
            ],
        ),
        (
            "mxor_xor_alias_for_orx",
            MemOp::Xor,
            4,
            &[
                "SRLX {t}, {a}, {k}\nNEG {t}\nXOR {m}, {a}\nXOR {m}, {t}\nMXOR {d}, [{m}]\nXOR {m}, {t}\nXOR {m}, {a}\nNEG {t}\nSRLX {t}, {a}, {k}",
            ],
        ),
        (
            "exch_omit_both_neg",
            MemOp::Exch,
            4,
            &[
                "SRLX {t}, {a}, {k}\nORX {m}, {a}, {t}\nEXCH {d}, [{m}]\nORX {m}, {a}, {t}\nSRLX {t}, {a}, {k}",
            ],
        ),
        (
            "mxor_omit_second_neg",
            MemOp::Xor,
            4,
            &[
                "SRLX {t}, {a}, {k}\nNEG {t}\nORX {m}, {a}, {t}\nMXOR {d}, [{m}]\nORX {m}, {a}, {t}\nSRLX {t}, {a}, {k}",
            ],
        ),
        (
            "exch_msize1_omit_trailing_orx",
            MemOp::Exch,
            1,
            &[
                "SRLX {t}, {a}, {k}\nNEG {t}\nORX {m}, {a}, {t}\nEXCH {d}, [{m}]\nNEG {t}\nSRLX {t}, {a}, {k}",
            ],
        ),
        (
            "mxor_msize1_omit_trailing_orx",
            MemOp::Xor,
            1,
            &[
                "SRLX {t}, {a}, {k}\nNEG {t}\nORX {m}, {a}, {t}\nMXOR {d}, [{m}]\nNEG {t}\nSRLX {t}, {a}, {k}",
            ],
        ),
        (
            "exch_msize4_omit_trailing_orx",
            MemOp::Exch,
            4,
            &[
                "SRLX {t}, {a}, {k}\nNEG {t}\nORX {m}, {a}, {t}\nEXCH {d}, [{m}]\nNEG {t}\nSRLX {t}, {a}, {k}",
            ],
        ),
        (
            "mxor_msize4_omit_trailing_srlx",
            MemOp::Xor,
            4,
            &[
                "SRLX {t}, {a}, {k}\nNEG {t}\nORX {m}, {a}, {t}\nMXOR {d}, [{m}]\nORX {m}, {a}, {t}\nNEG {t}",
            ],
        ),
    ];

    for (tag, op, msize, code) in cases {
        let rule_name = match op {
            MemOp::Exch => "exch-pow2-guarded",
            MemOp::Xor => "mxor-pow2-guarded",
        };
        let bad = Rule {
            name: rule_name,
            roles: &["d", "a", "t", "m"],
            meaning: Meaning::GuardedPow2(op),
            code,
        };
        let cert =
            lemma_with(&bad, &pow2_inst(rule_name, msize)).unwrap_or_else(|e| panic!("{tag}: {e}"));
        let v = prove_cold(tag, &cert);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{tag}: expected Refuted, got {:?}",
            v.outcome
        );
    }

    for (tag, rule_name, regs) in [
        ("exch_alias_da", "exch-pow2-guarded", regs4(1, 1, 4, 5)),
        ("mxor_alias_da", "mxor-pow2-guarded", regs4(1, 1, 4, 5)),
        ("exch_zero_t", "exch-pow2-guarded", regs4(1, 2, 0, 5)),
        ("exch_zero_m", "exch-pow2-guarded", regs4(1, 2, 4, 0)),
    ] {
        let cert = lemma(&Inst {
            rule: rule_name.into(),
            regs,
            k: 4,
        })
        .unwrap_or_else(|e| panic!("{tag}: {e}"));
        let v = prove_cold(tag, &cert);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{tag}: expected Refuted, got {:?}",
            v.outcome
        );
    }
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn pow2_guard_real_programs_and_corruptions_cold_z3() {
    let crc = parsed(CRC32_TABLE);
    let crc_c = wf::check(&crc).expect("crc checked");
    for msize in [1u32, 1024] {
        let p = compile_mem(&crc_c, msize).expect("crc compiles");
        for cert in [
            backend(&crc_c, &p, &format!("crc32_table msize {msize}")).expect("sim"),
            backend_back(&crc_c, &p, &format!("crc32_table msize {msize} back")).expect("back"),
            backend_backward(&crc_c, &p, &format!("crc32_table msize {msize}")).expect("backward"),
        ] {
            let v = prove_cold(&format!("crc_{msize}"), &cert);
            assert_eq!(v.outcome, Outcome::Proved, "{}", cert.name);
        }
    }

    let arr = module("array_reverse.rc");
    let arr_c = wf::check(&arr).expect("arr checked");
    for msize in [1u32, 4] {
        let p = compile_mem(&arr_c, msize).expect("arr compiles");
        for cert in [
            backend(&arr_c, &p, &format!("array_reverse msize {msize}")).expect("sim"),
            backend_back(&arr_c, &p, &format!("array_reverse msize {msize} back")).expect("back"),
            backend_backward(&arr_c, &p, &format!("array_reverse msize {msize}"))
                .expect("backward"),
        ] {
            let v = prove_cold(&format!("arr_{msize}"), &cert);
            assert_eq!(v.outcome, Outcome::Proved, "{}", cert.name);
        }
    }

    let pb = module("parked_bounds.rc");
    let pb_c = wf::check(&pb).expect("pb checked");
    let pb1 = compile_mem(&pb_c, 1).expect("pb1 compiles");
    let shifted = changed(&pb1, &|a| {
        a.replacen(
            "    SRLX r5, r2, 0\n",
            "    XORI r7, 0\n    SRLX r5, r2, 0\n",
            1,
        )
    });
    assert!(backend_struct::check(&pb_c, &shifted).is_err());
    for (tag, cert) in [
        (
            "pb1_shift_whole",
            backend_cert::backend(&pb_c, &shifted, "near: pb1 shifted stop site").expect("whole"),
        ),
        (
            "pb1_shift_sim",
            backend_words(&pb_c, &shifted, "near: pb1 shifted stop site").expect("sim"),
        ),
    ] {
        let v = prove_cold(tag, &cert);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{tag}: {:?}",
            v.outcome
        );
    }

    let ex1 = parsed("x a\nprocedure main\n  x <=> m[a]");
    let ex1_c = wf::check(&ex1).expect("ex1 checked");
    let ex1_p = compile_mem(&ex1_c, 1).expect("ex1 compiles");
    let exch_line = ex1_p
        .asm
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("EXCH r1, ["))
        .expect("EXCH")
        .to_string();
    let mxor_line = exch_line.replacen("EXCH ", "MXOR ", 1);
    let swapped = changed(&ex1_p, &|a| lines(a, &exch_line, &mxor_line));
    assert!(backend_struct::check(&ex1_c, &swapped).is_err());
    for (tag, cert) in [
        (
            "ex1_mxor_whole",
            backend_cert::backend(&ex1_c, &swapped, "near: ex1 mxor for exch").expect("whole"),
        ),
        (
            "ex1_mxor_sim",
            backend_words(&ex1_c, &swapped, "near: ex1 mxor for exch").expect("sim"),
        ),
    ] {
        let v = prove_cold(tag, &cert);
        assert!(
            matches!(v.outcome, Outcome::Refuted(_)),
            "{tag}: {:?}",
            v.outcome
        );
    }
}
