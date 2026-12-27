use super::fixtures::SCALAR;
use super::parity::FIXTURES;
use recant_ast::ast::StmtKind;
use recant_mir::spatial::{ChannelId, RegionId, SpatialError};
use recant_mir::spatial_ast::{SpatialAstError as Error, lower_program};
use recant_mir::spatial_declarations;

#[test]
fn an_edition_header_and_real_declarations_are_required() {
    let graph = recant_syntax::spatial::parse(SCALAR).unwrap();
    for src in [
        "procedure main\n skip",
        "edition \"2027\"\nfn main() { skip }",
    ] {
        let ast = recant_syntax::contracts::parse(src).unwrap();
        assert!(matches!(
            lower_program(&ast.program, &spatial_declarations!(ast, graph)),
            Err(Error::EditionRequired)
        ));
    }
    let src = "edition \"2028\"\nfn main() { skip }";
    let ast = recant_syntax::contracts::parse(src).unwrap();
    let empty = recant_syntax::spatial::parse(src).unwrap();
    assert!(matches!(
        lower_program(&ast.program, &spatial_declarations!(ast, empty)),
        Err(Error::MissingDeclarations)
    ));
}

#[test]
fn malformed_surface_programs_are_rejected_by_the_checked_front_end() {
    for src in [
        SCALAR.replace("2028", "2027"),
        SCALAR.replace("u32, 3", "u32, 0"),
        SCALAR.replace("region A", "region A at imaginary"),
        SCALAR.replace("to B", "to B via mystery"),
        SCALAR.replace("to B", "to C"),
        SCALAR.replace("recv q, y", "commit q"),
        SCALAR.replace("send q, x", "send q, y"),
        SCALAR.replace("send q, x", "send q, B::y"),
        SCALAR.replace("recv q, y", "recv q, A::x"),
        SCALAR.replace("cant A::put(); ", ""),
    ] {
        assert!(recant_syntax::spatial::parse(&src).is_err(), "{src}");
    }
}

#[test]
fn lowering_checks_its_own_inputs() {
    let ast = recant_syntax::contracts::parse(SCALAR).unwrap();
    let graph = recant_syntax::spatial::parse(SCALAR).unwrap();
    let mut d = spatial_declarations!(ast, graph);
    d.channels[0].capacity = 0;
    assert!(matches!(
        lower_program(&ast.program, &d),
        Err(Error::InvalidCapacity(_))
    ));
    d.channels[0].capacity = 4;
    assert!(matches!(
        lower_program(&ast.program, &d),
        Err(Error::Layout(_))
    ));
    d.channels[0].capacity = 3;
    d.channels[0].dst = "absent";
    assert!(matches!(
        lower_program(&ast.program, &d),
        Err(Error::UnknownRegion(_))
    ));
    d.channels[0].dst = "A";
    assert!(matches!(
        lower_program(&ast.program, &d),
        Err(Error::Spatial(SpatialError::SelfLoop(ChannelId(0))))
    ));
    d.channels[0].src = "B";
    assert!(matches!(
        lower_program(&ast.program, &d),
        Err(Error::Spatial(SpatialError::WrongProducer(
            RegionId(0),
            ChannelId(0)
        )))
    ));
    let mut d = spatial_declarations!(ast, graph);
    d.channels[0].element = "u64";
    assert!(matches!(
        lower_program(&ast.program, &d),
        Err(Error::UnsupportedType(_))
    ));
    d.channels[0].element = "u32";
    d.regions[0].arch = "gpu";
    assert!(matches!(
        lower_program(&ast.program, &d),
        Err(Error::UnknownTarget(_))
    ));
    d.regions[0].arch = "native";
    for place in ["absent", "B::x"] {
        d.channels[0].sites[0].place = Some(place);
        assert_eq!(
            lower_program(&ast.program, &d),
            Err(Error::Layout("q".into()))
        );
    }
    let d = spatial_declarations!(ast, graph);
    let mut program = ast.program.clone();
    program.procs.last_mut().unwrap().body.reverse();
    assert!(matches!(
        lower_program(&program, &d),
        Err(Error::Schedule(ChannelId(0)))
    ));
    program.procs.last_mut().unwrap().body.reverse();
    program.procs.last_mut().unwrap().body.pop();
    assert!(matches!(
        lower_program(&program, &d),
        Err(Error::Spatial(SpatialError::TokenImbalance(
            ChannelId(0),
            1,
            0
        )))
    ));
    program.procs.pop();
    assert!(matches!(
        lower_program(&program, &d),
        Err(Error::InvalidAst(_))
    ));
}

#[test]
fn transfer_sites_reject_extra_statements_and_duplicate_exchanges() {
    let src = SCALAR.replace("send q, x", "x += 99; send q, x");
    let ast = recant_syntax::contracts::parse(&src).unwrap();
    let graph = recant_syntax::spatial::parse(&src).unwrap();
    let d = spatial_declarations!(ast, graph);
    lower_program(&ast.program, &d).unwrap();
    let mut program = ast.program.clone();
    let body = &mut program.procs[0].body;
    let mut update = body.remove(0);
    update.span = d.channels[0].sites[0].span;
    let exchange = body
        .iter()
        .find(|s| matches!(s.kind, StmtKind::Mem { .. }))
        .unwrap()
        .clone();
    for extra in [update, exchange] {
        let mut altered = program.clone();
        altered.procs[0].body.push(extra);
        assert_eq!(lower_program(&altered, &d), Err(Error::Layout("q".into())));
    }
    let src = FIXTURES[3].1;
    let ast = recant_syntax::contracts::parse(src).unwrap();
    let graph = recant_syntax::spatial::parse(src).unwrap();
    let mut program = ast.program.clone();
    let body = &mut program.procs[1].body;
    let receipt = body
        .iter()
        .rposition(|s| matches!(s.kind, StmtKind::Mem { .. }))
        .unwrap();
    body.remove(receipt);
    assert_eq!(
        lower_program(&program, &spatial_declarations!(ast, graph)),
        Err(Error::Layout("output".into()))
    );
}

#[test]
fn each_call_to_a_commit_site_needs_a_receipt() {
    let src = r#"edition "2028"
region A {
    x: u32
    y: u32
    fn emit() { send output, x; send output, y }
}
region B { fn flush() needs(Horizon) { commit output } }
channel output: Stream<u32, 2> from A to B
fn main() needs(Horizon) {
    cant A::emit(); cant B::flush(); cant B::flush()
}"#;
    let mut ast = recant_syntax::contracts::parse(src).unwrap();
    let graph = recant_syntax::spatial::parse(src).unwrap();
    let lowered = lower_program(&ast.program, &spatial_declarations!(ast, graph)).unwrap();
    assert_eq!(lowered.commit_order, [ChannelId(0), ChannelId(0)]);
    let receipts = ast
        .arrays
        .iter_mut()
        .find(|a| a.name == "$stream$output$receipts")
        .unwrap();
    assert_eq!(receipts.len, 2);
    receipts.len = 1;
    assert_eq!(
        lower_program(&ast.program, &spatial_declarations!(ast, graph)),
        Err(Error::Layout("output".into()))
    );
    let once = FIXTURES[3].1;
    let mut short = recant_syntax::contracts::parse(once).unwrap();
    let graph = recant_syntax::spatial::parse(once).unwrap();
    short
        .program
        .procs
        .last_mut()
        .unwrap()
        .body
        .extend_from_within(..);
    assert_eq!(
        lower_program(&short.program, &spatial_declarations!(short, graph)),
        Err(Error::Layout("output".into()))
    );
}

#[test]
fn unsupported_bodies_and_wide_pairs_are_never_silently_ignored() {
    for src in [
        SCALAR.replace("send q, x", "burn x; send q, x"),
        SCALAR
            .replace("x: u32", "x: u32 z: u32")
            .replace("send q, x", "x += z * z; send q, x"),
        SCALAR.replace("u32", "u64"),
    ] {
        let graph = recant_syntax::spatial::parse(&src).unwrap();
        let ast = recant_syntax::contracts::parse(&src).unwrap();
        assert!(matches!(
            lower_program(&ast.program, &spatial_declarations!(ast, graph)),
            Err(Error::Unsupported(_) | Error::UnsupportedType(_))
        ));
    }
}
