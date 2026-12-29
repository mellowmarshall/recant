#![doc = "Compile the reversible Transformer kernels and verify exact PISA-T inversion."]

#[path = "../../recant-netlist/tests/rev_transformer/cases.rs"]
mod cases;

use recant_backend::exec::Outcome;
use recant_emu::{encoding::decode, isa::Instr, machine::Dir};
use recant_mir::charge_audit::{ChargeClassification, audit};

#[test]
fn reversible_transformer() {
    for cases::Kernel {
        name,
        path,
        inputs,
        reference,
    } in cases::kernels()
    {
        let src = std::fs::read_to_string(&path).unwrap();
        let parsed = recant_syntax::contracts::parse_file(&path, &src).unwrap();
        let (m, _) = recant_mir::lower::lower_contracted(&parsed).unwrap();
        let audit = audit(&m);
        assert_eq!(audit.classification, ChargeClassification::ZeroBurn);
        assert_eq!(audit.op_ratios.burn_ops, 0);
        assert_eq!(audit.op_ratios.erased_bits, 0);
        assert_eq!(audit.op_ratios.worst_case_erased_bits, Some(0));
        let checked = recant_mir::wf::check(&m).unwrap();
        let compiled = recant_backend::compile(&checked).unwrap();
        assert!(
            compiled
                .program
                .machine
                .prog
                .iter()
                .all(|&w| !matches!(decode(w), Instr::Burn { .. }))
        );

        let round_trip = |x: &[u32]| {
            let want = reference(x);
            let execute = |words, dir| compiled.run(compiled.load(words, dir), 100_000);
            assert_eq!(
                execute(x, Dir::Forward),
                Outcome::Done(want.clone()),
                "{name} {x:?}"
            );
            assert_eq!(execute(&want, Dir::Backward), Outcome::Done(x.to_vec()));
        };
        for input in &inputs {
            round_trip(input);
        }
        if name == "branchless_relu_clamp" {
            for value in 0..=u16::MAX {
                round_trip(&[u32::from(value), 0, 0]);
            }
        }
    }
}
