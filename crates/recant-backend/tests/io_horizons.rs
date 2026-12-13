#![doc = "I/O horizons in compiled PISA-T programs."]

use recant_backend::{Compiled, compile, exec::Outcome, regs::Home};
use recant_emu::machine::{Dir, Trap};
use recant_mir::interp::Stop;

fn compile_source(source: &str) -> Compiled {
    let program = recant_syntax::parse(source).unwrap();
    let module = recant_mir::lower::lower(&program).unwrap();
    compile(&recant_mir::wf::check(&module).unwrap()).unwrap()
}

#[test]
fn io_horizons_transfer_bits_through_a_spilled_home() {
    let names: Vec<_> = (0..31).map(|k| format!("v{k}")).collect();
    let mut source = format!("{} x\nprocedure main\n", names.join(" "));
    for name in &names {
        source.push_str(&format!(
            " {name} += 1;\n {name} += 2;\n {name} += 3;\n {name} += 4;\n"
        ));
    }
    source.push_str(" in_exch x;\n x += 9;\n out_commit x\n");
    let compiled = compile_source(&source);
    assert!(matches!(compiled.layout.home(31), Home::Word(_)));

    let mut machine = compiled.load(&[0; 32], Dir::Forward);
    machine.input.extend([u32::MAX, 15]);
    let outcome = compiled.run_observed(
        machine,
        10_000,
        |_| {},
        |m| {
            assert_eq!(m.input, [15]);
            assert_eq!(m.output, [8]);
        },
    );
    let Outcome::Done(store) = outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(store[..31], [10; 31]);
    assert_eq!(store[31], 8);
    assert!(matches!(
        compiled.run(compiled.load(&store, Dir::Backward), 10_000),
        Outcome::Trap(Trap::THorizon, _)
    ));
}

#[test]
fn io_horizons_match_isa_traps_and_preserve_prior_output() {
    let compiled = compile_source("x\nprocedure main\n out_commit x;\n in_exch x\n");
    for (word, input, trap, stop) in [
        (11, vec![9], Trap::TNull, Stop::Null),
        (11, vec![], Trap::TNull, Stop::Null),
        (0, vec![], Trap::TIn, Stop::In),
    ] {
        let mut m = compiled.load(&[word], Dir::Forward);
        m.input.extend(&input);
        let result = compiled.run(m, 100);
        let Outcome::Trap(why, at) = result else {
            panic!("{result:?}")
        };
        assert_eq!(why, trap);
        assert_eq!(compiled.core_stop(why, &at), Some(stop));
        assert_eq!(compiled.store(&at), [word]);
        assert_eq!(at.input, input);
        assert_eq!(at.output, [word]);
    }
    for op in ["in_exch", "out_commit"] {
        let compiled = compile_source(&format!("x\nprocedure main\n {op} x\n"));
        let mut m = compiled.load(&[42], Dir::Backward);
        m.input.push_back(9);
        let result = compiled.run(m, 100);
        let Outcome::Trap(Trap::THorizon, at) = result else {
            panic!("{result:?}")
        };
        assert_eq!(compiled.store(&at), [42]);
        assert_eq!(at.input, [9]);
        assert!(at.output.is_empty());
    }
}

#[test]
fn backward_parked_io_horizon_stops_with_parked_on_mir_and_pisat() {
    for op in ["in_exch", "out_commit"] {
        let source = format!("a b\nprocedure main\n {op} a;\n wake a\n");
        let program = recant_syntax::parse(&source).unwrap();
        let module = recant_mir::lower::lower(&program).unwrap();
        let checked = recant_mir::wf::check(&module).unwrap();
        let compiled = compile(&checked).unwrap();
        let state = recant_mir::interp::State::flat(2, &[3, 4]).unwrap();

        let mir_bwd = recant_mir::interp::run_state(
            &checked,
            recant_mir::ir::Dir::Backward,
            100,
            100,
            state.clone(),
        );
        assert_eq!(mir_bwd, Err(Stop::Parked), "{op}");

        let emu_bwd = compiled.run(compiled.load(&[3, 4], Dir::Backward), 100);
        let Outcome::Trap(why, at) = emu_bwd else {
            panic!("{op}: {emu_bwd:?}")
        };
        assert_eq!(why, Trap::TPark, "{op}");
        assert_eq!(compiled.core_stop(why, &at), Some(Stop::Parked), "{op}");
    }
}

#[test]
fn in_end_and_its_inverse_are_refused_with_a_diagnostic() {
    let program = recant_syntax::parse("x\nprocedure main\n in_end x\n").unwrap();
    let module = recant_mir::lower::lower(&program).unwrap();
    for (module, what) in [
        (recant_mir::invert::module(&module), "un_in_end"),
        (module, "in_end"),
    ] {
        let checked = recant_mir::wf::check(&module).unwrap();
        let Err(error) = compile(&checked) else {
            panic!("PISA-T compiled `{what}`");
        };
        assert!(
            matches!(&error, recant_backend::Error::Unsupported { what: w, .. } if *w == what),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            format!("main: the backend has no rule for `{what}`")
        );
    }
}
