use super::calls::ok_starts;
use super::*;

/// The first value `ins` defines (scheduling and rethreading keep it).
fn first_def(ins: &Instr) -> Value {
    match ins {
        Instr::Update { dst, .. } | Instr::Mem { dst, .. } | Instr::Flag { dst, .. } => *dst,
        Instr::Swap { dst, .. } => dst.0,
        Instr::Call { results, .. } => results.at(0),
    }
}

/// The order of `chain`'s superblock nodes (in [`guards::dag`] layout) as
/// scheduled in `q`, instructions matched by the first value they define.
fn chain_order(p: &Proc, q: &Proc, chain: &Chain, dag: &Dag) -> Vec<usize> {
    let mut at: HashMap<Value, usize> = HashMap::new();
    let mut idx = 0usize;
    for (k, &bi) in chain.members.iter().enumerate() {
        idx += usize::from(k > 0);
        for ins in &p.blocks[bi].body {
            at.insert(first_def(ins), idx);
            idx += 1;
        }
    }
    assert_eq!(idx, dag.nodes.len(), "{}: superblock layout", p.name);
    let guards: Vec<usize> = dag
        .nodes
        .iter()
        .filter(|n| n.is_guard)
        .map(|n| n.idx)
        .collect();
    let mut order = Vec::with_capacity(idx);
    for (k, &bi) in chain.members.iter().enumerate() {
        if k > 0 {
            order.push(guards[k - 1]);
        }
        order.extend(q.blocks[bi].body.iter().map(|i| at[&first_def(i)]));
    }
    order
}

/// Every chain of `p`, as scheduled in `q`, is a topological order of its
/// guarded superblock DAG with every head and arm unchanged; returns the
/// chain member blocks.
pub(super) fn assert_chains_hazard_free(
    name: &str,
    p: &Proc,
    q: &Proc,
    calls: &Footprints,
) -> HashSet<usize> {
    let mut members = HashSet::new();
    for chain in guards::chains(p) {
        let dag = guards::dag(p, &chain, calls);
        let order = chain_order(p, q, &chain, &dag);
        dag.verify_order(&order)
            .unwrap_or_else(|e| panic!("{name} {} chain {:?}: {e}", p.name, chain.members));
        for &bi in &chain.members {
            assert_eq!(
                p.blocks[bi].head, q.blocks[bi].head,
                "{name} {} b{bi}",
                p.name
            );
        }
        for &bi in chain.arms.iter().flatten() {
            assert_eq!(p.blocks[bi], q.blocks[bi], "{name} {} arm b{bi}", p.name);
        }
        members.extend(chain.members.iter().copied());
    }
    members
}

/// Blocks Pass 3 changes in `rep` that belong to an assertion-diamond chain.
fn chain_blocks_changed(m: &Module, rep: &recant_opt::sched::SchedReport) -> usize {
    let members: HashSet<(String, usize)> = m
        .procs
        .iter()
        .chain([&m.main])
        .flat_map(|p| {
            guards::chains(p)
                .into_iter()
                .flat_map(|c| c.members)
                .map(|b| (p.name.clone(), b))
        })
        .collect();
    rep.blocks
        .iter()
        .filter(|b| b.changed && members.contains(&(b.proc.clone(), b.block)))
        .count()
}

/// Pass 3 slice 3 (#920): every #44 stdlib kernel's assertion-only diamonds
/// (native array bounds checks, `local`/`delocal` zero checks) form chains
/// that Pass 3 schedules as guarded superblocks. `crc32_byte`, `siphash_round`,
/// `pid_struct`, and `fir_array` gain modelled pairs across bounds-check and
/// bare zero-check guards (#2211); `popcount` cannot (its only chained updates
/// sit alone between guards). Forward and backward R-MIR and `recant-emu`
/// runs stay bit-exact.
#[test]
fn assertion_diamond_chains_schedule_as_guarded_superblocks_with_parity() {
    let mut gained = Vec::new();
    for (name, src, msize, fuel) in STDLIB {
        let orig = lowered(src);
        let chains: usize = orig
            .procs
            .iter()
            .chain([&orig.main])
            .map(|p| guards::chains(p).len())
            .sum();
        assert!(
            chains > 0,
            "{name}: every stdlib kernel has assertion diamonds"
        );
        let (out, rep) = schedule(&orig);
        let changed = chain_blocks_changed(&orig, &rep);
        println!(
            "pass3-s3 {name} (UNCALIBRATED [I] weights): {chains} chains, {changed} chain blocks \
             changed of {} changed, pairs {} -> {}, clean {} -> {}, peak slot load {} -> {}",
            rep.blocks_changed,
            rep.pairs_before,
            rep.pairs_after,
            rep.clean_pairs_before,
            rep.clean_pairs_after,
            rep.peak_load_before,
            rep.peak_load_after
        );
        if changed > 0 {
            assert!(
                rep.pairs_after > rep.pairs_before,
                "{name}: pairs {} -> {}",
                rep.pairs_before,
                rep.pairs_after
            );
            gained.push(name);
        }
        assert_rmir_and_emu_bijection(name, &orig, &out, msize, fuel, &ok_starts(name, src));
    }
    assert_eq!(
        gained,
        ["crc32_byte", "siphash_round", "pid_struct", "fir_array"]
    );
}

/// The chain of `p` whose last member ends the procedure.
fn end_chain(p: &Proc) -> Chain {
    guards::chains(p)
        .into_iter()
        .find(|c| {
            matches!(
                p.blocks[*c.members.last().expect("members")].tail,
                Link::Ends(_)
            )
        })
        .expect("end chain")
}

/// Pass 3 slice 3 (#920): a guard node reads exactly the slots of its exit
/// assertion and is an issue boundary; moving a write of a guarded slot
/// across its assertion (either way) or a memory access across a guard is a
/// hazard the superblock DAG refuses.
#[test]
fn guard_nodes_refuse_moving_guarded_writes_and_memory_across_assertions() {
    let crc = lowered(CRC32_BYTE);
    let calls = Footprints::of(&crc);
    let (b_slot, i_slot) = (3usize, 4usize);

    // `crc32_byte`: `st.reg ^= byte & 0xFF` | assert `b == 0` | `b ^= 0`.
    let proc = &crc.procs[0];
    let head = &guards::chains(proc)[0];
    assert_eq!(head.members, [0, 3]);
    let dag = guards::dag(proc, head, &calls);
    assert_eq!(dag.nodes.len(), 3);
    let g = &dag.nodes[1];
    assert!(g.is_guard && g.writes.is_empty() && g.island == Island::Barrier);
    assert_eq!(g.reads, [b_slot]);
    assert!(!dag.can_pair(0, 1) && !dag.can_pair(1, 2) && dag.can_pair(0, 2));
    let err = dag
        .verify_order(&[0, 2, 1])
        .expect_err("write of b hoisted above its assertion");
    assert_eq!(
        (err.earlier, err.later, err.kind),
        (1, 2, Some(HazardKind::War))
    );
    dag.verify_order(&[1, 0, 2])
        .expect("st.reg crosses the guard");
    // `b == 0` is a bare direct-zero guard (#2211): no leading `XORI` and no
    // trailing clear op, so source order has 0 pairs while sinking `st.reg`
    // below the guard pairs `st.reg ^= byte & 0xFF` with `b ^= 0` (1 pair, 3 reads).
    assert!(
        !g.guard_lead && !g.guard_trail && !g.uses_temp,
        "direct-zero guard emits bare BNZ + CBNZ"
    );
    assert_eq!(ScheduleScore::of_order(&dag, &[0, 1, 2]).pairs, 0);
    assert_eq!(ScheduleScore::of_order(&dag, &[1, 0, 2]).pairs, 1);

    // `main`: `i ^= LAST_BYTE` | assert `i == 0` | `out ^= ~ctx.reg`.
    let tail = end_chain(&crc.main);
    let dag = guards::dag(&crc.main, &tail, &calls);
    assert!(dag.nodes[1].is_guard && dag.nodes[1].reads == [i_slot]);
    let err = dag
        .verify_order(&[1, 0, 2])
        .expect_err("write of i sunk below its assertion");
    assert_eq!(
        (err.earlier, err.later, err.kind),
        (0, 1, Some(HazardKind::Raw))
    );

    // `main`'s loop body: bounds check `i < 4` before `byte ^= msg[i]`.
    let body = guards::chains(&crc.main)
        .into_iter()
        .find(|c| c.members.len() > 4)
        .expect("loop body chain");
    let dag = guards::dag(&crc.main, &body, &calls);
    let mem = dag
        .nodes
        .iter()
        .position(|n| n.is_mem)
        .expect("memory access");
    let guard = mem - 1;
    assert!(dag.nodes[guard].is_guard && dag.nodes[guard].reads == [i_slot]);
    assert!(
        dag.nodes[guard].guard_lead && dag.nodes[guard].guard_trail && dag.nodes[guard].uses_temp,
        "bounds check i < 4 emits leading XORI and trailing clear op"
    );
    assert_eq!(dag.hazard_between(guard, mem), Some(HazardKind::GuardOrder));
    let mut order: Vec<usize> = (0..dag.nodes.len()).collect();
    order.swap(guard, mem);
    let err = dag
        .verify_order(&order)
        .expect_err("memory access hoisted above its bounds check");
    assert_eq!(err.kind, Some(HazardKind::GuardOrder));
    for (u, n) in dag.nodes.iter().enumerate().filter(|(_, n)| n.is_guard) {
        for (v, w) in dag.nodes.iter().enumerate().skip(u + 1) {
            if w.is_ordered_effect() {
                assert!(
                    dag.hazard_between(u, v).is_some(),
                    "guard {u} vs effect {v}"
                );
            }
        }
        assert!(n.preds.iter().all(|&q| q < u) && n.succs.iter().all(|&q| q > u));
    }

    // With bare direct-zero guards (#2211), the scheduled kernel pairs across
    // both `proc[0]` and `main`'s end chain while leaving the already-optimal
    // loop-body chain unchanged (no stop moves).
    let (out, _) = schedule(&crc);
    assert_eq!(out.procs[0].blocks[0].body.len(), 0);
    assert_eq!(out.procs[0].blocks[3].body.len(), 2);
    assert_eq!(out.main.blocks[tail.members[0]].body.len(), 2);
    assert_eq!(out.main.blocks[tail.members[1]].body.len(), 0);
    for &bi in &body.members {
        assert_eq!(out.main.blocks[bi], crc.main.blocks[bi]);
    }
}

/// `chain`'s blocks of `m`'s `main` (and their diamonds' arms) as a
/// standalone `main`: first head as `begin`, last tail as `end`.
fn chain_main(m: &Module, chain: &Chain) -> Module {
    let mut blocks: Vec<_> = chain
        .members
        .iter()
        .map(|&b| (*m.main.blocks[b]).clone())
        .collect();
    blocks[0].head = Link::Ends(blocks[0].head.values().clone());
    let last = blocks.last_mut().expect("members");
    last.tail = Link::Ends(last.tail.values().clone());
    blocks.extend(
        chain
            .arms
            .iter()
            .flatten()
            .map(|&a| (*m.main.blocks[a]).clone()),
    );
    Module {
        vars: m.vars.clone(),
        procs: m.procs.clone(),
        main: Proc {
            borrowed: Vec::new(),
            name: "chain".to_string(),
            blocks: blocks.into_iter().map(Arc::new).collect(),
        },
    }
}

/// Forward and backward runs of `a` and `b` agree exactly (words or stop
/// kind) from every store in `starts`.
fn assert_same_runs(
    what: &str,
    a: &Module,
    b: &Module,
    (fuel, budget): (u32, u32),
    starts: &[Vec<u32>],
) {
    let (ca, cb) = (wf::check(a).expect("wf"), wf::check(b).expect("wf"));
    for st in starts {
        for dir in [Dir::Forward, Dir::Backward] {
            assert_eq!(
                run(&ca, dir, fuel, budget, st),
                run(&cb, dir, fuel, budget, st),
                "{what}: {dir:?} from {st:x?}"
            );
        }
    }
}

/// Pass 3 slice 3 (#920) regression: an R-MIR link may permute slots.
/// Swapping `i` and `byte` on the `if 1` tail of the bounds-check diamond
/// after `call crc32_byte(ctx, byte)` in `crc32_byte.rc`'s `main` (block 13)
/// keeps the module well formed and park-clean; that diamond is not
/// transparent, so the chain ends at block 13, and the scheduled module
/// stops exactly as the original (forward `SAssert` from the review's
/// input, not `SMem`), as a whole and on the original chain's extent.
#[test]
fn permuted_diamond_links_end_chains_and_keep_exact_stops() {
    let clean = lowered(CRC32_BYTE);
    let mut crc = clean.clone();
    let (i_slot, byte_slot) = (4usize, 5usize);
    let blk = Arc::make_mut(&mut crc.main.blocks[13]);
    assert!(matches!(&blk.body[..], [Instr::Call { .. }]));
    let Link::Fork(f) = &mut blk.tail else {
        panic!("block 13 ends with the `if 1` entry test");
    };
    assert_eq!(f.cond, Expr::Lit(1));
    f.values.edit(|l| l.swap(i_slot, byte_slot));
    let ca = wf::check(&crc).expect("a permuting link is well formed");
    park::check(&ca).expect("and park-clean");

    // The permuted diamond is not matched: block 13 ends its chain, and its
    // join starts a new one.
    let wide = guards::chains(&clean.main)
        .into_iter()
        .find(|c| c.members.contains(&13))
        .expect("the clean loop-body chain");
    assert_eq!(wide.members, [4, 7, 10, 13, 16, 19, 22]);
    let split = guards::chains(&crc.main);
    let c13 = split
        .iter()
        .find(|c| c.members.contains(&13))
        .expect("chain of 13");
    assert_eq!(c13.members, [4, 7, 10, 13]);
    assert!(split.iter().any(|c| c.members.first() == Some(&16)));

    let calls = Footprints::of(&crc);
    let (out, rep) = schedule(&crc);
    assert!(rep.blocks_changed > 0, "the other chains still schedule");
    let cb = wf::check(&out).expect("scheduled wf");
    park::check(&cb).expect("scheduled park");
    assert_chains_hazard_free("permuted crc32_byte", &crc.main, &out.main, &calls);
    assert_eq!(
        out.main.blocks[13], crc.main.blocks[13],
        "the permuting link is kept"
    );

    let review = vec![0, 0, 0, 0, 0, 0, 49, 50, 51, 52];
    assert_eq!(run(&ca, Dir::Forward, 16, 16, &review), Err(Stop::Assert));
    assert_eq!(run(&cb, Dir::Forward, 16, 16, &review), Err(Stop::Assert));
    let mut starts = vec![
        review,
        vec![0, 0, 0, 0, 0, 0, 97, 98, 99, 100],
        vec![u32::MAX, 0, 0, 0, 0, 0, 49, 50, 51, 52],
        vec![0x641c_1f5c, 4, 0x9be3_e0a3, 0, 0, 0, 49, 50, 51, 52],
    ];
    let mut z: u32 = 0x9e37_79b9;
    for k in 0..12u32 {
        let mut st: Vec<u32> = (0..10)
            .map(|_| {
                z ^= z << 13;
                z ^= z >> 17;
                z ^= z << 5;
                z
            })
            .collect();
        st[i_slot] %= 6;
        if k % 2 == 0 {
            st[3] = 0;
            st[byte_slot] = 0;
        }
        starts.push(st);
    }
    assert_same_runs("permuted crc32_byte", &crc, &out, (16, 16), &starts);

    // The review's extracted chain (the clean chain's extent).
    let (xa, xb) = (chain_main(&crc, &wide), chain_main(&out, &wide));
    let cx = wf::check(&xa).expect("chain wf");
    let edge = vec![u32::MAX, 0, 0, 0, 0, 0, 49, 50, 51, 52];
    assert_eq!(run(&cx, Dir::Forward, 64, 0, &edge), Err(Stop::Assert));
    for budget in [0, 16] {
        assert_same_runs("permuted chain", &xa, &xb, (64, budget), &starts);
    }

    // A permutation on a chain's last tail (fir_array's loop exit test, not a
    // diamond link) leaves the chain whole; re-emission renames each value
    // to the live value of its own slot, so the chain schedules and keeps the
    // permutation with exact runs.
    let fir = lowered(FIR_ARRAY);
    let fir_wide = guards::chains(&fir.main)
        .into_iter()
        .max_by_key(|c| c.members.len())
        .expect("fir_array loop-body chain");
    let last_bi = *fir_wide.members.last().expect("last member");
    let mut tail_perm = fir.clone();
    let Link::Fork(f) = &mut Arc::make_mut(&mut tail_perm.main.blocks[last_bi]).tail else {
        panic!("last chain block ends with the loop exit test");
    };
    f.values.edit(|l| l.swap(0, 2));
    let ct = wf::check(&tail_perm).expect("a permuting loop tail is well formed");
    park::check(&ct).expect("and park-clean");
    let fir_calls = Footprints::of(&tail_perm);
    let chain = guards::chains(&tail_perm.main)
        .into_iter()
        .find(|c| c.members.contains(&last_bi))
        .expect("fir_array loop-body chain");
    assert_eq!(chain.members, fir_wide.members);
    let (tout, trep) = schedule(&tail_perm);
    assert!(
        chain
            .members
            .iter()
            .any(|&b| tout.main.blocks[b] != tail_perm.main.blocks[b]),
        "the chain still schedules: {} blocks changed",
        trep.blocks_changed
    );
    assert_chains_hazard_free(
        "tail-permuted fir_array",
        &tail_perm.main,
        &tout.main,
        &fir_calls,
    );
    let fir_starts = ok_starts("fir_array", FIR_ARRAY);
    assert_same_runs(
        "tail-permuted fir_array",
        &tail_perm,
        &tout,
        (16, 16),
        &fir_starts,
    );
    let (ya, yb) = (chain_main(&tail_perm, &chain), chain_main(&tout, &chain));
    assert_same_runs("tail-permuted chain", &ya, &yb, (64, 0), &fir_starts);
}

/// #941: in `pid_step`'s exit chain of `signed_pid_loop.rc`, moving
/// `old_prev <=> s.prev` ahead of the `delocal err` zero check gains no pair
/// and issues `SUB r17, r11 | SWAP r13, r5`: 4 register-file operand reads
/// in one group against the original 3 (`SUB r17, r11 | XORI r16, 1`), which
/// raised the unstaggered peak tank load. Pass 3 keeps the superblock's read
/// peak, its run lines hold, and the scheduled module stays bit-exact.
#[test]
fn signed_pid_loop_exit_chain_never_raises_the_id_read_peak() {
    let name = "signed_pid_loop";
    let (msize, fuel) = (161, 32);
    let orig = lowered(SIGNED_PID_LOOP);
    let calls = Footprints::of(&orig);
    let pid = orig
        .procs
        .iter()
        .position(|p| p.name.starts_with("pid_step"));
    let p = &orig.procs[pid.expect("pid_step")];
    let chain = end_chain(p);
    let mut dag = guards::dag(p, &chain, &calls);
    let last = &p.blocks[*chain.members.last().expect("members")];
    dag.exit = Exit::of(&orig, p, &last.tail);
    assert_eq!(dag.exit, Exit::Return, "pid_step is a leaf");
    let (order, before, after) = schedule_dag(&dag, &SchedConfig::default());
    dag.verify_order(&order).expect("hazard-free");
    assert_eq!(before.peak_reads, 3, "{name}: original read peak");
    assert!(after.pairs >= before.pairs && after.peak_reads <= before.peak_reads);

    // The zero check is the last guard; the swap follows it in source order.
    let zero = dag.nodes.iter().rposition(|n| n.is_guard).expect("guard");
    let swap = dag.nodes.iter().position(|n| n.island == Island::Move);
    let swap = swap.expect("old_prev <=> s.prev");
    assert_eq!((zero + 1, dag.nodes[zero - 1].island), (swap, Island::Add));
    let at = |o: &[usize], i: usize| o.iter().position(|&k| k == i);
    assert!(
        at(&order, zero) < at(&order, swap),
        "swap stays after the check"
    );
    // With bare `delocal err` (#2211), moving `old_prev <=> s.prev` ahead of
    // the zero check would gain a pair (`SUB r17, r11 | SWAP r13, r5`) at 4
    // ID reads, both with and without the epilogue; the guard-superblock read
    // cap (`bound.max(3)`) refuses the 4-read spike in both cases (#941).
    assert!(!dag.nodes[zero].guard_lead && !dag.nodes[zero].guard_trail);
    let mut moved: Vec<usize> = (0..dag.nodes.len()).collect();
    moved.swap(zero, swap);
    dag.verify_order(&moved)
        .expect("the swap may cross the check");
    let bad = ScheduleScore::of_order(&dag, &moved);
    assert_eq!((bad.pairs, bad.peak_reads), (before.pairs + 1, 4));
    let mut blind = dag.clone();
    blind.exit = Exit::Opaque;
    let ident: Vec<usize> = (0..dag.nodes.len()).collect();
    let (b0, b1) = (
        ScheduleScore::of_order(&blind, &ident),
        ScheduleScore::of_order(&blind, &moved),
    );
    assert_eq!(
        (b1.pairs, b0.peak_reads, b1.peak_reads),
        (b0.pairs + 1, 2, 4)
    );
    let (bo, _, ba) = schedule_dag(&blind, &SchedConfig::default());
    assert!(
        at(&bo, zero) < at(&bo, swap) && ba.peak_reads <= 3,
        "{name}: guard read cap keeps swap after check even without epilogue"
    );

    // Its run lines hold, and Pass 3 keeps forward and backward parity.
    let ca = wf::check(&orig).expect("wf");
    let runs = recant_ast::runs::runs(SIGNED_PID_LOOP).expect("runs");
    assert_eq!(runs.len(), 3, "{name}: run lines");
    for r in &runs {
        let s0 = State::flat(orig.vars.len(), &r.start).expect("flat state");
        let end = run_state(&ca, Dir::Forward, r.fuel, r.budget, s0).expect("runs");
        let want = recant_ast::runs::Outcome::Ok(end.words());
        assert_eq!(r.want, want, "{name}: run line");
    }
    let (out, rep) = schedule(&orig);
    assert!(rep.pairs_after > rep.pairs_before, "{name}: {rep:?}");
    let q = &out.procs[pid.expect("pid_step")];
    for &bi in &chain.members {
        let n = q.blocks[bi].body.len();
        assert_eq!(n, p.blocks[bi].body.len(), "{name}: b{bi} keeps its body");
    }
    assert_rmir_and_emu_bijection(
        name,
        &orig,
        &out,
        msize,
        fuel,
        &ok_starts(name, SIGNED_PID_LOOP),
    );
}

#[test]
fn guard_lead_and_trail_match_backend_diamond_layout() {
    let cases = [
        ("v == 0", false, false, false, 0usize),
        ("0 == v", false, false, false, 0),
        ("!v", false, false, false, 0),
        ("v == 5", false, true, true, 1),
        ("v == w", false, true, false, 1),
        ("!(v < w)", false, true, false, 1),
        ("v", true, false, false, 1),
        ("!!v", true, false, false, 1),
        ("!(v == 0)", true, false, false, 1),
        ("!(0 == v)", true, false, false, 1),
        ("v < 4", true, true, true, 2),
        ("v < w", true, true, false, 2),
    ];
    for (cond, want_lead, want_trail, want_temp, want_pairs) in cases {
        let src = format!(
            "a b v w\nprocedure main\n  a += 1;\n  if 1 then skip else skip fi {cond};\n  b += 1\n"
        );
        let m = lowered(&src);
        let calls = Footprints::of(&m);
        let chains = guards::chains(&m.main);
        assert_eq!(chains.len(), 1, "{cond}: one assertion chain");
        let dag = guards::dag(&m.main, &chains[0], &calls);
        assert_eq!(dag.nodes.len(), 3, "{cond}: a, guard, b");
        let g = &dag.nodes[1];
        assert!(g.is_guard, "{cond}");
        assert_eq!(
            (g.guard_lead, g.guard_trail, g.uses_temp),
            (want_lead, want_trail, want_temp),
            "{cond}: guard flags"
        );
        let score = ScheduleScore::of_order(&dag, &[0, 1, 2]);
        assert_eq!(score.pairs, want_pairs, "{cond}: source-order pairs");
        let (out, rep) = schedule(&m);
        for r in &rep.blocks {
            assert_eq!(
                r.instrs,
                out.main.blocks[r.block].body.len(),
                "{cond}: BlockReport.instrs matches block body len (excludes guard)"
            );
        }
        if !want_lead && !want_trail {
            let moved = ScheduleScore::of_order(&dag, &[1, 0, 2]);
            assert_eq!(moved.pairs, 1, "{cond}: crossing bare guard pairs a and b");
            assert_eq!(rep.pairs_before, 0, "{cond}: no phantom Trail in report");
            assert_eq!(rep.pairs_after, 1, "{cond}: scheduled report gains 1 pair");
        }
    }
}
