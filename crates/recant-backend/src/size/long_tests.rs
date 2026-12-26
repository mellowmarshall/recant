use super::{LongCount, count, count_incremental, count_with_index};
use crate::long;
use crate::regs::{Layout, link};
use crate::rules::asm::count_flow_piece;
use crate::rules::flows::CHUNK;
use crate::size::{Count, NEAR, Sizes, Whole};
use crate::{Error, Target, compile, size::pass::Piece};
use recant_meter::{Unit, measure};
use recant_mir::ir::{Block, Expr, Instr, Module, UpdateOp};
use recant_mir::{
    lower::{lower, lower_contracted},
    park, wf,
};
use std::path::PathBuf;
use std::sync::Arc;

fn load_shipped(rel: &str) -> Module {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    let src = std::fs::read_to_string(&path).expect("read shipped");
    let parsed = recant_syntax::contracts::parse_file(&path, &src).expect("parse shipped");
    let (m, map) = lower_contracted(&parsed).expect("lower shipped");
    let checked = wf::check(&m).expect("wf shipped");
    let ds = park::diagnostics(&checked, &map);
    assert!(ds.is_empty(), "{rel}: {ds:?}");
    m
}

fn mutate_first_proc(m: &Module) -> (Module, Option<usize>) {
    for (pi, p) in m.procs.iter().enumerate() {
        for (bi, blk) in p.blocks.iter().enumerate() {
            for (si, ins) in blk.body.iter().enumerate() {
                if let Instr::Update { op, dst, src, e } = ins {
                    let new_ins = match op {
                        UpdateOp::Add => Instr::Update {
                            op: UpdateOp::Sub,
                            dst: *dst,
                            src: *src,
                            e: e.clone(),
                        },
                        UpdateOp::Sub => Instr::Update {
                            op: UpdateOp::Add,
                            dst: *dst,
                            src: *src,
                            e: e.clone(),
                        },
                        UpdateOp::Xor => match e {
                            Expr::Lit(k) => Instr::Update {
                                op: UpdateOp::Xor,
                                dst: *dst,
                                src: *src,
                                e: Expr::Lit(k ^ 1),
                            },
                            _ => continue,
                        },
                        UpdateOp::Rotl | UpdateOp::Rotr => continue,
                    };
                    let mut m2 = m.clone();
                    let mut b2: Block = (**blk).clone();
                    b2.body[si] = new_ins;
                    m2.procs[pi].blocks[bi] = Arc::new(b2);
                    if wf::check(&m2).is_ok() {
                        return (m2, Some(pi));
                    }
                }
            }
        }
    }
    panic!("no mutable update found");
}

fn multi_proc_with_step(step: &str) -> Module {
    let pad = "v2 += 1;\n  ".repeat(18_000);
    let src = format!(
        "v0 v1 v2\n\
         procedure step\n  {step}\n\
         procedure pad_a\n  {pad}v2 += 1\n\
         procedure pad_b\n  {pad}v2 += 1\n\
         procedure caller\n  call step;\n  v0 += 5\n\
         procedure main\n  call step;\n  call pad_a;\n  call pad_b;\n  call caller;\n  uncall caller\n"
    );
    lower(&recant_syntax::parse(&src).expect("parse fixture")).expect("lower fixture")
}

fn multi_proc_long_fixture() -> Module {
    multi_proc_with_step("v1 += 1;\n  v0 ^= v1")
}

fn assert_fast_long_path(label: &str, m: &Module) {
    let c = wf::check(m).expect("wf");
    let comp = compile(&c).expect("compile");
    let want = comp.program.machine.prog.len();
    let sizes = Sizes::of(&c).expect("sizes");
    assert_eq!(sizes.links_fit(), Ok(false), "{label}");
    assert_eq!(sizes.long_len(), Some(want as u32), "{label}");
    assert_eq!(sizes.len(), want, "{label}");

    let (m2, proc_idx) = mutate_first_proc(m);
    let c2 = wf::check(&m2).expect("wf2");
    let (local_res, local_w) = measure(|| sizes.local(&m2, proc_idx));
    assert!(matches!(local_res, Err(Whole::Links)), "{label}");
    let (rec_res, rec_w) = measure(|| sizes.recount(&c2, proc_idx));
    let rec = rec_res.expect("recount");
    let (of2_res, of2_w) = measure(|| Sizes::of(&c2));
    let of2 = of2_res.expect("of2");
    assert_eq!(rec.len(), of2.len(), "{label}");
    assert_eq!(rec.long_len(), Some(of2.len() as u32), "{label}");
    assert_eq!(
        rec_w.get(Unit::Compile),
        local_w.get(Unit::Compile) + of2_w.get(Unit::Compile),
        "{label}"
    );
}

#[test]
fn delta_matches_flow_templates() {
    let site = ["p0_entry".into(), "p0_exit".into(), "main_c0".into()];
    let mut near_labels = Vec::new();
    let mut near = long::inst(link(), &site, None);
    let near_len = count_flow_piece(&mut near, 0, 0, &mut near_labels, false).expect("near");
    let near_site = near_labels
        .iter()
        .find(|(l, _)| l == "main_c0")
        .map(|(_, o)| *o)
        .expect("near site");

    for n in 1..=4i64 {
        for sign in [1i64, -1i64] {
            let k = sign * n * i64::from(CHUNK);
            let mut long_labels = Vec::new();
            let mut inst = long::inst(link(), &site, Some(k));
            let long_len =
                count_flow_piece(&mut inst, 0, 0, &mut long_labels, false).expect("long");
            let long_site = long_labels
                .iter()
                .find(|(l, _)| l == "main_c0")
                .map(|(_, o)| *o)
                .expect("long site");
            assert_eq!(
                long::delta(k),
                Some((long_site - near_site, long_len - near_len))
            );
        }
    }

    for bad in [0i64, 1, -1, i64::from(CHUNK) + 1, i64::MAX, i64::MIN] {
        assert_eq!(long::delta(bad), None);
    }
}

#[test]
fn shipped_programs_use_fast_long_path() {
    for rel in [
        "spec/lang/ed2027/sort_showcase.rc",
        "spec/lang/ed2027/bulk_composite_ops.rc",
    ] {
        let m = load_shipped(rel);
        assert_fast_long_path(rel, &m);
    }

    assert_fast_long_path("multi_proc_long_fixture", &multi_proc_long_fixture());

    let near_rel = "spec/lang/ed2027/number_showcase.rc";
    let near_m = load_shipped(near_rel);
    let near_c = wf::check(&near_m).expect("wf near");
    let near_comp = compile(&near_c).expect("compile near");
    let near_sizes = Sizes::of(&near_c).expect("sizes near");
    assert_eq!(near_sizes.links_fit(), Ok(true), "{near_rel}");
    assert_eq!(near_sizes.long_len(), None, "{near_rel}");
    assert_eq!(
        near_sizes.len(),
        near_comp.program.machine.prog.len(),
        "{near_rel}"
    );
    assert!(
        near_comp
            .flows
            .iter()
            .all(|f| f.inst.flow != "call-up" && f.inst.flow != "call-down"),
        "{near_rel}"
    );
    let (near_m2, near_proc) = mutate_first_proc(&near_m);
    let near_c2 = wf::check(&near_m2).expect("wf near2");
    let near_local = near_sizes.local(&near_m2, near_proc).expect("local near");
    let near_rec = near_sizes
        .recount(&near_c2, near_proc)
        .expect("recount near");
    let near_of2 = Sizes::of(&near_c2).expect("of2 near");
    assert_eq!(near_local.len(), near_of2.len(), "{near_rel}");
    assert_eq!(near_rec.len(), near_of2.len(), "{near_rel}");
}

#[test]
fn ambiguous_missing_scratch_and_limit_fall_back() {
    let m = load_shipped("spec/lang/ed2027/sort_showcase.rc");
    let c = wf::check(&m).expect("wf");
    let base = Sizes::of(&c).expect("sizes");
    assert!(matches!(
        count(base.layout, &base.parts),
        LongCount::Exact(_)
    ));

    let scratch = Layout::scratch(2).expect("scratch");
    assert_eq!(count(scratch, &base.parts), LongCount::Fallback);

    let mut dup_parts = base.parts.clone();
    let pass = Arc::make_mut(&mut dup_parts[0])
        .passes
        .last_mut()
        .expect("pass");
    let first_piece = pass.pieces[0].as_ref();
    let mut dup_labels = first_piece.labels.clone();
    let any_label = base.parts[1]
        .passes
        .last()
        .expect("p1")
        .pieces
        .iter()
        .flat_map(|p| p.labels.iter())
        .next()
        .expect("label")
        .0
        .clone();
    dup_labels.push((any_label, 0));
    pass.pieces[0] = Arc::new(Piece {
        len: first_piece.len,
        labels: dup_labels,
        shorts: first_piece.shorts.clone(),
        links: first_piece.links.clone(),
        calls: first_piece.calls.clone(),
        reads: first_piece.reads.clone(),
    });
    assert_eq!(count(base.layout, &dup_parts), LongCount::Fallback);

    let mut miss_parts = base.parts.clone();
    let pass = Arc::make_mut(&mut miss_parts[1])
        .passes
        .last_mut()
        .expect("p1");
    for piece in &mut pass.pieces {
        if !piece.labels.is_empty() {
            let mut ls = piece.labels.clone();
            ls.pop();
            *piece = Arc::new(Piece {
                len: piece.len,
                labels: ls,
                shorts: piece.shorts.clone(),
                links: piece.links.clone(),
                calls: piece.calls.clone(),
                reads: piece.reads.clone(),
            });
            break;
        }
    }
    assert_eq!(count(base.layout, &miss_parts), LongCount::Fallback);

    let call_piece_idx = base.parts[0]
        .passes
        .last()
        .expect("p0")
        .pieces
        .iter()
        .position(|p| !p.calls.is_empty())
        .expect("call piece");
    let site_name =
        base.parts[0].passes.last().expect("p0").pieces[call_piece_idx].calls[0][2].clone();
    let site_off = base.parts[0].passes.last().expect("p0").pieces[call_piece_idx]
        .labels
        .iter()
        .find(|(l, _)| l == &site_name)
        .map(|(_, o)| *o)
        .expect("site offset");
    for delta in [-1i32, 0, 1] {
        let mut coll_parts = base.parts.clone();
        let pass = Arc::make_mut(&mut coll_parts[0])
            .passes
            .last_mut()
            .expect("p0");
        let old = pass.pieces[call_piece_idx].as_ref();
        let mut ls = old.labels.clone();
        ls.push((
            format!("synthetic_coll_{delta}"),
            (site_off as i32 + delta) as u32,
        ));
        pass.pieces[call_piece_idx] = Arc::new(Piece {
            len: old.len,
            labels: ls,
            shorts: old.shorts.clone(),
            links: old.links.clone(),
            calls: old.calls.clone(),
            reads: old.reads.clone(),
        });
        assert_eq!(count(base.layout, &coll_parts), LongCount::Fallback);
    }

    let mut over_parts = base.parts.clone();
    let over0 = Arc::make_mut(&mut over_parts[0]);
    let pass = over0.passes.last_mut().expect("p0");
    let old = pass.pieces[0].as_ref();
    let bump = NEAR + 1;
    pass.pieces[0] = Arc::new(Piece {
        len: old.len + bump,
        labels: old.labels.clone(),
        shorts: old.shorts.clone(),
        links: old.links.clone(),
        calls: old.calls.clone(),
        reads: old.reads.clone(),
    });
    over0.len += bump;
    assert_eq!(count(base.layout, &over_parts), LongCount::Fallback);
}

fn fill_updates(n: usize) -> String {
    let mut s = "v1 += 1;\n  ".repeat(n.saturating_sub(1));
    s.push_str("v1 += 1");
    s
}

#[test]
fn too_far_direct_and_internal_long_call_agree_with_compile() {
    let direct_src = format!(
        "v0 v1\n\
         procedure p\n  {}\n\
         procedure main\n  call p\n",
        fill_updates(34_000)
    );
    let direct = lower(&recant_syntax::parse(&direct_src).expect("parse")).expect("lower");
    let direct_c = wf::check(&direct).expect("wf");
    assert!(matches!(compile(&direct_c), Err(Error::TooFar { .. })));
    let direct_count = Sizes::count_of(&direct_c).expect("count_of");
    assert!(matches!(direct_count, Count::TooFar(_)));
    assert_eq!(direct_count.len(), None);
    let Count::TooFar(direct_sizes) = &direct_count else {
        panic!("expected TooFar");
    };
    assert_eq!(
        count(direct_sizes.layout, &direct_sizes.parts),
        LongCount::TooFar
    );

    let base_src = "v0 v1\nprocedure q\n  v1 += 1\nprocedure p\n  skip;\n  call q\nprocedure main\n  call q;\n  call p\n";
    let base_m = lower(&recant_syntax::parse(base_src).expect("parse")).expect("lower");
    let cb = compile(&wf::check(&base_m).expect("wf base")).expect("compile base");
    let p_t = Target::Proc(1, recant_mir::ir::Dir::Forward);
    let p_span =
        i64::from(cb.program.labels[&p_t.exit()]) - i64::from(cb.program.labels[&p_t.entry()]);
    let need_p = (32_766 - p_span) as usize;
    let push_src = format!(
        "v0 v1\n\
         procedure q\n  {}\n\
         procedure p\n  {};\n  call q\n\
         procedure main\n  call q;\n  call p\n",
        fill_updates(40),
        fill_updates(need_p)
    );
    let push = lower(&recant_syntax::parse(&push_src).expect("parse push")).expect("lower push");
    let push_c = wf::check(&push).expect("wf push");
    assert!(matches!(compile(&push_c), Err(Error::TooFar { .. })));
    let push_count = Sizes::count_of(&push_c).expect("count_of push");
    assert!(matches!(push_count, Count::TooFar(_)));
    assert_eq!(push_count.len(), None);
    let Count::TooFar(push_sizes) = &push_count else {
        panic!("expected TooFar");
    };
    assert_eq!(
        count(push_sizes.layout, &push_sizes.parts),
        LongCount::TooFar
    );
}

#[test]
fn count_recount_handles_too_far_reachable_unreachable_and_shrink_recovery() {
    let make = |p_n: usize, q_k: u32, dead_k: u32| {
        let src = format!(
            "v0 v1\n\
             procedure p\n  {}\n\
             procedure q\n  v1 += {q_k}\n\
             procedure dead\n  v1 += {dead_k}\n\
             procedure main\n  call p;\n  call q\n",
            fill_updates(p_n)
        );
        lower(&recant_syntax::parse(&src).expect("parse")).expect("lower")
    };

    let m0 = make(34_000, 1, 1);
    let m_q = make(34_000, 3, 1);
    let m_dead = make(34_000, 1, 3);
    let m_small = make(10, 1, 1);

    let c0 = wf::check(&m0).expect("wf0");
    let c_q = wf::check(&m_q).expect("wf q");
    let c_dead = wf::check(&m_dead).expect("wf dead");
    let c_small = wf::check(&m_small).expect("wf small");

    let cnt0 = Sizes::count_of(&c0).expect("cnt0");
    assert!(matches!(cnt0, Count::TooFar(_)));
    assert_eq!(cnt0.len(), None);

    let (cnt_q, rec_w) = measure(|| cnt0.recount(&c_q, Some(1)).expect("recount q"));
    let (of_q, of_w) = measure(|| Sizes::of(&c_q));
    assert!(matches!(of_q, Err(Error::TooFar { .. })));
    assert!(matches!(cnt_q, Count::TooFar(_)));
    assert_eq!(cnt_q.len(), None);
    assert!(
        rec_w.get(Unit::Compile) < of_w.get(Unit::Compile),
        "rec={} of={}",
        rec_w.get(Unit::Compile),
        of_w.get(Unit::Compile)
    );

    let cnt_dead = cnt0.recount(&c_dead, Some(2)).expect("recount dead");
    assert!(matches!(cnt_dead, Count::TooFar(_)));
    assert_eq!(cnt_dead.len(), None);

    let cnt_small = cnt0.recount(&c_small, Some(0)).expect("recount small");
    let want_small = compile(&c_small)
        .expect("compile small")
        .program
        .machine
        .prog
        .len();
    assert!(matches!(cnt_small, Count::Exact(_)));
    assert_eq!(cnt_small.len(), Some(want_small));
}

#[test]
fn long_index_incremental_matches_full_count_across_deltas_and_shifted_call_site() {
    let m0 = multi_proc_long_fixture();
    let c0 = wf::check(&m0).expect("wf0");
    let base = Sizes::of(&c0).expect("sizes0");
    let (res0, idx0) = count_with_index(base.layout, &base.parts);
    let idx0 = idx0.expect("long index");
    assert_eq!(res0, count(base.layout, &base.parts));

    let (res_same, idx_same) = count_incremental(base.layout, &base.parts, &base.parts, &idx0);
    let idx_same = idx_same.expect("same index");
    assert_eq!(res_same, res0);
    assert!(Arc::ptr_eq(&idx0, &idx_same));

    let (m_eq, proc_eq) = mutate_first_proc(&m0);
    let c_eq = wf::check(&m_eq).expect("wf eq");
    let rec_eq = base.recount(&c_eq, proc_eq).expect("recount eq");
    let (res_eq, _) = count_incremental(rec_eq.layout, &base.parts, &rec_eq.parts, &idx0);
    assert_eq!(res_eq, count(rec_eq.layout, &rec_eq.parts));
    assert_eq!(rec_eq.len(), Sizes::of(&c_eq).expect("of eq").len());

    let step = "v1 += 1;\n  v1 += 2;\n  v1 += 3;\n  v0 ^= v1";
    let m_len = multi_proc_with_step(step);
    let c_len = wf::check(&m_len).expect("wf len");
    let rec_len = base.recount(&c_len, Some(0)).expect("recount len");
    let (res_len, idx_len) = count_incremental(rec_len.layout, &base.parts, &rec_len.parts, &idx0);
    assert_eq!(res_len, count(rec_len.layout, &rec_len.parts));
    assert_eq!(rec_len.len(), Sizes::of(&c_len).expect("of len").len());
    let idx_len = idx_len.expect("idx_len");
    assert!(!Arc::ptr_eq(&idx0, &idx_len));

    let step = "if v0 == 0 then v1 += 1 else v1 += 2 fi v0 == 0";
    let m_topo = multi_proc_with_step(step);
    let c_topo = wf::check(&m_topo).expect("wf topo");
    let rec_topo = base.recount(&c_topo, Some(0)).expect("recount topo");
    let (res_topo, _) = count_incremental(rec_topo.layout, &base.parts, &rec_topo.parts, &idx0);
    assert_eq!(res_topo, count(rec_topo.layout, &rec_topo.parts));
    assert_eq!(rec_topo.len(), Sizes::of(&c_topo).expect("of topo").len());

    let mut shifted_parts = base.parts.clone();
    let p0 = Arc::make_mut(&mut shifted_parts[0]);
    let pass = p0.passes.last_mut().expect("p0 pass");
    let call_piece_idx = pass
        .pieces
        .iter()
        .position(|p| !p.calls.is_empty())
        .expect("call piece");
    let old_piece = pass.pieces[call_piece_idx].as_ref();
    let site_name = old_piece.calls[0][2].clone();
    let mut ls = old_piece.labels.clone();
    let site_label = ls
        .iter_mut()
        .find(|(l, _)| l == &site_name)
        .expect("site label");
    if site_label.1 + 1 < old_piece.len {
        site_label.1 += 1;
    } else {
        site_label.1 -= 1;
    }
    pass.pieces[call_piece_idx] = Arc::new(Piece {
        len: old_piece.len,
        labels: ls,
        shorts: old_piece.shorts.clone(),
        links: old_piece.links.clone(),
        calls: old_piece.calls.clone(),
        reads: old_piece.reads.clone(),
    });
    let (res_shift, idx_shift) = count_incremental(base.layout, &base.parts, &shifted_parts, &idx0);
    assert_eq!(res_shift, count(base.layout, &shifted_parts));
    if let Some(new_idx) = idx_shift {
        assert!(!Arc::ptr_eq(&idx0, &new_idx));
    }
}
