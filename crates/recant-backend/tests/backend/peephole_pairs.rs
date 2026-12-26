//! Positive cancellation tests for `recant_backend::peephole`.

use recant_backend::op::Op;
use recant_backend::peephole::{CancelKind, optimize_asm, optimize_ops};
use recant_backend::regs::Layout;
use recant_emu::asm::assemble;
use recant_emu::isa::Reg;
use recant_emu::machine::{Dir, Res};
use recant_emu::step::run;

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

    let b_orig = run(limit, Res::Run(r_orig.machine().with_dir(Dir::Backward)));
    let b_opt = run(limit, Res::Run(r_opt.machine().with_dir(Dir::Backward)));
    assert_eq!(b_orig.trap(), b_opt.trap(), "{name}: bwd trap");
    assert_eq!(
        b_orig.machine().regs,
        b_opt.machine().regs,
        "{name}: bwd regs"
    );
    assert_eq!(b_orig.machine().mem, b_opt.machine().mem, "{name}: bwd mem");
}

#[test]
fn peephole_cancels_all_safe_reversible_pairs_and_nested_spills() {
    let src = "\
.mem 16
.data 3, 0xdeadbeef
.reg r1, 11
.reg r2, 22
.reg r3, 33
.reg r4, 1
.reg r29, 0
        XOR r1, r2
        XOR r1, r2
        XORI r1, 42
        XORI r1, 42
        ADD r1, r2
        SUB r1, r2
        ADDI r1, 15
        ADDI r1, -15
        NEG r2
        NEG r2
        ROTL r1, 7
        ROTR r1, 7
        ROTL r2, 16
        ROTL r2, 16
        SWAP r1, r2
        SWAP r2, r1
        CSWAP r4, r1, r2
        CSWAP r4, r2, r1
        ANDX r3, r1, r2
        ANDX r3, r2, r1
        ORX r3, r1, r2
        ORX r3, r1, r2
        SLLX r3, r1, 3
        SLLX r3, r1, 3
        SLTUX r3, r1, r2
        SLTUX r3, r1, r2
        XORI r29, 3
        EXCH r1, [r29]
        XORI r29, 3
        XORI r29, 3
        EXCH r1, [r29]
        MXOR r2, [r29]
        MXOR r2, [r29]
        XORI r29, 3
        ADDI r1, 9
        HALT
";
    let res = optimize_asm(src).expect("optimize_asm");
    assert_eq!(res.delta.removed_of(CancelKind::Xor), 1);
    assert_eq!(res.delta.removed_of(CancelKind::Xori), 3);
    assert_eq!(res.delta.removed_of(CancelKind::AddSub), 1);
    assert_eq!(res.delta.removed_of(CancelKind::Addi), 1);
    assert_eq!(res.delta.removed_of(CancelKind::Neg), 1);
    assert_eq!(res.delta.removed_of(CancelKind::Rotate), 2);
    assert_eq!(res.delta.removed_of(CancelKind::Swap), 1);
    assert_eq!(res.delta.removed_of(CancelKind::Cswap), 1);
    assert_eq!(res.delta.removed_of(CancelKind::Bitwise), 2);
    assert_eq!(res.delta.removed_of(CancelKind::Shift), 1);
    assert_eq!(res.delta.removed_of(CancelKind::Compare), 1);
    assert_eq!(res.delta.removed_of(CancelKind::Exch), 1);
    assert_eq!(res.delta.removed_of(CancelKind::Mxor), 1);
    assert_eq!(res.delta.pairs_removed, 17);
    assert_eq!(res.delta.instructions_after, 2);
    assert_asm_parity("all_safe_pairs", src, &res.asm, 1_000);

    let layout = Layout::spilled(25, 2).expect("spilled layout");
    let r24 = Reg::from_bits(24);
    let r29 = layout.addr();
    let ops = [
        Op::Xori(r29, 4),
        Op::Exch(r24, r29),
        Op::Xori(r29, 4),
        Op::Xori(r29, 4),
        Op::Exch(r24, r29),
        Op::Xori(r29, 4),
        Op::Addi(Reg::from_bits(1), 1),
    ];
    let (opt_ops, op_delta) = optimize_ops(&ops, layout);
    assert_eq!(opt_ops, vec![Op::Addi(Reg::from_bits(1), 1)]);
    assert_eq!(op_delta.spill_exch_removed, 2);
    assert_eq!(op_delta.spill_addr_removed, 4);
}

#[test]
fn peephole_allows_unsigned_addi_literals_without_aborting_pass() {
    let src = "\
.reg r1, 10
.reg r2, 3
.reg r3, 7
        ADDI r1, 65535
        XOR r2, r3
        XOR r2, r3
        HALT
";
    let res = optimize_asm(src).expect("unsigned addi literal");
    assert_eq!(res.delta.instructions_removed, 2);
    assert_asm_parity("unsigned_addi", src, &res.asm, 100);
}
