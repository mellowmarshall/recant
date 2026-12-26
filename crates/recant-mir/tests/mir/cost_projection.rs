use recant_mir::cost::{self, Events, Unbounded, WORD_BITS};
use recant_mir::cost_target::{Projection, project, project_all};
use recant_mir::interp::{Ran, State, run_seen};
use recant_mir::ir::{Dir, Instr, Module};
use recant_mir::target::{Adiabatic2LalCostModel, TargetArch, TargetCostModel};
use recant_mir::wf::{self, Checked};

fn module(src: &str) -> Module {
    recant_mir::lower::lower(&recant_syntax::parse(src).unwrap()).unwrap()
}

fn measured(checked: &Checked<'_>, model: &dyn TargetCostModel, input: &[u32]) -> Projection {
    let slots = checked.module().vars.len();
    let state = State::flat(slots, input).unwrap();
    let mut events = Events::default();
    let (mut execution_cost, mut depth, mut reversible_op_cost, mut memory_cost) = (0, 0, 0, 0);
    run_seen(checked, Dir::Forward, 64, 64, state, |s| match s.ran {
        Ran::Instr(i) => {
            events = events.plus(Events::of(i));
            let instr = i.to_instr();
            let price = model.instr_cost(&instr);
            execution_cost += price;
            depth += model.instr_depth(&instr);
            match instr {
                Instr::Update { .. } | Instr::Swap { .. } => reversible_op_cost += price,
                Instr::Mem { .. } => memory_cost += price,
                _ => {}
            }
        }
        Ran::End(_) => {
            events = events.plus(Events::end());
            execution_cost += model.block_end_cost();
            depth += model.block_end_depth();
        }
    })
    .unwrap();
    let hold_cost = depth * slots as u64 * model.hold_per_slot_step();
    Projection {
        arch: model.arch(),
        events,
        event_cost: model.events_cost(events),
        execution_cost,
        weighted_cost: execution_cost + hold_cost,
        burn_penalty: events.0[1] / WORD_BITS * model.burn_word_cost(),
        reversible_op_cost,
        memory_cost,
        depth,
        hold_cost,
    }
}

#[test]
fn all_targets_price_executed_iterations_and_both_call_directions() {
    let m = module(
        "k x y z
         procedure mix
           from k == 0 do
             k += 2; x += y * 3; x <=> y; x ^= m[0]
           loop skip until k == 6
         procedure main call mix; uncall mix; burn z",
    );
    let checked = wf::check(&m).unwrap();
    let all = project_all(&checked);
    assert_eq!(all, project_all(&checked));
    let counts = cost::infer(&m);
    for (idx, arch) in TargetArch::ALL.into_iter().enumerate() {
        let model = arch.default_model();
        let single = project(&checked, model.as_ref());
        let main = all.main.as_ref().unwrap()[idx];
        assert_eq!(main.arch, arch);
        assert_eq!(main, measured(&checked, model.as_ref(), &[0, 1, 3, 7, 5]));
        assert_eq!(main, single.main.unwrap());
        assert_eq!(main.events, *counts.main.as_ref().unwrap());
        assert_eq!(main.events.0[4], 6);
        assert_eq!(main.burn_penalty, model.burn_word_cost());
        let callee = all.of(Some(0)).as_ref().unwrap()[idx];
        assert_eq!(callee, *single.procs[0].as_ref().unwrap());
        assert_eq!(callee.events, *counts.procs[0].as_ref().unwrap());
        assert_eq!(callee.events.0[4], 3);
        assert_eq!(main.reversible_op_cost, 2 * callee.reversible_op_cost);
        assert_eq!(main.memory_cost, 2 * callee.memory_cost);
    }
}

#[test]
fn target_prices_choose_their_own_heaviest_branch() {
    let m = module(
        "a x y procedure main
         if a == 0 then x += y * 3 else x <=> y; x <=> y fi a == 0",
    );
    let checked = wf::check(&m).unwrap();
    let all = project_all(&checked).main.unwrap();
    for p in all {
        let model = p.arch.default_model();
        let heavy = measured(&checked, model.as_ref(), &[0, 1, 2]);
        let swaps = measured(&checked, model.as_ref(), &[1, 1, 2]);
        assert_eq!(p.events, heavy.events.max(swaps.events));
        assert_eq!(
            p.execution_cost,
            heavy.execution_cost.max(swaps.execution_cost)
        );
        assert_eq!(
            p.weighted_cost,
            heavy.weighted_cost.max(swaps.weighted_cost)
        );
        assert_eq!(p.depth, heavy.depth.max(swaps.depth));
        assert_eq!(
            p.reversible_op_cost,
            match p.arch {
                TargetArch::OpticalMzi => heavy.reversible_op_cost,
                _ => swaps.reversible_op_cost,
            }
        );
    }
}

#[test]
fn saturation_preserves_independent_dimensions_and_real_counts() {
    let m = module(
        "k x procedure inc
         from k == 0 do k += 2; x ^= m[0] loop skip until k == 6
         procedure main call inc; burn x",
    );
    let checked = wf::check(&m).unwrap();
    let model = Adiabatic2LalCostModel {
        rev_op: u64::MAX / 2,
        bit_burn: u64::MAX,
        rail_pressure: u64::MAX,
        memory_op: 7,
        ..Default::default()
    };
    let p = project(&checked, &model).main.unwrap();
    assert_eq!(p.events, cost::infer(&m).main.unwrap());
    assert_eq!(p.event_cost, u64::MAX);
    assert_eq!(p.execution_cost, u64::MAX);
    assert_eq!(p.weighted_cost, u64::MAX);
    assert_eq!(p.reversible_op_cost, u64::MAX);
    assert_eq!(p.hold_cost, u64::MAX);
    assert_eq!(p.burn_penalty, u64::MAX);
    assert_eq!(p.memory_cost, 21);
    assert_eq!(p.depth, p.events.steps());
    assert_eq!(Events([u64::MAX - 1, 32, 0, 0, 0, 1, 0]).steps(), u64::MAX);
}

#[test]
fn overflowing_event_counts_and_recursive_cycles_stay_refused() {
    let nested = module(
        "i j n procedure main
         from i == 0 do
            from j == 0 do j += 1 loop skip until j == n;
            i += 1
         loop skip until i == n",
    );
    let checked = wf::check(&nested).unwrap();
    let why = cost::infer(&nested).main.unwrap_err();
    assert!(matches!(why, Unbounded::Overflow { .. }));
    assert_eq!(project_all(&checked).main, Err(why));

    let cycle = module("k procedure a call b procedure b call a procedure main call a");
    let checked = wf::check(&cycle).unwrap();
    let all = project_all(&checked);
    let costs = cost::infer(&cycle);
    assert_eq!(all.main.unwrap_err(), costs.main.unwrap_err());
    for (p, c) in all.procs.into_iter().zip(costs.procs) {
        assert_eq!(p.unwrap_err(), c.unwrap_err());
    }
}

#[test]
fn nested_strides_price_every_inner_pass_for_each_target() {
    let mut body = "x += 1".to_string();
    for counter in ["a", "b", "c", "d", "e", "f"] {
        body = format!(
            "from {counter} == 0 do {body}; {counter} += 2 loop skip until {counter} == 4; {counter} -= 4"
        );
    }
    let m = module(&format!("a b c d e f x procedure main {body}"));
    let checked = wf::check(&m).unwrap();
    for price in project_all(&checked).main.unwrap() {
        let model = price.arch.default_model();
        assert_eq!(price, measured(&checked, model.as_ref(), &[0; 7]));
    }
}
