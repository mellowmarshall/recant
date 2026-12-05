//! The lowering of the examples that translate core.bend's own example
//! programs gives core.bend's terms, compared with the text of
//! spec/core/core.bend (white space aside).

use recant_ast::lower::lower;

use recant_syntax::parse;

const CORE: &str = include_str!("../../../../spec/core/core.bend");

fn example(name: &str) -> recant_ast::lower::CoreTerms {
    let path = format!(
        "{}/../../spec/lang/examples/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    let src = std::fs::read_to_string(&path).expect("example is readable");
    let p = parse(&src).unwrap_or_else(|d| panic!("{name}: {d:?}"));
    lower(&p).unwrap_or_else(|ds| panic!("{name}: {ds:?}"))
}

/// The body of `def NAME() -> ...:` in core.bend, without white space.
fn core_def(name: &str) -> String {
    let head = format!("def {name}() -> ");
    let start = CORE
        .find(&head)
        .unwrap_or_else(|| panic!("core.bend defines {name}"));
    let body = &CORE[start..];
    let body = &body[body.find(":\n").map_or(0, |i| i + 2)..];
    let end = body.find("\n\n").unwrap_or(body.len());
    squash(&body[..end])
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

#[test]
fn call_swap_is_procs_and_prog() {
    let t = example("call_swap.rc");
    assert_eq!(squash(&t.procs), core_def("procs"));
    assert_eq!(squash(&t.prog), core_def("prog"));
    assert_eq!(t.vars, 2);
}

#[test]
fn sum_loop_is_lprocs_and_lprog() {
    let t = example("sum_loop.rc");
    assert_eq!(squash(&t.procs), core_def("lprocs"));
    assert_eq!(squash(&t.prog), core_def("lprog"));
    assert_eq!(t.vars, 3);
}

/// dprocs is written with core.bend's helper mac(x, y, z), which is
/// SUpd{OAdd{}, x, EMul{EVar{y}, EVar{z}}}.
#[test]
fn dot_product_is_dprocs_and_dprog() {
    let t = example("dot_product.rc");
    assert_eq!(squash(&t.prog), core_def("dprog"));
    let mac =
        |x: u8, y: u8, z: u8| format!("SUpd{{OAdd{{}},{x}n,EMul{{EVar{{{y}n}},EVar{{{z}n}}}}}}");
    let dprocs = core_def("dprocs")
        .replace("mac(6n,0n,3n)", &mac(6, 0, 3))
        .replace("mac(6n,1n,4n)", &mac(6, 1, 4))
        .replace("mac(6n,2n,5n)", &mac(6, 2, 5));
    assert_eq!(squash(&t.procs), dprocs);
    assert_eq!(t.vars, 8);
}

#[test]
fn shift_rotate_is_sprog() {
    let t = example("shift_rotate.rc");
    assert_eq!(squash(&t.prog), core_def("sprog"));
    assert_eq!(squash(&t.procs), "PNil{}");
}
