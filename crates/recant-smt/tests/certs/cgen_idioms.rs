use crate::support::z3;
use recant_mir::ir::Module;
use recant_mir::wf;
use recant_smt::cgen_cert::{self, CgenError, Outcome};

const CHACHA_QR: &str = include_str!("../../../../spec/lang/examples/chacha_quarter_round.rc");
const MEM_XOR: &str = include_str!("../../../../spec/lang/examples/memory/memory_xor.rc");
const CALL_MEM: &str = include_str!("../../../../spec/lang/examples/memory/call_memory.rc");
const SINGLE_MEM_XOR: &str = "x\nprocedure main\n  x ^= m[0]\n";
const ASSERT_BOUND_SRC: &str =
    "x y\nprocedure main\n  if 1 then skip else skip fi x < 3;\n  y += x\n";
const SIGNED_CSWAP_SRC: &str = "\
a b c h
procedure main
  h rotl= 1; h ^= a <$ b; if h & 1 then a <=> b else skip fi h & 1;
  h rotl= 1; h ^= b <$ c; if h & 1 then b <=> c else skip fi h & 1
";

fn lower_src(src: &str) -> Module {
    let parsed = recant_syntax::parse_checked(src).expect("parses");
    recant_mir::lower::lower(&parsed).expect("lowers")
}

#[test]
fn cgen_alias_mem_scoping_shadowing_restrict_and_decls_fail_closed() {
    let mem_m = lower_src(MEM_XOR);
    let mem_c = wf::check(&mem_m).expect("wf");
    let mem_src = recant_cgen::emit(&mem_m, 4).expect("emit");

    let escaped_alias = mem_src.replacen(
        "uint32_t *restrict m = rc_m;",
        "{ uint32_t *restrict m = rc_m; }",
        1,
    );
    assert_ne!(escaped_alias, mem_src);
    assert!(matches!(
        cgen_cert::certificate(&mem_c, &escaped_alias, 4, "alias-scope-escape"),
        Err(CgenError::Unsupported(_))
    ));

    let escaped_alias_dyn_outer = mem_src.replacen(
        "uint32_t *restrict m = rc_m;",
        "const uint32_t m[4] = { 0u, 0u, 0u, 0u }; { uint32_t *restrict m = rc_m; }",
        1,
    );
    assert_ne!(escaped_alias_dyn_outer, mem_src);
    assert!(matches!(
        cgen_cert::certificate(
            &mem_c,
            &escaped_alias_dyn_outer,
            4,
            "alias-escape-dyn-outer"
        ),
        Err(CgenError::Unsupported(_))
    ));

    let write_const_shadow = mem_src.replacen(
        "v[1] ^= m[rc_a];",
        "{ const uint32_t m[4] = { 0u, 0u, 0u, 0u }; m[0] = v[1]; } v[1] ^= m[rc_a];",
        1,
    );
    assert!(matches!(
        cgen_cert::certificate(&mem_c, &write_const_shadow, 4, "write-shadowed-const-array"),
        Err(CgenError::Malformed(_))
    ));

    let write_non_mem = mem_src.replacen(
        "v[1] ^= m[rc_a];",
        "{ const uint32_t arr[2] = { 0u, 0u }; arr[0] = 1u; } v[1] ^= m[rc_a];",
        1,
    );
    assert!(matches!(
        cgen_cert::certificate(&mem_c, &write_non_mem, 4, "write-non-mem-array"),
        Err(CgenError::Malformed(_))
    ));

    let restrict_mix_direct = mem_src.replacen("v[1] ^= m[rc_a];", "v[1] ^= rc_m[rc_a];", 1);
    assert!(matches!(
        cgen_cert::certificate(&mem_c, &restrict_mix_direct, 4, "restrict-mix-rc-m"),
        Err(CgenError::Unsupported(_))
    ));

    let cm_m = lower_src(CALL_MEM);
    let cm_c = wf::check(&cm_m).expect("wf");
    let cm_src = recant_cgen::emit(&cm_m, 4).expect("emit");
    let restrict_callee = cm_src.replacen(
        "static RC_UNUSED void rc_main_f(uint32_t *restrict v)\n{\n    (void)v;",
        "static RC_UNUSED void rc_main_f(uint32_t *restrict v)\n{\n    (void)v;\n    uint32_t *restrict m = rc_m;",
        1,
    );
    assert_ne!(restrict_callee, cm_src);
    assert!(matches!(
        cgen_cert::certificate(&cm_c, &restrict_callee, 4, "restrict-caller-callee-mem"),
        Err(CgenError::Unsupported(_))
    ));

    let chacha = lower_src(CHACHA_QR);
    let c_chacha = wf::check(&chacha).expect("wf");
    let base = recant_cgen::emit(&chacha, 0).expect("emit");

    for (tag, bad) in [
        (
            "shadow-v-alias",
            base.replacen(
                "v[0] += v[1];",
                "{ uint32_t *restrict v = rc_m; } v[0] += v[1];",
                1,
            ),
        ),
        (
            "shadow-v-array",
            base.replacen(
                "v[0] += v[1];",
                "{ const uint32_t v[4] = { 0u, 0u, 0u, 0u }; } v[0] += v[1];",
                1,
            ),
        ),
        (
            "shadow-rc-m",
            base.replacen("v[0] += v[1];", "{ uint32_t rc_m = 0u; } v[0] += v[1];", 1),
        ),
        (
            "self-init-ub",
            base.replacen(
                "v[0] += v[1];",
                "uint32_t rc_x = v[1]; { uint32_t rc_x = rc_x; v[0] += rc_x; }",
                1,
            ),
        ),
        (
            "dup-same-scope",
            base.replacen(
                "v[0] += v[1];",
                "uint32_t rc_x = 0u; uint32_t rc_x = 1u; v[0] += v[1];",
                1,
            ),
        ),
    ] {
        assert_ne!(bad, base, "{tag}");
        assert!(
            matches!(
                cgen_cert::certificate(&c_chacha, &bad, 0, tag),
                Err(CgenError::Malformed(_))
            ),
            "{tag}: expected Malformed"
        );
    }

    let range_signed = base.replacen(
        "v[0] += v[1];",
        "const int32_t rc_s = (int32_t)v[0]; RC_RANGE(rc_s, 1u, 0u); v[0] += v[1];",
        1,
    );
    assert!(matches!(
        cgen_cert::certificate(&c_chacha, &range_signed, 0, "range-signed-local"),
        Err(CgenError::Unsupported(_))
    ));

    let range_long = base.replacen("v[0] += v[1];", "RC_RANGE(v[0], 0L, 2u); v[0] += v[1];", 1);
    assert!(matches!(
        cgen_cert::certificate(&c_chacha, &range_long, 0, "range-long-suffix"),
        Err(CgenError::Unsupported(_))
    ));

    let oct_msize = mem_src.replacen(
        "#define RC_MSIZE ((size_t)4)",
        "#define RC_MSIZE ((size_t)010)",
        1,
    );
    assert!(matches!(
        cgen_cert::certificate(&mem_c, &oct_msize, 10, "octal-msize-is-8-not-10"),
        Err(CgenError::Malformed(_))
    ));
    let bad_oct_msize = mem_src.replacen(
        "#define RC_MSIZE ((size_t)4)",
        "#define RC_MSIZE ((size_t)08)",
        1,
    );
    assert!(matches!(
        cgen_cert::certificate(&mem_c, &bad_oct_msize, 8, "invalid-octal-msize"),
        Err(CgenError::Unsupported(_))
    ));
}

#[test]
#[ignore = "needs Z3: scripts/smt/setup.sh"]
fn cgen_r4_idioms_prove_and_refute_exploits_in_z3() {
    let solver = z3();

    let sc_m = lower_src(SIGNED_CSWAP_SRC);
    let sc_c = wf::check(&sc_m).expect("wf");
    let sc_src = recant_cgen::emit(&sc_m, 0).expect("emit");
    assert!(sc_src.contains("const int32_t rc_a = (int32_t)"));
    assert_eq!(
        cgen_cert::verify(&solver, &sc_c, &sc_src, 0, "signed-cswap-run").expect("decided"),
        Outcome::Proved
    );

    let chacha = lower_src(CHACHA_QR);
    let c_chacha = wf::check(&chacha).expect("wf");
    let base = recant_cgen::emit(&chacha, 0).expect("emit");
    let sb_mut_ok = base.replacen(
        "v[0] += v[1];",
        "uint32_t rc_d = 0u; if (v[1] < 3u) { rc_d = v[2]; } v[0] += rc_d; v[0] -= (v[1] < 3u ? v[2] : 0u); v[0] += v[1];",
        1,
    );
    assert_ne!(sb_mut_ok, base);
    assert_eq!(
        cgen_cert::verify(&solver, &c_chacha, &sb_mut_ok, 0, "single-branch-mut-ok")
            .expect("decided"),
        Outcome::Proved
    );
    let sb_mut_bad = base.replacen(
        "v[0] += v[1];",
        "uint32_t rc_d = 1u; if (v[1] < 3u) { rc_d = v[2]; } v[0] += rc_d; v[0] -= (v[1] < 3u ? v[2] : 0u); v[0] += v[1];",
        1,
    );
    assert!(matches!(
        cgen_cert::verify(&solver, &c_chacha, &sb_mut_bad, 0, "single-branch-mut-bad")
            .expect("decided"),
        Outcome::Refuted(_)
    ));

    let bound_m = lower_src(ASSERT_BOUND_SRC);
    let bound_c = wf::check(&bound_m).expect("wf");
    let bound_src = recant_cgen::emit(&bound_m, 0).expect("emit");
    let local_range_ok = bound_src.replacen(
        "RC_ASSERT(((uint32_t)(v[0] < 3u)) != 0u);",
        "uint32_t rc_l = v[0]; RC_ASSERT(((uint32_t)(rc_l < 3u)) != 0u); RC_RANGE(rc_l, 0u, 2u);",
        1,
    );
    assert_ne!(local_range_ok, bound_src);
    assert_eq!(
        cgen_cert::verify(&solver, &bound_c, &local_range_ok, 0, "local-range-ok")
            .expect("decided"),
        Outcome::Proved
    );
    let local_range_ub = bound_src.replacen(
        "RC_ASSERT(((uint32_t)(v[0] < 3u)) != 0u);",
        "uint32_t rc_l = v[0]; RC_RANGE(rc_l, 0u, 2u);",
        1,
    );
    assert!(matches!(
        cgen_cert::verify(&solver, &bound_c, &local_range_ub, 0, "local-range-ub")
            .expect("decided"),
        Outcome::Refuted(_)
    ));

    let sm_m = lower_src(SINGLE_MEM_XOR);
    let sm_c = wf::check(&sm_m).expect("wf");
    let sm_src = recant_cgen::emit(&sm_m, 4).expect("emit");
    let escaped_m_outer = sm_src
        .replacen(
            "uint32_t *restrict m = rc_m;",
            "const uint32_t m[4] = { 0u, 0u, 0u, 0u }; { uint32_t *restrict m = rc_m; }",
            1,
        )
        .replacen("v[0] ^= m[rc_a];", "v[0] ^= m[0];", 1);
    assert_ne!(escaped_m_outer, sm_src);
    assert!(matches!(
        cgen_cert::verify(
            &solver,
            &sm_c,
            &escaped_m_outer,
            4,
            "escaped-m-reads-outer-array"
        )
        .expect("decided"),
        Outcome::Refuted(_)
    ));

    let mem_m = lower_src(MEM_XOR);
    let mem_c = wf::check(&mem_m).expect("wf");
    let mem_src = recant_cgen::emit(&mem_m, 4).expect("emit");
    for (tag, bad) in [
        (
            "shadowed-const-m-read",
            mem_src.replacen(
                "v[1] ^= m[rc_a];",
                "{ const uint32_t m[4] = { 0u, 0u, 0u, 0u }; v[1] ^= m[0]; }",
                1,
            ),
        ),
        (
            "mem-u64-trunc-oob-read",
            mem_src.replacen(
                "v[1] ^= m[rc_a];",
                "const uint32_t rc_oob = m[4294967296ULL]; v[1] ^= m[rc_a];",
                1,
            ),
        ),
        (
            "mem-i64-neg-oob-read",
            mem_src.replacen(
                "v[1] ^= m[rc_a];",
                "const uint32_t rc_oob = m[-4294967296LL]; v[1] ^= m[rc_a];",
                1,
            ),
        ),
        (
            "mem-u64-trunc-oob-write",
            mem_src.replacen(
                "v[1] ^= m[rc_a];",
                "m[4294967296ULL] = m[0]; v[1] ^= m[rc_a];",
                1,
            ),
        ),
        (
            "mem-i32-neg-oob-read",
            mem_src.replacen(
                "v[1] ^= m[rc_a];",
                "const uint32_t rc_oob = m[(int32_t)-2]; v[1] ^= m[rc_a];",
                1,
            ),
        ),
    ] {
        assert_ne!(bad, mem_src, "{tag}");
        let o = cgen_cert::verify(&solver, &mem_c, &bad, 4, tag).expect("decided");
        assert!(
            matches!(o, Outcome::Refuted(_)),
            "{tag}: expected Refuted, got {o:?}"
        );
    }

    for (tag, bad) in [
        (
            "var-compound-i64-overflow",
            base.replacen(
                "v[0] += v[1];",
                "v[0] += 9223372036854775807LL; v[0] += 1u; v[0] += v[1];",
                1,
            ),
        ),
        (
            "local-compound-i64-overflow",
            base.replacen(
                "v[0] += v[1];",
                "uint32_t rc_k = v[0]; rc_k += 9223372036854775807LL; v[0] += v[1];",
                1,
            ),
        ),
    ] {
        assert_ne!(bad, base, "{tag}");
        let o = cgen_cert::verify(&solver, &c_chacha, &bad, 0, tag).expect("decided");
        assert!(
            matches!(o, Outcome::Refuted(_)),
            "{tag}: expected Refuted, got {o:?}"
        );
    }
}
