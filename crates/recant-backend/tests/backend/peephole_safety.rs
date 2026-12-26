//! Negative safety proofs and regression tests for `recant_backend::peephole`.

use recant_backend::op::Op;
use recant_backend::peephole::{
    PeepholeConfig, optimize_asm, optimize_asm_with, optimize_compiled, optimize_compiled_with,
    optimize_ops,
};
use recant_backend::regs::Layout;
use recant_backend::{compile, compile_mem};
use recant_emu::asm::assemble;
use recant_emu::isa::Reg;
use recant_emu::machine::{Dir, PEAK, Res, Trap};
use recant_emu::step::run;
use recant_mir::ir::FlagOp;
use recant_mir::{lower, wf};

fn assert_asm_parity(name: &str, src: &str, opt_src: &str, limit: u64) {
    let orig = assemble(src).expect("orig assembles");
    let opt = assemble(opt_src).expect("opt assembles");

    let r_orig = run(limit, Res::Run(orig.machine.clone()));
    let r_opt = run(limit, Res::Run(opt.machine.clone()));
    assert_eq!(r_orig.trap(), r_opt.trap(), "{name}: fwd trap");
    assert_eq!(
        r_orig.machine().regs,
        r_opt.machine().regs,
        "{name}: fwd regs"
    );
    assert_eq!(r_orig.machine().mem, r_opt.machine().mem, "{name}: fwd mem");
    assert_eq!(
        r_orig.machine().park,
        r_opt.machine().park,
        "{name}: fwd park"
    );
    assert_eq!(
        r_orig.machine().output,
        r_opt.machine().output,
        "{name}: fwd output"
    );

    let b_orig = run(limit, Res::Run(r_orig.machine().with_dir(Dir::Backward)));
    let b_opt = run(limit, Res::Run(r_opt.machine().with_dir(Dir::Backward)));
    assert_eq!(b_orig.trap(), b_opt.trap(), "{name}: bwd trap");
    assert_eq!(
        b_orig.machine().regs,
        b_opt.machine().regs,
        "{name}: bwd regs"
    );
    assert_eq!(b_orig.machine().mem, b_opt.machine().mem, "{name}: bwd mem");
    assert_eq!(
        b_orig.machine().park,
        b_opt.machine().park,
        "{name}: bwd park"
    );
}

#[test]
fn peephole_never_folds_across_branch_targets_labels_or_numeric_spans() {
    let cases = [
        (
            "label_between",
            ".reg r1, 5\n.reg r2, 9\n  XOR r1, r2\nmid: XOR r1, r2\n  HALT\n",
        ),
        (
            "numeric_span",
            ".reg r1, 1\n.reg r2, 7\n.reg r3, 3\n.reg r4, 0\n  BNZ r1, 4\n  XOR r2, r3\n  XOR r2, r3\n  ADDI r4, 1\n  CBNZ r1, 4\n  HALT\n",
        ),
        (
            "numeric_swapbr",
            ".reg r1, 5\n.reg r2, 9\n  ADDI r31, 4\n  SWAPBR r31\n  XOR r1, r2\n  XOR r1, r2\n  SWAPBR r31\n  HALT\n",
        ),
    ];
    for (name, src) in cases {
        let res = optimize_asm(src).expect(name);
        assert_eq!(res.delta.instructions_removed, 0, "{name}");
        assert_asm_parity(name, src, &res.asm, 100);
    }

    let branch_target = "\
.reg r1, 1
.reg r2, 7
.reg r3, 3
        BNZ r1, join
        XOR r2, r3
join:   CBRA join_src
        XOR r2, r3
        HALT
join_src: BRA join
";
    assert_eq!(
        optimize_asm(branch_target)
            .expect("branch_target")
            .delta
            .instructions_removed,
        0
    );
}

#[test]
fn peephole_never_folds_across_intervening_reads_writes_or_memory_aliases() {
    let cases = [
        (
            "intervening_read",
            ".reg r1, 5\n.reg r2, 9\n.reg r3, 0\n  XOR r1, r2\n  ADD r3, r1\n  XOR r1, r2\n  HALT\n",
        ),
        (
            "intervening_write",
            ".reg r1, 5\n.reg r2, 9\n  XOR r1, r2\n  ADDI r2, 1\n  XOR r1, r2\n  HALT\n",
        ),
        (
            "mem_alias",
            ".mem 8\n.data 1, 0x55\n.reg r1, 0xaa\n.reg r2, 0\n.reg r28, 1\n.reg r29, 1\n  EXCH r1, [r29]\n  MXOR r2, [r28]\n  EXCH r1, [r29]\n  HALT\n",
        ),
    ];
    for (name, src) in cases {
        let res = optimize_asm(src).expect(name);
        assert_eq!(res.delta.instructions_removed, 0, "{name}");
        assert_asm_parity(name, src, &res.asm, 100);
    }

    let intervening_tmem = "\
.mem 4
.reg r1, 5
.reg r2, 9
.reg r3, 1
.reg r4, 99
        XOR r1, r2
        EXCH r3, [r4]
        XOR r1, r2
        HALT
";
    let r4 = optimize_asm(intervening_tmem).expect("intervening_tmem");
    assert_eq!(r4.delta.instructions_removed, 0);
    let m_orig = run(100, Res::Run(assemble(intervening_tmem).unwrap().machine));
    let m_opt = run(100, Res::Run(r4.program.machine));
    assert_eq!(m_orig.trap(), Some(Trap::TMem));
    assert_eq!(m_opt.trap(), Some(Trap::TMem));
    assert_eq!(m_orig.machine().regs, m_opt.machine().regs);
    assert_eq!(m_opt.machine().reg(Reg::from_bits(1)), 5 ^ 9);

    let window_zero = ".reg r1, 5\n.reg r2, 9\n.reg r3, 1\n.reg r4, 2\n  XOR r1, r2\n  ADD r3, r4\n  XOR r1, r2\n  HALT\n";
    let r5 = optimize_asm_with(
        window_zero,
        PeepholeConfig {
            fold_across_step_labels: false,
            max_window: 0,
            max_passes: 2,
        },
    )
    .expect("window_zero");
    assert_eq!(r5.delta.instructions_removed, 0);
}

#[test]
fn peephole_preserves_park_traps_tmem_static_traps_and_horizons() {
    let trap_cases = [
        (
            "park_case",
            ".reg r1, 5\n.reg r2, 9\n  PARK r1\n  XOR r1, r2\n  XOR r1, r2\n  WAKE r1\n  HALT\n",
            Trap::TPark,
        ),
        (
            "init_park",
            ".park r1, 1\n.reg r2, 9\n  XOR r1, r2\n  XOR r1, r2\n  HALT\n",
            Trap::TPark,
        ),
        (
            "oob_exch",
            ".mem 4\n.reg r1, 7\n.reg r29, 0\n  XORI r29, 99\n  EXCH r1, [r29]\n  EXCH r1, [r29]\n  XORI r29, 99\n  HALT\n",
            Trap::TMem,
        ),
        ("tzero", "  XOR r0, r1\n  XOR r0, r1\n  HALT\n", Trap::TZero),
        (
            "talias",
            "  XOR r1, r1\n  XOR r1, r1\n  HALT\n",
            Trap::TAlias,
        ),
        (
            "swap_alias",
            "  SWAP r1, r1\n  SWAP r1, r1\n  HALT\n",
            Trap::TAlias,
        ),
        (
            "br_nonzero",
            ".br 5\n.reg r1, 3\n.reg r2, 4\n  XOR r1, r2\n  XOR r1, r2\n  HALT\n",
            Trap::TCome,
        ),
    ];
    for (name, src, want_trap) in trap_cases {
        let r = optimize_asm(src).expect(name);
        assert_eq!(r.delta.instructions_removed, 0, "{name}");
        assert_eq!(
            run(100, Res::Run(r.program.machine)).trap(),
            Some(want_trap),
            "{name}"
        );
    }

    let addi_min = ".reg r1, 0\n  ADDI r1, -32768\n  ADDI r1, -32768\n  HALT\n";
    let rmin = optimize_asm(addi_min).expect("addi_min");
    assert_eq!(rmin.delta.instructions_removed, 0);
    assert_asm_parity("addi_min", addi_min, &rmin.asm, 100);

    let horizon_between =
        ".reg r1, 3\n.reg r2, 4\n.reg r3, 5\n  XOR r1, r2\n  BURN r3\n  XOR r1, r2\n  HALT\n";
    assert_eq!(
        optimize_asm(horizon_between)
            .expect("horizon")
            .delta
            .instructions_removed,
        0
    );

    let mem_prog = "x y\n\nprocedure main\n  x += 0;\n  x <=> m[y]\n";
    let parsed = recant_syntax::parse(mem_prog).expect("parse mem_prog");
    let module = lower::lower(&parsed).expect("lower mem_prog");
    let checked = wf::check(&module).expect("wf mem_prog");
    let compiled = compile_mem(&checked, 8).expect("compile_mem");
    let opt = optimize_compiled(&compiled).expect("opt mem_prog");
    let mut m_parked = opt
        .compiled
        .load(&[1, 0, 0, 0, 0, 0, 0, 0, 0, 0], Dir::Forward);
    m_parked.park[1] = PEAK;
    assert_eq!(run(100, Res::Run(m_parked)).trap(), Some(Trap::TPark));
}

#[test]
fn peephole_preserves_nonzero_pc_nonzero_br_at_label_and_bwd_dir() {
    let numeric_pc = "\
.pc 2
.reg r1, 5
.reg r2, 9
        XOR r1, r2
        XOR r1, r2
        ADDI r1, 7
        HALT
";
    let rpc = optimize_asm(numeric_pc).expect("numeric_pc");
    assert_eq!(rpc.delta.instructions_removed, 0);
    assert_asm_parity("numeric_pc", numeric_pc, &rpc.asm, 100);

    let pc_lbl_br = "\
.pc entry
.br 5
.reg r1, 3
.reg r2, 4
        ADDI r1, 1
entry:  XOR r1, r2
        XOR r1, r2
        HALT
";
    let rbr = optimize_asm(pc_lbl_br).expect("pc_lbl_br");
    assert_eq!(rbr.delta.instructions_removed, 0);
    assert_eq!(
        run(100, Res::Run(rbr.program.machine)).trap(),
        Some(Trap::TCome)
    );

    let bwd_tmem = "\
.dir bwd
.pc end_lbl
.mem 4
.reg r1, 7
.reg r29, 0
        EXCH r1, [r29]
        EXCH r1, [r29]
        XORI r29, 99
end_lbl: HALT
";
    let rbwd = optimize_asm(bwd_tmem).expect("bwd_tmem");
    assert_eq!(rbwd.delta.instructions_removed, 0);
    assert_eq!(
        run(100, Res::Run(rbwd.program.machine)).trap(),
        Some(Trap::TMem)
    );
}

#[test]
fn peephole_preserves_swapbr_reg_hazards_and_label_arithmetic_constants() {
    let reg_swapbr = "\
.reg r1, 5
.reg r2, 9
.reg r31, 3
        SWAPBR r31
        XOR r1, r2
        XOR r1, r2
        SWAPBR r31
        HALT
";
    let r1 = optimize_asm(reg_swapbr).expect("reg_swapbr");
    assert_eq!(r1.delta.instructions_removed, 0);
    assert_asm_parity("reg_swapbr", reg_swapbr, &r1.asm, 100);

    let add_swapbr = "\
.reg r1, 5
.reg r2, 9
.reg r3, 4
        ADD r31, r3
        SWAPBR r31
        XOR r1, r2
        XOR r1, r2
        SWAPBR r31
        HALT
";
    let r2 = optimize_asm(add_swapbr).expect("add_swapbr");
    assert_eq!(r2.delta.instructions_removed, 0);
    assert_asm_parity("add_swapbr", add_swapbr, &r2.asm, 100);

    let dir_label_const = "\
.mem 4
.reg r1, end_lbl
.data 0, end_lbl
.reg r2, 3
.reg r3, 7
        XOR r2, r3
        XOR r2, r3
end_lbl: HALT
";
    let r3 = optimize_asm(dir_label_const).expect("dir_label_const");
    assert_eq!(r3.delta.instructions_removed, 0);
    assert_asm_parity("dir_label_const", dir_label_const, &r3.asm, 100);

    let xori_label_const = "\
.reg r1, 0
.reg r2, 3
.reg r3, 7
        XOR r2, r3
        XOR r2, r3
        XORI r1, end_lbl
end_lbl: HALT
";
    let r4 = optimize_asm(xori_label_const).expect("xori_label_const");
    assert_eq!(r4.delta.instructions_removed, 0);
    assert_asm_parity("xori_label_const", xori_label_const, &r4.asm, 100);

    let addi_diff_swapbr = "\
.reg r2, 3
.reg r3, 7
start:  ADDI r31, end - start
        XOR r2, r3
        XOR r2, r3
end:    HALT
";
    let r5 = optimize_asm(addi_diff_swapbr).expect("addi_diff_swapbr");
    assert_eq!(r5.delta.instructions_removed, 0);
    assert_asm_parity("addi_diff_swapbr", addi_diff_swapbr, &r5.asm, 100);

    let bnz_to_swapbr = "\
.reg r1, 1
.reg r2, 3
.reg r3, 7
        BNZ r1, tgt
        XOR r2, r3
        XOR r2, r3
tgt:    SWAPBR r31
        HALT
";
    let r6 = optimize_asm(bnz_to_swapbr).expect("bnz_to_swapbr");
    assert_eq!(r6.delta.instructions_removed, 0);
    assert_asm_parity("bnz_to_swapbr", bnz_to_swapbr, &r6.asm, 100);
}

#[test]
fn peephole_compiled_runtime_inputs_mid_stretch_r29_and_ops_park() {
    let base_src = "x a\n\nprocedure main\n  x += 0\n";
    let parsed = recant_syntax::parse(base_src).expect("parse base");
    let module = lower::lower(&parsed).expect("lower base");
    let checked = wf::check(&module).expect("wf base");
    let mut compiled = compile(&checked).expect("compile base");
    compiled.asm =
        ".mem 4\nmain_b0:\nmain_b0_s0:\n    EXCH r1, [r2]\n    EXCH r1, [r2]\nmain_halt: HALT\n"
            .to_string();
    compiled.program = assemble(&compiled.asm).expect("reassemble base");
    let opt = optimize_compiled(&compiled).expect("opt compiled runtime input");
    assert_eq!(opt.delta.instructions_removed, 0);
    let m_oob = opt.compiled.load(&[7, 99], Dir::Forward);
    assert_eq!(run(100, Res::Run(m_oob)).trap(), Some(Trap::TMem));

    let mut decls = String::new();
    for i in 0..44 {
        if i > 0 {
            decls.push(' ');
        }
        decls.push_str(&format!("v{i}"));
    }
    let rotv_src =
        format!("{decls}\n\nprocedure main\n  v0 ^= v25;\n  v26 rotl= v1;\n  v27 ^= v26 ^ v25\n");
    let rotv_c = compile(
        &wf::check(&lower::lower(&recant_syntax::parse(&rotv_src).unwrap()).unwrap()).unwrap(),
    )
    .expect("compile rotv");
    let strict_cfg = PeepholeConfig {
        fold_across_step_labels: false,
        max_window: 4,
        max_passes: 4,
    };
    let mut synthetic_mid = rotv_c.clone();
    synthetic_mid.asm =
        ".mem 4\nmain_b0:\nmain_b0_s0:\n    XORI r29, 99\nmain_b0_s1:\n    EXCH r24, [r29]\n    EXCH r24, [r29]\n    XORI r29, 99\nmain_halt: HALT\n"
            .to_string();
    synthetic_mid.program = assemble(&synthetic_mid.asm).expect("reassemble mid");
    let opt_mid = optimize_compiled_with(&synthetic_mid, strict_cfg).expect("opt mid");
    assert_eq!(opt_mid.delta.instructions_removed, 0);
    assert_eq!(
        run(100, Res::Run(opt_mid.compiled.program.machine)).trap(),
        Some(Trap::TMem)
    );

    let rotv_opt = optimize_compiled_with(&rotv_c, strict_cfg).expect("opt rotv");
    let vals: Vec<u32> = (0..44)
        .map(|i| (i as u32).wrapping_mul(0x9e37_79b9))
        .collect();
    let r_a = run(100_000, Res::Run(rotv_c.load(&vals, Dir::Forward)));
    let r_b = run(
        100_000,
        Res::Run(rotv_opt.compiled.load(&vals, Dir::Forward)),
    );
    assert_eq!(r_a.trap(), r_b.trap());
    assert_eq!(
        rotv_c.store(r_a.machine()),
        rotv_opt.compiled.store(r_b.machine())
    );

    let reg_layout = Layout::registers(4).expect("reg layout");
    let r1 = Reg::from_bits(1);
    let r2 = Reg::from_bits(2);
    let ops = [
        Op::Flag(FlagOp::Park { z: false }, r1, Reg::ZERO),
        Op::Xor(r1, r2),
        Op::Xor(r1, r2),
        Op::Flag(FlagOp::Wake { z: false }, r1, Reg::ZERO),
    ];
    let (kept_ops, op_delta) = optimize_ops(&ops, reg_layout);
    assert_eq!(op_delta.instructions_removed, 0);
    assert_eq!(kept_ops.len(), 4);
    let mut asm_text = String::from(".reg r1, 5\n.reg r2, 9\n");
    for o in kept_ops {
        asm_text.push_str(&o.text());
    }
    asm_text.push_str("    HALT\n");
    let p_ops = assemble(&asm_text).expect("ops assemble");
    assert_eq!(run(100, Res::Run(p_ops.machine)).trap(), Some(Trap::TPark));

    let spill_layout = Layout::spilled(25, 2).expect("spilled layout");
    let r24 = Reg::from_bits(24);
    let r29 = spill_layout.addr();
    let bad_exch_ops = [Op::Exch(r29, r29), Op::Exch(r24, r29), Op::Exch(r24, r29)];
    let (_, bad_delta) = optimize_ops(&bad_exch_ops, spill_layout);
    assert_eq!(bad_delta.instructions_removed, 0);

    let mut out_spilled = rotv_c.clone();
    out_spilled.asm =
        ".mem 4\nmain_b0:\nmain_b0_s0:\n    XORI r29, 99\n    OUT_COMMIT r24\n    EXCH r24, [r29]\n    EXCH r24, [r29]\n    XORI r29, 99\nmain_halt: HALT\n"
            .to_string();
    out_spilled.program = assemble(&out_spilled.asm).expect("reassemble out_spilled");
    let opt_out = optimize_compiled(&out_spilled).expect("opt out_spilled");
    assert_eq!(opt_out.delta.instructions_removed, 0);
    assert_eq!(
        run(100, Res::Run(opt_out.compiled.program.machine)).trap(),
        Some(Trap::TMem)
    );
}
