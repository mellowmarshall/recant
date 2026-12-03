#![doc = "Checked arithmetic assertions in R-MIR."]

use recant_mir::{
    interp::{self, State, Stop},
    ir::Dir,
    lower, parse, print, wf,
};

#[test]
fn partial_rhs_is_evaluated_even_when_a_shift_discards_all_its_bits() {
    let p = recant_syntax::parse("a b out\nprocedure main\n out ^= (a % b) << 32").unwrap();
    let m = lower::lower(&p).unwrap();
    let m = parse::parse(&print::print(&m)).unwrap();
    let c = wf::check(&m).unwrap();
    for dir in [Dir::Forward, Dir::Backward] {
        let before = State::flat(m.vars.len(), &[31, 0, 7]).unwrap();
        let (stop, at) = interp::run_before_stop(&c, dir, 10, 10, before.clone()).unwrap_err();
        assert_eq!(stop, Stop::Assert);
        assert_eq!(at.state.as_ref(), Some(&before));
        assert_eq!(
            interp::run(&c, dir, 10, 10, &[31, 3, 7]).unwrap(),
            [31, 3, 7]
        );
    }
}
