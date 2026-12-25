use recant_emu::encoding::encode;
use recant_emu::isa::{Instr, Off26, Reg};
use recant_emu::machine::{Dir, Machine, PEAK};

use crate::decode::{Resolved, decode};
use crate::exec::execute;
use crate::mem::{Port, Tick, access, sequence};
use crate::pipeline::is_branch;
use crate::uop::{Fetched, Uop};

use super::{Issued, Kind, Resource, after_first, check, pairs, with_after_first};

fn reg(n: u32) -> Reg {
    Reg::new(n).expect("valid register")
}

fn decoded(m: &Machine, pc: u32, instr: Instr) -> (Uop, Resolved, u32) {
    let f = Fetched {
        thread: 0,
        word: encode(instr),
        pc,
    };
    let (u, r) = decode(m, f).expect("instruction decodes");
    (u, r, m.br)
}

fn vec_statics(i: Instr) -> (Vec<Resource>, Vec<Resource>, Kind) {
    use Resource::{Flag, Reg as R};
    let regs = |w: &[Reg], r: &[Reg]| {
        let mut reads: Vec<Resource> = w.iter().chain(r).flat_map(|x| [R(*x), Flag(*x)]).collect();
        reads.extend([Resource::Br, Resource::Dir]);
        (reads, w.iter().map(|x| R(*x)).collect::<Vec<_>>())
    };
    let plain = |w: &[Reg], r: &[Reg]| {
        let (reads, writes) = regs(w, r);
        (reads, writes, Kind::Plain)
    };
    match i {
        Instr::Add { d, s } | Instr::Sub { d, s } | Instr::Xor { d, s } => plain(&[d], &[s]),
        Instr::Neg { d } | Instr::Addi { d, .. } | Instr::Xori { d, .. } => plain(&[d], &[]),
        Instr::Rotl { d, .. } | Instr::Rotr { d, .. } => plain(&[d], &[]),
        Instr::Andx { d, a, b }
        | Instr::Orx { d, a, b }
        | Instr::Mac { d, a, b }
        | Instr::Sltux { d, a, b } => plain(&[d], &[a, b]),
        Instr::Sllx { d, a, .. } | Instr::Srlx { d, a, .. } => plain(&[d], &[a]),
        Instr::Swap { a, b } => plain(&[a, b], &[]),
        Instr::Cswap { c, a, b } => plain(&[a, b], &[c]),
        Instr::Park { d } | Instr::Wake { d } | Instr::Parkz { d } | Instr::Wakez { d } => {
            let (reads, _) = regs(&[], &[d]);
            (reads, vec![Flag(d)], Kind::Plain)
        }
        Instr::Mxor { d, a } | Instr::Exch { d, a } => {
            let (reads, writes) = regs(&[d], &[a]);
            (reads, writes, Kind::Mem)
        }
        _ => (Vec::new(), Vec::new(), Kind::Alone),
    }
}

fn vec_pairs(a: Instr, b: Instr) -> bool {
    let (ra, wa, ka) = vec_statics(a);
    let (rb, wb, kb) = vec_statics(b);
    let limits = !matches!(
        (ka, kb),
        (Kind::Alone, _) | (_, Kind::Alone) | (Kind::Mem, Kind::Mem)
    );
    let meets = |w: &[Resource], r: &[Resource], o: &[Resource]| {
        w.iter().any(|x| r.contains(x) || o.contains(x))
    };
    limits && !meets(&wa, &rb, &wb) && !meets(&wb, &ra, &wa)
}

fn vec_effects(issued: &Issued) -> (Vec<Resource>, Vec<Resource>) {
    let u = issued.u;
    let ops = &u.regs[..u.nops];
    let mut reads: Vec<Resource> = ops.iter().map(|r| Resource::Reg(*r)).collect();
    reads.extend(ops.iter().map(|r| Resource::Flag(*r)));
    reads.extend([Resource::Br, Resource::Dir]);
    let mut writes: Vec<Resource> = u.writes.iter().map(|r| Resource::Reg(*r)).collect();
    writes.extend(u.park.map(|(r, _)| Resource::Flag(r)));
    if let Some(a) = u.addr {
        reads.push(Resource::Mem(a));
        if sequence(u.ctrl).contains(&Tick::Write) {
            writes.push(Resource::Mem(a));
        }
    }
    if issued.r.br != issued.br || u.come.is_some() {
        writes.push(Resource::Br);
    }
    if issued.r.pops {
        reads.push(Resource::Input);
        writes.push(Resource::Input);
    }
    if u.out.is_some() {
        writes.push(Resource::Output);
    }
    (reads, writes)
}

fn vec_check(a: &Issued, b: &Issued) -> Result<(), String> {
    let (ra, wa) = vec_effects(a);
    let (rb, wb) = vec_effects(b);
    for (w, other) in [(&wa, [&rb, &wb]), (&wb, [&ra, &wa])] {
        if let Some(x) = w.iter().find(|x| other.iter().any(|o| o.contains(x))) {
            return Err(format!(
                "{:?} and {:?} share {x:?}, written by one of them",
                a.u.ctrl, b.u.ctrl
            ));
        }
    }
    if a.u.addr.is_some() && b.u.addr.is_some() {
        return Err(format!(
            "{:?} and {:?}: two data-memory accesses in one bundle",
            a.u.ctrl, b.u.ctrl
        ));
    }
    let alone = |u: &Uop| {
        u.ctrl.is_horizon() || is_branch(u.ctrl) || matches!(u.ctrl, Instr::Swapbr { .. })
    };
    if let Some(u) = [a.u, b.u].into_iter().find(|u| alone(u)) {
        return Err(format!(
            "{:?}, a branch, SWAPBR or horizon, in a bundle",
            u.ctrl
        ));
    }
    Ok(())
}

fn assert_after_first_parity(m: &mut Machine, a: &Uop, b: &Uop) {
    let before = m.clone();
    let want = after_first(&before, a, b);
    let mut seen = None;
    with_after_first(m, a, b, |after| seen = Some(after.clone()));
    assert_eq!(seen.as_ref(), Some(&want));
    assert_eq!(*m, before);
}

#[test]
fn after_first_patch_restore_matches_cloned_reference() {
    let (r1, r2, r3, r4) = (reg(1), reg(2), reg(3), reg(4));
    let plain_a = Instr::Addi { d: r1, imm: 5 };
    let plain_b = Instr::Addi { d: r2, imm: 7 };
    let exch_b = Instr::Exch { d: r3, a: r4 };
    let mxor_b = Instr::Mxor { d: r3, a: r4 };

    for dir in [Dir::Forward, Dir::Backward] {
        let (pc_a, pc_b, pc_done) = match dir {
            Dir::Forward => (0, 1, 2),
            Dir::Backward => (1, 0, 0),
        };
        for second in [plain_b, exch_b, mxor_b] {
            let mut m = Machine::new(vec![encode(plain_a), encode(second)], 32, 4);
            m.dir = dir;
            m.pc = match dir {
                Dir::Forward => 0,
                Dir::Backward => 2,
            };
            m.set_reg(r1, 0x10);
            m.set_reg(r2, 0x20);
            m.set_reg(r3, 0xdead_beef);
            m.set_reg(r4, 2);
            m.mem[2] = 0x1234_5678;

            let (mut a, _, _) = decoded(&m, pc_a, plain_a);
            let (mut b, _, _) = decoded(&m, pc_b, second);
            execute(&mut a);
            execute(&mut b);
            if b.addr.is_some() {
                access(&mut m.mem, &mut Port::default(), &mut b).expect("mem access");
            }
            m.pc = pc_done;
            m.set_reg(r1, a.results[0]);

            assert_after_first_parity(&mut m, &a, &b);

            if matches!(second, Instr::Exch { .. }) {
                let before = m.clone();
                let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    with_after_first(&mut m, &a, &b, |_| panic!("callback panic"));
                }));
                assert!(panicked.is_err());
                assert_eq!(m, before);
            }
        }
    }
}

#[test]
fn pairs_and_check_bitmasks_match_vec_reference() {
    let (r0, r1, r2, r3, r4, r31) = (reg(0), reg(1), reg(2), reg(3), reg(4), reg(31));
    let off3 = Off26::from_bits(3);
    let sample = [
        Instr::Add { d: r1, s: r2 },
        Instr::Sub { d: r2, s: r3 },
        Instr::Xor { d: r31, s: r1 },
        Instr::Neg { d: r31 },
        Instr::Addi { d: r1, imm: 1 },
        Instr::Xori { d: r31, imm: 2 },
        Instr::Andx {
            d: r1,
            a: r2,
            b: r31,
        },
        Instr::Orx {
            d: r3,
            a: r4,
            b: r0,
        },
        Instr::Mac {
            d: r2,
            a: r3,
            b: r4,
        },
        Instr::Sllx {
            d: r1,
            a: r2,
            sh: r3,
        },
        Instr::Srlx {
            d: r31,
            a: r4,
            sh: r1,
        },
        Instr::Rotl { d: r1, sh: r2 },
        Instr::Rotr { d: r31, sh: r3 },
        Instr::Sltux {
            d: r4,
            a: r1,
            b: r31,
        },
        Instr::Swap { a: r1, b: r31 },
        Instr::Cswap {
            c: r3,
            a: r1,
            b: r2,
        },
        Instr::Exch { d: r1, a: r2 },
        Instr::Mxor { d: r3, a: r4 },
        Instr::Park { d: r1 },
        Instr::Wake { d: r31 },
        Instr::Parkz { d: r2 },
        Instr::Wakez { d: r3 },
        Instr::Bnz { s: r1, off: 3 },
        Instr::Cbnz { s: r1, off: 3 },
        Instr::Bgtz { s: r2, off: 3 },
        Instr::Cbgtz { s: r2, off: 3 },
        Instr::Bra { off: off3 },
        Instr::Cbra { off: off3 },
        Instr::Swapbr { d: r1 },
        Instr::Burn { d: r1 },
        Instr::In { d: r1 },
        Instr::Out { s: r1 },
        Instr::Halt,
        Instr::Illegal,
    ];
    for &a in &sample {
        for &b in &sample {
            assert_eq!(pairs(a, b), vec_pairs(a, b), "pairs({a:?}, {b:?})");
        }
    }

    let mut m = Machine::new(Vec::new(), 32, 4);
    m.set_reg(r2, 0);
    m.set_reg(r4, 1);
    m.input.push_back(7);
    let mut m_parked = m.clone();
    m_parked.set_park(r31, PEAK);
    let mut m_nz = m.clone();
    m_nz.set_reg(r1, 5);

    let cases = [
        (
            decoded(&m, 0, Instr::Addi { d: r1, imm: 1 }),
            decoded(&m, 1, Instr::Xor { d: r31, s: r2 }),
        ),
        (
            decoded(&m, 0, Instr::Addi { d: r1, imm: 1 }),
            decoded(&m, 1, Instr::Addi { d: r1, imm: 2 }),
        ),
        (
            decoded(&m, 0, Instr::Addi { d: r31, imm: 1 }),
            decoded(&m, 1, Instr::Xor { d: r2, s: r31 }),
        ),
        (
            decoded(&m, 0, Instr::Park { d: r1 }),
            decoded(&m, 1, Instr::Xor { d: r2, s: r1 }),
        ),
        (
            decoded(&m_parked, 0, Instr::Wake { d: r31 }),
            decoded(&m, 1, Instr::Xor { d: r2, s: r31 }),
        ),
        (
            decoded(&m, 0, Instr::Exch { d: r1, a: r2 }),
            decoded(&m, 1, Instr::Mxor { d: r3, a: r2 }),
        ),
        (
            decoded(&m, 0, Instr::Exch { d: r1, a: r2 }),
            decoded(&m, 1, Instr::Mxor { d: r3, a: r4 }),
        ),
        (
            decoded(&m, 0, Instr::Mxor { d: r1, a: r2 }),
            decoded(&m, 1, Instr::Mxor { d: r3, a: r2 }),
        ),
        (
            decoded(&m, 0, Instr::Bra { off: off3 }),
            decoded(&m, 1, Instr::Addi { d: r2, imm: 1 }),
        ),
        (
            decoded(&m, 0, Instr::Bnz { s: r1, off: 3 }),
            decoded(&m, 1, Instr::Addi { d: r2, imm: 1 }),
        ),
        (
            decoded(&m_nz, 0, Instr::Swapbr { d: r1 }),
            decoded(&m, 1, Instr::Addi { d: r2, imm: 1 }),
        ),
        (
            decoded(&m, 0, Instr::Swapbr { d: r1 }),
            decoded(&m, 1, Instr::Addi { d: r2, imm: 1 }),
        ),
        (
            decoded(&m, 0, Instr::In { d: r1 }),
            decoded(&m, 1, Instr::Addi { d: r2, imm: 1 }),
        ),
        (
            decoded(&m, 0, Instr::In { d: r1 }),
            decoded(&m, 1, Instr::In { d: r2 }),
        ),
        (
            decoded(&m, 0, Instr::Out { s: r1 }),
            decoded(&m, 1, Instr::Out { s: r2 }),
        ),
        (
            decoded(&m, 0, Instr::Burn { d: r1 }),
            decoded(&m, 1, Instr::Addi { d: r2, imm: 1 }),
        ),
    ];

    for ((ua, ra, bra), (ub, rb, brb)) in cases {
        let ia = Issued {
            u: &ua,
            r: ra,
            br: bra,
        };
        let ib = Issued {
            u: &ub,
            r: rb,
            br: brb,
        };
        assert_eq!(check(&ia, &ib), vec_check(&ia, &ib));
        assert_eq!(check(&ib, &ia), vec_check(&ib, &ia));
    }
}
