use super::count;
use crate::long;
use crate::regs::{Layout, link};
use crate::rules::asm::count_flow_piece;
use crate::rules::flows::CHUNK;
use crate::size::{NEAR, Sizes, Whole};
use crate::{compile, size::pass::Piece};
use recant_meter::{Unit, measure};
use recant_mir::ir::{Block, Expr, Instr, Module, UpdateOp};
use recant_mir::{lower::lower_contracted, park, wf};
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
        "spec/lang/ed2027/number_showcase.rc",
        "spec/lang/ed2027/sort_showcase.rc",
    ] {
        let m = load_shipped(rel);
        let c = wf::check(&m).expect("wf");
        let comp = compile(&c).expect("compile");
        let want = comp.program.machine.prog.len();
        let sizes = Sizes::of(&c).expect("sizes");
        assert_eq!(sizes.links_fit(), Ok(false), "{rel}");
        assert_eq!(sizes.long_len(), Some(want as u32), "{rel}");
        assert_eq!(sizes.len(), want, "{rel}");

        let (m2, proc_idx) = mutate_first_proc(&m);
        let c2 = wf::check(&m2).expect("wf2");
        let (local_res, local_w) = measure(|| sizes.local(&m2, proc_idx));
        assert!(matches!(local_res, Err(Whole::Links)), "{rel}");
        let (rec_res, rec_w) = measure(|| sizes.recount(&c2, proc_idx));
        let rec = rec_res.expect("recount");
        let (of2_res, of2_w) = measure(|| Sizes::of(&c2));
        let of2 = of2_res.expect("of2");
        assert_eq!(rec.len(), of2.len(), "{rel}");
        assert_eq!(rec.long_len(), Some(of2.len() as u32), "{rel}");
        assert_eq!(
            rec_w.get(Unit::Compile),
            local_w.get(Unit::Compile) + of2_w.get(Unit::Compile),
            "{rel}"
        );
    }
}

#[test]
fn ambiguous_missing_scratch_and_limit_fall_back() {
    let m = load_shipped("spec/lang/ed2027/number_showcase.rc");
    let c = wf::check(&m).expect("wf");
    let base = Sizes::of(&c).expect("sizes");
    assert!(count(base.layout, &base.parts).is_some());

    let scratch = Layout::scratch(2).expect("scratch");
    assert_eq!(count(scratch, &base.parts), None);

    let mut dup_parts = base.parts.clone();
    let pass = dup_parts[0].passes.last_mut().expect("pass");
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
    assert_eq!(count(base.layout, &dup_parts), None);

    let mut miss_parts = base.parts.clone();
    let pass = miss_parts[1].passes.last_mut().expect("p1");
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
    assert_eq!(count(base.layout, &miss_parts), None);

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
        let pass = coll_parts[0].passes.last_mut().expect("p0");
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
        assert_eq!(count(base.layout, &coll_parts), None);
    }

    let mut over_parts = base.parts.clone();
    let pass = over_parts[0].passes.last_mut().expect("p0");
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
    over_parts[0].len += bump;
    assert_eq!(count(base.layout, &over_parts), None);
}
