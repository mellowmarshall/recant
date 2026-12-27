#![doc = "Edition gates, graph extraction, ownership, schedules and lowering for Law L13."]

use recant_ast::ast::{MemOp, StmtKind, UpdateOp};
use recant_syntax::edition::{is_modern, is_spatial, spatial_only};
use recant_syntax::laws::{BY_SPATIAL, LAWS, Status, laws_of};
use recant_syntax::lexer::{Kind, lex};
use recant_syntax::spatial::{self, Architecture, Link, Operation, ScalarType};
use recant_syntax::{contracts, parse_checked};

#[path = "spatial_bindings.rs"]
mod bindings;
#[path = "spatial_calls.rs"]
mod calls;
#[path = "spatial_endpoints.rs"]
mod endpoints;

const PIPELINE: &str = include_str!("../../../../spec/lang/ed2028/pipeline_2stage.rc");
const FFT: &str = include_str!("../../../../spec/lang/ed2028/fft_islands.rc");
const LINKS: &str = include_str!("../../../../spec/lang/ed2028/hetero_links.rc");
const OUTPUT: &str = include_str!("../../../../spec/lang/ed2028/commit_horizon.rc");

const SIMPLE: &str = r#"edition "2028"
region A { x: u32; fn put() { send q, x } }
region B { y: u32; fn take() { recv q, y } }
channel q: Stream<u32, 1> from A to B
fn main() { cant put(); cant take() }"#;

fn rejects(src: &str, number: u8, at: &str) {
    let errors = parse_checked(src).expect_err(src);
    let d = &errors[0];
    assert_eq!(
        d.code.id(),
        format!("R-SPT-{number:03}"),
        "{src}\n{errors:?}"
    );
    assert_eq!(laws_of(d.code), ["L13"]);
    assert!(!d.message.is_empty());
    assert_eq!(&src[d.span.start..d.span.end], at, "{src}\n{errors:?}");
}

#[test]
fn spatial_registry_is_permanent() {
    let law = LAWS.last().unwrap();
    assert_eq!(
        (law.id, law.name, law.status),
        ("L13", "Spatial & channel linearity", Status::Enforced)
    );
    assert_eq!(law.enforced_by, [BY_SPATIAL]);
    let names = [
        "spatial-edition-required",
        "unknown-region",
        "invalid-channel-spec",
        "channel-endpoint-aliasing",
        "cross-region-access",
        "channel-ownership-violation",
        "channel-imbalance",
        "channel-horizon-required",
    ];
    assert_eq!(law.codes.len(), names.len());
    for (i, (code, name)) in law.codes.iter().zip(names).enumerate() {
        assert_eq!(code.name(), name);
        assert_eq!(code.id(), format!("R-SPT-{:03}", i + 1));
    }
    for edition in ["2026", "2027", "2028"] {
        let tokens = lex(&format!("edition \"{edition}\"")).tokens;
        assert_eq!(is_modern(&tokens), edition != "2026");
        assert_eq!(is_spatial(&tokens), edition == "2028");
    }
}

#[test]
fn older_editions_keep_every_identifier() {
    for word in [
        "region", "channel", "Stream", "via", "send", "recv", "commit", "at",
    ] {
        assert_eq!(spatial_only(word), word != "at");
        let legacy = format!("edition \"2026\"\nu32 {word}\nprocedure main {word} += 1");
        let modern = format!("edition \"2027\"\n{word}: u32\nfn main() {{ {word} += 1 }}");
        for source in [
            legacy,
            modern,
            format!("procedure {word} skip\nprocedure main call {word}"),
            format!("edition \"2027\"\nfn {word}() {{}} fn main() {{cant {word}()}}"),
        ] {
            let p = parse_checked(&source).unwrap();
            recant_ast::lower::lower(&p).unwrap();
        }
        let tokens = lex(&format!("edition \"2028\"\n{word}")).tokens;
        assert_eq!(tokens[2].kind == Kind::Terminal, word != "at");
    }
}

#[test]
fn older_commit_identifiers_preserve_syntax_errors() {
    for source in [
        "edition \"2026\"\ncommit\nx\nprocedure main\n if x == 1 then skip",
        "edition \"2027\"\ncommit: u32\nx: u32\ny: u32\nfn main() { x += commit\ny += 1\nif x == 1 { }",
        "edition \"2027\"\ncommit: u32\nx: u32\ny: u32\nfn main() { x += commit y += 1 }",
    ] {
        let errors = parse_checked(source).unwrap_err();
        assert_eq!(errors[0].code.id(), "R-SYN-001", "{source}\n{errors:?}");
    }
}

#[test]
fn array_xor_reads_do_not_restore_transfers() {
    let source = SIMPLE
        .replace("x: u32", "x: [u32; 2]")
        .replace("y: u32", "y: [u32; 2]; tmp: u32")
        .replace("send q, x", "send q, x[0]; send q, x[1]")
        .replace("recv q, y", "recv q, y[0]; tmp ^= y[0]; recv q, y[0]")
        .replace("1>", "2>");
    rejects(&source, 6, "recv q, y[0]");
    parse_checked(&source.replace("tmp ^= y[0]; recv q, y[0]", "tmp ^= y[0]; recv q, y[1]"))
        .unwrap();
}

#[test]
fn edition_gate() {
    for edition in ["2026", "2027"] {
        rejects(&SIMPLE.replace("2028", edition), 1, "region");
        rejects(
            &format!(
                "edition \"{edition}\"\nchannel ch: Stream<u32, 2> from S to T\nfn main() {{}}"
            ),
            1,
            "channel",
        );
        for op in ["send q, x", "recv q, y", "commit q"] {
            rejects(
                &format!("edition \"{edition}\"\nfn main() {{ {op} }}"),
                1,
                op.split_whitespace().next().unwrap(),
            );
        }
    }
    rejects("region X {}\nprocedure main skip", 1, "region");
}

#[test]
fn typed_graph_and_inherited_modern_forms() {
    let graph = spatial::parse(PIPELINE).unwrap();
    assert_eq!(graph, spatial::parse(PIPELINE).unwrap());
    assert_eq!(contracts::parse(PIPELINE).unwrap().edition, "2028");
    assert_eq!(graph.regions[0].name, "Producer");
    assert_eq!(graph.regions[0].arch, Architecture::TwoLal);
    assert_eq!(graph.regions[1].arch, Architecture::Optical);
    assert_eq!(graph.regions[0].state, ["first", "second"]);
    assert_eq!(graph.regions[1].procedures, ["take"]);
    let q = &graph.channels[0];
    assert_eq!(
        (q.element, q.capacity, q.link),
        (ScalarType::U32, 4, Link::Wdm)
    );
    assert_eq!((&*q.src, &*q.dst), ("Producer", "Consumer"));
    assert_eq!(q.sites.len(), 4);
    assert_eq!(q.sites[0].operation, Operation::Send);
    assert_eq!(q.sites[2].operation, Operation::Recv);
    assert_eq!(q.sites[2].place.as_deref(), Some("first"));
    assert_eq!(
        &PIPELINE[q.sites[2].span.start..q.sites[2].span.end],
        "recv samples, first"
    );
    let links = spatial::parse(LINKS).unwrap();
    assert_eq!(links.regions[2].arch, Architecture::Pisa);
    assert_eq!(
        links.channels.iter().map(|c| c.link).collect::<Vec<_>>(),
        [Link::Wire, Link::HybridBond, Link::Serdes, Link::Wdm]
    );
    assert_eq!(
        spatial::parse(FFT).unwrap().channels[0].element,
        ScalarType::Q16
    );
    let output = spatial::parse(OUTPUT).unwrap();
    assert_eq!(output.channels[0].link, Link::Wire);
    assert_eq!(output.channels[0].sites[1].operation, Operation::Commit);
    parse_checked("edition \"2028\"\nv: simd<u16, 4>\nfn main() { rotl_lanes(v, 1) }").unwrap();
}

#[test]
fn unknown_region() {
    for (from, to) in [("from A", "from C"), ("to B", "to C")] {
        rejects(&SIMPLE.replace(from, to), 2, "C");
    }
}

#[test]
fn invalid_specs() {
    rejects(&SIMPLE.replace("to B", "to A"), 3, "A");
    rejects(
        &SIMPLE.replace("region A", "region A at impossible"),
        3,
        "impossible",
    );
    rejects(&SIMPLE.replace("to B", "to B via copper"), 3, "copper");
    for n in [
        "0",
        "4294967296",
        "18446744073709551616",
        "-1",
        "4294967295 + 2",
        "UNKNOWN",
    ] {
        rejects(&SIMPLE.replace("1>", &format!("{n}>")), 3, n);
    }
    let source = SIMPLE
        .replace("region A", "const DEPTH = 2\nregion A")
        .replace("1>", "DEPTH + 1>");
    assert_eq!(spatial::parse(&source).unwrap().channels[0].capacity, 3);
}

#[test]
fn endpoint_aliasing() {
    rejects(&SIMPLE.replace("send q, x", "recv q, x"), 4, "recv q, x");
    rejects(&SIMPLE.replace("recv q, y", "send q, y"), 4, "send q, y");
    rejects(
        &SIMPLE.replace("send q, x }", "send q, x } fn second() {send q, x}"),
        4,
        "send q, x",
    );
    rejects(
        &SIMPLE.replace("recv q, y }", "recv q, y } fn second() {recv q, y}"),
        4,
        "recv q, y",
    );
    rejects(&SIMPLE.replace("cant take()", "recv q, y"), 4, "recv q, y");
}

#[test]
fn cross_region_access() {
    for (operation, at) in [
        ("x += 1", "x"),
        ("y ^= x", "x"),
        ("y ^= A::x", "A::x"),
        ("y ^= A.x", "A.x"),
        ("cant helper(x)", "x"),
    ] {
        rejects(
            &SIMPLE.replace("recv q, y", &format!("recv q, y; {operation}")),
            5,
            at,
        );
    }
    rejects(
        &SIMPLE
            .replace("x: u32", "x: u32; data: [u32; 4]")
            .replace("recv q, y", "recv q, y; y ^= data[1]"),
        5,
        "data",
    );
}

#[test]
fn linear_ownership() {
    for operation in [
        "send q, x; send q, x",
        "park x; send q, x",
        "with {send q, x} do {skip}",
    ] {
        rejects(&SIMPLE.replace("send q, x", operation), 6, "send q, x");
    }
    rejects(
        &SIMPLE.replace("recv q, y", "recv q, y; recv q, y"),
        6,
        "recv q, y",
    );
    rejects(
        &SIMPLE.replace("cant put()", "with {cant put()} do {skip}"),
        6,
        "send q, x",
    );
    rejects(&SIMPLE.replace("x: u32", "secret x: u32"), 6, "x");
    rejects(&SIMPLE.replace("y: u32", "secret y: u32"), 6, "y");
    rejects(&SIMPLE.replace("x: u32", "x: i32"), 6, "x");
    rejects(&SIMPLE.replace("send q, x", "send other, x"), 6, "other");
    let shared = SIMPLE.replace("fn put() { send q, x }", "fn put(a: &u32) { send q, a }");
    rejects(&shared, 6, "a: &u32");
    let alias = SIMPLE
        .replace(
            "fn put() { send q, x }",
            "fn put(a: u32, b: u32) { send q, a } fn start() { cant put(x,x) }",
        )
        .replace("cant put();", "cant start();");
    rejects(&alias, 6, "x");
    parse_checked(&SIMPLE.replace("send q, x", "park x; wake x; send q, x")).unwrap();
}

#[test]
fn static_balance_and_deadlock() {
    rejects(
        &SIMPLE.replace("cant put(); cant take()", "cant take(); cant put()"),
        7,
        "recv q, y",
    );
    rejects(&SIMPLE.replace("; cant take()", ""), 7, "send q, x");
    rejects(
        &SIMPLE.replace("send q, x", "send q, x; x += 1; send q, x"),
        7,
        "send q, x",
    );
    rejects(
        &SIMPLE.replace("send q, x", "if x == 1 { send q, x }"),
        7,
        "if x == 1 { send q, x }",
    );
    let cycle = SIMPLE
        .replace("send q, x", "recv back, x; send q, x")
        .replace("recv q, y", "recv q, y; send back, y")
        .replace(
            "fn main",
            "channel back: Stream<u32, 1> from B to A\nfn main",
        );
    rejects(&cycle, 7, "recv back, x");
    let counted = SIMPLE
        .replace("send q, x", "for i in 0..2 { x += 1; send q, x }")
        .replace("recv q, y", "for i in 0..2 { recv q, y; y -= 1 }");
    rejects(&counted, 7, "send q, x");
    parse_checked(&counted.replace("1>", "2>")).unwrap();
    parse_checked(&SIMPLE.replace("cant take()", "recant put()")).unwrap();
}

#[test]
fn commit_requires_horizon() {
    rejects(
        &OUTPUT.replace("flush() needs(Horizon)", "flush()"),
        8,
        "commit output",
    );
    rejects(
        &OUTPUT.replace("flush() needs(Horizon)", "flush() needs[Memory]"),
        8,
        "commit output",
    );
    parse_checked(&OUTPUT.replace("needs(Horizon)", "needs [Horizon]")).unwrap();
}

#[test]
fn no_nondeterministic_channel_operations() {
    for op in ["select { recv q, y }", "try_recv q, y", "try_send q, x"] {
        assert_eq!(
            parse_checked(&SIMPLE.replace("recv q, y", op)).unwrap_err()[0]
                .code
                .id(),
            "R-SYN-001"
        );
    }
}

#[test]
fn lowering_uses_only_reversible_moves_and_count_updates() {
    let program = parse_checked(PIPELINE).unwrap();
    for (name, op) in [
        ("Producer::emit", UpdateOp::Add),
        ("Consumer::take", UpdateOp::Sub),
    ] {
        let p = program.procs.iter().find(|p| p.name.text == name).unwrap();
        let mut moves = 0;
        let mut updates = 0;
        for stmt in &p.body {
            match &stmt.kind {
                StmtKind::Mem {
                    op: MemOp::Exch, ..
                } => moves += 1,
                StmtKind::Update { op: delta, x, .. } if x.text.ends_with("$count") => {
                    assert_eq!(*delta, op);
                    updates += 1;
                }
                StmtKind::Burn(_) | StmtKind::OutCommit(_) => panic!("unexpected horizon"),
                _ => {}
            }
        }
        assert_eq!((moves, updates), (2, 2));
    }
    for ty in ["bool", "i8", "u16", "i32", "u64", "i64", "q16", "q32"] {
        parse_checked(&SIMPLE.replace("u32", ty)).unwrap();
    }
}

#[test]
fn indexed_places_and_explicit_scheduling() {
    let source = SIMPLE
        .replace("x: u32", "x: [u32; 3]")
        .replace("y: u32", "y: [u32; 3]")
        .replace("send q, x", "for i in 0..3 { send q, x[i] }")
        .replace("recv q, y", "for i in 0..3 { recv q, y[i] }")
        .replace("1>", "3>");
    let p = parse_checked(&source).unwrap();
    assert!(p.vars.iter().any(|x| x.text.starts_with("_transfer")));
    rejects(&source.replace("x: [u32", "secret x: [u32"), 6, "x");
    let scheduled = SIMPLE.replace(
        "cant put(); cant take()",
        "cant put(); cant take(); recant take(); recant put()",
    );
    parse_checked(&scheduled).unwrap();
    let borrowed = SIMPLE.replace(
        "fn take() { recv q, y }",
        "fn take() { recv q, y } fn modify(z: u32) { z += 1 }",
    );
    for call in ["modify", "B::modify"] {
        rejects(
            &borrowed.replace("send q, x", &format!("cant {call}(x); send q, x")),
            5,
            call,
        );
    }
}

#[test]
fn bounded_summary_checks_large_loops_without_unrolling() {
    let schedule = SIMPLE
        .replace("send q, x", "x += 1; send q, x")
        .replace("recv q, y", "recv q, y; y -= 1")
        .replace(
            "cant put(); cant take()",
            "for i in 0..1000000000 { cant put(); cant take() }",
        );
    parse_checked(&schedule).unwrap();
    let unbalanced = schedule.replace("cant put(); cant take()", "cant put()");
    rejects(&unbalanced, 7, "send q, x");
}

#[test]
fn editor_index_preserves_spatial_items_before_an_incomplete_procedure() {
    use recant_syntax::grammar::Rule::*;
    let source = SIMPLE.split_once("fn main").unwrap().0.to_owned() + "fn main() {";
    let tree = recant_syntax::parse::modern_index(&source, &lex(&source).tokens);
    let items: Vec<_> = tree.kids.iter().map(|item| item.rule).collect();
    assert_eq!(
        items,
        [
            ModuleHeader,
            RegionDefinition,
            RegionDefinition,
            ChannelDeclaration,
            Procedure
        ]
    );
    assert!(tree.kids[1].kids.iter().any(|node| node.rule == Procedure));
}
