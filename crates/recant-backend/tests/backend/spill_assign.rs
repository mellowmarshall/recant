use recant_ast::runs::{Outcome as RunOutcome, runs};
use recant_backend::exec::Outcome;
use recant_backend::op::{Op, lines};
use recant_backend::regs::{Home, Layout};
use recant_backend::select::{Mode, Sel};
use recant_backend::spill::{Assigned, V, assign};
use recant_backend::{Error, compile, compile_mem};
use recant_emu::asm::assemble;
use recant_emu::machine::{Dir as EmuDir, Machine, Res, Trap};
use recant_emu::step::run_code;
use recant_mir::eval::{apply, eval};
use recant_mir::interp::{State, run_state};
use recant_mir::ir::{Dir, Expr, FlagOp, Instr, Link, Module, UpdateOp, Value};
use recant_mir::{lower::lower_contracted, wf};
use std::path::Path;

fn load_shipped(rel: &str) -> (Module, u32, Vec<recant_ast::runs::Run>) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(rel);
    let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {rel}: {e}"));
    let parsed = recant_syntax::contracts::parse_file(&path, &src)
        .unwrap_or_else(|ds| panic!("parse {rel}: {ds:?}"));
    let declared = parsed
        .arrays
        .iter()
        .map(|r| r.base.saturating_add(r.len))
        .max()
        .unwrap_or(0);
    let (m, _) = lower_contracted(&parsed).unwrap_or_else(|ds| panic!("lower {rel}: {ds:?}"));
    let uses_mem = m.procs.iter().chain([&m.main]).any(|p| {
        p.blocks
            .iter()
            .any(|b| b.body.iter().any(|i| matches!(i, Instr::Mem { .. })))
    });
    let msize = if uses_mem { declared } else { 0 };
    let vecs = runs(&src).unwrap_or_else(|e| panic!("runs {rel}: {e}"));
    (m, msize, vecs)
}

fn by_slot(e: &Expr, slots: &[Value]) -> Expr {
    let map = |x: &Expr| Box::new(by_slot(x, slots));
    match e {
        Expr::Lit(k) => Expr::Lit(*k),
        Expr::Val(v) => Expr::Val(Value(slots.iter().position(|w| w == v).unwrap_or(0) as u32)),
        Expr::Bin(op, a, b) => Expr::Bin(*op, map(a), map(b)),
        Expr::Not(a) => Expr::Not(map(a)),
        Expr::Shift(op, a, k) => Expr::Shift(*op, map(a), *k),
        Expr::Wide(lane, args) => Expr::Wide(*lane, Box::new(args.each_ref().map(|a| *map(a)))),
    }
}

fn select_update(
    layout: Layout,
    op: UpdateOp,
    d: usize,
    e: &Expr,
    mode: Mode,
) -> Option<Vec<Op<V>>> {
    let reg = |v: Value| V::Var(v.0 as usize);
    let mut sel = Sel::new(&reg, mode);
    sel.names(layout, Some(V::Var(d)), e);
    sel.update(op, V::Var(d), e);
    sel.finish().ok()
}

fn select_cond(layout: Layout, cond: &Expr, mode: Mode) -> Option<Vec<Op<V>>> {
    let reg = |v: Value| V::Var(v.0 as usize);
    let mut sel = Sel::new(&reg, mode);
    sel.names(layout, None, cond);
    sel.xor_into(V::Cond, cond);
    sel.finish().ok()
}

fn renumber_temps(code: &[Op<V>], f: impl Fn(u32) -> u32) -> Vec<Op<V>> {
    code.iter()
        .map(|o| {
            o.map(|v| match v {
                V::Temp(t) => V::Temp(f(t)),
                other => other,
            })
        })
        .collect()
}

fn has_temp(code: &[Op<V>]) -> bool {
    code.iter()
        .any(|o| o.regs().into_iter().any(|v| matches!(v, V::Temp(_))))
}

fn fits_direct(code: &[Op<V>], layout: Layout) -> bool {
    code.iter().all(|o| {
        o.regs().into_iter().all(|v| match v {
            V::Zero => true,
            V::Cond => !layout.is_scratch(),
            V::Var(i) => matches!(layout.home(i), Home::Reg(_)),
            V::Temp(j) => j < layout.temp_regs(),
        })
    })
}

fn assert_renumber_parity(what: &str, code: &[Op<V>], layout: Layout) -> Assigned {
    let dense = assign(code, layout).unwrap_or_else(|e| panic!("{what}: dense failed: {e}"));
    let baseline = if fits_direct(code, layout) {
        let over = renumber_temps(code, |t| layout.temp_regs() + t);
        assign(&over, layout).unwrap_or_else(|e| panic!("{what} (over): failed: {e}"))
    } else {
        assign(code, layout).unwrap_or_else(|e| panic!("{what}: spilled baseline failed: {e}"))
    };
    let asc = renumber_temps(code, |t| 100_000_000u32.wrapping_add(t.wrapping_mul(997)));
    let desc = renumber_temps(code, |t| u32::MAX - t.wrapping_mul(1_000_003));
    let mixed = renumber_temps(code, |t| match t {
        0 => u32::MAX,
        1 => 0,
        n => 500_000_000u32 ^ n.wrapping_mul(2_654_435_761),
    });
    for (tag, sparse_code) in [("asc", asc), ("desc", desc), ("mixed", mixed)] {
        let sparse = assign(&sparse_code, layout)
            .unwrap_or_else(|e| panic!("{what} ({tag}): sparse failed: {e}"));
        assert_eq!(sparse.ops, baseline.ops, "{what} ({tag}): ops diverged");
        assert_eq!(
            sparse.slots, baseline.slots,
            "{what} ({tag}): slots diverged"
        );
    }
    dense
}

fn assert_store_and_clean(what: &str, m: &Machine, layout: Layout, slots: u32, want: &[u32]) {
    for (i, &w) in want.iter().enumerate() {
        let got = match layout.home(i) {
            Home::Reg(r) => m.reg(r),
            Home::Word(a) => m.mem[a as usize],
        };
        assert_eq!(got, w, "{what}: var {i} mismatch");
    }
    for r in layout.pool() {
        assert_eq!(m.reg(r), 0, "{what}: pool reg {r} nonzero");
    }
    assert_eq!(m.reg(layout.addr()), 0, "{what}: r29 nonzero");
    assert_eq!(m.reg(layout.cond()), 0, "{what}: cond nonzero");
    for s in 0..slots {
        assert_eq!(
            m.mem[layout.slot(s) as usize],
            0,
            "{what}: slot {s} nonzero"
        );
    }
}

fn verify_update_on_emu(
    what: &str,
    assigned: &Assigned,
    layout: Layout,
    op: UpdateOp,
    d: usize,
    expr_by_slot: &Expr,
    start: &[u32],
) {
    let rhs = eval(expr_by_slot, &|v| start.get(v.0 as usize).copied())
        .unwrap_or_else(|| panic!("{what}: R-MIR eval returned None"));
    let mut want = start.to_vec();
    want[d] = apply(op, want[d], rhs);

    let insts: Vec<_> = assigned.ops.iter().map(|o| o.inst()).collect();
    let mut asm = lines(&insts);
    asm.push_str("HALT\n");
    let prog = assemble(&asm).unwrap_or_else(|e| panic!("{what}: assemble failed: {e}"));
    let mut m = prog.machine.clone();
    let needed_mem = layout.msize().max(
        layout
            .frame()
            .saturating_add(layout.msize())
            .saturating_add(assigned.slots)
            .saturating_add(16),
    ) as usize;
    if m.mem.len() < needed_mem {
        m.mem.resize(needed_mem, 0);
    }
    for (i, &w) in start.iter().enumerate() {
        match layout.home(i) {
            Home::Reg(r) => m.set_reg(r, w),
            Home::Word(a) => m.mem[a as usize] = w,
        }
    }
    m.dir = EmuDir::Forward;
    m.pc = 0;

    let mut after = match run_code(1_000_000, Res::Run(m), prog.code(), |_| {}) {
        Res::Stop(Trap::THalt, m) => m,
        Res::Stop(t, _) => panic!("{what}: forward trapped with {t:?}"),
        Res::Run(_) => panic!("{what}: forward hit step limit"),
    };
    assert_store_and_clean(
        &format!("{what} fwd"),
        &after,
        layout,
        assigned.slots,
        &want,
    );

    after.dir = EmuDir::Backward;
    let back = match run_code(1_000_000, Res::Run(after), prog.code(), |_| {}) {
        Res::Stop(Trap::TPc, m) if m.pc == 0 => m,
        Res::Stop(t, m) => panic!("{what}: backward trapped with {t:?} at pc {}", m.pc),
        Res::Run(_) => panic!("{what}: backward hit step limit"),
    };
    assert_store_and_clean(&format!("{what} bwd"), &back, layout, assigned.slots, start);
}

fn check_link_cond(tag: &str, link: &Link, layout: Layout, counts: &mut [usize; 3]) {
    if let Link::Fork(fork) = link {
        let e = by_slot(&fork.cond, &fork.values.to_vec());
        if let Some(vops) = select_cond(layout, &e, Mode::Keep)
            && has_temp(&vops)
        {
            let assigned = assert_renumber_parity(tag, &vops, layout);
            if fits_direct(&vops, layout) {
                counts[0] += 1;
            } else {
                counts[1] += 1;
                if assigned.slots > 0 {
                    counts[2] += 1;
                }
            }
        }
    }
}

#[test]
fn shipped_spilled_programs_match_under_sparse_temp_renumbering_and_emulator() {
    let programs = [
        "spec/lang/ed2027/stdlib_v2_showcase.rc",
        "spec/lang/ed2027/bignum_showcase.rc",
        "spec/lang/examples/scoped/fft8_q15.rc",
    ];
    let mut counts = [0usize; 3];
    let mut emu_checked_no_slots = 0usize;
    let mut emu_checked_with_slots = 0usize;

    for rel in programs {
        let (m, msize, vecs) = load_shipped(rel);
        let checked = wf::check(&m).unwrap_or_else(|e| panic!("wf {rel}: {e:?}"));
        let compiled =
            compile_mem(&checked, msize).unwrap_or_else(|e| panic!("compile {rel}: {e}"));
        let layout = compiled.layout;
        assert!(layout.is_spilled(), "{rel}: expected spilled layout");

        let nvars = m.vars.len();
        for (idx, r) in vecs.iter().enumerate() {
            let s0 = State::flat(nvars, &r.start).expect("flat state");
            let end = run_state(&checked, Dir::Forward, r.fuel, r.budget, s0)
                .unwrap_or_else(|e| panic!("{rel} run {idx}: R-MIR forward failed: {e}"));
            let end_words = end.words();
            if let RunOutcome::Ok(want) = &r.want {
                assert_eq!(
                    &end_words, want,
                    "{rel} run {idx}: R-MIR matches run vector"
                );
            }
            let fwd = compiled.run(compiled.load(&r.start, EmuDir::Forward), 50_000_000);
            assert_eq!(
                fwd,
                Outcome::Done(end_words.clone()),
                "{rel} run {idx}: emulator forward"
            );
            let back_mir = run_state(&checked, Dir::Backward, r.fuel, r.budget, end)
                .unwrap_or_else(|e| panic!("{rel} run {idx}: R-MIR backward failed: {e}"));
            assert_eq!(back_mir.words(), r.start, "{rel} run {idx}: R-MIR backward");
            let bwd = compiled.run(compiled.load(&end_words, EmuDir::Backward), 50_000_000);
            assert_eq!(
                bwd,
                Outcome::Done(r.start.clone()),
                "{rel} run {idx}: emulator backward"
            );
        }

        let start: Vec<u32> = (0..nvars)
            .map(|i| ((i as u32).wrapping_mul(0x0001_0003) ^ 0x0000_5a31) | 1)
            .collect();

        for (pi, proc) in m.procs.iter().chain([&m.main]).enumerate() {
            for (bi, block) in proc.blocks.iter().enumerate() {
                let mut slots = block.head.values().to_vec();
                check_link_cond(
                    &format!("{rel} p{pi} b{bi} head"),
                    &block.head,
                    layout,
                    &mut counts,
                );
                for (si, instr) in block.body.iter().enumerate() {
                    match instr {
                        Instr::Update { op, dst, src, e } => {
                            let d = slots.iter().position(|w| w == src).unwrap_or(0);
                            let expr_s = by_slot(e, &slots);
                            for (mtag, mode) in [
                                ("keep", Mode::Keep),
                                (
                                    "uncomp",
                                    Mode::Uncompute {
                                        cap: layout.temp_regs(),
                                    },
                                ),
                            ] {
                                let Some(vops) = select_update(layout, *op, d, &expr_s, mode)
                                else {
                                    continue;
                                };
                                let tag = format!("{rel} p{pi} b{bi} s{si} {mtag}");
                                let assigned = assert_renumber_parity(&tag, &vops, layout);
                                let direct = fits_direct(&vops, layout);
                                if has_temp(&vops) {
                                    if direct {
                                        counts[0] += 1;
                                    } else {
                                        counts[1] += 1;
                                        if assigned.slots > 0 {
                                            counts[2] += 1;
                                        }
                                    }
                                }
                                let can_emu =
                                    !assigned.ops.iter().any(|o| matches!(o, Op::AssertZero(_)));
                                if !direct && can_emu {
                                    if assigned.slots > 0 && emu_checked_with_slots < 8 {
                                        verify_update_on_emu(
                                            &tag, &assigned, layout, *op, d, &expr_s, &start,
                                        );
                                        emu_checked_with_slots += 1;
                                    } else if assigned.slots == 0
                                        && has_temp(&vops)
                                        && emu_checked_no_slots < 8
                                    {
                                        verify_update_on_emu(
                                            &tag, &assigned, layout, *op, d, &expr_s, &start,
                                        );
                                        emu_checked_no_slots += 1;
                                    }
                                }
                            }
                            slots[d] = *dst;
                        }
                        Instr::Swap { dst, src } => {
                            let a = slots.iter().position(|w| w == &src.0).unwrap_or(0);
                            let b = slots.iter().position(|w| w == &src.1).unwrap_or(0);
                            slots[a] = dst.0;
                            slots[b] = dst.1;
                        }
                        Instr::Mem { op, dst, src, addr } => {
                            let d = slots.iter().position(|w| w == src).unwrap_or(0);
                            let addr_s = by_slot(addr, &slots);
                            let reg = |v: Value| V::Var(v.0 as usize);
                            let mut sel = Sel::new(&reg, Mode::Keep);
                            sel.names(layout, Some(V::Var(d)), &addr_s);
                            sel.mem(*op, V::Var(d), &addr_s, (msize > 0).then_some(msize as u16));
                            if let Ok(vops) = sel.finish() {
                                let tag = format!("{rel} p{pi} b{bi} s{si} mem");
                                let assigned = assert_renumber_parity(&tag, &vops, layout);
                                if has_temp(&vops) && !fits_direct(&vops, layout) {
                                    counts[1] += 1;
                                    if assigned.slots > 0 {
                                        counts[2] += 1;
                                    }
                                }
                            }
                            slots[d] = *dst;
                        }
                        Instr::Flag { dst, src, .. } => {
                            let d = slots.iter().position(|w| w == src).unwrap_or(0);
                            slots[d] = *dst;
                        }
                        Instr::Call { results, .. } => {
                            slots = results.to_vec();
                        }
                    }
                }
                check_link_cond(
                    &format!("{rel} p{pi} b{bi} tail"),
                    &block.tail,
                    layout,
                    &mut counts,
                );
            }
        }
    }

    assert!(counts[0] > 0, "expected direct ops with temporaries");
    assert!(counts[1] > 0, "expected spilled ops with temporaries");
    assert!(counts[2] > 0, "expected spilled ops using temporary slots");
    assert!(
        emu_checked_no_slots > 0,
        "expected emulator checks on spilled ops without slots"
    );
    assert!(
        emu_checked_with_slots > 0,
        "expected emulator checks on spilled ops with slots"
    );
}

#[test]
fn sparse_temp_boundary_preserves_spilled_routing_flags_and_errors() {
    let (m, msize, _) = load_shipped("spec/lang/ed2027/stdlib_v2_showcase.rc");
    let checked = wf::check(&m).expect("wf");
    let layout = compile_mem(&checked, msize).expect("compile").layout;
    assert!(layout.is_spilled());

    let resident = (0..layout.vars())
        .find(|&i| matches!(layout.home(i), Home::Reg(_)))
        .expect("resident var");
    let other_resident = (0..layout.vars())
        .find(|&i| i != resident && matches!(layout.home(i), Home::Reg(_)))
        .expect("second resident var");

    let e = Expr::Bin(
        recant_mir::ir::BinOp::Add,
        Box::new(Expr::Val(Value(other_resident as u32))),
        Box::new(Expr::Lit(7)),
    );
    let base_ops = select_update(layout, UpdateOp::Xor, resident, &e, Mode::Keep).expect("sel");
    assert!(has_temp(&base_ops));
    assert!(fits_direct(&base_ops, layout));

    let just_over = renumber_temps(&base_ops, |t| layout.temp_regs() + t);
    let huge = renumber_temps(&base_ops, |t| u32::MAX - t);
    let a_over = assign(&just_over, layout).expect("over cap spills");
    let a_huge = assign(&huge, layout).expect("u32::MAX spills");
    assert_eq!(a_huge.ops, a_over.ops);
    assert_eq!(a_huge.slots, a_over.slots);

    let start: Vec<u32> = (0..layout.vars()).map(|i| (i as u32 + 1) * 19).collect();
    verify_update_on_emu(
        "resident_only_sparse_temp",
        &a_huge,
        layout,
        UpdateOp::Xor,
        resident,
        &e,
        &start,
    );

    let with_unused_flag_dense = [
        Op::Xori(V::Temp(layout.temp_regs()), 5),
        Op::Xor(V::Var(resident), V::Temp(layout.temp_regs())),
        Op::Flag(FlagOp::Park { z: false }, V::Var(resident), V::Temp(0)),
        Op::Xori(V::Temp(layout.temp_regs()), 5),
    ];
    let with_unused_flag_sparse = [
        Op::Xori(V::Temp(u32::MAX), 5),
        Op::Xor(V::Var(resident), V::Temp(u32::MAX)),
        Op::Flag(FlagOp::Park { z: false }, V::Var(resident), V::Temp(0)),
        Op::Xori(V::Temp(u32::MAX), 5),
    ];
    let f_dense = assign(&with_unused_flag_dense, layout).expect("dense flag");
    let f_sparse = assign(&with_unused_flag_sparse, layout).expect("sparse flag");
    assert_eq!(f_sparse.ops, f_dense.ops);
    assert_eq!(f_sparse.slots, f_dense.slots);

    let simple_src = "v0 v1\nprocedure main\n  v0 += v1\n";
    let simple_m = recant_mir::lower::lower(&recant_syntax::parse(simple_src).unwrap()).unwrap();
    let simple_l = compile(&wf::check(&simple_m).unwrap()).unwrap().layout;
    assert!(!simple_l.is_spilled());
    let too_many = [
        Op::Xori(V::Temp(100), 1),
        Op::Xor(V::Var(0), V::Temp(100)),
        Op::Xori(V::Temp(100), 1),
    ];
    assert_eq!(
        assign(&too_many, simple_l).unwrap_err(),
        Error::TooManyTemporaries {
            vars: simple_l.vars(),
            need: 101,
        }
    );
    let largest = renumber_temps(&too_many, |_| u32::MAX);
    assert_eq!(
        assign(&largest, simple_l).unwrap_err(),
        Error::TooManyTemporaries {
            vars: simple_l.vars(),
            need: u32::MAX,
        }
    );
}
