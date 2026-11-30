//! The array's rules on small configurations: link timing in ticks, the
//! latch protocol, hazards, faults that change nothing, the static
//! checks; the configuration image; the PE operations against the PISA-T
//! emulator (one source of truth for the shared operations); and a CRC-32
//! driven through the controller's memory map only.

use recant_emu::isa::{Instr, Reg as EReg};
use recant_emu::machine::Machine;
use recant_engine::array::{Array, FaultKind};
use recant_engine::config::{Config, SegmentBuilder, Topology};
use recant_engine::controller::{self, Engine};
use recant_engine::counters::Activity;
use recant_engine::image::{MAGIC, MAGIC_V2, decode, encode, from_image, to_image};
use recant_engine::kernels::crc32;
use recant_engine::op::{Dir, Op, Reg};
use recant_engine::timing::{HOP_TICKS, TICKS_PER_CYCLE, latency, tick};
use recant_workloads::qgemm::Lcg;

const T: Topology = Topology::DEFAULT;

fn config(slots: &[(usize, usize, Op)]) -> Config {
    let mut seg = SegmentBuilder::new(T.pes());
    for &(pe, slot, op) in slots {
        seg.place(pe, slot, op);
    }
    let mut cfg = Config::new(T);
    cfg.segments.push(seg.finish(1));
    cfg
}

fn r(n: u8) -> Reg {
    Reg::r(n)
}

#[test]
fn a_hop_is_ready_the_next_cycle() {
    // PE 0 sends east in cycle 0; PE 1 receives in cycle 1
    let mut cfg = config(&[
        (
            0,
            0,
            Op::Send {
                dir: Dir::E,
                s: r(1),
            },
        ),
        (
            1,
            1,
            Op::Recv {
                d: r(2),
                dir: Dir::W,
            },
        ),
    ]);
    cfg.live.push((0, r(1), 42));
    let mut a = Array::new(cfg).expect("valid");
    assert!(
        latency(
            Op::Send {
                dir: Dir::E,
                s: r(1)
            }
            .class()
        ) + HOP_TICKS
            <= TICKS_PER_CYCLE
    );
    a.step().expect("send");
    a.step().expect("receive one cycle later");
    assert_eq!(a.state().regs[1][2], 42);
    assert_eq!(a.state().regs[0][1], 0, "a send moves the word");
}

#[test]
fn receiving_in_the_sending_cycle_faults() {
    let mut cfg = config(&[
        (
            0,
            0,
            Op::Send {
                dir: Dir::E,
                s: r(1),
            },
        ),
        (
            1,
            0,
            Op::Recv {
                d: r(2),
                dir: Dir::W,
            },
        ),
    ]);
    cfg.live.push((0, r(1), 42));
    let mut a = Array::new(cfg).expect("valid");
    let before = a.state().clone();
    let f = a.step().expect_err("same cycle");
    assert_eq!(f.kind, FaultKind::Conflict);
    assert_eq!(a.state(), &before, "a faulting cycle changes nothing");
}

#[test]
fn a_preloaded_token_is_ready_at_once() {
    let mut cfg = config(&[(
        1,
        0,
        Op::Recv {
            d: r(2),
            dir: Dir::W,
        },
    )]);
    cfg.tokens.push((0, Dir::E, 7));
    let mut a = Array::new(cfg).expect("valid");
    a.step().expect("token ready at tick 0");
    assert_eq!(a.state().regs[1][2], 7);
    assert_eq!(tick(1), TICKS_PER_CYCLE);
}

#[test]
fn a_multiply_needs_three_cycles() {
    let mac = Op::Mac {
        d: r(1),
        a: r(2),
        b: r(3),
    };
    let use_it = Op::Add { d: r(4), s: r(1) };
    let mut a = Array::new(config(&[(0, 0, mac), (0, 1, use_it)])).expect("valid");
    a.step().expect("mac");
    assert_eq!(a.step().expect_err("too early").kind, FaultKind::Hazard);
    let mut a = Array::new(config(&[(0, 0, mac), (0, 3, use_it)])).expect("valid");
    for _ in 0..4 {
        a.step().expect("in time");
    }
}

#[test]
fn latch_protocol() {
    let send = Op::Send {
        dir: Dir::E,
        s: r(1),
    };
    let mut cfg = config(&[(0, 0, send)]);
    cfg.tokens.push((0, Dir::E, 1));
    let mut a = Array::new(cfg).expect("valid");
    assert_eq!(a.step().expect_err("full").kind, FaultKind::LatchFull);
    let mut a = Array::new(config(&[(
        1,
        0,
        Op::Recv {
            d: r(2),
            dir: Dir::W,
        },
    )]))
    .expect("valid");
    assert_eq!(a.step().expect_err("empty").kind, FaultKind::LatchEmpty);
    let mut cfg = config(&[(
        1,
        0,
        Op::Recv {
            d: r(2),
            dir: Dir::W,
        },
    )]);
    cfg.tokens.push((0, Dir::E, 1));
    cfg.live.push((1, r(2), 5));
    let mut a = Array::new(cfg).expect("valid");
    assert_eq!(a.step().expect_err("not zero").kind, FaultKind::NotZero);
}

#[test]
fn static_checks() {
    for bad in [
        Op::Add { d: r(1), s: r(1) },
        Op::Xor {
            d: Reg::ZERO,
            s: r(1),
        },
        Op::Cswap {
            c: r(1),
            a: r(1),
            b: r(2),
        },
        Op::Rotl { d: r(1), sh: 32 },
    ] {
        assert!(Array::new(config(&[(0, 0, bad)])).is_err(), "{bad:?}");
    }
    let mut cfg = config(&[(0, 0, Op::Neg { d: r(3) })]);
    cfg.consts.push((0, r(3), 1));
    assert!(Array::new(cfg).is_err(), "writes a constant");
    let mut cfg = config(&[]);
    cfg.tokens.push((0, Dir::N, 0));
    assert!(Array::new(cfg).is_err(), "token toward a port");
    let mut cfg = config(&[(0, 0, Op::Nop)]);
    cfg.repeat = 0;
    assert!(Array::new(cfg).is_err(), "zero outer repeat");
    let mut seg = SegmentBuilder::new(T.pes());
    seg.pad_to(2);
    let mut cfg = Config::new(T);
    cfg.repeat = u32::MAX;
    cfg.segments.push(seg.finish(u32::MAX));
    assert!(Array::new(cfg).is_err(), "cycle count overflow");
}

#[test]
fn images_round_trip_and_words_are_canonical() {
    let plan = crc32::plan(&[b"xy"]).expect("maps");
    let image = to_image(&plan.config);
    assert_eq!(image[0], MAGIC, "repeat == 1 uses format 1");
    assert_eq!(from_image(&image).expect("decodes"), plan.config);
    let mut bad = image.clone();
    bad.push(0);
    assert!(from_image(&bad).is_err(), "trailing word");
    // Format 2: outer repeat > 1 round-trips and drives slot_at/of_schedule
    let mut s0 = SegmentBuilder::new(T.pes());
    s0.place(0, 0, Op::Neg { d: r(1) });
    let mut s1 = SegmentBuilder::new(T.pes());
    s1.place(0, 0, Op::Xor { d: r(2), s: r(1) });
    let mut rep = Config::new(T);
    rep.repeat = 5;
    rep.segments = vec![s0.finish(1), s1.finish(2)];
    let img2 = to_image(&rep);
    assert_eq!(img2[0], MAGIC_V2, "repeat > 1 uses format 2");
    assert_eq!(from_image(&img2).expect("decodes v2"), rep);
    assert!(from_image(&img2[..2]).is_err(), "truncated v2");
    let mut bad_rep = img2.clone();
    bad_rep[2] = 0;
    assert!(from_image(&bad_rep).is_err(), "zero outer repeat in v2");
    bad_rep[2] = 1;
    let err = from_image(&bad_rep).expect_err("non-canonical repeat == 1 in v2");
    assert!(err.0.contains("non-canonical repeat"), "{err:?}");
    assert_eq!(rep.cycles(), 15);
    assert_eq!(rep.slot_at(0), rep.slot_at(3));
    assert_eq!(rep.slot_at(2), rep.slot_at(14));
    assert_eq!(rep.slot_at(15), None);
    let mut a = Array::new(rep.clone()).expect("valid");
    while a.step().expect("steps") {}
    assert_eq!(a.counters().cycles, 15);
    assert_eq!(a.counters().forward, Activity::of_schedule(&rep));
    while a.step_back().expect("steps back") {}
    assert_eq!(a.state().cycle, 0);
    assert_eq!(a.counters().backward, a.counters().forward);
    assert_eq!(decode(1 << 26 | 1), None, "reserved bits set");
    assert_eq!(decode(63 << 26), None, "unknown opcode");
    assert_eq!(decode(0), Some(Op::Nop));
}

/// One PISA-T instruction on the emulator, from registers `regs`.
fn emulate(i: Instr, regs: &[u32]) -> Vec<u32> {
    let mut m = Machine::new(vec![recant_emu::encoding::encode(i)], 32, 0);
    m.regs[..regs.len()].copy_from_slice(regs);
    recant_emu::step::fstep(&mut m).expect("runs");
    m.regs
}

#[test]
fn shared_operations_equal_pisa_t() {
    let er = |n: u32| EReg::new(n).expect("register");
    let (d, a, b) = (r(1), r(2), r(3));
    let sh = 13u8;
    let pairs = [
        (Op::Add { d, s: a }, Instr::Add { d: er(1), s: er(2) }),
        (Op::Sub { d, s: a }, Instr::Sub { d: er(1), s: er(2) }),
        (Op::Xor { d, s: a }, Instr::Xor { d: er(1), s: er(2) }),
        (Op::Neg { d }, Instr::Neg { d: er(1) }),
        (
            Op::Andx { d, a, b },
            Instr::Andx {
                d: er(1),
                a: er(2),
                b: er(3),
            },
        ),
        (
            Op::Orx { d, a, b },
            Instr::Orx {
                d: er(1),
                a: er(2),
                b: er(3),
            },
        ),
        (
            Op::Mac { d, a, b },
            Instr::Mac {
                d: er(1),
                a: er(2),
                b: er(3),
            },
        ),
        (
            Op::Sltux { d, a, b },
            Instr::Sltux {
                d: er(1),
                a: er(2),
                b: er(3),
            },
        ),
        (
            Op::Sllx { d, a, sh },
            Instr::Sllx {
                d: er(1),
                a: er(2),
                sh: er(13),
            },
        ),
        (
            Op::Srlx { d, a, sh },
            Instr::Srlx {
                d: er(1),
                a: er(2),
                sh: er(13),
            },
        ),
        (
            Op::Rotl { d, sh },
            Instr::Rotl {
                d: er(1),
                sh: er(13),
            },
        ),
        (
            Op::Rotr { d, sh },
            Instr::Rotr {
                d: er(1),
                sh: er(13),
            },
        ),
        (Op::Swap { a: d, b: a }, Instr::Swap { a: er(1), b: er(2) }),
        (
            Op::Cswap { c: b, a: d, b: a },
            Instr::Cswap {
                c: er(3),
                a: er(1),
                b: er(2),
            },
        ),
    ];
    let mut g = Lcg(1);
    for (op, instr) in pairs {
        assert_eq!(
            encode(op),
            recant_emu::encoding::encode(instr),
            "{op:?} encodes as PISA-T"
        );
        for case in 0..50 {
            let mut regs = [0u32; 32];
            for v in &mut regs[1..4] {
                *v = g.next_u32();
            }
            if case % 5 == 0 {
                regs[3] = 0;
            }
            if case % 5 == 1 {
                regs[3] = regs[2]; // the boundary of the compares
            }
            let mut pe = regs;
            recant_engine::alu::apply(op, &mut pe);
            assert_eq!(pe.to_vec(), emulate(instr, &regs), "{op:?}");
        }
    }
}

#[test]
fn engine_operations_and_their_inverses() {
    let mut g = Lcg(2);
    let (d, a, b) = (r(1), r(2), r(3));
    for _ in 0..200 {
        let regs: [u32; 32] = std::array::from_fn(|i| if i == 0 { 0 } else { g.next_u32() });
        let (x, y) = (regs[2] as i32 as i64, regs[3] as i32 as i64);
        let mut pe = regs;
        recant_engine::alu::apply(Op::Mulhx { d, a, b }, &mut pe);
        assert_eq!(pe[1], regs[1] ^ ((x * y) >> 32) as u32);
        for op in [
            Op::Mulhx { d, a, b },
            Op::Mac { d, a, b },
            Op::Rotl { d, sh: 5 },
            Op::Add { d, s: a },
        ] {
            let mut pe = regs;
            recant_engine::alu::apply(op, &mut pe);
            recant_engine::alu::apply(op.inverse(), &mut pe);
            assert_eq!(pe, regs, "{op:?} then its inverse");
        }
    }
}

#[test]
fn crc32_through_the_memory_map() {
    let data = b"123456789";
    let plan = crc32::plan(&[data]).expect("maps");
    let mut e = Engine::new();
    assert_eq!(e.read32(controller::ID), controller::ID_VALUE);
    e.write32(controller::CONFIG_CTRL, 1);
    for w in to_image(&plan.config) {
        e.write32(controller::CONFIG_DATA, w);
    }
    e.write32(controller::CONFIG_CTRL, 2);
    assert_eq!(e.read32(controller::STATUS) & 8, 8, "configured");
    let (port, words) = &plan.inputs[0];
    for &w in words {
        e.write32(controller::PORT_BASE + 8 * *port as u32, w);
    }
    e.write32(controller::RUN_CYCLES, u32::MAX);
    e.write32(controller::CTRL, 1 | 4);
    let status = e.read32(controller::STATUS);
    assert_eq!(status & 7, 1 | 4, "done, no fault, interrupt pending");
    assert_eq!(
        u64::from(e.read32(controller::CYCLE_LO)),
        plan.config.cycles()
    );
    let count = e.read32(controller::COUNT_BASE + 4 * *port as u32);
    assert_eq!(count as usize, data.len() + 1);
    let out: Vec<u32> = (0..count)
        .map(|_| e.read32(controller::PORT_BASE + 8 * *port as u32 + 4))
        .collect();
    assert_eq!(out[data.len()], recant_workloads::crc32::checksum(data));
    // the drained outputs are a horizon: a backward run faults
    e.write32(controller::CTRL, 1 | 2);
    assert_eq!(
        e.read32(controller::FAULT) & 0xff,
        FaultKind::LatchEmpty.code()
    );
}
