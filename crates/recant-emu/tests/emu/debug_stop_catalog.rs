use recant_emu::debug::{RunReport, Session, Stop, Watch};
use recant_emu::machine::Trap;

#[derive(Clone, Copy)]
pub(crate) enum RevHorizon {
    ReversibleAfterBurn,
    MatchAt { pc: u32, steps: u64 },
    MismatchAt { pc: u32, steps: u64 },
}

pub(crate) struct FamilySpec {
    pub(crate) fwd_cmd: &'static str,
    pub(crate) rev_cmd: &'static str,
    pub(crate) list_cmd: &'static str,
    pub(crate) run_fwd: fn(&mut Session) -> RunReport,
    pub(crate) run_rev: fn(&mut Session) -> RunReport,
    pub(crate) make_stop: fn(u32) -> Stop,
    pub(crate) prog: &'static str,
    pub(crate) site_pc: u32,
    pub(crate) first_steps: u64,
    pub(crate) land_pc: u32,
    pub(crate) second_pos: i128,
    pub(crate) reversible: bool,
    pub(crate) watch: Option<Watch>,
    pub(crate) display_expr: &'static str,
    pub(crate) first_site_line: &'static str,
    pub(crate) horizon_prog: &'static str,
    pub(crate) rev_horizon: RevHorizon,
    pub(crate) trap_prog: &'static str,
    pub(crate) trap_pc: u32,
    pub(crate) trap: Trap,
}

const BRANCH_PROG: &str = "\
.reg r3, 2
        ADDI r1, 1
        SWAPBR r3
        HALT
        SWAPBR r3
        ADDI r1, 1
        HALT
";

const BRANCH_HORIZON: &str = "\
        ADDI r1, 1
        SWAPBR r3
        BURN r1
        SWAPBR r3
        HALT
";

const BRANCH_TRAP: &str = "\
        ADDI r1, 1
        CBNZ r1, 1
        HALT
";

const MEM_PROG: &str = "\
.mem 4
.data 0, 7, 9
        ADDI r1, 1
ex:     EXCH r2, [r1]
        ADDI r3, 1
        MXOR r4, [r0]
        HALT
";

const MEM_HORIZON: &str = "\
        ADDI r1, 1
        EXCH r2, [r0]
        BURN r3
        MXOR r4, [r0]
        HALT
";

const MEM_TRAP: &str = "\
.mem 4
        ADDI r1, 99
        EXCH r2, [r1]
        HALT
";

const SWAP_PROG: &str = "\
.reg r1, 5
.reg r2, 7
        ADDI r6, 1
sw:     SWAP r1, r2
        ADDI r3, 1
        CSWAP r3, r1, r2
        HALT
";

const SWAP_HORIZON: &str = "\
        ADDI r1, 1
        SWAP r1, r2
        BURN r3
        CSWAP r1, r4, r5
        HALT
";

const SWAP_TRAP: &str = "\
        ADDI r1, 1
        SWAP r1, r0
        HALT
";

const SHIFT_PROG: &str = "\
.reg r1, 3
        ADDI r6, 1
sl:     SLLX r2, r1, 2
        SRLX r3, r2, 1
        HALT
";

const SHIFT_HORIZON: &str = "\
        ADDI r1, 1
        ROTL r1, 1
        BURN r3
        SRLX r4, r1, 1
        HALT
";

const SHIFT_TRAP: &str = "\
        ADDI r1, 1
        SLLX r0, r1, 1
        HALT
";

const ALU_PROG: &str = "\
.reg r1, 3
        SWAP r6, r7
first:  ADDI r1, 4
        SLLX r2, r1, 1
        XORI r3, 5
        HALT
";

const ALU_HORIZON: &str = "\
        ADDI r1, 1
        XORI r1, 2
        BURN r3
        ADD r4, r1
        HALT
";

const ALU_TRAP: &str = "\
.reg r1, 1
        SWAP r6, r7
        ADD r0, r1
        HALT
";

const HORIZON_PROG: &str = "\
.input 42
.reg r2, 5
        ADDI r2, 1
take:   IN_EXCH r1
        ADDI r1, 3
emit:   OUT_COMMIT r1
        ADDI r2, 2
erase:  BURN r1
        ADDI r2, 4
done:   HALT
";

const HORIZON_TRAP: &str = "\
        ADDI r2, 1
        IN_EXCH r1
        HALT
";

const IN_PROG: &str = "\
.input 11, 22
        ADDI r1, 1
i1:     IN_EXCH r2
        ADDI r1, 1
i2:     IN_EXCH r4
        HALT
";

const IN_HORIZON: &str = "\
.input 11
        ADDI r1, 1
        IN_EXCH r2
        BURN r1
        ADDI r3, 1
        HALT
";

const OUT_PROG: &str = "\
.reg r1, 7
        ADDI r2, 1
o1:     OUT_COMMIT r1
        ADDI r2, 1
o2:     OUT_COMMIT r2
        HALT
";

const OUT_HORIZON: &str = "\
.reg r1, 7
        ADDI r2, 1
        OUT_COMMIT r1
        BURN r2
        ADDI r3, 1
        HALT
";

const OUT_TRAP: &str = "\
.park r1, 1
        ADDI r2, 1
        OUT_COMMIT r1
        HALT
";

pub(crate) const FAMILIES: &[FamilySpec] = &[
    FamilySpec {
        fwd_cmd: "branch",
        rev_cmd: "rbranch",
        list_cmd: "branches",
        run_fwd: Session::run_to_branch,
        run_rev: Session::run_to_rbranch,
        make_stop: Stop::Branch,
        prog: BRANCH_PROG,
        site_pc: 1,
        first_steps: 2,
        land_pc: 3,
        second_pos: 3,
        reversible: true,
        watch: Some(Watch::Reg(3)),
        display_expr: "r3",
        first_site_line: "pc=1 | SWAPBR r3\n",
        horizon_prog: BRANCH_HORIZON,
        rev_horizon: RevHorizon::ReversibleAfterBurn,
        trap_prog: BRANCH_TRAP,
        trap_pc: 1,
        trap: Trap::TCome,
    },
    FamilySpec {
        fwd_cmd: "memory",
        rev_cmd: "rmemory",
        list_cmd: "mems",
        run_fwd: Session::run_to_memory,
        run_rev: Session::run_to_rmemory,
        make_stop: Stop::Memory,
        prog: MEM_PROG,
        site_pc: 1,
        first_steps: 2,
        land_pc: 2,
        second_pos: 4,
        reversible: true,
        watch: Some(Watch::Mem(1)),
        display_expr: "r2",
        first_site_line: "pc=1 (ex) | EXCH r2, [r1]\n",
        horizon_prog: MEM_HORIZON,
        rev_horizon: RevHorizon::ReversibleAfterBurn,
        trap_prog: MEM_TRAP,
        trap_pc: 1,
        trap: Trap::TMem,
    },
    FamilySpec {
        fwd_cmd: "swap",
        rev_cmd: "rswap",
        list_cmd: "swaps",
        run_fwd: Session::run_to_swap,
        run_rev: Session::run_to_rswap,
        make_stop: Stop::Swap,
        prog: SWAP_PROG,
        site_pc: 1,
        first_steps: 2,
        land_pc: 2,
        second_pos: 4,
        reversible: true,
        watch: Some(Watch::Reg(1)),
        display_expr: "r1",
        first_site_line: "pc=1 (sw) | SWAP r1, r2\n",
        horizon_prog: SWAP_HORIZON,
        rev_horizon: RevHorizon::ReversibleAfterBurn,
        trap_prog: SWAP_TRAP,
        trap_pc: 1,
        trap: Trap::TZero,
    },
    FamilySpec {
        fwd_cmd: "shift",
        rev_cmd: "rshift",
        list_cmd: "shifts",
        run_fwd: Session::run_to_shift,
        run_rev: Session::run_to_rshift,
        make_stop: Stop::Shift,
        prog: SHIFT_PROG,
        site_pc: 1,
        first_steps: 2,
        land_pc: 2,
        second_pos: 3,
        reversible: true,
        watch: Some(Watch::Reg(2)),
        display_expr: "r2",
        first_site_line: "pc=1 (sl) | SLLX r2, r1, 2\n",
        horizon_prog: SHIFT_HORIZON,
        rev_horizon: RevHorizon::ReversibleAfterBurn,
        trap_prog: SHIFT_TRAP,
        trap_pc: 1,
        trap: Trap::TZero,
    },
    FamilySpec {
        fwd_cmd: "alu",
        rev_cmd: "ralu",
        list_cmd: "alus",
        run_fwd: Session::run_to_alu,
        run_rev: Session::run_to_ralu,
        make_stop: Stop::Alu,
        prog: ALU_PROG,
        site_pc: 1,
        first_steps: 2,
        land_pc: 2,
        second_pos: 4,
        reversible: true,
        watch: Some(Watch::Reg(1)),
        display_expr: "r1",
        first_site_line: "pc=1 (first) | ADDI r1, 4\n",
        horizon_prog: ALU_HORIZON,
        rev_horizon: RevHorizon::ReversibleAfterBurn,
        trap_prog: ALU_TRAP,
        trap_pc: 1,
        trap: Trap::TZero,
    },
    FamilySpec {
        fwd_cmd: "horizon",
        rev_cmd: "rhorizon",
        list_cmd: "horizons",
        run_fwd: Session::run_to_horizon,
        run_rev: Session::run_to_rhorizon,
        make_stop: Stop::Horizon,
        prog: HORIZON_PROG,
        site_pc: 1,
        first_steps: 2,
        land_pc: 2,
        second_pos: 4,
        reversible: false,
        watch: Some(Watch::Reg(1)),
        display_expr: "r1",
        first_site_line: "pc=1 (take) | IN_EXCH r1\n",
        horizon_prog: HORIZON_PROG,
        rev_horizon: RevHorizon::MatchAt { pc: 5, steps: 1 },
        trap_prog: HORIZON_TRAP,
        trap_pc: 1,
        trap: Trap::TIn,
    },
    FamilySpec {
        fwd_cmd: "in",
        rev_cmd: "rin",
        list_cmd: "ins",
        run_fwd: Session::run_to_in,
        run_rev: Session::run_to_rin,
        make_stop: Stop::In,
        prog: IN_PROG,
        site_pc: 1,
        first_steps: 2,
        land_pc: 2,
        second_pos: 4,
        reversible: false,
        watch: Some(Watch::Reg(2)),
        display_expr: "r2",
        first_site_line: "pc=1 (i1) | IN_EXCH r2\n",
        horizon_prog: IN_HORIZON,
        rev_horizon: RevHorizon::MismatchAt { pc: 2, steps: 1 },
        trap_prog: HORIZON_TRAP,
        trap_pc: 1,
        trap: Trap::TIn,
    },
    FamilySpec {
        fwd_cmd: "out",
        rev_cmd: "rout",
        list_cmd: "outs",
        run_fwd: Session::run_to_out,
        run_rev: Session::run_to_rout,
        make_stop: Stop::Out,
        prog: OUT_PROG,
        site_pc: 1,
        first_steps: 2,
        land_pc: 2,
        second_pos: 4,
        reversible: false,
        watch: None,
        display_expr: "r2",
        first_site_line: "pc=1 (o1) | OUT_COMMIT r1\n",
        horizon_prog: OUT_HORIZON,
        rev_horizon: RevHorizon::MismatchAt { pc: 2, steps: 1 },
        trap_prog: OUT_TRAP,
        trap_pc: 1,
        trap: Trap::TPark,
    },
];
