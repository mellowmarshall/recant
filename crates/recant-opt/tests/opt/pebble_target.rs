use super::contract::{samples, want};
use crate::pebble_fixtures::{
    self, ARX_HASH, DOT_PRODUCT, DOT_PRODUCT_ZERO, MULTI_CALL_PARK, MULTI_CALL_PARK_ZERO,
    NESTED_LOCALS, NESTED_LOCALS_ZERO, STEP_ZERO, TWO_ZERO, call_pairs, lowered, stdlib, two,
};
use recant_mir::cost::{Events, WORD_BITS};
use recant_mir::interp::{Ran, State, Stop, run, run_seen, run_state};
use recant_mir::invert::Oriented;
use recant_mir::ir::{Dir, FlagOp, Instr, Module};
use recant_mir::{park, wf};
use recant_opt::park_opt::ParkPrice;
use recant_opt::pebble::{
    Adiabatic2LalCostModel, NativeHostCostModel, OpticalMziCostModel, ParkWeights, PebbleCost,
    PebblePark, Pebbled, PisaTCostModel, TargetArch, TargetCostModel, calibrated, pebble,
    pebble_for, pebble_step_with, pebble_with_model, pebble_with_park, pebble_with_park_for,
    pebble_with_park_model,
};
use recant_workloads::crc32::{POLY, step as crc_step};

fn assert_clean(m: &Module) {
    let c = wf::check(m).expect("wf::check");
    park::check(&c).expect("park::check");
}

fn burn_count(m: &Module) -> usize {
    let is_burn = |i: &&Instr| {
        matches!(
            i,
            Instr::Flag {
                op: FlagOp::Burn,
                ..
            }
        )
    };
    m.main
        .blocks
        .iter()
        .flat_map(|b| &b.body)
        .filter(is_burn)
        .count()
}

fn uncall_procs(m: &Module) -> Vec<usize> {
    let uncall = |i: &Instr| match i {
        Instr::Call {
            dir: Dir::Backward,
            proc,
            ..
        } => Some(*proc),
        _ => None,
    };
    m.main
        .blocks
        .iter()
        .flat_map(|b| &b.body)
        .filter_map(uncall)
        .collect()
}

fn ran_burn(c: &wf::Checked, fuel: u32, start: &[u32]) -> bool {
    let mut seen = false;
    let st = State::flat(c.module().vars.len(), start).expect("state");
    let _ = run_seen(c, Dir::Forward, fuel, fuel, st, |s| {
        seen |= matches!(
            s.ran,
            Ran::Instr(Oriented::Flag {
                op: FlagOp::Burn,
                ..
            })
        );
    });
    seen
}

fn verify_forward_and_backward(
    orig: &Module,
    opt: &Module,
    fuel: u32,
    starts: &[Vec<u32>],
) -> Vec<Result<Vec<u32>, Stop>> {
    let (co, cp) = (
        wf::check(orig).expect("orig wf"),
        wf::check(opt).expect("opt wf"),
    );
    park::check(&cp).expect("opt park::check");
    starts
        .iter()
        .map(|st| {
            let s0 = State::flat(orig.vars.len(), st).expect("state");
            let fwd_orig = run_state(&co, Dir::Forward, fuel, fuel, s0.clone());
            let fwd_opt = run_state(&cp, Dir::Forward, fuel, fuel, s0);
            assert_eq!(
                fwd_orig,
                fwd_opt,
                "forward mismatch for {st:?}\n{}",
                recant_mir::print::print(opt)
            );
            if let Ok(end_state) = &fwd_opt {
                let end_words = end_state.words();
                let back = run(&cp, Dir::Backward, fuel, fuel, &end_words);
                if ran_burn(&cp, fuel, st) {
                    assert_eq!(
                        back,
                        Err(Stop::Horizon),
                        "burn must stop backward at SHorizon"
                    );
                } else {
                    assert_eq!(
                        back,
                        Ok(st.clone()),
                        "unburned schedule must invert cleanly"
                    );
                }
            }
            fwd_opt.map(|s| s.words())
        })
        .collect()
}

fn assert_pebbled_monotone(r: &Pebbled) {
    assert!(r.cost <= r.all_recant.min(r.all_burn), "monotone: {r:?}");
}

fn assert_park_monotone(r: &PebblePark) {
    assert!(r.cost <= r.all_recant.min(r.all_burn), "monotone: {r:?}");
    assert!(r.cost <= r.cost_without_park, "park monotone: {r:?}");
}

fn multi_stage_kernel() -> (Module, Vec<u32>) {
    let deep_body = (1..=36u32)
        .map(|k| format!("d ^= x + {k}"))
        .collect::<Vec<_>>()
        .join("; ");
    let swaps = "c <=> w0; w0 <=> c; ".repeat(9);
    let src = format!(
        "x a b c d out
procedure nl_stage
  b += x * 3; b += x * 5; b += x * 7; b += x * 11; b += x * 13
procedure swap_stage
  local w0 = 0 do c ^= x; {swaps}c ^= x << 1 delocal w0 = 0
procedure deep_stage
  {deep_body}
procedure main
  a ^= x ^ 5; out ^= a; a ^= x ^ 5;
  call nl_stage; out ^= b; uncall nl_stage;
  call swap_stage; out ^= c; uncall swap_stage;
  call deep_stage; out ^= d; uncall deep_stage
"
    );
    let zero = vec![0, u32::MAX, u32::MAX, u32::MAX, u32::MAX, 0, 0];
    (lowered(&src), zero)
}

#[test]
fn pisa_t_bit_exact_and_cost_exact_parity_with_baseline() {
    let step_mod = recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses");
    let two_mod = recant_mir::parse::parse(&two(POLY, POLY)).expect("parses");
    let multi_mod = lowered(MULTI_CALL_PARK);

    let mut corpus: Vec<(&str, Module, Vec<u32>)> = vec![
        ("lifted_crc_step", step_mod, STEP_ZERO.to_vec()),
        ("lifted_crc_two", two_mod, TWO_ZERO.to_vec()),
        ("multi_call_park", multi_mod, MULTI_CALL_PARK_ZERO.to_vec()),
    ];
    for k in stdlib().into_iter().chain(call_pairs()) {
        corpus.push((k.name, k.module, k.zero));
    }

    let prices = [
        PebbleCost::default(),
        PebbleCost::burn_ratio(2),
        PebbleCost::burn_ratio(4),
        PebbleCost::burn_ratio(10),
        PebbleCost {
            op: 64,
            bit: 1,
            memory: 0,
            control: 0,
        },
    ];
    let park_prices = [
        ParkPrice::disabled(),
        ParkPrice::default(),
        ParkPrice::uniform(1, 2),
    ];

    for (name, m, zero) in &corpus {
        let (def_legacy, rep_legacy) = pebble(m, zero, &PebbleCost::default());
        let (def_arch, rep_arch) = pebble_for(m, zero, TargetArch::PisaT);
        assert_eq!(def_arch, def_legacy, "{name}: default PisaT module drift");
        assert_eq!(rep_arch, rep_legacy, "{name}: default PisaT report drift");

        for price in &prices {
            let model = PisaTCostModel::from(*price);
            assert_eq!(
                pebble_with_model(m, zero, &model),
                pebble(m, zero, price),
                "{name}: pebble parity at {price:?}"
            );
            for park_price in &park_prices {
                let parked_model = model.with_park(ParkWeights::from(*park_price));
                assert_eq!(
                    pebble_with_park_model(m, zero, &parked_model),
                    pebble_with_park(m, zero, price, park_price),
                    "{name}: pebble_with_park parity at {price:?}/{park_price:?}"
                );
            }
        }

        for pt in calibrated::default_points().expect("calibrated points") {
            let model = pt.pisa_model();
            assert_eq!(
                pebble_with_model(m, zero, &model),
                pebble(m, zero, &pt.cost),
                "{name}: calibrated pebble parity at eta={}",
                pt.eta
            );
            assert_eq!(
                pebble_with_park_model(m, zero, &model),
                pebble_with_park(m, zero, &pt.cost, &pt.park),
                "{name}: calibrated pebble_with_park parity at eta={}",
                pt.eta
            );
        }
    }
}

#[test]
fn multi_stage_kernel_yields_four_distinct_optimal_schedules_and_exact_semantics() {
    let (m, zero) = multi_stage_kernel();
    let starts = vec![
        vec![0, 0, 0, 0, 0, 0, 0],
        vec![5, 0, 0, 0, 0, 99, 0],
        vec![0xdead_beef, 0, 0, 0, 0, 0x1234_5678, 0],
        vec![u32::MAX, 0, 0, 0, 0, 7, 0],
    ];

    let (out_pisa, rep_pisa) = pebble_for(&m, &zero, TargetArch::PisaT);
    let (out_2lal, rep_2lal) = pebble_for(&m, &zero, TargetArch::Adiabatic2Lal);
    let (out_mzi, rep_mzi) = pebble_for(&m, &zero, TargetArch::OpticalMzi);
    let (out_host, rep_host) = pebble_for(&m, &zero, TargetArch::NativeHost);

    for (out, rep) in [
        (&out_pisa, &rep_pisa),
        (&out_2lal, &rep_2lal),
        (&out_mzi, &rep_mzi),
        (&out_host, &rep_host),
    ] {
        assert_clean(out);
        assert_pebbled_monotone(rep);
        assert_eq!(rep.regions, 4, "{rep:?}");
        let _ = verify_forward_and_backward(&m, out, 8, &starts);
    }

    assert_eq!(
        (rep_pisa.burns, burn_count(&out_pisa)),
        (1, 1),
        "{rep_pisa:?}"
    );
    assert_eq!(uncall_procs(&out_pisa), vec![0, 1]);

    assert_eq!(
        (rep_2lal.burns, burn_count(&out_2lal)),
        (2, 2),
        "{rep_2lal:?}"
    );
    assert_eq!(uncall_procs(&out_2lal), vec![0]);

    assert_eq!((rep_mzi.burns, burn_count(&out_mzi)), (2, 2), "{rep_mzi:?}");
    assert_eq!(uncall_procs(&out_mzi), vec![1]);

    assert_eq!(
        (rep_host.burns, burn_count(&out_host)),
        (4, 4),
        "{rep_host:?}"
    );
    assert!(uncall_procs(&out_host).is_empty());

    let outputs = [&out_pisa, &out_2lal, &out_mzi, &out_host];
    for i in 0..outputs.len() {
        for j in (i + 1)..outputs.len() {
            assert_ne!(
                outputs[i], outputs[j],
                "architectures {i} and {j} must diverge"
            );
        }
    }
}

#[test]
fn real_corpus_kernels_diverge_physically_across_architectures() {
    let step_mod = recant_mir::parse::parse(&pebble_fixtures::step(POLY)).expect("parses");
    let step_starts: Vec<Vec<u32>> = samples()
        .into_iter()
        .map(|[c, w]| {
            let mut s = vec![0; 10];
            (s[0], s[1]) = (c, w & 0xff);
            s
        })
        .collect();
    for (arch, want_burns) in [
        (TargetArch::PisaT, 0usize),
        (TargetArch::Adiabatic2Lal, 0),
        (TargetArch::OpticalMzi, 0),
        (TargetArch::NativeHost, 7),
    ] {
        let (out, rep) = pebble_for(&step_mod, &STEP_ZERO, arch);
        assert_pebbled_monotone(&rep);
        assert_eq!((rep.regions, rep.burns), (7, want_burns), "{arch}: {rep:?}");
        let ends = verify_forward_and_backward(&step_mod, &out, 4, &step_starts);
        for (end, st) in ends.iter().zip(&step_starts) {
            let end = end.as_ref().expect("runs");
            assert_eq!(end[2], want(st[0], st[1]));
            assert_eq!(&end[3..], &[0; 7]);
        }
    }

    let nested = lowered(NESTED_LOCALS);
    let nested_starts = vec![
        vec![3, 4, 0, 0, 0, 0],
        vec![3, 4, 0, 1, 0, 0],
        vec![3, 4, 0, 0, 0, 5],
    ];
    for (arch, want_burns) in [
        (TargetArch::PisaT, 0usize),
        (TargetArch::Adiabatic2Lal, 1),
        (TargetArch::OpticalMzi, 1),
        (TargetArch::NativeHost, 1),
    ] {
        let (out, rep) = pebble_for(&nested, &NESTED_LOCALS_ZERO, arch);
        assert_pebbled_monotone(&rep);
        assert_eq!((rep.regions, rep.burns), (1, want_burns), "{arch}: {rep:?}");
        let ends = verify_forward_and_backward(&nested, &out, 4, &nested_starts);
        assert_eq!(ends[0], Ok(vec![3, 4, 0, 25, 0, 0]));
        assert_eq!(ends[2], Err(Stop::Assert));
    }

    let arx = lowered(ARX_HASH);
    let arx_zero = [u32::MAX; 4];
    for (arch, want_burns) in [
        (TargetArch::PisaT, 0usize),
        (TargetArch::Adiabatic2Lal, 2),
        (TargetArch::OpticalMzi, 2),
        (TargetArch::NativeHost, 2),
    ] {
        let (out, rep) = pebble_for(&arx, &arx_zero, arch);
        assert_pebbled_monotone(&rep);
        assert_eq!((rep.regions, rep.burns), (1, want_burns), "{arch}: {rep:?}");
        let ends = verify_forward_and_backward(&arx, &out, 8, &[vec![0, 0, 0, 0]]);
        assert_eq!(ends[0], Ok(vec![0, 0, 2_046_664_826, 0]));
        let fuel = verify_forward_and_backward(&arx, &out, 7, &[vec![0, 0, 0, 0]]);
        assert_eq!(fuel[0], Err(Stop::Fuel));
    }

    let dot = lowered(DOT_PRODUCT);
    let dot_starts = vec![vec![1, 2, 3, 4, 5, 6, 0, 0], vec![1, 2, 3, 4, 5, 6, 0, 99]];
    for (arch, want_burns) in [
        (TargetArch::PisaT, 0usize),
        (TargetArch::Adiabatic2Lal, 0),
        (TargetArch::OpticalMzi, 0),
        (TargetArch::NativeHost, 1),
    ] {
        let (out, rep) = pebble_for(&dot, &DOT_PRODUCT_ZERO, arch);
        assert_pebbled_monotone(&rep);
        assert_eq!((rep.regions, rep.burns), (1, want_burns), "{arch}: {rep:?}");
        let ends = verify_forward_and_backward(&dot, &out, 4, &dot_starts);
        assert_eq!(ends[0], Ok(vec![1, 2, 3, 4, 5, 6, 0, 32]));
    }

    let multi = lowered(MULTI_CALL_PARK);
    let multi_starts = vec![
        vec![0, 0, 0, 0, 0],
        vec![5, 19, 0, 0, 0],
        vec![0xdead_beef, 0x1234_5678, 0, 0, 0],
    ];
    let (p_pisa, rp_pisa) = pebble_with_park_for(&multi, &MULTI_CALL_PARK_ZERO, TargetArch::PisaT);
    let (p_2lal, rp_2lal) =
        pebble_with_park_for(&multi, &MULTI_CALL_PARK_ZERO, TargetArch::Adiabatic2Lal);
    let (p_mzi, rp_mzi) =
        pebble_with_park_for(&multi, &MULTI_CALL_PARK_ZERO, TargetArch::OpticalMzi);
    let (p_host, rp_host) =
        pebble_with_park_for(&multi, &MULTI_CALL_PARK_ZERO, TargetArch::NativeHost);
    for (out, rep) in [
        (&p_pisa, &rp_pisa),
        (&p_2lal, &rp_2lal),
        (&p_mzi, &rp_mzi),
        (&p_host, &rp_host),
    ] {
        assert_clean(out);
        assert_park_monotone(rep);
        let _ = verify_forward_and_backward(&multi, out, 4, &multi_starts);
    }
    assert_eq!(rp_pisa.burns + rp_pisa.peak_parks + rp_pisa.zero_parks, 0);
    assert_eq!(
        (rp_host.burns, rp_host.peak_parks + rp_host.zero_parks),
        (2, 0)
    );
    assert!(
        rp_2lal.peak_parks + rp_2lal.zero_parks > 0 && rp_2lal.cost < rp_2lal.cost_without_park
    );
    assert!(rp_mzi.peak_parks + rp_mzi.zero_parks > 0 && rp_mzi.cost < rp_mzi.cost_without_park);
    let (arx_mzi_park, rp_arx_mzi) = pebble_with_park_for(&arx, &arx_zero, TargetArch::OpticalMzi);
    assert_clean(&arx_mzi_park);
    assert_park_monotone(&rp_arx_mzi);
    assert_eq!(rp_arx_mzi.burns, 2);
    assert!(rp_arx_mzi.zero_parks > 0);

    let two_mod = recant_mir::parse::parse(&two(POLY, POLY)).expect("parses");
    let two_starts: Vec<Vec<u32>> = samples()
        .into_iter()
        .map(|[crc, w]| vec![crc, 0, 0, 0, w])
        .collect();
    let (two_host, rep_two_host) = pebble_for(&two_mod, &TWO_ZERO, TargetArch::NativeHost);
    assert_pebbled_monotone(&rep_two_host);
    assert!(rep_two_host.burns > 0, "{rep_two_host:?}");
    for (end, st) in verify_forward_and_backward(&two_mod, &two_host, 4, &two_starts)
        .iter()
        .zip(&two_starts)
    {
        let crc = st[0];
        let want_out = crc_step(crc_step(crc, false), false) ^ crc_step(crc, false);
        assert_eq!(
            end.as_ref().expect("runs"),
            &vec![crc, want_out, 0, 0, st[4].wrapping_add(6)]
        );
    }
}

struct ExtremeCustomModel {
    burn_cost: u64,
    op_cost: u64,
}

impl TargetCostModel for ExtremeCustomModel {
    fn arch(&self) -> TargetArch {
        TargetArch::NativeHost
    }

    fn events_cost(&self, Events(e): Events) -> u64 {
        let burned = e[1].div_ceil(WORD_BITS);
        self.op_cost
            .saturating_mul(e[0])
            .saturating_add(self.burn_cost.saturating_mul(burned))
    }

    fn instr_cost(&self, instr: &Instr) -> u64 {
        match instr {
            Instr::Flag {
                op: FlagOp::Burn | FlagOp::Unburn,
                ..
            } => self.burn_cost,
            Instr::Update { .. } | Instr::Swap { .. } => self.op_cost,
            _ => 0,
        }
    }

    fn instr_depth(&self, _instr: &Instr) -> u64 {
        1
    }

    fn burn_word_cost(&self) -> u64 {
        self.burn_cost
    }
}

#[test]
fn pluggable_custom_model_adiabatic_ramp_sensitivity_and_consensus_step() {
    let dot = lowered(DOT_PRODUCT);
    let slow = Adiabatic2LalCostModel::from_rc_ramp(10, 8);
    let fast = Adiabatic2LalCostModel::from_rc_ramp(400, 8);
    let (_, r_slow) = pebble_with_model(&dot, &DOT_PRODUCT_ZERO, &slow);
    let (_, r_fast) = pebble_with_model(&dot, &DOT_PRODUCT_ZERO, &fast);
    assert_eq!(
        r_slow.burns, 0,
        "slow adiabatic ramp keeps dot reversible: {r_slow:?}"
    );
    assert_eq!(
        r_fast.burns, 1,
        "fast dissipative ramp burns dot: {r_fast:?}"
    );

    let custom_burn = ExtremeCustomModel {
        burn_cost: 5,
        op_cost: 100,
    };
    let custom_max = ExtremeCustomModel {
        burn_cost: u64::MAX,
        op_cost: u64::MAX,
    };
    let (out_custom, rep_custom) = pebble_with_model(&dot, &DOT_PRODUCT_ZERO, &custom_burn);
    assert_clean(&out_custom);
    assert_pebbled_monotone(&rep_custom);
    assert_eq!(rep_custom.burns, 1);

    let (out_max, rep_max) = pebble_with_model(&dot, &DOT_PRODUCT_ZERO, &custom_max);
    assert_clean(&out_max);
    assert_pebbled_monotone(&rep_max);

    let native = NativeHostCostModel::default();
    let optical = OpticalMziCostModel::default();
    let nested = lowered(NESTED_LOCALS);
    let agreed = pebble_step_with(
        &nested,
        &NESTED_LOCALS_ZERO,
        &[&native, &optical],
        &mut |_, _| true,
    );
    assert_eq!(burn_count(&agreed), 1);

    let disagreed = pebble_step_with(
        &nested,
        &NESTED_LOCALS_ZERO,
        &[&native, &PisaTCostModel::default()],
        &mut |_, _| true,
    );
    assert_eq!(disagreed, nested);
}
