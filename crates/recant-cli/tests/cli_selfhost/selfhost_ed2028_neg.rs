//! Wave 48 negative differential parity tests verifying exact Law L13 diagnostic
//! code (`R-SPT-001`..`R-SPT-008`) and byte-offset parity between Rust `recant`
//! and `selfhost` Stage 1.

use crate::selfhost_params::refused_at;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SIMPLE: &str = r#"edition "2028"
region A { x: u32; fn put() { send q, x } }
region B { y: u32; fn take() { recv q, y } }
channel q: Stream<u32, 1> from A to B
fn main() { cant A::put(); cant B::take() }
"#;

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
fn main() { cant r.run(); cant r.drain() }
"#;

fn first_json_diag(src: &str) -> (String, usize) {
    let f = Temp::with("ed2028_neg.rc", src);
    let r = recant(&["check", "--json", f.path().to_str().expect("path")]);
    assert_eq!(r.code, Exit::Diagnostics, "Rust accepted:\n{src}\n{r:?}");
    let code_tag = "\"code\":\"";
    let ci = r.out.find(code_tag).expect("code in json") + code_tag.len();
    let ce = r.out[ci..].find('"').expect("code end") + ci;
    let code = r.out[ci..ce].to_owned();
    let span_tag = "\"span\":{\"start\":";
    let si = r.out.find(span_tag).expect("span start") + span_tag.len();
    let se = r.out[si..].find(',').expect("span end") + si;
    let start: usize = r.out[si..se].parse().expect("start usize");
    (code, start)
}

fn assert_code_and_offset(src: &str, want_code: &str) {
    let (code, start) = first_json_diag(src);
    assert_eq!(code, want_code, "wrong diagnostic code for:\n{src}");
    assert_eq!(
        refused_at(src),
        Some(start),
        "stage 1 offset mismatch for {want_code}:\n{src}"
    );
}

#[test]
fn law_l13_r_spt_001_edition_gate_and_commit_syntax_preservation() {
    for src in [
        "edition \"2027\"\nregion A { x: u32 }\nfn main() { skip }\n",
        "edition \"2027\"\nchannel q: Stream<u32, 4> from A to B\nfn main() { skip }\n",
        "edition \"2027\"\nfn main() { send q, x }\n",
        "edition \"2027\"\nfn main() { recv q, x }\n",
        "edition \"2027\"\nfn main() { commit q }\n",
        "procedure main\n  send q, x\n",
        "procedure main\n  recv q, x\n",
        "procedure main\n  commit q\n",
    ] {
        assert_code_and_offset(src, "R-SPT-001");
    }
    assert_code_and_offset(
        "edition \"2027\"\ncommit: u32\nfn main() { commit = 1 }\n",
        "R-SYN-001",
    );
}

#[test]
fn law_l13_r_spt_002_and_r_spt_003_regions_and_channels() {
    for src in [
        SIMPLE.replace("from A to B", "from Ghost to B"),
        SIMPLE.replace("from A to B", "from A to Ghost"),
    ] {
        assert_code_and_offset(&src, "R-SPT-002");
    }
    for src in [
        SIMPLE.replace("region A", "region A { z: u32 }\nregion A"),
        SIMPLE.replace(
            "channel q: Stream<u32, 1> from A to B",
            "channel q: Stream<u32, 1> from A to B\nchannel q: Stream<u32, 1> from A to B",
        ),
    ] {
        assert_code_and_offset(&src, "R-WF-001");
    }

    for src in [
        SIMPLE.replace("region A", "region A at bogus"),
        SIMPLE.replace("from A to B", "from A to A"),
        SIMPLE.replace("Stream<u32, 1>", "Stream<u32, 0>"),
        SIMPLE.replace("Stream<u32, 1>", "Stream<u32, 4294967296>"),
        SIMPLE.replace("from A to B", "from A to B via laser"),
    ] {
        assert_code_and_offset(&src, "R-SPT-003");
    }
    assert_code_and_offset(
        "edition \"2028\"\nstruct S { v: u32 }\nregion A { s: S; fn put() { send q, s } }\nregion B { t: S; fn take() { recv q, t } }\nchannel q: Stream<S, 1> from A to B\nfn main() { cant A::put(); cant B::take() }\n",
        "R-SYN-001",
    );
}

#[test]
fn law_l13_r_spt_004_endpoint_ownership_and_uniqueness() {
    for src in [
        SIMPLE.replace("send q, x", "recv q, x"),
        SIMPLE.replace("recv q, y", "send q, y"),
        SIMPLE
            .replace("fn main()", "fn main() needs(Horizon)")
            .replace("send q, x", "commit q"),
        SIMPLE.replace(
            "fn put() { send q, x }",
            "fn put() { send q, x } fn put2() { send q, x }",
        ),
        r#"edition "2028"
struct Boxed { v: u32 }
trait T1 { fn push(&mut self) }
impl Boxed { fn push(&mut self) { send q, self.v } }
impl T1 for Boxed { fn push(&mut self) { send q, self.v } }
region A { a: Boxed; b: Boxed; fn put() { cant a.push(); cant T1::push(&mut b) } }
region B { x: u32; y: u32; fn take() { recv q, x; recv q, y } }
channel q: Stream<u32, 2> from A to B
fn main() { cant A::put(); cant B::take() }
"#
        .to_owned(),
        r#"edition "2028"
struct Boxed { v: u32 }
trait T1 { fn pull(&mut self) }
impl Boxed { fn pull(&mut self) needs(Horizon) { commit q } }
impl T1 for Boxed { fn pull(&mut self) { recv q, self.v } }
region A { x: u32; y: u32; fn put() { send q, x; send q, y } }
region B { a: Boxed; b: Boxed; fn take() needs(Horizon) { cant a.pull(); cant T1::pull(&mut b) } }
channel q: Stream<u32, 2> from A to B
fn main() needs(Horizon) { cant A::put(); cant B::take() }
"#
        .to_owned(),
        r#"edition "2028"
struct Boxed<const N: u32> { v: u32 }
impl<const N: u32> Boxed<N> { fn push(&mut self) { self.v += N; send q, self.v } }
region A { a: Boxed<1>; b: Boxed<2>; fn put() { cant a.push(); cant b.push() } }
region B { x: u32; y: u32; fn take() { recv q, x; recv q, y } }
channel q: Stream<u32, 2> from A to B
fn main() { cant A::put(); cant B::take() }
"#
        .to_owned(),
        r#"edition "2028"
region A {
    x: u32; y: u32
    fn put<const N: u32>(v: u32) { v += N; send q, v }
    fn start() { cant put::<1>(x); cant put::<2>(y) }
}
region B { a: u32; b: u32; fn take() { recv q, a; recv q, b } }
channel q: Stream<u32, 2> from A to B
fn main() { cant A::start(); cant B::take() }
"#
        .to_owned(),
        r#"edition "2028"
region A { x: u32; y: u32; fn put() { send q, x; send q, y } }
region B {
    a: u32; b: u32
    fn get<const N: u32>(v: u32) { recv q, v; v += N }
    fn take() { cant get::<1>(a); cant get::<2>(b) }
}
channel q: Stream<u32, 2> from A to B
fn main() { cant A::put(); cant B::take() }
"#
        .to_owned(),
    ] {
        assert_code_and_offset(&src, "R-SPT-004");
    }
}

#[test]
fn law_l13_r_spt_005_region_isolation_and_shadowing_escapes() {
    let bridge = SIMPLE
        .replace("send q, x", "cant bridge(x); send q, x")
        .replace("fn take()", "fn leak(z: u32) { y ^= z } fn take()")
        .replace(
            "fn main()",
            "fn bridge(z: u32) { cant B::leak(z) } fn main()",
        );
    let with_s = SIMPLE.replace(
        "recv q, y",
        "recv q, y; with { let x: u32 = 5 } do { y ^= x }; y ^= x",
    );
    let with_init = SIMPLE.replace(
        "recv q, y",
        "recv q, y; with { let x: u32 = x } do { y ^= x }",
    );
    let match_escape = r#"edition "2028"
enum Value { One(u32), Pair { x: u32, z: u32 } }
channel q: Stream<u32, 4> from A to B
region A { x: u32; fn send_one() { send q, x } }
region B {
    v: Value; y: u32
    fn take() {
        recv q, y
        match v { Value::One(x) => { y ^= x }, Value::Pair { x, z } => { y ^= x + z } }
        y ^= x
    }
}
fn main() { cant A::send_one(); cant B::take() }
"#;
    let rcv = SIMPLE
        .replace(
            "region A",
            "struct Boxed { v: u32 }\nimpl Boxed { fn inc(&mut self) { self.v += 1 } }\nregion A",
        )
        .replace("x: u32", "s: Boxed; x: u32")
        .replace("send q, x", "cant s.inc(); send q, x");

    for src in [
        SIMPLE.replace("recv q, y", "recv q, y; y ^= x"),
        SIMPLE.replace("recv q, y", "recv q, y; y ^= A::x"),
        SIMPLE.replace("recv q, y", "recv q, y; y ^= A.x"),
        SIMPLE
            .replace("fn put()", "fn sneak() { x += 1 } fn put()")
            .replace("recv q, y", "cant A::sneak(); recv q, y"),
        bridge,
        with_s,
        with_init,
        match_escape.to_owned(),
        rcv.replace("recv q, y", "cant A::s.inc(); recv q, y"),
        rcv.replace("self.v += 1", "cant B::take()"),
    ] {
        assert_code_and_offset(&src, "R-SPT-005");
    }
}

#[test]
fn law_l13_r_spt_006_linear_transfers_aliasing_and_types() {
    let dme = r#"edition "2028"
struct Boxed { v: u32 }
impl Boxed {
    fn push(&mut self, a: u32) { send q, self.v; send q, a }
    fn pull(&mut self, b: u32) { recv q, self.v; recv q, b }
}
region A { s: Boxed; x: u32; fn put() { cant s.push(x) } }
region B { t: Boxed; y: u32; fn take() { cant t.pull(y) } }
channel q: Stream<u32, 2> from A to B
fn main() { cant A::put(); cant B::take() }
"#;
    let slice = SIMPLE.replace(
        "x: u32; fn put() { send q, x }",
        "x: [u32; 3]; fn put() { cant pass(&mut x[1..3], &mut x[0..1]) } fn pass(a: &mut [u32], b: &mut [u32]) { send q, a[0] }",
    );

    for src in [
        SIMPLE
            .replace("Stream<u32, 1>", "Stream<u32, 2>")
            .replace("send q, x", "send q, x; send q, x")
            .replace("recv q, y", "recv q, y; recv q, y"),
        SIMPLE.replace("send q, x", "send ghost, x"),
        SIMPLE.replace("x: u32", "x: i32"),
        SIMPLE.replace("x: u32", "x: secret u32"),
        SIMPLE.replace("send q, x", "park x; send q, x; wake x"),
        SIMPLE.replace("cant A::put()", "with { cant A::put() } do { skip }"),
        dme.replace("s.push(x)", "s.push(s.v)"),
        dme.replace("push(&mut self", "push(&self"),
        slice.replace("x[0..1]", "x[1..3]"),
        slice.replace(
            " } fn pass",
            "; cant pass(&mut x[1..2], &mut x[0..1]) } fn pass",
        ),
    ] {
        assert_code_and_offset(&src, "R-SPT-006");
    }
}

#[test]
fn law_l13_r_spt_007_and_r_spt_008_schedules_and_horizons() {
    let mh = RUNNER
        .replace(
            "fn take() { recv q, y }",
            "fn take() needs(Horizon) { commit q }",
        )
        .replace("drain(&mut self)", "drain(&mut self) needs(Horizon)")
        .replace("fn main()", "fn main() needs(Horizon)");
    let mh_direct = mh
        .replace("cant B::take()", "commit q")
        .replace("fn take() needs(Horizon) { commit q }", "");

    for src in [
        SIMPLE.replace(
            "cant A::put(); cant B::take()",
            "cant B::take(); cant A::put()",
        ),
        SIMPLE.replace("; cant B::take()", ""),
        SIMPLE
            .replace("send q, x", "x += 1; send q, x")
            .replace("cant B::take()", "cant A::put(); cant B::take()"),
        "edition \"2028\"\nflag: u32\nregion A { x: u32; fn put() { send q, x } }\nregion B { y: u32; fn take() { recv q, y } }\nchannel q: Stream<u32, 2> from A to B\nfn main() { if flag != 0 { cant A::put() } else { skip }; cant B::take() }\n"
            .to_owned(),
        r#"edition "2028"
region A { x: u32; fn p() { recv q2, x; send q1, x } }
region B { y: u32; fn p() { recv q1, y; send q2, y } }
channel q1: Stream<u32, 2> from A to B
channel q2: Stream<u32, 2> from B to A
fn main() { cant A::p(); cant B::p() }
"#
        .to_owned(),
        SIMPLE.replace(
            "fn main()",
            "fn unused() { cant unused(); cant A::put() } fn main()",
        ),
        mh.replace("cant r.drain()", "recant r.drain()"),
    ] {
        assert_code_and_offset(&src, "R-SPT-007");
    }

    for src in [
        SIMPLE.replace("recv q, y", "commit q"),
        mh_direct.replace("drain(&mut self) needs(Horizon)", "drain(&mut self)"),
    ] {
        assert_code_and_offset(&src, "R-SPT-008");
    }
}
