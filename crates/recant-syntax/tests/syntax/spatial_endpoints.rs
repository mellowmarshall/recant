use super::{parse_checked, rejects, spatial};

fn two_sends(definitions: &str, state: &str, calls: &str) -> String {
    format!(
        r#"edition "2028"
{definitions}
region A {{ {state} fn put() {{ {calls} }} }}
region B {{ x: u32; y: u32; fn take() {{ recv q, x; recv q, y }} }}
channel q: Stream<u32, 2> from A to B
fn main() {{ cant A::put(); cant B::take() }}"#
    )
}

#[test]
fn trait_and_inherent_methods_have_distinct_endpoints() {
    let source = two_sends(
        r#"struct Boxed { v: u32 }
trait T1 { fn push(&mut self) }
impl Boxed { fn push(&mut self) { send q, self.v } }
impl T1 for Boxed { fn push(&mut self) { send q, self.v } }"#,
        "a: Boxed; b: Boxed;",
        "cant a.push(); cant T1::push(&mut b)",
    );
    rejects(&source, 4, "send q, self.v");
    let two_traits = source
        .replace(
            "impl Boxed",
            "trait T2 { fn push(&mut self) }\nimpl T2 for Boxed",
        )
        .replace("a.push()", "T2::push(&mut a)");
    rejects(&two_traits, 4, "send q, self.v");

    let single = source
        .replace("impl Boxed { fn push(&mut self) { send q, self.v } }", "")
        .replace("a.push()", "T1::push(&mut a)");
    let graph = spatial::parse(&single).unwrap();
    assert_eq!(graph.channels[0].sites[0].procedure, "T1 for Boxed::push");
}

#[test]
fn inherent_commit_and_trait_receive_share_the_consumer() {
    let source = r#"edition "2028"
struct Boxed { v: u32 }
trait T1 { fn pull(&mut self) }
impl Boxed { fn pull(&mut self) needs(Horizon) { commit q } }
impl T1 for Boxed { fn pull(&mut self) { recv q, self.v } }
region A { x: u32; y: u32; fn put() { send q, x; send q, y } }
region B {
    a: Boxed
    b: Boxed
    fn take() needs(Horizon) { cant a.pull(); cant T1::pull(&mut b) }
}
channel q: Stream<u32, 2> from A to B
fn main() needs(Horizon) { cant A::put(); cant B::take() }"#;
    rejects(source, 4, "recv q, self.v");
}

#[test]
fn specialized_impls_have_distinct_endpoints() {
    let source = two_sends(
        r#"struct Boxed<const N: u32> { v: u32 }
impl Boxed<1> { fn push(&mut self) { send q, self.v } }
impl Boxed<2> { fn push(&mut self) { send q, self.v } }"#,
        "a: Boxed<1>; b: Boxed<2>;",
        "cant a.push(); cant b.push()",
    );
    rejects(&source, 4, "send q, self.v");
    let single = source
        .replace(
            "impl Boxed<2> { fn push(&mut self) { send q, self.v } }",
            "",
        )
        .replace("b: Boxed<2>", "b: Boxed<1>");
    let graph = spatial::parse(&single).unwrap();
    assert_eq!(graph.channels[0].sites[0].procedure, "Boxed<1>::push");
}

#[test]
fn concrete_impls_cannot_share_a_producer() {
    for (definitions, state) in [
        (
            r#"struct Boxed<const N: u32> { v: u32 }
impl<const N: u32> Boxed<N> { fn push(&mut self) { self.v += N; send q, self.v } }"#,
            "a: Boxed<1>; b: Boxed<2>;",
        ),
        (
            r#"struct Boxed<T> { v: u32, tag: T }
impl<T> Boxed<T> { fn push(&mut self) { send q, self.v } }"#,
            "a: Boxed<u32>; b: Boxed<i32>;",
        ),
    ] {
        let source = two_sends(definitions, state, "cant a.push(); cant b.push()");
        rejects(&source, 4, "send q, self.v");
    }
}

#[test]
fn concrete_methods_cannot_share_a_producer() {
    let source = two_sends(
        r#"struct Boxed { v: u32 }
impl Boxed { fn push<const N: u32>(&mut self) { self.v += N; send q, self.v } }"#,
        "a: Boxed; b: Boxed;",
        "cant a.push::<1>(); cant b.push::<2>()",
    );
    rejects(&source, 4, "send q, self.v");
    parse_checked(&source.replace("push::<2>", "push::<1>")).unwrap();
}

#[test]
fn concrete_functions_cannot_share_a_producer() {
    let source = r#"edition "2028"
region A {
    x: u32
    y: u32
    fn put<const N: u32>(v: u32) { v += N; send q, v }
    fn start() { cant put::<1>(x); cant put::<2>(y) }
}
region B { a: u32; b: u32; fn take() { recv q, a; recv q, b } }
channel q: Stream<u32, 2> from A to B
fn main() { cant A::start(); cant B::take() }"#;
    rejects(source, 4, "send q, v");
    parse_checked(&source.replace("put::<2>", "put::<1>")).unwrap();
}

#[test]
fn concrete_functions_cannot_share_a_consumer() {
    let source = r#"edition "2028"
region A { x: u32; y: u32; fn put() { send q, x; send q, y } }
region B {
    a: u32
    b: u32
    fn get<const N: u32>(v: u32) { recv q, v; v += N }
    fn take() { cant get::<1>(a); cant get::<2>(b) }
}
channel q: Stream<u32, 2> from A to B
fn main() { cant A::put(); cant B::take() }"#;
    rejects(source, 4, "recv q, v");
    parse_checked(&source.replace("get::<2>", "get::<1>")).unwrap();
}
