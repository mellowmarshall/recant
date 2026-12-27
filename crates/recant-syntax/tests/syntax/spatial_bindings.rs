use super::{SIMPLE, parse_checked, rejects};

#[test]
fn setup_bindings_extend_through_the_body_only() {
    let source = SIMPLE.replace(
        "recv q, y",
        "recv q, y; with { let x: u32 = 5; let n: u32 = x } do { y ^= x + n }",
    );
    parse_checked(&source).unwrap();
    rejects(
        &source.replace("y ^= x + n }", "y ^= x + n }; y ^= x"),
        5,
        "x",
    );
    rejects(&source.replace("let x: u32 = 5", "let x: u32 = x"), 5, "x");
    let record = SIMPLE
        .replace("region A", "struct Cell { v: u32 }\nregion A")
        .replace("recv q, y", "let x: Cell; recv q, y; y ^= x.v");
    parse_checked(&record).unwrap();
}

#[test]
fn patterns_bind_only_the_guard_and_selected_arm() {
    let source = SIMPLE
        .replace(
            "region A",
            "enum Value { One(u32), Pair { x: u32, z: u32 } }\nregion A",
        )
        .replace("y: u32", "v: Value; y: u32");
    for statement in [
        "if let Value::One(x) = v { y ^= x } else { skip }",
        "match v { Value::One(x) => { y ^= x }, Value::Pair { x, .. } => { y ^= x } }",
        "match v { Value::One(x) if x == 0 => { y ^= x }, _ => { skip } }",
    ] {
        let program = source.replace("recv q, y", &format!("recv q, y; {statement}"));
        parse_checked(&program).unwrap();
        rejects(
            &program.replace(statement, &format!("{statement}; y ^= x")),
            5,
            "x",
        );
        if statement.contains("skip") {
            rejects(&program.replace("skip", "y ^= x"), 5, "x");
        }
    }
}

#[test]
fn const_parameters_hide_foreign_state_in_methods_and_functions() {
    let source = r#"edition "2028"
struct Boxed<const N: u32> { v: u32 }
impl<const N: u32> Boxed<N> { fn add(&mut self) { self.v += N } }
region A { N: u32; s: Boxed<3>; fn put() { cant s.add(); send q, s.v } }
region B {
    y: u32
    fn add<const N: u32>() { y += N }
    fn take() { recv q, y; cant add::<2>(); cant more::<7>(y) }
}
channel q: Stream<u32, 1> from A to B
fn more<const N: u32>(value: u32) { value += N }
fn main() { cant A::put(); cant B::take() }"#;
    parse_checked(source).unwrap();
    rejects(&source.replace("cant more::<7>(y)", "y += N"), 5, "N");
}

#[test]
fn module_values_are_visible_outside_the_region_that_shadows_them() {
    let source = SIMPLE.replace("recv q, y", "recv q, y; y += x");
    for declaration in ["const x = 2", "x: u32"] {
        let program = source.replace("region A", &format!("{declaration}\nregion A"));
        parse_checked(&program).unwrap();
        rejects(&program.replace("y += x", "y += A::x"), 5, "A::x");
    }
}
