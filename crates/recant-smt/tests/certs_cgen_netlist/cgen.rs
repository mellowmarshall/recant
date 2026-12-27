#[path = "cgen_idioms.rs"]
mod idioms;

use crate::support::z3;
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::wf;
use recant_smt::cert::{self, Claim};
use recant_smt::cgen_cert::{self, CgenError, Outcome};
use recant_smt::model::Val;

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const EXPRESSIONS: &str = include_str!("../../../../spec/lang/examples/expressions.rc");
const LINEAR_LAYER: &str = include_str!("../../../../spec/lang/examples/linear_layer.rc");
const CALL_SWAP: &str = include_str!("../../../../spec/lang/examples/call_swap.rc");
const SHIFT_ROTATE: &str = include_str!("../../../../spec/lang/examples/shift_rotate.rc");
const SUM_LOOP: &str = include_str!("../../../../spec/lang/examples/sum_loop.rc");
const FIBONACCI: &str = include_str!("../../../../spec/lang/examples/fibonacci.rc");
const CLAMP_IF: &str = include_str!("../../../../spec/lang/examples/scoped/clamp_if.rc");
const NESTED_LOCALS: &str = include_str!("../../../../spec/lang/examples/scoped/nested_locals.rc");
const FIR_ARRAY: &str = include_str!("../../../../spec/lang/examples/scoped/fir_array.rc");
const CRC32_BYTE: &str = include_str!("../../../../spec/lang/examples/scoped/crc32_byte.rc");
const MEM_XOR: &str = include_str!("../../../../spec/lang/examples/memory/memory_xor.rc");
const CALL_MEM: &str = include_str!("../../../../spec/lang/examples/memory/call_memory.rc");
const BURN: &str = include_str!("../../../../spec/lang/examples/memory/burn.rc");
const PARK_WAKE: &str = include_str!("../../../../spec/lang/examples/memory/park_wake.rc");
const ASSERT_BOUND_SRC: &str =
    "x y\nprocedure main\n  if 1 then skip else skip fi x < 3;\n  y += x\n";
const CSWAP_RUN_SRC: &str = "\
a b c h
procedure main
  h rotl= 1; h ^= a < b; if h & 1 then a <=> b else skip fi h & 1;
  h rotl= 1; h ^= b < c; if h & 1 then b <=> c else skip fi h & 1
";

fn lower_src(src: &str) -> Module {
    let parsed = recant_syntax::parse_checked(src).expect("parses");
    recant_mir::lower::lower(&parsed).expect("lowers")
}

fn balanced_parens(s: &str) -> bool {
    let mut depth = 0i64;
    for line in s.lines() {
        if line.trim_start().starts_with(';') {
            continue;
        }
        for ch in line.chars() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth < 0 {
                        return false;
                    }
                }
                _ => {}
            }
        }
    }
    depth == 0
}

fn read_words(cex: &[(String, Val)], prefix: &str, n: usize) -> Vec<u32> {
    (0..n)
        .map(|i| {
            let key = format!("{prefix}{i}");
            let (_, val) = cex.iter().find(|(k, _)| k == &key).expect("input in cex");
            match val {
                Val::Bv(v) => *v as u32,
                other => panic!("expected Bv for {key}, got {other:?}"),
            }
        })
        .collect()
}

#[test]
fn cgen_certificates_generate_balanced_qf_bv_and_qf_abv_queries() {
    let cases = [
        ("chacha_qr", CHACHA_QR, 0u32, false),
        ("expressions", EXPRESSIONS, 0, false),
        ("linear_layer", LINEAR_LAYER, 0, false),
        ("call_swap", CALL_SWAP, 0, false),
        ("shift_rotate", SHIFT_ROTATE, 0, false),
        ("clamp_if", CLAMP_IF, 0, false),
        ("nested_locals", NESTED_LOCALS, 0, false),
        ("memory_xor", MEM_XOR, 4, true),
        ("call_memory", CALL_MEM, 4, true),
        ("burn", BURN, 0, false),
        ("park_wake", PARK_WAKE, 0, false),
        ("fir_array", FIR_ARRAY, 8, true),
        ("crc32_byte", CRC32_BYTE, 4, true),
        ("cswap_run", CSWAP_RUN_SRC, 0, false),
    ];
    for (name, src, msize, needs_abv) in cases {
        let m = lower_src(src);
        let c = wf::check(&m).expect("wf");
        let c_src = recant_cgen::emit(&m, msize).expect("cgen emits");
        let cert = cgen_cert::certificate(&c, &c_src, msize, name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(cert.claim, Claim::Cgen, "{name}");
        assert_eq!(cert.query.matches("(check-sat)\n").count(), 2, "{name}");
        assert_eq!(cert.query.matches("(reset)\n").count(), 1, "{name}");
        assert!(balanced_parens(&cert.query), "{name}: unbalanced parens");
        if needs_abv {
            assert!(cert.query.starts_with("(set-logic QF_ABV)\n"), "{name}");
        } else {
            assert!(cert.query.starts_with("(set-logic QF_BV)\n"), "{name}");
        }
        assert_eq!(
            cert.inputs.len(),
            m.vars.len() * 2,
            "{name}: fwd+bwd inputs"
        );
    }
}

#[test]
fn cgen_soundly_returns_unsupported_outside_modeled_fragment() {
    for (name, src) in [("sum_loop", SUM_LOOP), ("fibonacci", FIBONACCI)] {
        let m = lower_src(src);
        let c = wf::check(&m).expect("wf");
        let c_src = recant_cgen::emit(&m, 0).expect("cgen emits");
        let err = cgen_cert::certificate(&c, &c_src, 0, name).expect_err("must refuse");
        assert!(
            matches!(err, CgenError::Unsupported(_)),
            "{name}: expected Unsupported, got {err:?}"
        );
    }

    let m = lower_src(CHACHA_QR);
    let c = wf::check(&m).expect("wf");
    let base_c = recant_cgen::emit(&m, 0).expect("cgen emits");
    let unsupported_cases = [
        (
            "unknown-helper",
            base_c.replacen("v[0] += v[1];", "v[0] += unknown_fn(v[1]);", 1),
        ),
        (
            "while-loop",
            base_c.replacen("v[0] += v[1];", "while (v[0] != 0u) { v[0] -= 1u; }", 1),
        ),
        (
            "io-call",
            base_c.replacen("v[0] += v[1];", "v[0] = rc_in_word();", 1),
        ),
        (
            "altered-runtime",
            base_c.replacen("k &= 31u;", "k &= 15u;", 1),
        ),
        (
            "injected-if0",
            base_c.replacen("v[0] += v[1];", "#if 0\nv[0] += v[1];\n#endif", 1),
        ),
        (
            "injected-define",
            base_c.replacen("v[0] += v[1];", "#define RC_ASSERT(c) ((void)0)\nv[0] += v[1];", 1),
        ),
        (
            "duplicate-fn",
            base_c.replacen(
                "static int rc_usage(",
                "static RC_UNUSED void rc_main_f(uint32_t *restrict v) { (void)v; }\nstatic int rc_usage(",
                1,
            ),
        ),
        (
            "bad-octal",
            base_c.replacen("v[0] += v[1];", "v[0] += 08u; v[0] += v[1];", 1),
        ),
        (
            "long-suffix",
            base_c.replacen("v[0] += v[1];", "v[0] += (uint32_t)1L; v[0] += v[1];", 1),
        ),
    ];
    for (tag, mutated) in unsupported_cases {
        assert_ne!(mutated, base_c, "{tag}: replacement must fire");
        assert!(
            matches!(
                cgen_cert::certificate(&c, &mutated, 0, tag),
                Err(CgenError::Unsupported(_))
            ),
            "{tag}: expected Unsupported"
        );
    }

    let mem_enabled_on_pure = base_c.replacen("#define RC_MEMORY 0", "#define RC_MEMORY 1", 1);
    assert!(matches!(
        cgen_cert::certificate(&c, &mem_enabled_on_pure, 0, "rc-mem-1-on-pure"),
        Err(CgenError::Malformed(_))
    ));

    let mem_m = lower_src(MEM_XOR);
    let mem_c = wf::check(&mem_m).expect("wf");
    let mem_src = recant_cgen::emit(&mem_m, 4).expect("cgen emits");
    let mem_disabled = mem_src.replacen("#define RC_MEMORY 1", "#define RC_MEMORY 0", 1);
    assert!(matches!(
        cgen_cert::certificate(&mem_c, &mem_disabled, 4, "rc-mem-0-on-mem"),
        Err(CgenError::Malformed(_))
    ));
    let msize_wrong = mem_src.replacen(
        "#define RC_MSIZE ((size_t)4)",
        "#define RC_MSIZE ((size_t)99)",
        1,
    );
    assert!(matches!(
        cgen_cert::certificate(&mem_c, &msize_wrong, 4, "rc-msize-mismatch"),
        Err(CgenError::Malformed(_))
    ));

    let cs_m = lower_src(CALL_SWAP);
    let cs_c = wf::check(&cs_m).expect("wf");
    let cs_src = recant_cgen::emit(&cs_m, 0).expect("cgen emits");
    let leak_local = cs_src
        .replacen("rc_p0_f(v);", "const uint32_t outer_x = v[0]; rc_p0_f(v);", 1)
        .replacen(
            "static RC_INLINE void rc_p0_f(uint32_t *restrict v)\n{\n    (void)v;",
            "static RC_INLINE void rc_p0_f(uint32_t *restrict v)\n{\n    (void)v;\n    const uint32_t leaked = outer_x;",
            1,
        );
    assert_ne!(leak_local, cs_src);
    assert!(matches!(
        cgen_cert::certificate(&cs_c, &leak_local, 0, "callee-reads-caller-local"),
        Err(CgenError::Unsupported(_))
    ));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn cgen_proves_real_kernels_forward_and_inverse_in_z3() {
    let solver = z3();
    let cases = [
        ("chacha_qr", CHACHA_QR, 0u32),
        ("expressions", EXPRESSIONS, 0),
        ("linear_layer", LINEAR_LAYER, 0),
        ("call_swap", CALL_SWAP, 0),
        ("shift_rotate", SHIFT_ROTATE, 0),
        ("clamp_if", CLAMP_IF, 0),
        ("nested_locals", NESTED_LOCALS, 0),
        ("memory_xor", MEM_XOR, 4),
        ("call_memory", CALL_MEM, 4),
        ("burn", BURN, 0),
        ("park_wake", PARK_WAKE, 0),
        ("fir_array", FIR_ARRAY, 8),
        ("crc32_byte", CRC32_BYTE, 4),
        ("cswap_run", CSWAP_RUN_SRC, 0),
    ];
    for (name, src, msize) in cases {
        let m = lower_src(src);
        let c = wf::check(&m).expect("wf");
        let outcome = cgen_cert::verify_emitted(&solver, &c, msize, name)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(outcome, Outcome::Proved, "{name}: expected Proved");
    }

    for (name, src) in [("sum_loop", SUM_LOOP), ("fibonacci", FIBONACCI)] {
        let m = lower_src(src);
        let c = wf::check(&m).expect("wf");
        let outcome = cgen_cert::verify_emitted(&solver, &c, 0, name).expect("no hard error");
        assert!(
            matches!(outcome, Outcome::Unsupported(_)),
            "{name}: expected Outcome::Unsupported, got {outcome:?}"
        );
    }

    let chacha = lower_src(CHACHA_QR);
    let c_chacha = wf::check(&chacha).expect("wf");
    let emitted = recant_cgen::emit(&chacha, 0).expect("emit");
    let valid_literals = emitted.replacen(
        "v[0] += v[1];",
        "const uint64_t rc_u64 = 1ULL << 40; const uint32_t rc_oct = 010u; const int64_t rc_i64 = 2147483648 + 2147483648; v[0] += (uint32_t)(rc_oct - 8u) + (uint32_t)((rc_u64 == 0ULL) ? 1u : 0u) + (uint32_t)((rc_i64 == 0) ? 1u : 0u); v[0] += v[1];",
        1,
    );
    assert_eq!(
        cgen_cert::verify(&solver, &c_chacha, &valid_literals, 0, "c99-literal-types")
            .expect("decided"),
        Outcome::Proved
    );
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn cgen_corrupted_c99_mutants_are_refuted_by_z3() {
    let solver = z3();

    let chacha = lower_src(CHACHA_QR);
    let c_chacha = wf::check(&chacha).expect("wf");
    let emitted = recant_cgen::emit(&chacha, 0).expect("emit");

    let bad_fwd = emitted.replacen("v[0] += v[1];", "v[0] ^= v[1];", 1);
    let Outcome::Refuted(cex_fwd) =
        cgen_cert::verify(&solver, &c_chacha, &bad_fwd, 0, "chacha-bad-fwd").expect("decided")
    else {
        panic!("expected Refuted for corrupted forward op");
    };
    let f_in = read_words(&cex_fwd, "f", chacha.vars.len());
    assert!(run(&c_chacha, Dir::Forward, 4, 0, &f_in).is_ok());

    let bad_bwd = emitted.replacen("rc_rotr(v[3], 16u)", "rc_rotr(v[3], 15u)", 1);
    let Outcome::Refuted(cex_bwd) =
        cgen_cert::verify(&solver, &c_chacha, &bad_bwd, 0, "chacha-bad-bwd").expect("decided")
    else {
        panic!("expected Refuted for corrupted inverse op");
    };
    let b_in = read_words(&cex_bwd, "b", chacha.vars.len());
    assert!(run(&c_chacha, Dir::Backward, 4, 0, &b_in).is_ok());

    let ub_mutants = [
        (
            "raw-shift-u64-trunc",
            emitted.replacen(
                "v[0] += v[1];",
                "const uint32_t rc_ub = v[0] << 4294967297ULL; v[0] += v[1];",
                1,
            ),
        ),
        (
            "raw-shift-symbolic",
            emitted.replacen(
                "v[0] += v[1];",
                "const uint32_t rc_ub = v[0] << v[1]; v[0] += v[1];",
                1,
            ),
        ),
        (
            "signed-add-overflow",
            emitted.replacen(
                "v[0] += v[1];",
                "const int32_t rc_ov = (int32_t)v[0] + (int32_t)v[1]; v[0] += v[1];",
                1,
            ),
        ),
        (
            "signed-neg-min",
            emitted.replacen(
                "v[0] += v[1];",
                "const int32_t rc_ov = -(-2147483647 - 1); v[0] += v[1];",
                1,
            ),
        ),
        (
            "octal-is-not-decimal",
            emitted.replacen("v[0] += v[1];", "v[0] += (010u - 10u); v[0] += v[1];", 1),
        ),
    ];
    for (tag, bad) in ub_mutants {
        assert_ne!(bad, emitted, "{tag}");
        let o = cgen_cert::verify(&solver, &c_chacha, &bad, 0, tag).expect("decided");
        assert!(
            matches!(o, Outcome::Refuted(_)),
            "{tag}: expected Refuted, got {o:?}"
        );
    }

    let bound_m = lower_src(ASSERT_BOUND_SRC);
    let bound_c = wf::check(&bound_m).expect("wf");
    let bound_src = recant_cgen::emit(&bound_m, 0).expect("emit");
    let range_ub = bound_src.replacen(
        "RC_ASSERT(((uint32_t)(v[0] < 3u)) != 0u);",
        "RC_RANGE(v[0], 0u, 2u);",
        1,
    );
    assert_ne!(range_ub, bound_src, "assert pattern must match");
    let o_range =
        cgen_cert::verify(&solver, &bound_c, &range_ub, 0, "rc-range-ub-exploit").expect("decided");
    assert!(
        matches!(o_range, Outcome::Refuted(_)),
        "expected Refuted when RC_ASSERT is replaced by RC_RANGE UB hint, got {o_range:?}"
    );

    let mem_mod = lower_src(MEM_XOR);
    let c_mem = wf::check(&mem_mod).expect("wf");
    let mem_c = recant_cgen::emit(&mem_mod, 4).expect("emit");
    for (tag, bad_mem) in [
        (
            "mem-xor-bad-op",
            mem_c.replacen("v[1] ^= m[rc_a];", "v[1] += m[rc_a];", 1),
        ),
        (
            "mem-dead-oob-read",
            mem_c.replacen(
                "v[1] ^= m[rc_a];",
                "const uint32_t rc_oob = m[999999u]; v[1] ^= m[rc_a];",
                1,
            ),
        ),
        (
            "mem-noop-oob-write",
            mem_c.replacen(
                "v[1] ^= m[rc_a];",
                "m[999999u] = m[999999u]; v[1] ^= m[rc_a];",
                1,
            ),
        ),
    ] {
        assert_ne!(bad_mem, mem_c, "{tag}");
        let o_mem = cgen_cert::verify(&solver, &c_mem, &bad_mem, 4, tag).expect("decided");
        assert!(
            matches!(o_mem, Outcome::Refuted(_)),
            "{tag}: expected Refuted, got {o_mem:?}"
        );
    }

    let fir = lower_src(FIR_ARRAY);
    let c_fir = wf::check(&fir).expect("wf");
    let fir_c = recant_cgen::emit(&fir, 8).expect("emit");
    let bad_fir = fir_c.replacen("v[0] += ", "v[0] -= ", 1);
    assert_ne!(bad_fir, fir_c);
    let cert_fir = cgen_cert::certificate_dir(&c_fir, &bad_fir, 8, Dir::Forward, "fir-bad-loop")
        .expect("cert builds");
    let v_fir = cert::prove(&solver, &cert_fir).expect("decided");
    assert!(
        matches!(v_fir.outcome, cert::Outcome::Refuted(_)),
        "expected Refuted for corrupted counted-loop op, got {:?}",
        v_fir.outcome
    );
}

#[test]
fn restrict_covers_writes_and_calls_before_the_declaration_in_its_block() {
    let m = lower_src(CALL_MEM);
    let c = wf::check(&m).unwrap();
    let src = recant_cgen::emit(&m, 4).unwrap();
    let insert = |stmts: &str| {
        let head = "rc_main_f(uint32_t *restrict v)\n{\n    (void)v;";
        let changed = src.replacen(head, &format!("{head}\n    {stmts}"), 1);
        assert_ne!(changed, src);
        changed
    };
    for before in [
        "rc_m[0] = v[0];",
        "{ rc_m[0] = v[0]; }",
        "v[0] ^= rc_m[0];",
        "rc_p0_f(v);",
    ] {
        let bad = insert(&format!(
            "{{ {before} uint32_t *restrict a = rc_m; a[0] = v[1]; }}"
        ));
        assert!(
            matches!(
                cgen_cert::certificate(&c, &bad, 4, "pre-declaration"),
                Err(CgenError::Unsupported(why)) if why.contains("restrict")
            ),
            "{before}"
        );
    }
    let separate = insert("rc_m[0] = v[0]; { uint32_t *restrict a = rc_m; a[0] = v[1]; }");
    cgen_cert::certificate(&c, &separate, 4, "separate blocks").unwrap();
    let early = insert("{ a[0] = v[1]; uint32_t *restrict a = rc_m; }");
    assert!(matches!(
        cgen_cert::certificate(&c, &early, 4, "before scope"),
        Err(CgenError::Unsupported(why)) if why.contains("non-memory pointer")
    ));
}
