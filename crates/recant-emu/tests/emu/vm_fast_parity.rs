use recant_emu::asm::assemble;
use recant_emu::code::Code;
use recant_emu::machine::{Dir, Machine, Res, Trap};
use recant_emu::step::{run, run_code, run_code_quiet, step};

fn ref_run(n: u64, mut m: Machine) -> (Vec<Machine>, Res, u64) {
    let mut seen = Vec::new();
    for i in 0..n {
        seen.push(m.clone());
        if let Err(t) = step(&mut m) {
            return (seen, Res::Stop(t, m), i + 1);
        }
    }
    (seen, Res::Run(m), n)
}

fn ref_run_quiet(n: u64, mut m: Machine) -> (Res, u64) {
    for i in 0..n {
        if let Err(t) = step(&mut m) {
            return (Res::Stop(t, m), i + 1);
        }
    }
    (Res::Run(m), n)
}

fn assert_full_parity(limit: u64, m: &Machine, code: &Code, label: &str) {
    let (want_seen, want_res, want_steps) = ref_run(limit, m.clone());
    let mut got_seen = Vec::new();
    let (got_obs, obs_work) = recant_meter::measure(|| {
        run_code(limit, Res::Run(m.clone()), code, |s| {
            got_seen.push(s.clone())
        })
    });
    let (got_quiet, quiet_work) =
        recant_meter::measure(|| run_code_quiet(limit, Res::Run(m.clone()), code));
    let (got_run, run_work) = recant_meter::measure(|| run(limit, Res::Run(m.clone())));
    assert_eq!(got_seen, want_seen, "{label}: observed snapshots");
    assert_eq!(got_obs, want_res, "{label}: run_code result");
    assert_eq!(got_quiet, want_res, "{label}: run_code_quiet result");
    assert_eq!(got_run, want_res, "{label}: run result");
    assert_eq!(
        obs_work.get(recant_meter::Unit::Emu),
        want_steps,
        "{label}: run_code Emu meter"
    );
    assert_eq!(
        quiet_work.get(recant_meter::Unit::Emu),
        want_steps,
        "{label}: run_code_quiet Emu meter"
    );
    assert_eq!(
        run_work.get(recant_meter::Unit::Emu),
        want_steps,
        "{label}: run Emu meter"
    );
}

#[test]
fn fused_forward_and_backward_step_prefix_parity() {
    let src = "\
.mem 16
.data 1, 0x11223344, 0x55667788, 0x99aabbcc, 0xdeadbeef
.reg r1, 0x12345678
.reg r2, 0x9abcdef0
.reg r3, 0x0fedcba9
.reg r4, 0x01020304
.reg r5, 3
.reg r6, 0
.reg r7, 1
.reg r8, 2
.reg r10, 0
.reg r11, 0
.reg r12, 0
.reg r13, 0
.reg r29, 0
        ROTL  r1, 16
        XORI  r1, 0x1357
        ROTR  r1, 16
        XORI  r1, 0x2468
        ROTL  r2, 16
        XORI  r2, 0x7abc
        ROTR  r2, 16
        XORI  r10, 1
        SLTUX r11, r6, r10
        XORI  r10, 1
        XORI  r10, 1
        SLTUX r12, r10, r10
        XORI  r10, 1
        XORI  r13, 0
        XORI  r29, 1
        EXCH  r1, [r29]
        XORI  r29, 1
        XORI  r29, 2
        MXOR  r2, [r29]
        XORI  r29, 2
        ADDI  r29, 3
        EXCH  r3, [r29]
        ADDI  r29, -3
        XORI  r13, 5
        ANDX  r12, r1, r13
        XORI  r13, 5
        ADD   r1, r2
        XOR   r3, r1
        ROTL  r3, 16
        ADD   r4, r3
        XOR   r2, r4
        ROTL  r2, 12
        ROTR  r2, 12
        XOR   r2, r4
        SUB   r4, r3
        NEG   r1
        MAC   r1, r7, r8
        NEG   r1
        XOR   r4, r1
        ROTL  r4, 7
        ROTR  r4, 7
        XOR   r4, r1
        ROTL  r4, 5
        XOR   r4, r2
        ADD   r4, r7
        ROTL  r4, 3
        ADD   r4, r8
        XOR   r4, r1
        XOR   r4, r2
        SUB   r4, r8
        BRA   0
        BNZ   r5, 0
        BGTZ  r5, 0
loop_c: CBNZ  r6, loop_b
        ADDI  r31, sub_en - call_s
call_s: SWAPBR r31
        ADDI  r31, sub_ex - call_s
        ADDI  r5, -1
        ADDI  r6, 1
loop_b: BNZ   r5, loop_c
        PARK  r10
        ADD   r1, r2
        WAKE  r10
        BGTZ  r7, gt_t
        BRA   gt_j
gt_t:   CBGTZ r7, gt_s
gt_j:   CBRA  gt_s
        ADDI  r1, 1
        HALT
sub_en: SWAPBR r31
        ADD   r1, r2
        XOR   r3, r1
        ROTL  r3, 8
        ADDI  r31, sub_ex - sub_en
        NEG   r31
sub_ex: SWAPBR r31
";
    let src = src.replace(
        "        BGTZ  r7, gt_t\n        BRA   gt_j\ngt_t:   CBGTZ r7, gt_s\ngt_j:   CBRA  gt_s\n",
        "gt_s:   BGTZ  r7, gt_t\n        ADDI  r4, 1\ngt_t:   CBGTZ r7, gt_s\n",
    );
    let prog = assemble(&src).expect("assembles");
    let code = prog.code();
    let (_, end_res, total_fwd) = ref_run(500, prog.machine.clone());
    let Res::Stop(Trap::THalt, end_m) = end_res else {
        panic!("expected THalt, got {end_res:?}");
    };
    for k in 0..=total_fwd + 2 {
        assert_full_parity(k, &prog.machine, code, &format!("fused fwd k={k}"));
    }
    let bwd_start = end_m.with_dir(Dir::Backward);
    let (_, bwd_end, total_bwd) = ref_run(500, bwd_start.clone());
    let Res::Stop(Trap::TPc, restored) = bwd_end else {
        panic!("expected backward TPc at start, got {bwd_end:?}");
    };
    assert_eq!(restored.regs, prog.machine.regs);
    assert_eq!(restored.mem, prog.machine.mem);
    for k in 0..=total_bwd + 2 {
        assert_full_parity(k, &bwd_start, code, &format!("fused bwd k={k}"));
    }
}

#[test]
fn fused_mid_op_traps_match_reference_step() {
    let cases = [
        (
            "tmem_xori_exch_fwd",
            Dir::Forward,
            0u32,
            ".mem 4\n.reg r1, 7\n.reg r29, 0\n  XORI r29, 9\n  EXCH r1, [r29]\n  XORI r29, 9\n  HALT\n",
        ),
        (
            "tmem_xori_mxor_fwd",
            Dir::Forward,
            0u32,
            ".mem 4\n.reg r1, 7\n.reg r29, 0\n  XORI r29, 9\n  MXOR r1, [r29]\n  XORI r29, 9\n  HALT\n",
        ),
        (
            "tmem_addi_exch_fwd",
            Dir::Forward,
            0u32,
            ".mem 4\n.reg r1, 7\n.reg r29, 0\n  ADDI r29, 9\n  EXCH r1, [r29]\n  ADDI r29, -9\n  HALT\n",
        ),
        (
            "tmem_exch_xori_bwd",
            Dir::Backward,
            4u32,
            ".mem 4\n.reg r1, 7\n.reg r29, 0\n  XORI r29, 1\n  EXCH r1, [r29]\n  XORI r29, 9\n  HALT\n",
        ),
        (
            "tmem_exch_addi_bwd",
            Dir::Backward,
            4u32,
            ".mem 4\n.reg r1, 7\n.reg r29, 0\n  ADDI r29, 1\n  EXCH r1, [r29]\n  ADDI r29, -9\n  HALT\n",
        ),
        (
            "tcome_bnz_cbnz",
            Dir::Forward,
            0u32,
            ".mem 4\n.reg r1, 1\n.reg r2, 0\ns: BNZ r1, t\n   ADDI r3, 1\nt: CBNZ r2, s\n   HALT\n",
        ),
        (
            "tcome_bra_cbnz",
            Dir::Forward,
            0u32,
            ".mem 4\n.reg r2, 0\ns: BRA t\n   ADDI r3, 1\nt: CBNZ r2, s\n   HALT\n",
        ),
        (
            "tcome_bgtz_cbgtz",
            Dir::Forward,
            0u32,
            ".mem 4\n.reg r1, 1\n.reg r2, -1\ns: BGTZ r1, t\n   ADDI r3, 1\nt: CBGTZ r2, s\n   HALT\n",
        ),
        (
            "call_swapbr_nonzero_link",
            Dir::Forward,
            0u32,
            ".mem 4\n.reg r31, 1\n  ADDI r31, sub_en - cs\ncs: SWAPBR r31\n  ADDI r31, sub_ex - cs\n  HALT\nsub_en: SWAPBR r31\n  ADDI r1, 1\n  ADDI r31, sub_ex - sub_en\n  NEG r31\nsub_ex: SWAPBR r31\n",
        ),
        (
            "ret_swapbr_bad_link",
            Dir::Forward,
            0u32,
            ".mem 4\n  ADDI r31, sub_en - cs\ncs: SWAPBR r31\n  ADDI r31, sub_ex - cs\n  HALT\nsub_en: SWAPBR r31\n  ADDI r31, 1\n  ADDI r31, sub_ex - sub_en\n  NEG r31\nsub_ex: SWAPBR r31\n",
        ),
    ];
    for (name, dir, pc, src) in cases {
        let p = assemble(src).expect("assembles");
        let code = p.code();
        let mut m = p.machine.clone();
        m.dir = dir;
        m.pc = pc;
        for limit in 0..=12 {
            assert_full_parity(limit, &m, code, &format!("{name} limit={limit}"));
        }
    }
}

#[test]
fn compute_kernel_fast_vm_forward_and_backward_parity() {
    let src = "\
.mem 8
.data 1, 0x12345678, 0x9abcdef0
.reg r1, 0x61707865
.reg r2, 0x3320646e
.reg r3, 0x79622d32
.reg r4, 0x6b206574
.reg r5, 25000
.reg r6, 0
.reg r29, 0
loop_c: CBNZ  r6, loop_b
        ADD   r1, r2
        XOR   r4, r1
        ROTL  r4, 16
        ADD   r3, r4
        XOR   r2, r3
        ROTL  r2, 12
        ADD   r1, r2
        XOR   r4, r1
        ROTL  r4, 8
        ADD   r3, r4
        XOR   r2, r3
        ROTL  r2, 7
        ROTL  r1, 16
        XORI  r1, 0x1357
        ROTR  r1, 16
        XORI  r1, 0x2468
        XORI  r29, 1
        EXCH  r1, [r29]
        XORI  r29, 1
        ADDI  r31, mix_en - call_s
call_s: SWAPBR r31
        ADDI  r31, mix_ex - call_s
        ADDI  r5, -1
        ADDI  r6, 1
loop_b: BNZ   r5, loop_c
        HALT
mix_en: SWAPBR r31
        ADD   r2, r3
        XOR   r4, r2
        ROTL  r4, 9
        ADDI  r31, mix_ex - mix_en
        NEG   r31
mix_ex: SWAPBR r31
";
    let p = assemble(src).expect("assembles");
    let code = p.code();
    let limit = 2_000_000u64;

    let (zero_res, zero_work) =
        recant_meter::measure(|| run_code_quiet(0, Res::Run(p.machine.clone()), code));
    assert_eq!(zero_res, Res::Run(p.machine.clone()));
    assert_eq!(zero_work.get(recant_meter::Unit::Emu), 0);

    let (ref_res, ref_steps) = ref_run_quiet(limit, p.machine.clone());
    let (fast_res, fast_work) =
        recant_meter::measure(|| run_code_quiet(limit, Res::Run(p.machine.clone()), code));
    assert_eq!(fast_res, ref_res);
    assert_eq!(fast_work.get(recant_meter::Unit::Emu), ref_steps);
    assert!(ref_steps > 700_000, "kernel ran {ref_steps} steps");

    let Res::Stop(Trap::THalt, end_m) = fast_res else {
        panic!("expected THalt");
    };
    let bwd_start = end_m.with_dir(Dir::Backward);
    let (ref_bwd, ref_bwd_steps) = ref_run_quiet(limit, bwd_start.clone());
    let (fast_bwd, fast_bwd_work) =
        recant_meter::measure(|| run_code_quiet(limit, Res::Run(bwd_start), code));
    assert_eq!(fast_bwd, ref_bwd);
    assert_eq!(fast_bwd_work.get(recant_meter::Unit::Emu), ref_bwd_steps);
    let Res::Stop(Trap::TPc, restored) = fast_bwd else {
        panic!("expected backward TPc");
    };
    assert_eq!(restored.regs, p.machine.regs);
    assert_eq!(restored.mem, p.machine.mem);
}
