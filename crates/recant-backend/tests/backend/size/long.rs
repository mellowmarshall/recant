use super::{dense_fill, module, sizes, whole};
use recant_backend::exec::Outcome;
use recant_backend::size::{Sizes, Whole};
use recant_backend::{Compiled, Error, Target, compile};
use recant_emu::machine::Dir as EmuDir;
use recant_meter::{Unit, measure};
use recant_mir::interp::run;
use recant_mir::ir::{Dir, Module};
use recant_mir::{lower::lower_contracted, park, wf};
use std::path::PathBuf;

const LIMIT: u64 = 2_000_000;

fn run_both_ways(m: &Module, c: &Compiled, start: &[u32]) {
    let checked = wf::check(m).expect("checked");
    let end = run(&checked, Dir::Forward, 128, 128, start).expect("mir fwd");
    assert_eq!(
        c.run(c.load(start, EmuDir::Forward), LIMIT),
        Outcome::Done(end.clone())
    );
    let back = run(&checked, Dir::Backward, 128, 128, &end).expect("mir bwd");
    assert_eq!(back, start);
    assert_eq!(
        c.run(c.load(&end, EmuDir::Backward), LIMIT),
        Outcome::Done(start.to_vec())
    );
}

fn check_long_pair(a: &Module, b: &Module, proc: Option<usize>, start: &[u32]) -> Compiled {
    let ca = wf::check(a).expect("wf a");
    let cb = wf::check(b).expect("wf b");
    let comp_a = compile(&ca).expect("compile a");
    let comp_b = compile(&cb).expect("compile b");
    let (sa, _) = measure(|| Sizes::of(&ca).expect("sizes a"));
    assert_eq!(sa.len(), comp_a.program.machine.prog.len());
    let (local_res, local_w) = measure(|| sa.local(b, proc));
    assert!(matches!(local_res, Err(Whole::Links)));
    let (rec, rec_w) = measure(|| sa.recount(&cb, proc).expect("recount b"));
    let (sb, sb_w) = measure(|| Sizes::of(&cb).expect("sizes b"));
    assert_eq!(rec.len(), comp_b.program.machine.prog.len());
    assert_eq!(sb.len(), comp_b.program.machine.prog.len());
    assert_eq!(
        rec_w.get(Unit::Compile),
        local_w.get(Unit::Compile) + sb_w.get(Unit::Compile)
    );
    run_both_ways(b, &comp_b, start);
    comp_b
}

fn count_flow(c: &Compiled, name: &str) -> usize {
    c.flows.iter().filter(|f| f.inst.flow == name).count()
}

fn label_pos(c: &Compiled, name: &str) -> i64 {
    i64::from(c.program.labels[name])
}

#[test]
fn long_call_triggered_solely_by_return() {
    let make = |k: u32| {
        let p_fill = dense_fill(10_000);
        let main_fill = dense_fill(26_000);
        module(&format!(
            "v0 v1\nprocedure p\n  v1 += {k};\n  {p_fill}\nprocedure main\n  call p;\n  {main_fill}\n"
        ))
    };
    let a = make(1);
    let b = make(3);
    let c = check_long_pair(&a, &b, Some(0), &[5, 7]);
    let p = Target::Proc(0, Dir::Forward);
    let site = Target::Main.site(0);
    let d = label_pos(&c, &p.entry()) - label_pos(&c, &site);
    let x = label_pos(&c, &p.exit()) - label_pos(&c, &site);
    assert!(i16::try_from(d).is_ok(), "d={d}");
    assert!(i16::try_from(x).is_err(), "x={x}");
    assert_eq!(count_flow(&c, "call-up"), 1);
    assert_eq!(count_flow(&c, "call"), 0);
}

#[test]
fn long_calls_in_both_directions_and_uncall() {
    let pad = dense_fill(20_000);
    let make = |k: u32| {
        module(&format!(
            "v0 v1\nprocedure p\n  v1 += {k}\nprocedure f1\n  {pad}\nprocedure f2\n  {pad}\nprocedure q\n  call p;\n  v0 += 2\nprocedure main\n  call p;\n  call f1;\n  call f2;\n  call q;\n  uncall q\n"
        ))
    };
    let a = make(1);
    let b = make(5);
    let c = check_long_pair(&a, &b, Some(0), &[11, 13]);
    assert!(count_flow(&c, "call-up") >= 2);
    assert!(count_flow(&c, "call-down") >= 1);
}

#[test]
fn multi_chunk_and_swapbr_site_shift_boundaries() {
    let base = module("v0 v1\nprocedure p\n  v1 += 1\nprocedure main\n  call p;\n  skip\n");
    let c0 = compile(&wf::check(&base).expect("wf")).expect("compile");
    let p = Target::Proc(0, Dir::Forward);
    let base_d = label_pos(&c0, &p.entry()) - label_pos(&c0, &Target::Main.site(0));
    let near_2chunk = (65_534 - base_d) as usize;

    for delta in [-3isize, -2, -1, 0, 1] {
        let gap = dense_fill((near_2chunk as isize + delta) as usize);
        let a = module(&format!(
            "v0 v1\nprocedure p\n  v1 += 1\nprocedure main\n  call p;\n  {gap}\n"
        ));
        let b = module(&format!(
            "v0 v1\nprocedure p\n  v1 += 3\nprocedure main\n  call p;\n  {gap}\n"
        ));
        let comp = check_long_pair(&a, &b, Some(0), &[3, 9]);
        let call_up = comp
            .flows
            .iter()
            .find(|f| f.inst.flow == "call-up")
            .expect("call-up");
        let want_k = if delta <= -2 { 32_767 } else { 2 * 32_767 };
        assert_eq!(call_up.inst.k, want_k, "delta={delta}");
    }

    let pad = dense_fill(24_000);
    let na = module(&format!(
        "v0 v1\nprocedure p\n  v1 += 1\nprocedure f1\n  {pad}\nprocedure f2\n  {pad}\nprocedure f3\n  {pad}\nprocedure q\n  call p\nprocedure main\n  call p;\n  call f1;\n  call f2;\n  call f3;\n  call q\n"
    ));
    let nb = module(&format!(
        "v0 v1\nprocedure p\n  v1 += 2\nprocedure f1\n  {pad}\nprocedure f2\n  {pad}\nprocedure f3\n  {pad}\nprocedure q\n  call p\nprocedure main\n  call p;\n  call f1;\n  call f2;\n  call f3;\n  call q\n"
    ));
    let comp = check_long_pair(&na, &nb, Some(0), &[4, 8]);
    let call_down = comp
        .flows
        .iter()
        .find(|f| f.inst.flow == "call-down")
        .expect("call-down");
    assert_eq!(call_down.inst.k, 2 * 32_767);
}

#[test]
fn multi_pass_long_call_cascade() {
    let probe = module(
        "v0 v1\nprocedure p\n  v1 += 1\nprocedure q\n  v1 += 2\nprocedure main\n  call p;\n  call q;\n  skip\n",
    );
    let cp = compile(&wf::check(&probe).expect("wf")).expect("compile");
    let p = Target::Proc(0, Dir::Forward);
    let base_x = label_pos(&cp, &p.exit()) - label_pos(&cp, &Target::Main.site(0));
    let fill_n = (32_767 - base_x) as usize;
    let gap = dense_fill(fill_n);
    let q_pad = dense_fill(100);
    let make = |k: u32| {
        module(&format!(
            "v0 v1\nprocedure p\n  v1 += {k}\nprocedure q\n  {q_pad}\nprocedure main\n  call p;\n  call q;\n  {gap}\n"
        ))
    };
    let a = make(1);
    let b = make(3);
    let c = check_long_pair(&a, &b, Some(0), &[2, 5]);
    assert_eq!(count_flow(&c, "call-up"), 2);
}

#[test]
fn procedure_exit_entry_limit_direct_and_pushed_by_internal_long_call() {
    for fill_n in [34_000usize, 67_000usize] {
        let m = module(&format!(
            "v0 v1\nprocedure p\n  {}\nprocedure main\n  call p\n",
            dense_fill(fill_n)
        ));
        let c = wf::check(&m).expect("wf");
        let (s_res, s_w) = measure(|| Sizes::of(&c));
        let (c_res, c_w) = measure(|| compile(&c));
        assert!(matches!(s_res, Err(Error::TooFar { .. })));
        assert_eq!(s_res.err(), c_res.err());
        if fill_n == 34_000 {
            assert!(c_w.get(Unit::Compile) > 0);
            assert!(s_w.get(Unit::Compile) > c_w.get(Unit::Compile));
        } else {
            assert_eq!(c_w.get(Unit::Compile), 0);
        }
    }

    let base = module(
        "v0 v1\nprocedure q\n  v1 += 1\nprocedure p\n  skip;\n  call q\nprocedure main\n  call q;\n  call p\n",
    );
    let cb = compile(&wf::check(&base).expect("wf")).expect("compile");
    let p_t = Target::Proc(1, Dir::Forward);
    let p_span = label_pos(&cb, &p_t.exit()) - label_pos(&cb, &p_t.entry());
    let need_p = (32_766 - p_span) as usize;
    let p_fill = dense_fill(need_p);
    let m_near = module(&format!(
        "v0 v1\nprocedure q\n  v1 += 1\nprocedure p\n  {p_fill};\n  call q\nprocedure main\n  call q;\n  call p\n"
    ));
    let m_push = module(&format!(
        "v0 v1\nprocedure q\n  {}\nprocedure p\n  {p_fill};\n  call q\nprocedure main\n  call q;\n  call p\n",
        dense_fill(40)
    ));
    let c_near = wf::check(&m_near).expect("wf near");
    let comp_near = compile(&c_near).expect("near compiles");
    assert_eq!(count_flow(&comp_near, "call-down"), 0);
    let c_push = wf::check(&m_push).expect("wf push");
    let s_near = sizes(&m_near);
    let (rec_res, rec_w) = measure(|| s_near.recount(&c_push, Some(0)));
    let (local_res, local_w) = measure(|| s_near.local(&m_push, Some(0)));
    let (of_res, of_w) = measure(|| Sizes::of(&c_push));
    let (comp_res, _) = measure(|| compile(&c_push));
    assert!(matches!(local_res, Err(Whole::Links)));
    assert!(matches!(comp_res, Err(Error::TooFar { .. })));
    assert_eq!(of_res.err(), comp_res.as_ref().err().cloned());
    assert_eq!(rec_res.err(), comp_res.err());
    assert_eq!(
        rec_w.get(Unit::Compile),
        local_w.get(Unit::Compile) + of_w.get(Unit::Compile)
    );
}

#[test]
fn interaction_with_far_branches_existing_and_triggered() {
    let make_existing = |k: u32| {
        let arm = dense_fill(33_500);
        module(&format!(
            "v0 v1\nprocedure p\n  v1 += {k}\nprocedure main\n  call p;\n  if v0 == 0 then\n    {arm}\n  else skip fi v0 == 0\n"
        ))
    };
    let a = make_existing(1);
    let b = make_existing(3);
    let c = check_long_pair(&a, &b, Some(0), &[0, 4]);
    assert!(count_flow(&c, "call-up") >= 1);
    assert!(
        c.flows
            .iter()
            .any(|f| f.inst.flow == "far-jump" || f.inst.flow == "far-entry")
    );

    let after_fill = dense_fill(500);
    let probe = module(&format!(
        "v0 v1\nprocedure p\n  v1 += 1\nprocedure main\n  if v0 == 0 then\n    call p;\n    skip\n  else skip fi v0 == 0;\n  {after_fill}\n"
    ));
    let cp = compile(&wf::check(&probe).expect("wf")).expect("compile");
    let mut max_span = 0i64;
    for f in &cp.flows {
        if f.inst.flow == "cond-jump" || f.inst.flow == "cond-entry" {
            let d = (label_pos(&cp, &f.inst.labels[1]) - label_pos(&cp, &f.inst.labels[0])).abs();
            max_span = max_span.max(d);
        }
    }
    let arm_fill = dense_fill((32_766 - max_span) as usize);
    let make_trigger = |k: u32| {
        module(&format!(
            "v0 v1\nprocedure p\n  v1 += {k}\nprocedure main\n  if v0 == 0 then\n    call p;\n    {arm_fill}\n  else skip fi v0 == 0;\n  {after_fill}\n"
        ))
    };
    let ta = make_trigger(1);
    let tb = make_trigger(3);
    let tc = check_long_pair(&ta, &tb, Some(0), &[0, 2]);
    assert!(count_flow(&tc, "call-up") >= 1);
    assert!(
        tc.flows
            .iter()
            .any(|f| f.inst.flow == "far-jump" || f.inst.flow == "far-entry")
    );
}

#[test]
fn spilled_layouts_with_and_without_reg_probe() {
    let gap = dense_fill(34_000);
    let vars27: Vec<String> = (0..27).map(|i| format!("v{i}")).collect();
    let make27 = |k: u32| {
        module(&format!(
            "{}\nprocedure p\n  v25 += v26 ^ {k}\nprocedure main\n  call p;\n  v0 += (v1 + v2) * (v3 + v4);\n  {gap}\n",
            vars27.join(" ")
        ))
    };
    let a27 = make27(1);
    let b27 = make27(3);
    let start27: Vec<u32> = (0..27).collect();
    let c27 = check_long_pair(&a27, &b27, Some(0), &start27);
    assert!(c27.layout.is_spilled());
    assert_eq!(count_flow(&c27, "call-up"), 1);

    let vars30: Vec<String> = (0..30).map(|i| format!("v{i}")).collect();
    let make30 = |k: u32| {
        module(&format!(
            "{}\nprocedure p\n  v28 += v29 ^ {k}\nprocedure main\n  call p;\n  {gap}\n",
            vars30.join(" ")
        ))
    };
    let a30 = make30(1);
    let b30 = make30(3);
    let start30: Vec<u32> = (0..30).collect();
    let c30 = check_long_pair(&a30, &b30, Some(0), &start30);
    assert!(c30.layout.is_spilled());
    assert_eq!(count_flow(&c30, "call-up"), 1);
}

#[test]
fn shipped_showcases_match_compile_at_msize_zero() {
    for rel in [
        "spec/lang/ed2027/number_showcase.rc",
        "spec/lang/ed2027/sort_showcase.rc",
    ] {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel);
        let src = std::fs::read_to_string(&path).expect("read");
        let parsed = recant_syntax::contracts::parse_file(&path, &src).expect("parse");
        let (m, map) = lower_contracted(&parsed).expect("lower");
        let c = wf::check(&m).expect("wf");
        assert!(park::diagnostics(&c, &map).is_empty());
        assert_eq!(Ok(sizes(&m).len()), whole(&m), "{rel}");
    }
}
