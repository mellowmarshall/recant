//! The requantization stages alone, on every PE of the array at once,
//! against `recant_workloads::quant::requantize` over a dense range of
//! accumulators: small right shifts and multipliers near ½ put many
//! values exactly on the rounding ties of both roundings (the nudge of the
//! doubling high multiply and the divide by a power of two), and negative
//! products exercise the truncation toward zero. Random GEMM tiles almost
//! never land on these cases.

use recant_engine::array::Array;
use recant_engine::config::{Config, SegmentBuilder, Topology};
use recant_engine::kernels::requant;
use recant_engine::sched::pad;
use recant_workloads::qgemm::Lcg;
use recant_workloads::quant::{Activation, Requant, requantize};

/// Requantize `accs` (one per PE) on the array; the OUT registers.
fn on_array(accs: &[i32], rq: Requant, zero_point: i8, act: Activation) -> Vec<i8> {
    let topo = Topology::DEFAULT;
    let mut cfg = Config::new(topo);
    let mut seg = SegmentBuilder::new(topo.pes());
    for (pe, &acc) in accs.iter().enumerate() {
        seg.place_all(pe, 0, &pad(&requant::ops(rq)));
        cfg.live.push((pe, requant::ACC, acc as u32));
        for (reg, v, parked) in requant::registers(rq, zero_point, act) {
            if parked {
                cfg.consts.push((pe, reg, v));
            } else {
                cfg.live.push((pe, reg, v));
            }
        }
    }
    cfg.segments.push(seg.finish(1));
    let mut a = Array::new(cfg).expect("valid");
    while a.step().expect("no fault") {}
    (0..accs.len())
        .map(|pe| a.state().regs[pe][requant::OUT.index()] as i32 as i8)
        .collect()
}

#[test]
fn requantization_matches_tflite_on_the_ties() {
    let pes = Topology::DEFAULT.pes();
    let multipliers = [
        Requant {
            multiplier: 1 << 30,
            shift: 0,
        },
        Requant {
            multiplier: 1 << 30,
            shift: -1,
        },
        Requant {
            multiplier: (1 << 30) + 3,
            shift: -2,
        },
        Requant {
            multiplier: 1_518_500_250,
            shift: -3,
        },
        Requant {
            multiplier: (1 << 30) + (1 << 29),
            shift: -5,
        },
        Requant {
            multiplier: 1 << 30,
            shift: 1,
        },
        Requant::from_real(0.0123),
    ];
    let clamps = [
        (0i8, Activation::NONE),
        (-7, Activation::relu(-7)),
        (5, Activation { min: -20, max: 30 }),
    ];
    let accs: Vec<i32> = (-600..600)
        .chain([i32::MAX / 4, i32::MIN / 4, -(1 << 20) - 1])
        .collect();
    for rq in multipliers {
        for (z, act) in clamps {
            for chunk in accs.chunks(pes) {
                let golden: Vec<i8> = chunk
                    .iter()
                    .map(|&acc| requantize(acc, rq, z, act))
                    .collect();
                assert_eq!(
                    on_array(chunk, rq, z, act),
                    golden,
                    "{rq:?} Z {z} {act:?} accs {chunk:?}"
                );
            }
        }
    }
}

#[test]
fn requantization_matches_tflite_on_random_parameters() {
    let pes = Topology::DEFAULT.pes();
    let mut g = Lcg(4242);
    for _ in 0..60 {
        let multiplier = match g.next_u32() as i32 {
            i32::MIN => i32::MAX,
            m => m,
        };
        let rq = Requant {
            multiplier,
            shift: (g.next_u32() % 63) as i32 - 31,
        };
        let z = g.next_i8();
        let (lo, hi) = (g.next_i8(), g.next_i8());
        let act = Activation {
            min: lo.min(hi),
            max: lo.max(hi),
        };
        let left = rq.shift.max(0);
        // accumulators whose left shift stays in i32 (the golden function's contract)
        let accs: Vec<i32> = (0..pes).map(|_| (g.next_u32() as i32) >> left).collect();
        let golden: Vec<i8> = accs
            .iter()
            .map(|&acc| requantize(acc, rq, z, act))
            .collect();
        assert_eq!(on_array(&accs, rq, z, act), golden, "{rq:?} Z {z} {act:?}");
    }
}
