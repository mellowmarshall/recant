use super::{SIMPLE, parse_checked, rejects, spatial};

const RUNNER: &str = r#"edition "2028"
struct Runner { value: u32 }
r: Runner
impl Runner {
    fn go() { cant A::put() }
    fn run(&mut self) { cant Runner::go() }
    fn drain(&mut self) { cant B::take() }
}
region A { x: u32; fn put() { send q, x } }
region B { y: u32; fn take() { recv q, y } }
channel q: Stream<u32, 1> from A to B
fn main() { cant r.run(); cant r.drain() }"#;

#[test]
fn method_schedules() {
    for start in [
        "cant Runner::go()",
        "cant r.run()",
        "cant Runner::run(&mut r)",
    ] {
        let source = RUNNER.replace("cant r.run()", start);
        spatial::parse(&source).unwrap();
        rejects(&source.replace("; cant r.drain()", ""), 7, "send q, x");
        rejects(
            &source.replace(start, &format!("with {{ {start} }} do {{ skip }}")),
            6,
            "send q, x",
        );
        rejects(
            &source.replace("cant r.drain()", "cant A::put(); cant r.drain()"),
            6,
            "send q, x",
        );
        rejects(
            &source
                .replace("send q, x", "x += 1; send q, x")
                .replace("cant r.drain()", "cant A::put(); cant r.drain()"),
            7,
            "send q, x",
        );
    }
    rejects(
        &RUNNER.replace(
            "cant r.run(); cant r.drain()",
            "cant r.drain(); cant r.run()",
        ),
        7,
        "recv q, y",
    );
    let generic = RUNNER
        .replace("struct Runner", "struct Runner<const N: u32>")
        .replace("r: Runner", "r: Runner<1>")
        .replace("impl Runner", "impl Runner<1>")
        .replace("Runner::go()", "Runner::<1>::go()");
    parse_checked(&generic).unwrap();
    rejects(&generic.replace("; cant r.drain()", ""), 7, "send q, x");
}

#[test]
fn receiver_region_and_call_isolation() {
    let source = SIMPLE
        .replace(
            "region A",
            "struct Boxed { v: u32 }\nimpl Boxed { fn inc(&mut self) { self.v += 1 } }\nregion A",
        )
        .replace("x: u32", "s: Boxed; x: u32")
        .replace("send q, x", "cant s.inc(); send q, x");
    parse_checked(&source).unwrap();
    parse_checked(&source.replace("s.inc()", "A::s.inc()")).unwrap();
    let trait_impl = source.replace(
        "impl Boxed",
        "trait Step { fn inc(&mut self) }\nimpl Step for Boxed",
    );
    parse_checked(&trait_impl).unwrap();
    rejects(
        &trait_impl.replace("self.v += 1", "cant B::take()"),
        5,
        "inc",
    );
    for receiver in ["A::s", "s"] {
        rejects(
            &source.replace("recv q, y", &format!("cant {receiver}.inc(); recv q, y")),
            5,
            receiver,
        );
    }
    let through_method = source.replace("self.v += 1", "cant B::take()");
    rejects(&through_method, 5, "inc");
}

#[test]
fn direct_method_endpoints_and_linear_arguments() {
    let source = r#"edition "2028"
struct Boxed { v: u32 }
impl Boxed {
    fn push(&mut self, a: u32) { send q, self.v; send q, a }
    fn pull(&mut self, b: u32) { recv q, self.v; recv q, b }
}
region A { s: Boxed; x: u32; fn put() { cant s.push(x) } }
region B { t: Boxed; y: u32; fn take() { cant t.pull(y) } }
channel q: Stream<u32, 2> from A to B
fn main() { cant A::put(); cant B::take() }"#;
    let graph = spatial::parse(source).unwrap();
    assert_eq!(graph.channels[0].sites[0].procedure, "Boxed::push");
    rejects(
        &source.replace("s.push(x)", "s.push(s.v)"),
        6,
        "cant s.push(s.v)",
    );
    rejects(
        &source.replace("cant s.push(x)", "cant s.push(x); x += 1; cant s.push(x)"),
        6,
        "send q, self.v",
    );
    rejects(
        &source.replace("cant s.push(x)", "cant s.push(x); s.v += 1; cant s.push(x)"),
        6,
        "send q, a",
    );
    rejects(
        &source.replace("cant t.pull(y)", "cant t.push(y)"),
        5,
        "push",
    );
    rejects(&source.replace("push(&mut self", "push(&self"), 6, "&self");
}

#[test]
fn method_horizons() {
    let source = RUNNER
        .replace(
            "fn take() { recv q, y }",
            "fn take() needs(Horizon) { commit q }",
        )
        .replace("drain(&mut self)", "drain(&mut self) needs(Horizon)")
        .replace("fn main()", "fn main() needs(Horizon)");
    parse_checked(&source).unwrap();
    rejects(
        &source.replace("cant r.drain()", "recant r.drain()"),
        7,
        "recant r.drain()",
    );
    let direct = source
        .replace("cant B::take()", "commit q")
        .replace("fn take() needs(Horizon) { commit q }", "");
    parse_checked(&direct).unwrap();
    rejects(
        &direct.replace("drain(&mut self) needs(Horizon)", "drain(&mut self)"),
        8,
        "commit q",
    );
}

#[test]
fn zero_argument_and_indirect_cross_region_calls() {
    let source = SIMPLE.replace("fn put()", "fn sneak() { x += 1 } fn put()");
    for call in ["A::sneak", "sneak"] {
        rejects(
            &source.replace("recv q, y", &format!("cant {call}(); recv q, y")),
            5,
            call,
        );
    }
    let bridge = SIMPLE
        .replace("send q, x", "cant bridge(x); send q, x")
        .replace("fn take()", "fn leak(z: u32) { y ^= z } fn take()")
        .replace(
            "fn main()",
            "fn bridge(z: u32) { cant B::leak(z) } fn main()",
        );
    rejects(&bridge, 5, "bridge");
    rejects(
        &bridge.replace(
            "cant B::leak(z)",
            "cant relay(z) } fn relay(z: u32) { cant B::leak(z)",
        ),
        5,
        "bridge",
    );
    parse_checked(&bridge.replace("cant B::leak(z)", "z += 1")).unwrap();
    parse_checked(&SIMPLE.replace("fn main()", "fn main() { cant dispatch() } fn dispatch()"))
        .unwrap();
}

#[test]
fn recursive_channel_bodies_are_checked_even_when_unused() {
    let source = SIMPLE.replace(
        "fn main()",
        "fn unused() { cant unused(); with { cant A::put() } do { skip } } fn main()",
    );
    rejects(&source, 6, "send q, x");
    let recursive = "fn unused() { cant unused(); cant A::put() }";
    rejects(
        &SIMPLE.replace("fn main()", &format!("{recursive} fn main()")),
        7,
        recursive,
    );
}

#[test]
fn slice_calls_track_the_callers_elements() {
    let source = SIMPLE
        .replace("x: u32; fn put() { send q, x }",
            "x: [u32; 3]; fn put() { cant pass(&mut x[1..3], &mut x[0..1]) } fn pass(a: &mut [u32], b: &mut [u32]) { send q, a[0] }");
    parse_checked(&source).unwrap();
    rejects(&source.replace("x[0..1]", "x[1..3]"), 6, "&mut x[1..3]");
    rejects(
        &source.replace(
            " } fn pass",
            "; cant pass(&mut x[1..2], &mut x[0..1]) } fn pass",
        ),
        6,
        "send q, a[0]",
    );
}
