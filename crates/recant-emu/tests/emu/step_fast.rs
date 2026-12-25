use recant_emu::asm::assemble;
use recant_emu::code::Code;
use recant_emu::encoding::{decode_raw, encode};
use recant_emu::isa::{Instr, Reg};
use recant_emu::machine::{Dir, LIVE, Machine, NULL_ZERO, PEAK, Res, Trap};
use recant_emu::step::{run_code, run_code_quiet, step};

fn next(s: &mut u64) -> u32 {
    *s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *s;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) as u32
}

fn word(s: &mut u64, op: u32) -> u32 {
    let raw = (op << 26) | (next(s) & 0x03ff_ffff);
    match next(s) % 4 {
        0 => raw,
        _ => encode(decode_raw(raw)),
    }
}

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

fn machine32(s: &mut u64, prog: Vec<u32>) -> Machine {
    let len = prog.len() as u32;
    let mut m = Machine::new(prog, 32, 16);
    for r in 1..32 {
        m.regs[r] = match next(s) % 4 {
            0 => next(s) % 24,
            1 => 0,
            2 => 0x8000_0000 | (next(s) & 0xff),
            _ => next(s),
        };
        m.park[r] = match next(s) % 8 {
            0 => PEAK,
            1 => NULL_ZERO,
            2 => next(s) % 5,
            _ => LIVE,
        };
    }
    if next(s).is_multiple_of(16) {
        m.park[0] = next(s) % 4;
    }
    for slot in &mut m.mem {
        *slot = next(s);
    }
    for _ in 0..(next(s) % 3) {
        m.input.push_back(next(s));
    }
    m.br = match next(s) % 3 {
        0 => next(s) % 4,
        1 => 0u32.wrapping_sub(next(s) % 4),
        _ => 0,
    };
    m.pc = next(s) % (len + 2);
    if next(s).is_multiple_of(2) {
        m.dir = Dir::Backward;
    }
    m
}

fn assert_step_parity(limit: u64, m: &Machine, code: &Code, label: &str) {
    let (want_seen, want_res, want_charge) = ref_run(limit, m.clone());
    let mut got_seen = Vec::new();
    let m_obs = Res::Run(m.clone());
    let run_obs = || run_code(limit, m_obs, code, |x| got_seen.push(x.clone()));
    let (got_obs, obs_work) = recant_meter::measure(run_obs);
    let (got_quiet, quiet_work) =
        recant_meter::measure(|| run_code_quiet(limit, Res::Run(m.clone()), code));
    assert_eq!(got_seen, want_seen, "{label}: observed snapshots");
    assert_eq!(got_obs, want_res, "{label}: observed result");
    assert_eq!(got_quiet, want_res, "{label}: quiet result");
    assert_eq!(
        obs_work.get(recant_meter::Unit::Emu),
        want_charge,
        "{label}: observed Emu meter"
    );
    assert_eq!(
        quiet_work.get(recant_meter::Unit::Emu),
        want_charge,
        "{label}: quiet Emu meter"
    );
}

#[test]
fn fast_32_reg_differential_matches_reference_step_in_both_directions() {
    let mut s = 0x900d_f00d;
    let mut stops = 0usize;
    for op in 0..64 {
        for _ in 0..160 {
            let prog: Vec<u32> = (0..8).map(|_| word(&mut s, op)).collect();
            let code = Code::new(&prog);
            let m = machine32(&mut s, prog);
            assert_step_parity(10, &m, &code, &format!("random op {op}"));
            if run_code_quiet(10, Res::Run(m), &code).trap().is_some() {
                stops += 1;
            }
        }
    }
    assert!(stops > 64 * 80, "{stops} random runs stopped");

    let all_ops = "\
.mem 8
.data 1, 11, 22, 33
.input 77, 88
.reg r1, 5
.reg r2, 3
.reg r9, 1
.reg r10, -4
        ADDI  r3, 7
        XORI  r4, 0x55
        ADD   r3, r1
        SUB   r3, r2
        XOR   r4, r1
        NEG   r4
        ANDX  r5, r1, r2
        ORX   r5, r1, r3
        MAC   r6, r1, r2
        SLLX  r7, r1, 2
        SRLX  r7, r3, 1
        ROTL  r5, 5
        ROTR  r5, 3
        SLTUX r8, r2, r1
        SWAP  r1, r2
        CSWAP r9, r1, r2
        CSWAP r10, r3, r4
        EXCH  r3, [r9]
        MXOR  r4, [r9]
gt_s:   BGTZ  r1, gt_t
gt_t:   CBGTZ r1, gt_s
nz_s:   BNZ   r9, nz_t
nz_t:   CBNZ  r9, nz_s
b0:     BRA   c0
c0:     CBRA  b0
        PARK  r11
        PARKZ r12
        WAKEZ r12
        WAKE  r11
        IN_EXCH r13
        OUT_COMMIT r13
        BURN  r13
        HALT
";
    let p = assemble(all_ops).expect("assembles");
    let code = p.code();
    let total = ref_run(100, p.machine.clone()).2;
    for k in 0..=total + 1 {
        assert_step_parity(k, &p.machine, code, &format!("all_ops fwd {k}"));
    }

    let rev_src = include_str!("../../programs/ex_nest.s");
    let rev = assemble(rev_src).expect("assembles");
    let rev_code = rev.code();
    let fwd_end = run_code_quiet(1000, Res::Run(rev.machine.clone()), rev_code);
    let Res::Stop(Trap::THalt, end_m) = fwd_end else {
        panic!("expected THalt, got {fwd_end:?}");
    };
    let bwd_start = end_m.with_dir(Dir::Backward);
    let bwd_total = ref_run(1000, bwd_start.clone()).2;
    for k in 0..=bwd_total + 1 {
        assert_step_parity(k, &bwd_start, rev_code, &format!("ex_nest bwd {k}"));
    }

    let mut nonzero_r0 = rev.machine.clone();
    nonzero_r0.regs[0] = 0xdead_beef;
    assert_step_parity(100, &nonzero_r0, rev_code, "nonzero r0 preserved");

    let already = Res::Stop(Trap::THalt, end_m);
    let never = |_: &Machine| panic!("not called");
    let (obs_stop, obs_w) =
        recant_meter::measure(|| run_code(10, already.clone(), rev_code, never));
    let (quiet_stop, quiet_w) =
        recant_meter::measure(|| run_code_quiet(10, already.clone(), rev_code));
    assert_eq!(obs_stop, already);
    assert_eq!(quiet_stop, already);
    assert_eq!(obs_w.get(recant_meter::Unit::Emu), 0);
    assert_eq!(quiet_w.get(recant_meter::Unit::Emu), 0);
}

type Pairs<'a> = &'a [(usize, u32)];

#[derive(Clone, Copy)]
struct TrapEnv<'a> {
    dir: Dir,
    br: u32,
    parks: Pairs<'a>,
    regs: Pairs<'a>,
}

const FWD: TrapEnv<'static> = TrapEnv {
    dir: Dir::Forward,
    br: 0,
    parks: &[],
    regs: &[],
};

fn env<'a>(dir: Dir, br: u32, parks: Pairs<'a>, regs: Pairs<'a>) -> TrapEnv<'a> {
    TrapEnv {
        dir,
        br,
        parks,
        regs,
    }
}

struct TrapCase<'a> {
    label: &'a str,
    instr: Instr,
    env: TrapEnv<'a>,
    want: Trap,
}

fn tc<'a>(label: &'a str, instr: Instr, env: TrapEnv<'a>, want: Trap) -> TrapCase<'a> {
    TrapCase {
        label,
        instr,
        env,
        want,
    }
}

fn check_trap(c: TrapCase<'_>) {
    let prog = vec![encode(c.instr)];
    let code = Code::new(&prog);
    let mut m = Machine::new(prog, 32, 4);
    let e = c.env;
    m.dir = e.dir;
    m.pc = if e.dir == Dir::Backward { 1 } else { 0 };
    m.br = e.br;
    for &(idx, flag) in e.parks {
        m.park[idx] = flag;
    }
    for &(idx, val) in e.regs {
        m.regs[idx] = val;
    }
    let expected = Res::Stop(c.want, m.clone());
    let mut ref_m = m.clone();
    assert_eq!(step(&mut ref_m), Err(c.want), "{}: ref step trap", c.label);
    assert_eq!(ref_m, m, "{}: ref step unchanged", c.label);
    assert_eq!(
        run_code(4, Res::Run(m.clone()), &code, |_| {}),
        expected,
        "{}: run_code",
        c.label
    );
    assert_eq!(
        run_code_quiet(4, Res::Run(m), &code),
        expected,
        "{}: run_code_quiet",
        c.label
    );
}

#[test]
fn trap_priority_tpark_beats_tzero_talias_tcome_and_exact_order() {
    let r = Reg::from_bits;
    let cases = [
        tc(
            "park beats tzero on ADD r0, r1",
            Instr::Add { d: r(0), s: r(1) },
            env(Dir::Forward, 0, &[(1, PEAK)], &[]),
            Trap::TPark,
        ),
        tc(
            "park beats tzero on ADDI r0, 1",
            Instr::Addi { d: r(0), imm: 1 },
            env(Dir::Forward, 0, &[(0, PEAK)], &[]),
            Trap::TPark,
        ),
        tc(
            "park beats talias on ADD r1, r1",
            Instr::Add { d: r(1), s: r(1) },
            env(Dir::Forward, 0, &[(1, NULL_ZERO)], &[]),
            Trap::TPark,
        ),
        tc(
            "park beats tcome+tzero+talias on ADD r0, r0",
            Instr::Add { d: r(0), s: r(0) },
            env(Dir::Forward, 3, &[(0, PEAK)], &[]),
            Trap::TPark,
        ),
        tc(
            "park beats talias+tmem on EXCH r1, [r1]",
            Instr::Exch { d: r(1), a: r(1) },
            env(Dir::Forward, 0, &[(1, 3)], &[(1, 99)]),
            Trap::TPark,
        ),
        tc(
            "park beats thorizon on backward BURN r1",
            Instr::Burn { d: r(1) },
            env(Dir::Backward, 0, &[(1, PEAK)], &[]),
            Trap::TPark,
        ),
        tc(
            "park beats tzero on SWAPBR r0",
            Instr::Swapbr { d: r(0) },
            env(Dir::Forward, 5, &[(0, PEAK)], &[]),
            Trap::TPark,
        ),
        tc(
            "tcome beats tzero+talias on ADD r0, r0",
            Instr::Add { d: r(0), s: r(0) },
            env(Dir::Forward, 2, &[], &[]),
            Trap::TCome,
        ),
        tc(
            "tzero beats talias on ADD r0, r0",
            Instr::Add { d: r(0), s: r(0) },
            FWD,
            Trap::TZero,
        ),
        tc(
            "tzero beats talias on SWAP r0, r0",
            Instr::Swap { a: r(0), b: r(0) },
            FWD,
            Trap::TZero,
        ),
        tc(
            "talias beats second dst tzero on CSWAP r1, r1, r0",
            Instr::Cswap {
                c: r(1),
                a: r(1),
                b: r(0),
            },
            FWD,
            Trap::TAlias,
        ),
        tc(
            "second dst tzero on CSWAP r2, r1, r0",
            Instr::Cswap {
                c: r(2),
                a: r(1),
                b: r(0),
            },
            FWD,
            Trap::TZero,
        ),
        tc(
            "swapbr allows nonzero br and traps tzero on r0",
            Instr::Swapbr { d: r(0) },
            env(Dir::Forward, 7, &[], &[]),
            Trap::TZero,
        ),
        tc(
            "wake r0 live traps tzero before wake tpark",
            Instr::Wake { d: r(0) },
            FWD,
            Trap::TZero,
        ),
        tc(
            "wake r0 live with nonzero br traps tcome first",
            Instr::Wake { d: r(0) },
            env(Dir::Forward, 4, &[], &[]),
            Trap::TCome,
        ),
        tc(
            "park r0 backward live traps tzero before wake tpark",
            Instr::Park { d: r(0) },
            env(Dir::Backward, 0, &[], &[]),
            Trap::TZero,
        ),
        tc(
            "burn r0 backward traps thorizon before tcome and tzero",
            Instr::Burn { d: r(0) },
            env(Dir::Backward, 0, &[], &[]),
            Trap::THorizon,
        ),
        tc(
            "in_exch r0 backward traps thorizon before tzero",
            Instr::In { d: r(0) },
            env(Dir::Backward, 0, &[], &[]),
            Trap::THorizon,
        ),
        tc(
            "talias beats second dst tzero on CSWAP r0, r1, r0",
            Instr::Cswap {
                c: r(0),
                a: r(1),
                b: r(0),
            },
            FWD,
            Trap::TAlias,
        ),
        tc(
            "in_exch tnull beats tin on empty input",
            Instr::In { d: r(1) },
            env(Dir::Forward, 0, &[], &[(1, 7)]),
            Trap::TNull,
        ),
        tc(
            "exch out of bounds traps tmem with machine unchanged",
            Instr::Exch { d: r(1), a: r(2) },
            env(Dir::Forward, 0, &[], &[(1, 42), (2, 99)]),
            Trap::TMem,
        ),
    ];
    for case in cases {
        check_trap(case);
    }
}

#[test]
fn short_register_file_falls_back_and_raises_treg() {
    let r = Reg::from_bits;
    let prog = vec![
        encode(Instr::Addi { d: r(1), imm: 5 }),
        encode(Instr::Add { d: r(0), s: r(20) }),
        encode(Instr::Halt),
    ];
    let code = Code::new(&prog);

    for (nregs, nparks) in [(16usize, 16usize), (32, 16), (16, 32)] {
        let mut m = Machine::new(prog.clone(), nregs, 4);
        m.park = vec![LIVE; nparks];
        m.park[0] = PEAK;
        assert_step_parity(10, &m, &code, &format!("short {nregs}/{nparks} fwd"));
        let res = run_code_quiet(10, Res::Run(m.clone()), &code);
        assert_eq!(res.trap(), Some(Trap::TReg));
        assert_eq!(res.machine().pc, 1);
        assert_eq!(res.machine().regs[1], 5);

        let mut bwd = m;
        bwd.dir = Dir::Backward;
        bwd.pc = 2;
        assert_step_parity(10, &bwd, &code, &format!("short {nregs}/{nparks} bwd"));
        assert_eq!(
            run_code_quiet(10, Res::Run(bwd), &code).trap(),
            Some(Trap::TReg)
        );
    }

    let wide = Machine::new(prog, 40, 4);
    assert_step_parity(10, &wide, &code, "wide 40-reg fallback");
}

#[test]
fn mutated_prog_detaches_from_shared_code_table() {
    let r = Reg::from_bits;
    let p = assemble("  ADDI r1, 5\n  HALT\n").expect("assembles");
    let code = p.code();
    let mut m = p.machine.clone();
    m.prog[0] = encode(Instr::Addi { d: r(1), imm: 9 });
    assert_step_parity(10, &m, code, "mutated word");
    let res = run_code_quiet(10, Res::Run(m), code);
    assert_eq!(res.trap(), Some(Trap::THalt));
    assert_eq!(res.machine().regs[1], 9);

    let mut ins = p.machine.clone();
    ins.prog.insert(0, encode(Instr::Addi { d: r(2), imm: 3 }));
    assert_step_parity(10, &ins, code, "inserted word");
    let res = run_code_quiet(10, Res::Run(ins), code);
    assert_eq!(res.machine().regs[1], 5);
    assert_eq!(res.machine().regs[2], 3);

    let mut rem = p.machine.clone();
    rem.prog.remove(0);
    assert_step_parity(10, &rem, code, "removed word");
    let res = run_code_quiet(10, Res::Run(rem), code);
    assert_eq!(res.trap(), Some(Trap::THalt));
    assert_eq!(res.machine().regs[1], 0);

    let mut trunc = p.machine.clone();
    let len = trunc.prog.len();
    trunc.prog.truncate(len);
    assert_step_parity(10, &trunc, code, "truncate noop");
    trunc.prog.truncate(len - 1);
    assert_step_parity(10, &trunc, code, "truncated word");
    let res = run_code_quiet(10, Res::Run(trunc), code);
    assert_eq!(res.trap(), Some(Trap::TPc));
    assert_eq!(res.machine().regs[1], 5);
}
