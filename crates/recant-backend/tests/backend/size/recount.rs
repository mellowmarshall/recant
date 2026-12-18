use super::{dense_fill, fill, module, program, sizes, whole};
use recant_backend::regs::{MAX_FRAME, MAX_RESIDENT, MAX_VARS};
use recant_backend::size::{Sizes, Whole};
use recant_backend::{Error, compile};
use recant_meter::{Unit, measure};
use recant_mir::ir::Module;
use recant_mir::wf;

fn vars_decl(n: usize) -> String {
    (0..n)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn deep_expr(depth: usize) -> String {
    (0..depth).fold("v1".to_string(), |e, k| {
        format!("(({e} + v2) * (v3 + {k}))")
    })
}

fn check_recount_step(
    base: &Sizes,
    next: &Module,
    proc: Option<usize>,
    label: &str,
) -> (Sizes, u64, u64) {
    let chk = wf::check(next).expect("checked");
    let want = whole(next).expect("compiles");
    let (rec, rec_w) = measure(|| base.recount(&chk, proc).expect("recount"));
    let (full, full_w) = measure(|| Sizes::of(&chk).expect("of"));
    assert_eq!(rec.len(), want, "{label}: recount matches compile");
    assert_eq!(full.len(), want, "{label}: of matches compile");
    (rec, rec_w.get(Unit::Compile), full_w.get(Unit::Compile))
}

#[test]
fn whole_slots_recount_matches_compile_and_skips_untouched_procs() {
    let reads: Vec<String> = (1..20).map(|i| format!("v{i}")).collect();
    let hot = format!(
        "call p;\n  call q;\n  v0 += (v1 + v2) * (v3 + v4);\n  from v20 == 0 do v20 += 1; v0 ^= {} loop skip until v20 == 4",
        reads.join(" ^ ")
    );
    let big_q = fill(300);
    let m0 = program(27, "v0 += v1", &big_q, &hot);
    let m1 = program(27, &format!("v0 += {}", deep_expr(12)), &big_q, &hot);
    let m2 = program(27, &format!("v0 += {}", deep_expr(4)), &big_q, &hot);

    let s0 = sizes(&m0);
    assert_eq!(s0.local(&m1, Some(0)).unwrap_err(), Whole::Slots);
    let (s1, w1, full1) = check_recount_step(&s0, &m1, Some(0), "slots up");
    assert!(
        w1 < full1,
        "slots up should skip untouched q: {w1} vs {full1}"
    );

    assert_eq!(s1.local(&m2, Some(0)).unwrap_err(), Whole::Slots);
    let (s2, w2, full2) = check_recount_step(&s1, &m2, Some(0), "slots down");
    assert!(
        w2 < full2,
        "slots down should skip untouched q: {w2} vs {full2}"
    );
    assert_eq!(s2.local(&m2, Some(0)).expect("idempotent").len(), s2.len());

    // Leaf `main` spilled (`vars = 27` and `vars = 20`) with temp_slots up and down
    for nvars in [27usize, 20usize] {
        let leaf = |body: &str| {
            module(&format!(
                "{}\nprocedure main\n  if v2 == 0 then skip else skip fi v2 == 0;\n  {body}\n",
                vars_decl(nvars)
            ))
        };
        let base_body = format!("v0 += {}", deep_expr(8));
        let deeper_body = format!("v0 += {}", deep_expr(14));
        let a = leaf(&base_body);
        let b = leaf(&deeper_body);
        let sa = sizes(&a);
        assert!(
            compile(&wf::check(&a).unwrap())
                .unwrap()
                .layout
                .is_spilled()
        );
        assert_eq!(sa.local(&b, None).unwrap_err(), Whole::Slots);
        let (sb, _, _) = check_recount_step(&sa, &b, None, &format!("leaf {nvars} up"));
        assert_eq!(sb.local(&a, None).unwrap_err(), Whole::Slots);
        let _ = check_recount_step(&sb, &a, None, &format!("leaf {nvars} down"));
    }

    // Calling `main` with `vars = 20` (`vars <= MAX_RESIDENT`, `stack_start == temp_slots`)
    let call20 = |p_body: &str| {
        module(&format!(
            "{}\nprocedure p\n  {p_body}\nprocedure q\n  {big_q}\nprocedure main\n  call p;\n  call q\n",
            vars_decl(20)
        ))
    };
    let c0 = call20(&format!("v0 += {}", deep_expr(10)));
    let c1 = call20(&format!("v0 += {}", deep_expr(14)));
    let c2 = call20("v0 += v1");
    let sc0 = sizes(&c0);
    assert!(
        compile(&wf::check(&c0).unwrap())
            .unwrap()
            .layout
            .is_spilled()
    );
    assert_eq!(sc0.local(&c1, Some(0)).unwrap_err(), Whole::Slots);
    let (sc1, wc1, fullc1) = check_recount_step(&sc0, &c1, Some(0), "call20 slots up");
    assert!(
        wc1 < fullc1,
        "call20 should skip untouched q: {wc1} vs {fullc1}"
    );
    assert_eq!(sc1.local(&c2, Some(0)).unwrap_err(), Whole::Spill);
    let (sc2, _, _) = check_recount_step(&sc1, &c2, Some(0), "call20 spill -> regs");
    assert!(
        !compile(&wf::check(&c2).unwrap())
            .unwrap()
            .layout
            .is_spilled()
    );
    assert_eq!(
        sc2.local(&c2, Some(0)).expect("regs local").len(),
        sc2.len()
    );
}

#[test]
fn whole_slots_frame_overflow_falls_back_to_max_resident_and_recovers() {
    let mut stmts = Vec::with_capacity(6 * 40);
    for _ in 0..6 {
        for i in 0..40 {
            stmts.push(format!("v{i} += v{} ^ v{}", (i + 1) % 40, (i + 7) % 40));
        }
    }
    let bump: Vec<String> = (0..17).map(|i| format!("v{i} += 1")).collect();
    let body = format!(
        "{};\n  {};\n  {}",
        stmts.join(";\n  "),
        bump.join("; "),
        bump.join("; ")
    );
    let mut left = "v0".to_string();
    for step in 0..12 {
        left = format!("(({left} ^ v1) + ((v2 & v4) ^ {step}))");
    }
    let deep = format!("v3 ^= ({left} + (v17 & v18))");

    let probe_m = module(&format!("{}\nprocedure main\n  {body}\n", vars_decl(40)));
    let probe_c = compile(&wf::check(&probe_m).unwrap()).unwrap();
    let k = probe_c.layout.resident_vars();
    let base_slots = probe_c.layout.temp_slots();
    assert!(
        k < MAX_RESIDENT,
        "expected narrow k < MAX_RESIDENT, got {k}"
    );

    let deep_probe = module(&format!(
        "{}\nprocedure main\n  {body};\n  {deep}\n",
        vars_decl(40)
    ));
    let deep_c = compile(&wf::check(&deep_probe).unwrap()).unwrap();
    let deep_k = deep_c.layout.resident_vars();
    let deep_slots = deep_c.layout.temp_slots();
    assert!(deep_k < MAX_RESIDENT && deep_slots > base_slots);
    // Choose N so m_narrow fits at narrow k, while adding `deep` pushes
    // frame() one word past MAX_FRAME at deep_k and falls back to MAX_RESIDENT.
    let n = MAX_FRAME as usize + deep_k - deep_slots as usize + 1;
    assert!(n <= MAX_VARS);

    let extra: Vec<String> = (40..n).map(|i| format!("x{i}")).collect();
    let decl = format!("{} {}", vars_decl(40), extra.join(" "));
    let m_narrow = module(&format!("{decl}\nprocedure main\n  {body}\n"));
    let m_overflow = module(&format!("{decl}\nprocedure main\n  {body};\n  {deep}\n"));

    let c_narrow = compile(&wf::check(&m_narrow).unwrap()).unwrap();
    let c_overflow = compile(&wf::check(&m_overflow).unwrap()).unwrap();
    assert_eq!(c_narrow.layout.resident_vars(), k);
    assert_eq!(c_overflow.layout.resident_vars(), MAX_RESIDENT);

    let s_narrow = sizes(&m_narrow);
    let s_overflow = s_narrow
        .recount(&wf::check(&m_overflow).unwrap(), None)
        .expect("recount falls back to MAX_RESIDENT");
    assert_eq!(s_overflow.len(), c_overflow.program.machine.prog.len());

    let s_back = s_overflow
        .recount(&wf::check(&m_narrow).unwrap(), None)
        .expect("recount recovers narrow k");
    assert_eq!(s_back.len(), c_narrow.program.machine.prog.len());

    // Exceeding MAX_FRAME even at MAX_RESIDENT must return the same error as compile
    let max_decl = (0..MAX_VARS)
        .map(|i| format!("v{i}"))
        .collect::<Vec<_>>()
        .join(" ");
    let deep_err = format!("v0 += {}", deep_expr(12));
    let m_ok = module(&format!("{max_decl}\nprocedure main\n  v0 += v1\n"));
    let m_err = module(&format!("{max_decl}\nprocedure main\n  {deep_err}\n"));
    let s_ok = sizes(&m_ok);
    let rec_err = s_ok.recount(&wf::check(&m_err).unwrap(), None);
    let want_err = whole(&m_err);
    assert!(matches!(want_err, Err(Error::TooManyTemporaries { .. })));
    assert_eq!(rec_err.err(), want_err.err());
}

#[test]
fn whole_spill_resident_swap_and_k_shift_recount_incrementally() {
    let decl = vars_decl(32);
    let big_q = fill(300);
    let hot_init: Vec<String> = (0..21).map(|i| format!("v{i} += 1")).collect();
    let hot_loop = format!(
        "from v0 == 0 do v0 += 1; {} loop skip until v0 == 4;\n  v0 -= 4",
        hot_init[1..].join("; ")
    );
    let mk = |p_body: &str| {
        module(&format!(
            "{decl}\n\
             procedure p\n  {p_body}\n\
             procedure q\n  {big_q}\n\
             procedure main\n  {hot_loop};\n  call p;\n  uncall p;\n  call q\n"
        ))
    };
    let m0 = mk("v20 += 1;\n  v25 += 1");
    let swap_body: String = (0..40)
        .map(|_| "v25 += 1")
        .collect::<Vec<_>>()
        .join(";\n  ");
    let m1 = mk(&swap_body);

    let c0 = compile(&wf::check(&m0).unwrap()).unwrap();
    let c1 = compile(&wf::check(&m1).unwrap()).unwrap();
    assert_eq!(c0.layout.resident_vars(), MAX_RESIDENT);
    assert_eq!(c1.layout.resident_vars(), MAX_RESIDENT);
    assert_ne!(c0.layout, c1.layout, "resident swap expected");

    let s0 = sizes(&m0);
    assert_eq!(s0.local(&m1, Some(0)).unwrap_err(), Whole::Spill);
    let (s1, w1, full1) = check_recount_step(&s0, &m1, Some(0), "resident swap");
    assert!(
        w1 < full1,
        "resident swap should skip untouched q: {w1} vs {full1}"
    );

    // Resident count `k` shift (`MAX_RESIDENT` -> narrow `k`)
    let mut wide_stmts = Vec::new();
    for i in 0..32 {
        let (a, b, c) = (i, (i + 1) % 32, (i + 2) % 32);
        wide_stmts.push(format!("v{a} ^= ((v{b} + 1) * (v{c} + 3)) + (v{b} ^ v{c})"));
    }
    let wide_p = wide_stmts.join(";\n  ");
    let mk_k = |p_body: &str| {
        module(&format!(
            "{decl}\nprocedure p\n  {p_body}\nprocedure q\n  {big_q}\nprocedure main\n  call p;\n  uncall p;\n  call q\n"
        ))
    };
    let ka = mk_k(&hot_loop);
    let kb = mk_k(&wide_p);
    let cka = compile(&wf::check(&ka).unwrap()).unwrap();
    let ckb = compile(&wf::check(&kb).unwrap()).unwrap();
    assert_ne!(
        cka.layout.resident_vars(),
        ckb.layout.resident_vars(),
        "expected resident_vars() shift"
    );
    let ska = sizes(&ka);
    let (skb, _, _) = check_recount_step(&ska, &kb, Some(0), "k shift narrow");
    let _ = check_recount_step(&skb, &ka, Some(0), "k shift back");
    let _ = s1;
}

#[test]
fn whole_spill_first_spill_advances_or_fits_registers() {
    let big_r = fill(300);
    let spill_stmt = "v0 += (v1 + v2) * (v3 + v4)";
    let mk27 = |p: &str, q: &str| {
        module(&format!(
            "{}\n\
             procedure p\n  {p}\n\
             procedure q\n  {q}\n\
             procedure r\n  {big_r}\n\
             procedure main\n  call p;\n  call q;\n  call r\n",
            vars_decl(27)
        ))
    };
    let m0 = mk27(spill_stmt, spill_stmt);
    let m1 = mk27("v0 += v1", spill_stmt);
    let m2 = mk27("v0 += v1", "v0 += v2");
    let m3 = mk27("v0 += v1 ^ v2", "v0 += v2");

    let s0 = sizes(&m0);
    assert!(
        compile(&wf::check(&m0).unwrap())
            .unwrap()
            .layout
            .is_spilled()
    );
    assert_eq!(s0.local(&m1, Some(0)).unwrap_err(), Whole::Spill);
    let (s1, w1, full1) = check_recount_step(&s0, &m1, Some(0), "first_spill p->q");
    assert!(
        compile(&wf::check(&m1).unwrap())
            .unwrap()
            .layout
            .is_spilled()
    );
    assert!(
        w1 < full1,
        "advancing first_spill from p to q should skip r: {w1} vs {full1}"
    );

    // Now q also fits -> whole module transitions to registers-only
    assert_eq!(s1.local(&m2, Some(1)).unwrap_err(), Whole::Spill);
    let (s2, _, _) = check_recount_step(&s1, &m2, Some(1), "first_spill -> regs");
    assert!(
        !compile(&wf::check(&m2).unwrap())
            .unwrap()
            .layout
            .is_spilled()
    );
    assert_eq!(
        s2.local(&m3, Some(0)).expect("local after regs").len(),
        whole(&m3).unwrap()
    );

    // Same-target first_spill advancing across blocks in `main`
    let main_mk = |first: &str, then: &str| {
        program(
            27,
            &big_r,
            "skip",
            &format!("{first};\n  if v9 == 0 then\n    {then}\n  else skip fi v9 == 0;\n  call p"),
        )
    };
    let a = main_mk(spill_stmt, spill_stmt);
    let b = main_mk("v0 += v1", spill_stmt);
    let c = main_mk("v0 += v1", "v0 += v2");
    let sa = sizes(&a);
    assert_eq!(sa.local(&b, None).unwrap_err(), Whole::Spill);
    let (sb, wb, fullb) = check_recount_step(&sa, &b, None, "same-target first_spill advance");
    assert!(
        wb < fullb,
        "same-target scan should skip p: {wb} vs {fullb}"
    );
    let _ = check_recount_step(&sb, &c, None, "same-target -> regs");

    // `vars = 20` (`vars <= MAX_RESIDENT`, no SpillModel, `first_spill.is_some()`)
    let deep20 = format!("v0 += {}", deep_expr(10));
    let mk20 = |p: &str, q: &str| {
        module(&format!(
            "{}\n\
             procedure p\n  {p}\n\
             procedure q\n  {q}\n\
             procedure r\n  {big_r}\n\
             procedure main\n  call p;\n  call q;\n  call r\n",
            vars_decl(20)
        ))
    };
    let n0 = mk20(&deep20, &deep20);
    let n1 = mk20("v0 += v1", &deep20);
    let n2 = mk20("v0 += v1", "v0 += v2");
    let sn0 = sizes(&n0);
    assert_eq!(sn0.local(&n1, Some(0)).unwrap_err(), Whole::Spill);
    let (sn1, wn1, fulln1) = check_recount_step(&sn0, &n1, Some(0), "vars20 first_spill advance");
    assert!(wn1 < fulln1, "vars20 scan should skip r: {wn1} vs {fulln1}");
    let _ = check_recount_step(&sn1, &n2, Some(1), "vars20 -> regs");
}

#[test]
fn single_proc_whole_shape_and_calls_recount_incrementally() {
    let big_q = fill(300);

    // 1. Registers-only multi-proc module
    let reg_mk = |p_body: &str| {
        module(&format!(
            "v0 v1 v2 v3\n\
             procedure helper\n  v3 += 1\n\
             procedure p\n  {p_body}\n\
             procedure q\n  {big_q}\n\
             procedure main\n  call p;\n  uncall p;\n  call q\n"
        ))
    };
    let r0 = reg_mk("call helper;\n  v1 += 1");
    let r1 =
        reg_mk("call helper;\n  if v0 == 0 then\n    v1 += 2\n  else\n    v1 += 3\n  fi v0 == 0");
    let r2 = reg_mk(
        "call helper;\n  if !(v0 == 0) then\n    v1 += 2\n  else\n    v1 += 3\n  fi !(v0 == 0)",
    );
    let sr0 = sizes(&r0);
    assert_eq!(sr0.local(&r1, Some(1)).unwrap_err(), Whole::Shape);
    let (sr1, wr1, fullr1) = check_recount_step(&sr0, &r1, Some(1), "regs shape add if");
    assert!(wr1 < fullr1, "regs shape should skip q: {wr1} vs {fullr1}");
    assert_eq!(sr1.local(&r2, Some(1)).unwrap_err(), Whole::Shape);
    let (sr2, wr2, fullr2) = check_recount_step(&sr1, &r2, Some(1), "regs shape polarity");
    assert!(
        wr2 < fullr2,
        "regs polarity should skip q: {wr2} vs {fullr2}"
    );

    // Same-target-set Whole::Calls (adds a second call to already-reachable helper)
    let r3 = reg_mk(
        "call helper;\n  if !(v0 == 0) then\n    v1 += 2\n  else\n    call helper;\n    v1 += 3\n  fi !(v0 == 0)",
    );
    assert_eq!(sr2.local(&r3, Some(1)).unwrap_err(), Whole::Calls);
    let (_, wr3, fullr3) = check_recount_step(&sr2, &r3, Some(1), "regs same-target calls");
    assert!(wr3 < fullr3, "regs calls should skip q: {wr3} vs {fullr3}");

    // 2. Spilled multi-proc module (shape only, inter-proc call weight shift, shape + slots)
    let decl32 = vars_decl(32);
    let hot_init: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();
    let sp_mk = |p_body: &str| {
        module(&format!(
            "{decl32}\n\
             procedure helper\n  v26 += 1;\n  v27 ^= v26;\n  v28 += v27\n\
             procedure p\n  {p_body}\n\
             procedure q\n  {big_q}\n\
             procedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 4;\n  v0 -= 4;\n  call p;\n  uncall p;\n  call q\n",
            hot_init.join("; ")
        ))
    };
    let p0 = sp_mk("call helper;\n  v21 += 1");
    let p1 =
        sp_mk("call helper;\n  if v0 == 0 then\n    v21 += 2\n  else\n    v21 += 3\n  fi v0 == 0");
    // Moving `call helper` into a nested loop boosts helper's inter-proc weight and swaps ranking
    let p2 = sp_mk(
        "from v22 == 0 do\n    v22 += 1;\n    from v23 == 0 do\n      v23 += 1;\n      call helper\n    loop skip until v23 == 4;\n    v23 -= 4\n  loop skip until v22 == 4;\n  v22 -= 4",
    );
    // Shape + temp_slots increase simultaneously
    let p3 = sp_mk(&format!(
        "if v0 == 0 then\n    call helper;\n    v0 += {}\n  else\n    call helper;\n    v21 += 3\n  fi v0 == 0",
        deep_expr(12)
    ));
    let sp0 = sizes(&p0);
    assert_eq!(sp0.local(&p1, Some(1)).unwrap_err(), Whole::Shape);
    let (sp1, wp1, fullp1) = check_recount_step(&sp0, &p1, Some(1), "spilled shape add if");
    assert!(
        wp1 < fullp1,
        "spilled shape should skip q: {wp1} vs {fullp1}"
    );
    let (sp2, _, _) = check_recount_step(&sp1, &p2, Some(1), "spilled shape + call weight shift");
    let _ = check_recount_step(&sp2, &p3, Some(1), "spilled shape + slots");
}

#[test]
fn sequential_recount_chain_across_local_slots_shape_spill_and_links() {
    let decl = vars_decl(32);
    let big_q = fill(200);
    let hot_init: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();
    let mk = |p_body: &str| {
        module(&format!(
            "{decl}\n\
             procedure p\n  {p_body}\n\
             procedure q\n  {big_q}\n\
             procedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 4;\n  v0 -= 4;\n  call p;\n  uncall p;\n  call q\n",
            hot_init.join("; ")
        ))
    };
    let swap_body: String = (0..40)
        .map(|_| "v25 += 1")
        .collect::<Vec<_>>()
        .join(";\n  ");
    let steps: Vec<(&str, Module, Option<Whole>)> = vec![
        ("local", mk("v21 += 2"), None),
        (
            "slots up",
            mk(&format!("v0 += {}", deep_expr(12))),
            Some(Whole::Slots),
        ),
        (
            "shape add if",
            mk(&format!(
                "if v0 == 0 then v0 += {} else v21 += 3 fi v0 == 0",
                deep_expr(12)
            )),
            Some(Whole::Shape),
        ),
        (
            "spill swap",
            mk(&format!(
                "if v0 == 0 then v0 += {};\n  {swap_body} else v21 += 3 fi v0 == 0",
                deep_expr(12)
            )),
            Some(Whole::Spill),
        ),
        (
            "slots down",
            mk(&format!(
                "if v0 == 0 then {swap_body} else v21 += 3 fi v0 == 0"
            )),
            Some(Whole::Slots),
        ),
        ("shape remove if", mk(&swap_body), Some(Whole::Shape)),
        (
            "local again",
            mk(&format!("{swap_body};\n  v21 += 5")),
            None,
        ),
    ];

    let mut cur = sizes(&mk("v21 += 1"));
    for (label, m, want_whole) in &steps {
        let local = cur.local(m, Some(0));
        match want_whole {
            None => assert!(local.is_ok(), "{label}: expected local Ok, got {local:?}"),
            Some(w) => assert_eq!(local.unwrap_err(), *w, "{label}"),
        }
        let (next, _, _) = check_recount_step(&cur, m, Some(0), label);
        cur = next;
    }

    // Long-call chain mixing Shape, Slots, and Links
    let gap = dense_fill(34_000);
    let mk_long = |p_body: &str| {
        module(&format!(
            "{}\nprocedure p\n  {p_body}\nprocedure main\n  call p;\n  {gap}\n",
            vars_decl(30)
        ))
    };
    let l0 = mk_long("v28 += 1");
    let l1 = mk_long("if v0 == 0 then v28 += 2 else v28 += 3 fi v0 == 0");
    let l2 = mk_long(&format!(
        "if v0 == 0 then v0 += {} else v28 += 3 fi v0 == 0",
        deep_expr(12)
    ));
    let l3 = mk_long(&format!(
        "if v0 == 0 then v0 += {};\n  v28 += 5 else v28 += 3 fi v0 == 0",
        deep_expr(12)
    ));
    let sl0 = sizes(&l0);
    let (sl1, _, _) = check_recount_step(&sl0, &l1, Some(0), "long shape");
    let (sl2, _, _) = check_recount_step(&sl1, &l2, Some(0), "long slots");
    let _ = check_recount_step(&sl2, &l3, Some(0), "long local");
}

#[test]
fn whole_spill_resident_swap_with_stops_updates_threaded_blocks() {
    let decl = vars_decl(32);
    let hot_init: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();
    let mk = |p_body: &str| {
        module(&format!(
            "{decl}\n\
             procedure p\n  {p_body}\n\
             procedure q\n  if v20 == 0 then\n    v1 += 1\n  else\n    skip\n  fi v20 == 0;\n  if v25 == 0 then\n    v1 += 2\n  else\n    skip\n  fi v25 == 0\n\
             procedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 4;\n  v0 -= 4;\n  burn v1;\n  call p;\n  call q\n",
            hot_init.join("; ")
        ))
    };
    let swap_body: String = (0..60)
        .map(|_| "v25 += 1")
        .collect::<Vec<_>>()
        .join(";\n  ");
    let m0 = mk("v20 += 1;\n  v25 += 1");
    let m1 = mk(&swap_body);
    let c0 = compile(&wf::check(&m0).unwrap()).unwrap();
    let c1 = compile(&wf::check(&m1).unwrap()).unwrap();
    assert!(c0.uses_memory());
    assert_eq!(c0.layout.resident_vars(), MAX_RESIDENT);
    assert_eq!(c1.layout.resident_vars(), MAX_RESIDENT);
    assert_ne!(c0.layout, c1.layout);
    let s0 = sizes(&m0);
    assert_eq!(s0.local(&m1, Some(0)).unwrap_err(), Whole::Spill);
    let (s1, _, _) = check_recount_step(&s0, &m1, Some(0), "stops swap forward");
    let _ = check_recount_step(&s1, &m0, Some(0), "stops swap back");
}

/// A loop's weight follows its counter's step and its callees' writes to
/// the counter (#2048), so an edit of either with no change of shape
/// recounts as `compile` lays out: `p`'s loop by 1 (41 trips) holds
/// v25..v31 in registers over `main`'s loop of 31 trips, by 2 it weighs 16
/// and they spill, and a callee `q` that writes the counter does the same.
#[test]
fn counter_step_and_callee_write_edits_recount_like_compile() {
    let decl = vars_decl(32);
    let hot: Vec<String> = (1..21).map(|i| format!("v{i} += 1")).collect();
    let mk = |step: u32, q_body: &str| {
        module(&format!(
            "{decl}\n\
             procedure p\n  from v25 == 0 do v25 += {step}; call q; v26 += v25; v27 += v25; v28 += v25; v29 += v25; v30 += v25 loop skip until v25 == 40;\n  v25 -= 40\n\
             procedure q\n  {q_body}\n\
             procedure main\n  from v0 == 0 do v0 += 1; {} loop skip until v0 == 30;\n  v0 -= 30;\n  call p\n",
            hot.join("; ")
        ))
    };
    let (m0, m1, m2) = (
        mk(1, "v31 += v25"),
        mk(2, "v31 += v25"),
        mk(1, "v25 += v31"),
    );
    let layout = |m: &Module| compile(&wf::check(m).unwrap()).unwrap().layout;
    assert_ne!(layout(&m0), layout(&m1), "the step moves the layout");
    assert_ne!(layout(&m0), layout(&m2), "the callee's write moves it");
    let s0 = sizes(&m0);
    let (s1, _, _) = check_recount_step(&s0, &m1, Some(0), "step 1 -> 2");
    let (s2, _, _) = check_recount_step(&s1, &m0, Some(0), "step 2 -> 1");
    let _ = check_recount_step(&s2, &m2, Some(1), "callee writes the counter");
}

#[test]
fn single_trip_if_entry_edit_triggers_whole_shape_and_matches_compile() {
    let big_q = fill(200);
    for join in ["v2 == 0", "!v2"] {
        let mk_main = |entry: &str| {
            module(&format!(
                "v0 v1 v2\nprocedure main\n  if {entry} then v1 += 1 else v1 += 2 fi {join}\n"
            ))
        };
        let m_lit = mk_main("1");
        let m_lit2 = mk_main("2");
        let m_var = mk_main("v0");
        let s_lit = sizes(&m_lit);
        assert_eq!(s_lit.local(&m_var, None).unwrap_err(), Whole::Shape);
        let (s_var, _, _) = check_recount_step(&s_lit, &m_var, None, &format!("main 1->v0 {join}"));
        assert_eq!(s_var.local(&m_lit, None).unwrap_err(), Whole::Shape);
        let (s_back, _, _) =
            check_recount_step(&s_var, &m_lit, None, &format!("main v0->1 {join}"));
        assert_eq!(
            s_back.local(&m_lit2, None).expect("both single_trip").len(),
            whole(&m_lit2).expect("compiles")
        );

        let mk_proc = |entry: &str| {
            program(
                3,
                &format!("if {entry} then v1 += 1 else v1 += 2 fi {join}"),
                &big_q,
                "call p;\n  call q",
            )
        };
        let p_lit = mk_proc("1");
        let p_var = mk_proc("v0");
        let sp_lit = sizes(&p_lit);
        assert_eq!(sp_lit.local(&p_var, Some(0)).unwrap_err(), Whole::Shape);
        let (sp_var, w1, full1) =
            check_recount_step(&sp_lit, &p_var, Some(0), &format!("proc 1->v0 {join}"));
        assert!(
            w1 < full1,
            "recount should skip untouched q: {w1} vs {full1}"
        );
        assert_eq!(sp_var.local(&p_lit, Some(0)).unwrap_err(), Whole::Shape);
        let (_, w2, full2) =
            check_recount_step(&sp_var, &p_lit, Some(0), &format!("proc v0->1 {join}"));
        assert!(
            w2 < full2,
            "recount should skip untouched q: {w2} vs {full2}"
        );
    }
}
