use super::guarded::assert_chains_hazard_free;
use super::*;

pub(super) fn ok_starts(name: &str, src: &str) -> Vec<Vec<u32>> {
    let runs = recant_syntax::runs::runs(src).unwrap_or_else(|e| panic!("{name}: {e}"));
    let starts: Vec<Vec<u32>> = runs
        .into_iter()
        .filter(|r| matches!(r.want, recant_syntax::runs::Outcome::Ok(_)))
        .map(|r| r.start)
        .collect();
    assert!(!starts.is_empty(), "{name}: expected run vectors");
    starts
}

/// Sum of per-block scores of `m` under `calls` with every block scheduled
/// in place by `schedule_block` (slice 1 = opaque, slice 2 = exact).
fn block_totals(m: &Module, calls: &Footprints) -> (usize, usize, u32, u32) {
    let cfg = SchedConfig::default();
    let (mut pairs_before, mut pairs_after) = (0usize, 0usize);
    let (mut peak_before, mut peak_after) = (0u32, 0u32);
    for p in m.procs.iter().chain([&m.main]) {
        for b in &p.blocks {
            let (order, before, after) = schedule_block(b, calls, &cfg);
            Dag::build(b, calls)
                .verify_order(&order)
                .unwrap_or_else(|e| panic!("{}: hazard in schedule: {e}", p.name));
            pairs_before += before.pairs;
            pairs_after += after.pairs;
            peak_before = peak_before.max(before.peak_load);
            peak_after = peak_after.max(after.peak_load);
        }
    }
    (pairs_before, pairs_after, peak_before, peak_after)
}

#[test]
fn stdlib_kernels_schedule_across_calls_hazard_free_with_forward_and_backward_parity() {
    for (name, src, msize, fuel) in STDLIB {
        let orig = lowered(src);
        let calls = Footprints::of(&orig);
        let (out, rep) = schedule(&orig);
        assert_eq!(
            schedule(&orig),
            (out.clone(), rep.clone()),
            "{name}: deterministic"
        );
        let (idem, idem_rep) = schedule(&out);
        assert_eq!(idem_rep.blocks_changed, 0, "{name}: not idempotent");
        assert_eq!(idem, out, "{name}: second pass mutated module");

        // Hazard-free: every scheduled block is its original permuted by a
        // topological order of the exact-footprint DAG and rethreaded, and
        // every assertion-diamond chain a topological order of its guarded
        // superblock DAG, with heads and arms unchanged.
        let cfg = SchedConfig::default();
        for (p, q) in orig
            .procs
            .iter()
            .chain([&orig.main])
            .zip(out.procs.iter().chain([&out.main]))
        {
            let members = assert_chains_hazard_free(name, p, q, &calls);
            for (bi, (a, b)) in p.blocks.iter().zip(&q.blocks).enumerate() {
                if members.contains(&bi) {
                    continue;
                }
                let mut dag = Dag::build(a, &calls);
                dag.exit = Exit::of(&orig, p, &a.tail);
                let (order, _, _) = schedule_dag(&dag, &cfg);
                dag.verify_order(&order)
                    .unwrap_or_else(|e| panic!("{name} {} b{bi}: {e}", p.name));
                assert_eq!(**b, rethread(a, &order), "{name} {} b{bi}", p.name);
            }
        }

        // Dual-issue pairs never regress against the naive in-order schedule.
        assert!(rep.pairs_after >= rep.pairs_before, "{name}: {rep:?}");
        assert!(
            rep.clean_pairs_after >= rep.clean_pairs_before,
            "{name}: {rep:?}"
        );
        assert!(
            rep.peak_load_after <= rep.peak_load_before,
            "{name}: {rep:?}"
        );

        let (s1_before, s1_after, s1_peak_b, s1_peak_a) =
            block_totals(&orig, &Footprints::opaque());
        let (s2_before, s2_after, s2_peak_b, s2_peak_a) = block_totals(&orig, &calls);
        println!(
            "pass3-s2 {name} (UNCALIBRATED [I] weights): pairs naive {} -> slice1 {} -> slice2 {}, \
             clean {} -> {}, peak slot load naive {} -> slice1 {} -> slice2 {}, blocks changed {}",
            s2_before,
            s1_after,
            s2_after,
            rep.clean_pairs_before,
            rep.clean_pairs_after,
            s2_peak_b,
            s1_peak_a,
            s2_peak_a,
            rep.blocks_changed
        );
        assert_eq!(
            (s1_before, s1_peak_b),
            (s2_before, s2_peak_b),
            "{name}: same naive baseline"
        );
        assert!(
            s2_after >= s1_after,
            "{name}: exact calls must not lose pairs"
        );
        if name == "siphash_round" {
            // `sip_round`: 4 `arx_add` calls interleaved with 10 ARX updates,
            // already paired with the calls' `ADDI r31` link fix-ups in source
            // order. Slice 1 cannot move anything across the calls; slice 2
            // keeps all 8 pairs (7 in the body, 1 with the return epilogue)
            // and lowers the slot-load variance proxy without raising the
            // ID-read peak. Slice 3 also schedules `main`'s zero-check chains.
            assert_eq!((s1_before, s1_after, s2_after), (12, 12, 12), "{name}");
            let sip_changed = rep.blocks.iter().filter(|b| b.changed);
            assert_eq!(
                sip_changed.filter(|b| b.proc == "sip_round__st").count(),
                1,
                "{name}: sip_round changes"
            );
            let blk = &orig.procs[4].blocks[0];
            let cfg = SchedConfig::default();
            let (o1, _, _) = schedule_block(blk, &Footprints::opaque(), &cfg);
            assert!(
                o1.iter().enumerate().all(|(k, &i)| k == i),
                "slice 1 leaves sip_round"
            );
            let mut dag = Dag::build(blk, &calls);
            dag.exit = Exit::of(&orig, &orig.procs[4], &blk.tail);
            assert_eq!(dag.exit, Exit::Restore, "sip_round calls");
            let (o2, before, after) = schedule_dag(&dag, &cfg);
            assert_eq!(o2, vec![0, 1, 2, 4, 5, 3, 6, 7, 8, 9, 10, 11, 12, 13]);
            assert_eq!(
                (before.pairs, after.pairs, before.peak_load, after.peak_load),
                (8, 8, 20, 20)
            );
            assert_eq!((before.peak_reads, after.peak_reads), (3, 3));
            assert_eq!((before.load_sq_sum, after.load_sq_sum), (1392, 1344));
            // #941: moving update 9 between 11 and 12 reads 4 operands in
            // one issue group (`XOR r4, r1 | XOR r2, r3`) without a pair
            // gain; leaving it last loses the pair of the trailing update
            // with the epilogue's `EXCH r31, [r30]`.
            let score = |o: &[usize]| ScheduleScore::of_order(&dag, o);
            let old = score(&[0, 1, 2, 4, 5, 3, 6, 7, 8, 10, 11, 9, 12, 13]);
            assert_eq!((old.pairs, old.peak_reads, old.load_sq_sum), (8, 4, 1320));
            assert!(!old.is_better_than(before), "reads rise without pairs");
            let last = score(&[0, 1, 2, 4, 5, 3, 6, 7, 8, 10, 11, 12, 13, 9]);
            assert_eq!((last.pairs, last.peak_reads), (7, 3));
        }

        let starts = ok_starts(name, src);
        assert_rmir_and_emu_bijection(name, &orig, &out, msize, fuel, &starts);
    }
}

/// The first call instruction position of `b`.
fn first_call(b: &recant_mir::ir::Block) -> usize {
    b.body
        .iter()
        .position(|i| matches!(i, Instr::Call { .. }))
        .expect("block has a call")
}

#[test]
fn exact_call_footprints_fall_back_to_barriers_and_keep_uncall_and_ancilla_invariants() {
    // Exact footprints on `siphash_round.rc`: `arx_add(st.v0, st.v1)` reads
    // {v0, v1} and writes {v0}; `sip_round` reads and writes all four lanes.
    let sip = lowered(SIPHASH_ROUND);
    let fp = Footprints::of(&sip);
    let arx = fp.proc(0).expect("arx_add is exact");
    assert_eq!(
        (arx.reads.as_slice(), arx.writes.as_slice()),
        (&[0, 1][..], &[0][..])
    );
    let round = fp.proc(4).expect("sip_round is exact");
    assert_eq!(round.writes, vec![0, 1, 2, 3]);
    // `call arx_add(v0, v1); v1 rotl= 5; v1 ^= v0; v0 rotl= 16; call arx_add(v2, v3)`:
    // WAR on v1, RAW on v0, WAW on v0, then the two calls stay ordered.
    let rdag = Dag::build(&sip.procs[4].blocks[0], &fp);
    assert!(rdag.nodes[0].call_exact && !rdag.nodes[0].is_barrier());
    assert_eq!(rdag.hazard_between(0, 1), Some(HazardKind::War));
    assert_eq!(rdag.hazard_between(0, 2), Some(HazardKind::Raw));
    assert_eq!(rdag.hazard_between(0, 3), Some(HazardKind::Waw));
    assert_eq!(rdag.hazard_between(0, 4), Some(HazardKind::CallOrder));
    assert_eq!(
        rdag.hazard_between(1, 4),
        None,
        "v1 rotl= 5 may cross call arx_add(v2, v3)"
    );
    assert!(!rdag.can_pair(0, 4), "calls never dual-issue");
    let err = rdag
        .verify_order(&[3, 0, 1, 2, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13])
        .expect_err("moving v0 rotl= 16 above the call that writes v0 must fail");
    assert_eq!(err.kind, Some(HazardKind::Waw));

    // `uncall sip_round` (Dir::Backward) gets the same exact footprint.
    let uncall_blk = sip
        .main
        .blocks
        .iter()
        .find(|b| {
            b.body.iter().any(|i| {
                matches!(
                    i,
                    Instr::Call {
                        dir: Dir::Backward,
                        ..
                    }
                )
            })
        })
        .expect("siphash main uncalls sip_round");
    let udag = Dag::build(uncall_blk, &fp);
    let u = first_call(uncall_blk);
    assert!(udag.nodes[u].call_exact);
    assert_eq!(udag.nodes[u].writes, round.writes);

    // Memory-bearing callee (`memory/call_memory.rc`): barrier fallback.
    let cm = lowered(CALL_MEMORY);
    let cm_fp = Footprints::of(&cm);
    assert!(cm_fp.proc(0).is_none());
    let cm_dag = Dag::build(&cm.main.blocks[0], &cm_fp);
    assert!(cm_dag.nodes[first_call(&cm.main.blocks[0])].is_barrier());

    // Flag-bearing callee (`pid_struct.rc` `pid_step` parks `gains.ki`): barrier.
    let pid = lowered(PID_STRUCT);
    let pid_fp = Footprints::of(&pid);
    assert!(pid_fp.proc(0).is_none());
    let pid_blk = pid
        .main
        .blocks
        .iter()
        .find(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })))
        .expect("pid main calls pid_step");
    let pid_dag = Dag::build(pid_blk, &pid_fp);
    assert_eq!(
        pid_dag.hazard_between(0, first_call(pid_blk)),
        Some(HazardKind::CallBarrier)
    );

    // Recursive callee (`fibonacci.rc` `fib`): barrier, though pure in place.
    let fib = lowered(FIBONACCI);
    assert!(recant_opt::call_ancilla::summarize(&fib)[0].pure_inplace);
    let fib_fp = Footprints::of(&fib);
    assert!(fib_fp.proc(0).is_none());
    let rec_blk = fib.procs[0]
        .blocks
        .iter()
        .find(|b| b.body.iter().any(|i| matches!(i, Instr::Call { .. })))
        .expect("fib calls itself");
    assert!(Dag::build(rec_blk, &fib_fp).nodes[first_call(rec_blk)].is_barrier());

    // A call site that does not pass every slot in place is a barrier, even
    // for an exact callee (here `arx_add` with `v0`/`v1` arguments exchanged).
    let mut permuted = sip.procs[4].blocks[0].as_ref().clone();
    if let Instr::Call { args, .. } = &mut permuted.body[0] {
        args.swap(0, 1);
    }
    let perm_dag = Dag::build(&permuted, &fp);
    assert!(perm_dag.nodes[0].is_barrier() && !perm_dag.nodes[0].call_exact);

    // Call-site ancilla pairs (`ancilla::regions_in`) map one-to-one through
    // every schedule: no footprint writer crosses a call or an uncall.
    let mut pairs_checked = 0usize;
    for (name, src) in [
        ("dot_product", DOT_PRODUCT),
        ("arx_hash", ARX_HASH),
        ("chacha_qr_proc", CHACHA_QR_PROC),
        ("siphash_round", SIPHASH_ROUND),
        ("crc32_byte", CRC32_BYTE),
    ] {
        let m = lowered(src);
        let sums = recant_opt::call_ancilla::summarize(&m);
        let calls = Footprints::of(&m);
        let (out, _) = schedule(&m);
        let starts = ok_starts(name, src);
        let zero: Vec<u32> = (0..m.vars.len())
            .map(|s| {
                if starts.iter().all(|st| st[s] == 0) {
                    u32::MAX
                } else {
                    0
                }
            })
            .collect();
        for (p, q) in m
            .procs
            .iter()
            .chain([&m.main])
            .zip(out.procs.iter().chain([&out.main]))
        {
            for (bi, (a, b)) in p.blocks.iter().zip(&q.blocks).enumerate() {
                let entry = std::ptr::eq(p, &m.main) && bi == 0;
                let (_, before) = recant_opt::ancilla::regions_in(a, entry, &zero, &sums);
                let (_, after) = recant_opt::ancilla::regions_in(b, entry, &zero, &sums);
                let (order, _, _) = schedule_block(a, &calls, &SchedConfig::default());
                let mut inv = vec![0usize; order.len()];
                for (k, &i) in order.iter().enumerate() {
                    inv[i] = k;
                }
                let mapped: Vec<_> = before
                    .iter()
                    .map(|c| (c.proc, inv[c.call], inv[c.uncall], c.slots.clone()))
                    .collect();
                let got: Vec<_> = after
                    .iter()
                    .map(|c| (c.proc, c.call, c.uncall, c.slots.clone()))
                    .collect();
                assert_eq!(
                    mapped, got,
                    "{name} {} b{bi}: call-ancilla pairs moved",
                    p.name
                );
                pairs_checked += got.len();
            }
        }
    }
    assert!(
        pairs_checked >= 1,
        "expected a real call/uncall pair, got {pairs_checked}"
    );
}

#[test]
fn multi_call_kernel_gains_pairs_only_with_exact_call_footprints_and_keeps_parity() {
    let name = "multi_call_arx";
    let orig = lowered(MULTI_CALL_ARX);
    let calls = Footprints::of(&orig);
    let (out, rep) = schedule(&orig);
    assert_eq!(rep.blocks_changed, 1, "{name}: main is rescheduled");

    // Slice 1 (opaque calls) cannot move the chains; slice 2 interleaves them
    // with the calls' `ADDI r31` link fix-ups.
    let (s1_before, s1_after, _, _) = block_totals(&orig, &Footprints::opaque());
    let (s2_before, s2_after, s2_peak_b, s2_peak_a) = block_totals(&orig, &calls);
    println!(
        "pass3-s2 {name} (UNCALIBRATED [I] weights): pairs naive {s2_before} -> slice1 {s1_after} \
         -> slice2 {s2_after}, clean {} -> {}, peak slot load {s2_peak_b} -> {s2_peak_a}",
        rep.clean_pairs_before, rep.clean_pairs_after
    );
    assert_eq!(
        (s1_before, s1_after),
        (s2_before, s2_before),
        "slice 1 leaves {name}"
    );
    assert_eq!(
        (s2_before, s2_after),
        (3, 6),
        "{name}: slice 2 doubles the pairs"
    );
    // The module totals add the trailing update of each of the 4 `mix`
    // instances (one per call site), each paired with its return
    // epilogue's `ADDI r31` (#941), before and after.
    assert_eq!(orig.procs.len(), 4, "{name}: one `mix` per call site");
    assert_eq!((rep.pairs_before, rep.pairs_after), (7, 10));

    // Hazard-free and rethreaded: the scheduled main is its original
    // permuted by a topological order of the exact-footprint DAG.
    let main = &orig.main.blocks[0];
    let (order, _, _) = schedule_block(main, &calls, &SchedConfig::default());
    Dag::build(main, &calls)
        .verify_order(&order)
        .expect("hazard-free");
    assert_eq!(*out.main.blocks[0], rethread(main, &order));
    let mut pos = vec![0usize; order.len()];
    for (k, &i) in order.iter().enumerate() {
        pos[i] = k;
    }
    let is_call = |i: usize| matches!(main.body[i], Instr::Call { .. });
    let crossings = (0..order.len())
        .filter(|&i| !is_call(i))
        .flat_map(|i| {
            (0..order.len())
                .filter(move |&j| is_call(j))
                .map(move |j| (i, j))
        })
        .filter(|&(i, j)| (i < j) != (pos[i] < pos[j]))
        .count();
    assert!(crossings > 0, "{name}: an update crosses a call");

    // Bit-exact: each stated run vector on both modules, then forward and
    // backward R-MIR and recant-emu parity.
    let (ca, cb) = (wf::check(&orig).expect("wf"), wf::check(&out).expect("wf"));
    for r in recant_syntax::runs::runs(MULTI_CALL_ARX).expect("runs") {
        let recant_syntax::runs::Outcome::Ok(want) = &r.want else {
            panic!("{name}: every run returns");
        };
        assert_eq!(run(&ca, Dir::Forward, 4, 4, &r.start).as_ref(), Ok(want));
        assert_eq!(run(&cb, Dir::Forward, 4, 4, &r.start).as_ref(), Ok(want));
        assert_eq!(run(&cb, Dir::Backward, 4, 4, want), Ok(r.start.clone()));
    }
    let starts = ok_starts(name, MULTI_CALL_ARX);
    assert_rmir_and_emu_bijection(name, &orig, &out, 0, 4, &starts);
}
