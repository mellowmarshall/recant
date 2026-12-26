use recant_mir::cost::{Events, WORD_BITS};
use recant_mir::ir::{BinOp, Expr, FlagOp, Instr, UpdateOp, Value};
use recant_mir::lower::lower;
use recant_mir::target::{
    Adiabatic2LalCostModel, NativeHostCostModel, OpticalMziCostModel, ParkWeights, PisaTCostModel,
    TargetArch, TargetCostModel, callee_costs, module_cost,
};
use std::str::FromStr;

fn lowered(src: &str) -> recant_mir::ir::Module {
    lower(&recant_syntax::parse(src).expect("parses")).expect("lowers")
}

#[test]
fn target_arch_parsing_display_and_default_models_round_trip() {
    for arch in TargetArch::ALL {
        let name = arch.name();
        assert_eq!(arch.to_string(), name);
        assert_eq!(TargetArch::parse(name), Some(arch));
        assert_eq!(TargetArch::from_str(name), Ok(arch));
        assert_eq!(arch.default_model().arch(), arch);
    }
    assert_eq!(TargetArch::parse("2LAL"), Some(TargetArch::Adiabatic2Lal));
    assert_eq!(TargetArch::parse("mzi"), Some(TargetArch::OpticalMzi));
    assert_eq!(TargetArch::parse("native"), Some(TargetArch::NativeHost));
    assert_eq!(TargetArch::parse("pisat"), Some(TargetArch::PisaT));
    assert!(TargetArch::from_str("unknown-arch").is_err());
}

#[test]
fn all_four_models_satisfy_physical_cost_dimensions_and_consistency() {
    let burn_instr = Instr::Flag {
        op: FlagOp::Burn,
        dst: Value(1),
        src: Value(0),
    };
    let burn_ev = Events([0, WORD_BITS, 0, 0, 0, 0, 0]);
    let linear_upd = Instr::Update {
        op: UpdateOp::Xor,
        dst: Value(2),
        src: Value(0),
        e: Expr::Val(Value(1)),
    };
    let nonlinear_upd = Instr::Update {
        op: UpdateOp::Add,
        dst: Value(2),
        src: Value(0),
        e: Expr::Bin(
            BinOp::Mul,
            Box::new(Expr::Val(Value(1))),
            Box::new(Expr::Lit(7)),
        ),
    };
    let swap_instr = Instr::Swap {
        dst: (Value(2), Value(3)),
        src: (Value(0), Value(1)),
    };

    for arch in TargetArch::ALL {
        let model = arch.default_model();
        assert_eq!(model.burn_word_cost(), model.instr_cost(&burn_instr));
        assert_eq!(model.burn_word_cost(), model.events_cost(burn_ev));
    }

    let pisa = PisaTCostModel::default();
    assert_eq!(pisa.instr_cost(&linear_upd), 1);
    assert_eq!(pisa.instr_cost(&swap_instr), 1);
    assert_eq!(pisa.burn_word_cost(), WORD_BITS);
    assert_eq!(pisa.hold_per_slot_step(), 0);
    assert_eq!(pisa.park_weights(), ParkWeights::disabled());

    let adiabatic = Adiabatic2LalCostModel::default();
    let slow_ramp = Adiabatic2LalCostModel::from_rc_ramp(10, 8);
    let fast_ramp = Adiabatic2LalCostModel::from_rc_ramp(250, 8);
    assert!(slow_ramp.rev_op < adiabatic.rev_op);
    assert!(adiabatic.rev_op < fast_ramp.rev_op);
    assert_eq!(slow_ramp.burn_word_cost(), fast_ramp.burn_word_cost());
    assert!(adiabatic.burn_word_cost() > adiabatic.instr_cost(&linear_upd) * 10);
    assert!(adiabatic.hold_per_slot_step() > 0);
    assert!(adiabatic.park_weights().idle_step > 0);

    let optical = OpticalMziCostModel::default();
    assert!(optical.instr_cost(&swap_instr) * 10 < optical.instr_cost(&linear_upd));
    assert!(optical.instr_cost(&nonlinear_upd) > optical.instr_cost(&linear_upd));
    assert_eq!(optical.instr_depth(&swap_instr), 0);
    assert_eq!(optical.instr_depth(&linear_upd), 1);
    assert_eq!(optical.instr_depth(&nonlinear_upd), 2);
    assert!(optical.burn_word_cost() > adiabatic.burn_word_cost());
    assert!(optical.hold_per_slot_step() > adiabatic.hold_per_slot_step());

    let native = NativeHostCostModel::default();
    assert!(native.burn_word_cost() < native.instr_cost(&linear_upd));
    assert!(native.instr_cost(&nonlinear_upd) > native.instr_cost(&linear_upd));
    assert_eq!(native.hold_per_slot_step(), 0);
    assert_eq!(native.park_weights().idle_step, 0);
}

#[test]
fn callee_costs_distinguish_passive_swaps_from_nonlinear_updates_and_loops() {
    let m = lowered(
        "x a b c d out
         procedure perm
           a <=> b; b <=> c; c <=> d; d <=> a;
           a <=> b; b <=> c; c <=> d; d <=> a
         procedure nl
           a += x * 3; a += x * 5; a += x * 7; a += x * 9;
           a += x * 11; a += x * 13; a += x * 15; a += x * 17
         procedure main
           call perm;
           call nl;
           out ^= a;
           uncall nl;
           uncall perm",
    );
    let pisa = PisaTCostModel::default();
    let pisa_c = callee_costs(&m, &pisa);
    assert_eq!(pisa_c[0].exec, 8);
    assert_eq!(pisa_c[1].exec, 8);

    let optical = OpticalMziCostModel::default();
    let opt_c = callee_costs(&m, &optical);
    assert_eq!(opt_c[0].depth, 0);
    assert_eq!(opt_c[1].depth, 16);
    assert!(opt_c[0].exec < opt_c[1].exec);
    assert!(module_cost(&m, &optical) > module_cost(&m, &pisa));

    let looped = lowered(
        "i x acc
         procedure spin
           from i == 0 do
             acc += x * 3;
             i += 1
           loop
             skip
           until i == 4;
           i -= 4
         procedure main
           call spin",
    );
    let loop_opt = callee_costs(&looped, &optical);
    let loop_native = callee_costs(&looped, &NativeHostCostModel::default());
    assert!(loop_opt[0].exec > optical.active_mzi_op * 4);
    assert!(loop_opt[0].depth >= 8);
    assert!(loop_native[0].exec >= 4 * 20);
}
