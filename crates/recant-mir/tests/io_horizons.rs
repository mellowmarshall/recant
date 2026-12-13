#![doc = "I/O horizons in the R-MIR interpreter."]

use recant_mir::interp::{State, Stop, Streams, run_bounded_io};
use recant_mir::{invert, ir::Dir, lower, park, print, wf};

#[test]
fn io_horizons_share_streams_across_calls_and_stop_in_reverse() {
    let parsed = recant_syntax::parse(
        "x\ny\nprocedure read\n in_exch x\nprocedure main\n call read;\n x += 4;\n out_commit x;\n in_exch y;\n out_commit y\n",
    )
    .unwrap();
    let module = lower::lower(&parsed).unwrap();
    let checked = wf::check(&module).unwrap();
    let mut streams = Streams {
        input: [u32::MAX, 91, 77].into(),
        ..Streams::default()
    };
    let start = State::flat(2, &[0, 0]).unwrap();
    let end = run_bounded_io(&checked, Dir::Forward, 100, start, &mut streams, |_| {}).unwrap();
    assert_eq!(end.words(), [3, 91]);
    assert_eq!(streams.output, [3, 91]);
    assert_eq!(streams.input, [77]);
    let before = streams.clone();
    assert_eq!(
        run_bounded_io(
            &checked,
            Dir::Backward,
            100,
            end.clone(),
            &mut streams,
            |_| {}
        ),
        Err(Stop::Horizon)
    );
    assert_eq!(streams, before);
    let inverted = invert::module(&module);
    let text = print::print(&inverted);
    assert!(text.contains("un_out_commit"));
    assert_eq!(recant_mir::parse::parse(&text).unwrap(), inverted);
    assert_eq!(invert::module(&inverted), module);
    let checked = wf::check(&inverted).unwrap();
    assert_eq!(
        run_bounded_io(&checked, Dir::Forward, 100, end, &mut streams, |_| {}),
        Err(Stop::Horizon)
    );
}

#[test]
fn io_horizons_check_zero_before_consuming_input_and_reject_parked_targets() {
    for op in ["in_exch", "out_commit"] {
        let source = format!("x\nprocedure main\n park x;\n {op} x;\n wake x\n");
        let (module, map) = lower::lower_mapped(&recant_syntax::parse(&source).unwrap()).unwrap();
        let checked = wf::check(&module).unwrap();
        let diagnostics = park::diagnostics(&checked, &map);
        assert_eq!(diagnostics[0].code, recant_ast::diag::Code::ParkedAccess);
        assert!(diagnostics[0].message.contains(op));
    }

    let source = recant_syntax::parse("x\nprocedure main\n out_commit x;\n in_exch x\n").unwrap();
    let module = lower::lower(&source).unwrap();
    let checked = wf::check(&module).unwrap();
    for (word, input, stop) in [
        (42, vec![7], Stop::Null),
        (42, vec![], Stop::Null),
        (0, vec![], Stop::In),
    ] {
        let start = State::flat(1, &[word]).unwrap();
        let mut streams = Streams {
            input: input.clone().into(),
            ..Streams::default()
        };
        assert_eq!(
            run_bounded_io(&checked, Dir::Forward, 100, start, &mut streams, |_| {}),
            Err(stop)
        );
        assert_eq!(streams.input, input);
        assert_eq!(streams.output, [word]);
    }
}

#[test]
fn in_end_sets_the_bit_at_the_end_of_input_takes_no_word_and_stops_in_reverse() {
    let parsed = recant_syntax::parse(
        "x\ny\nprocedure probe\n in_end x\nprocedure main\n call probe;\n in_exch y;\n in_end x\n",
    )
    .unwrap();
    let module = lower::lower(&parsed).unwrap();
    let checked = wf::check(&module).unwrap();
    for (word, input, end) in [
        (0, vec![5], [1, 5]),
        (1, vec![5], [0, 5]),
        (0, vec![], [0, 0]),
    ] {
        let mut streams = Streams {
            input: input.clone().into(),
            ..Streams::default()
        };
        let start = State::flat(2, &[word, 0]).unwrap();
        let got = run_bounded_io(&checked, Dir::Forward, 100, start, &mut streams, |_| {});
        if input.is_empty() {
            assert_eq!(got, Err(Stop::In));
            assert_eq!(streams.input, input);
            continue;
        }
        assert_eq!(got.unwrap().words(), end);
        assert!(streams.input.is_empty() && streams.output.is_empty());
        let mut streams = Streams {
            input: [9].into(),
            ..Streams::default()
        };
        let back = State::flat(2, &end).unwrap();
        assert_eq!(
            run_bounded_io(&checked, Dir::Backward, 100, back, &mut streams, |_| {}),
            Err(Stop::Horizon)
        );
        assert_eq!(streams.input, [9]);
    }
    let inverted = invert::module(&module);
    let text = print::print(&inverted);
    assert!(text.contains("un_in_end"), "{text}");
    assert_eq!(recant_mir::parse::parse(&text).unwrap(), inverted);
    assert!(module.has_io() && inverted.has_io());

    let source = "x\nprocedure main\n park x;\n in_end x;\n wake x\n";
    let (module, map) = lower::lower_mapped(&recant_syntax::parse(source).unwrap()).unwrap();
    let diagnostics = park::diagnostics(&wf::check(&module).unwrap(), &map);
    assert_eq!(diagnostics[0].code, recant_ast::diag::Code::ParkedAccess);
    assert!(diagnostics[0].message.contains("in_end"));
}
