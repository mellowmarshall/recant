//! Wave 48 differential parity tests for Edition `"2028"` regions, channels,
//! Law L13 checks, reversible ring-buffer lowering, and Edition `"2026"`/`"2027"`
//! backward compatibility.

use crate::cgen_helpers::{padded, width};
use crate::selfhost::{Main, Stage1, root, stage1};
use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted_with, exec, native};
use crate::selfhost_impl::{run_parity, run_parity_with};
use crate::support::{Temp, csv, recant};
use recant_ast::runs::{IoRun, Outcome, runs_with_io};
use recant_cli::exit::Exit;

fn check_spec_file(s1: &Stage1, rel: &str) {
    let path = root().join(rel);
    let src = std::fs::read_to_string(&path).expect("read spec");
    let chk = recant(&["check".as_ref(), "--zero-burn".as_ref(), path.as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{rel}: {}", chk.err);

    let part = emitted_with(s1, &path).unwrap_or_else(|| panic!("stage 1 refused {rel}"));
    let n = native(&part);
    let w = width(&part);
    let io = runs_with_io(&src).expect("run lines");
    assert!(!io.is_empty(), "{rel}: expected run lines");

    let path_str = path.to_str().expect("path");
    for IoRun { run, input, output } in io {
        let (start, words) = (csv(&run.start), csv(&input));
        let mut args = Vec::new();
        if !run.start.is_empty() {
            args.extend(["--store", start.as_str()]);
        }
        if !input.is_empty() {
            args.extend(["--input", words.as_str()]);
        }
        let code = Some(if matches!(run.want, Outcome::Ok(_)) {
            0
        } else {
            3
        });
        let expected = match output.as_slice() {
            [] => padded(&run.want, w).to_string(),
            out => format!("{} out {out:?}", padded(&run.want, w)),
        };
        let got = exec(n.bin.path(), &args);
        assert_eq!(got, (code, expected), "{rel}: {args:?}");

        let mut rust_args = vec!["run", path_str, "--fuel", "100000"];
        rust_args.extend(&args);
        let want = recant(&rust_args);
        assert_eq!(got.0 == Some(0), want.code == Exit::Ok, "{rel}: {want:?}");
        assert_eq!(got.1, want.out.trim_end(), "{rel}: {args:?}");

        let Outcome::Ok(end) = &run.want else {
            continue;
        };
        if run.horizon || !input.is_empty() || !output.is_empty() {
            continue;
        }
        let end_csv = csv(end);
        let back = exec(n.bin.path(), &["--backward", "--store", &end_csv]);
        let want_back = rust_run(path_str, &end_csv, true);
        assert_eq!(back, (Some(0), want_back), "{rel}: backward {end_csv}");
    }
}

fn check_horizon_run(s1: &Stage1, src: &str, init: &[u32]) {
    let f = Temp::with("ed2028_horizon.rc", src);
    let path = f.path().to_str().expect("path");
    let chk = recant(&["check", "--zero-burn", path]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let part = emitted_with(s1, f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    let w = width(&part);
    let n = native(&part);
    let mut store = init.to_vec();
    let store_csv = if init.is_empty() {
        String::new()
    } else {
        store.resize(w, 0);
        csv(&store)
    };
    let mut args = Vec::new();
    if !store_csv.is_empty() {
        args.extend(["--store", store_csv.as_str()]);
    }
    let got = exec(n.bin.path(), &args);
    let mut rust_args = vec!["run", path, "--fuel", "100000"];
    rust_args.extend(&args);
    let want = recant(&rust_args);
    assert_eq!(want.code, Exit::Ok, "{src}\n{}", want.err);
    assert_eq!(got, (Some(0), want.out.trim_end().to_owned()), "{src}");
}

#[test]
#[ignore = "tier2"]
fn tier2_ed2028_spatial_parity() {
    let _budget = recant_meter_budgets::budget!();
    let s1 = stage1(Main::Emit);
    ed2028_specs_match_rust_forward_backward_stops_and_zero_burn(s1);
    ed2028_all_scalar_types_and_wide_commits_match_rust(s1);
    ed2028_indexed_slice_and_recant_transfers_match_rust(s1);
    ed2028_shadowing_methods_generics_and_receipts_match_rust(s1);
    ed2028_large_balanced_loop_and_simd_match_rust(s1);
}

fn ed2028_specs_match_rust_forward_backward_stops_and_zero_burn(s1: &Stage1) {
    for rel in [
        "spec/lang/ed2028/pipeline_2stage.rc",
        "spec/lang/ed2028/fft_islands.rc",
        "spec/lang/ed2028/hetero_links.rc",
        "spec/lang/ed2028/commit_horizon.rc",
    ] {
        check_spec_file(s1, rel);
    }
}

fn ed2028_all_scalar_types_and_wide_commits_match_rust(s1: &Stage1) {
    let all_types = r#"edition "2028"
region A {
    b: bool
    u8v: u8
    i8v: i8
    u16v: u16
    i16v: i16
    u32v: u32
    i32v: i32
    u64v: u64
    i64v: i64
    q16v: q16
    q32v: q32
    fn emit() {
        send cb, b; send cu8, u8v; send ci8, i8v
        send cu16, u16v; send ci16, i16v; send cu32, u32v
        send ci32, i32v; send cu64, u64v; send ci64, i64v
        send cq16, q16v; send cq32, q32v
    }
}
region B {
    b: bool
    u8v: u8
    i8v: i8
    u16v: u16
    i16v: i16
    u32v: u32
    i32v: i32
    u64v: u64
    i64v: i64
    q16v: q16
    q32v: q32
    fn take() {
        recv cb, b; recv cu8, u8v; recv ci8, i8v
        recv cu16, u16v; recv ci16, i16v; recv cu32, u32v
        recv ci32, i32v; recv cu64, u64v; recv ci64, i64v
        recv cq16, q16v; recv cq32, q32v
    }
}
channel cb: Stream<bool, 1> from A to B
channel cu8: Stream<u8, 1> from A to B
channel ci8: Stream<i8, 1> from A to B
channel cu16: Stream<u16, 1> from A to B
channel ci16: Stream<i16, 1> from A to B
channel cu32: Stream<u32, 1> from A to B
channel ci32: Stream<i32, 1> from A to B
channel cu64: Stream<u64, 1> from A to B
channel ci64: Stream<i64, 1> from A to B
channel cq16: Stream<q16, 1> from A to B
channel cq32: Stream<q32, 1> from A to B
fn main() { cant A::emit(); cant B::take() }
"#;
    run_parity_with(
        s1,
        all_types,
        14,
        &[(
            &[
                1,
                200,
                250,
                50000,
                65500,
                0xdead_beef,
                0xffff_fffe,
                0x1122_3344,
                0x5566_7788,
                0x99aa_bbcc,
                0xddee_ff00,
                65536,
                0x0001_0000,
                0x0002_0000,
            ],
            &[],
        )],
    );

    let wide_commit = r#"edition "2028"
region Src {
    w: u64
    q: q32
    fn emit() { send cw, w; send cq, q }
}
region Sink {
    fn flush() needs [Horizon] { commit cw; commit cq }
}
channel cw: Stream<u64, 2> from Src to Sink
channel cq: Stream<q32, 2> from Src to Sink
fn main() needs [Horizon] { cant Src::emit(); cant Sink::flush() }
"#;
    check_horizon_run(
        s1,
        wide_commit,
        &[0x1122_3344, 0x5566_7788, 0x0001_0000, 0x0002_0000],
    );
}

fn ed2028_indexed_slice_and_recant_transfers_match_rust(s1: &Stage1) {
    let indexed = r#"edition "2028"
region A {
    xs: [u32; 3]
    fn put() {
        for i in 0..3 { send q, xs[i] }
    }
}
region B {
    ys: [u32; 3]
    fn take() {
        for i in 0..3 { recv q, ys[i] }
    }
}
channel q: Stream<u32, 4> from A to B
fn main() { cant A::put(); cant B::take() }
"#;
    run_parity_with(s1, indexed, 10, &[(&[], &[11, 22, 33, 0, 0, 0])]);

    let sliced = r#"edition "2028"
region A {
    x: [u32; 3]
    fn put() { cant pass(&mut x[1..3], &mut x[0..1]) }
    fn pass(a: &mut [u32], b: &mut [u32]) {
        b[0] += 1
        send q, a[0]
    }
}
region B { y: u32; fn take() { recv q, y } }
channel q: Stream<u32, 2> from A to B
fn main() { cant A::put(); cant B::take() }
"#;
    run_parity_with(s1, sliced, 5, &[(&[], &[10, 20, 30])]);

    let recanted = r#"edition "2028"
region A { x: u32; fn put() { send q, x } }
region B { y: u32; fn take() { recv q, y } }
channel q: Stream<u32, 2> from A to B
fn main() {
    cant A::put()
    cant B::take()
    recant B::take()
    recant A::put()
}
"#;
    run_parity_with(s1, recanted, 2, &[(&[77, 0], &[])]);
}

fn ed2028_shadowing_methods_generics_and_receipts_match_rust(s1: &Stage1) {
    let with_shadow = r#"edition "2028"
region A {
    x: u32
    out: u32
    fn put() {
        with { let x: u32 = 5; let n: u32 = x } do { out ^= x + n }
        send q, out
    }
}
region B { y: u32; fn take() { recv q, y } }
channel q: Stream<u32, 1> from A to B
fn main() { cant A::put(); cant B::take() }
"#;
    run_parity_with(s1, with_shadow, 1, &[(&[99, 0, 0], &[])]);

    let match_shadow = r#"edition "2028"
enum Value { One(u32), Pair { x: u32, z: u32 } }
channel q: Stream<u32, 4> from A to B
region A { x: u32; fn send_one() { send q, x } }
region B {
    v: Value
    y: u32
    fn take() {
        recv q, y
        match v {
            Value::One(x) => { y ^= x },
            Value::Pair { x, z } => { y ^= x + z }
        }
    }
}
fn main() { cant A::send_one(); cant B::take() }
"#;
    run_parity_with(s1, match_shadow, 4, &[(&[12, 0, 5, 0, 0], &[])]);

    let const_shadow = r#"edition "2028"
const k = 4
struct Boxed<const N: u32> { v: u32 }
impl<const N: u32> Boxed<N> {
    fn push(&mut self) { self.v += N; send q, self.v }
}
region A {
    N: u32
    k: u32
    s: Boxed<5>
    fn put() { cant s.push() }
}
region B {
    y: u32
    fn add<const N: u32>() { y += N + k }
    fn take() { recv q, y; cant add::<3>() }
}
channel q: Stream<u32, 1> from A to B
fn main() { cant A::put(); cant B::take() }
"#;
    run_parity_with(s1, const_shadow, 1, &[(&[100, 200, 1, 0], &[])]);

    let receipts = r#"edition "2028"
struct Runner { value: u32 }
r: Runner
impl Runner {
    fn flush() needs(Horizon) { cant B::flush() }
    fn step(&mut self) needs(Horizon) {
        self.value += 1
        cant A::put(self.value)
        cant Runner::flush()
    }
}
region A { fn put(x: u32) { send q, x } }
region B { fn flush() needs(Horizon) { commit q } }
channel q: Stream<u32, 1> from A to B
fn main() needs(Horizon) { cant r.step(); cant r.step(); cant r.step() }
"#;
    check_horizon_run(s1, receipts, &[]);
}

fn ed2028_large_balanced_loop_and_simd_match_rust(s1: &Stage1) {
    let big_loop = r#"edition "2028"
flag: u32
region A { x: u32; fn put() { x += 1; send q, x } }
region B { y: u32; fn take() { recv q, y; y -= 1 } }
channel q: Stream<u32, 1> from A to B
fn main() {
    if flag != 0 {
        for i in 0..1000000000 {
            cant A::put()
            cant B::take()
        }
    }
}
"#;
    run_parity_with(s1, big_loop, 1, &[(&[0, 11, 0], &[])]);

    let with_simd = r#"edition "2028"
v: simd<u32, 4>
region A {
    x: q16
    fn put() {
        v += splat(1)
        send q, x
    }
}
region B {
    y: q16
    fn take() { recv q, y }
}
channel q: Stream<q16, 2> from A to B
fn main() { cant A::put(); cant B::take() }
"#;
    run_parity_with(s1, with_simd, 6, &[(&[65536, 0], &[1, 2, 3, 4])]);
}

#[test]
fn editions_2026_and_2027_keep_contextual_keywords_backward_compatible() {
    let ed26 = r#"region channel Stream via send recv commit at
procedure send
  region += 1;
  channel += 2;
  Stream += 3;
  via += 4;
  recv += 5;
  commit += 6;
  at += 7

procedure main
  call send
"#;
    run_parity(ed26, 0, &[(&[1, 2, 3, 4, 5, 6, 7, 8], &[])]);

    let ed27 = r#"edition "2027"
region: u32
channel: u32
Stream: u32
via: u32
send: u32
recv: u32
commit: u32
at: u32
fn main() {
    region += 1
    channel += 2
    Stream += 3
    via += 4
    send += 5
    recv += 6
    commit += 7
    at += 8
}
"#;
    run_parity(ed27, 0, &[(&[10, 20, 30, 40, 50, 60, 70, 80], &[])]);
}

pub(crate) const GUARDED: &str = r#"edition "2028"
enum Value { One(u32), Pair { x: u32, z: u32 } }
struct S { x: u32 }
region A { x: u32; fn put() { send q, x } }
region B {
    s: S; v: Value; y: u32
    fn take() {
        recv q, y
        match v { Value::One(a) if s.x == 0 => { y ^= a }, _ => { skip } }
    }
}
channel q: Stream<u32, 1> from A to B
fn main() { cant A::put(); cant B::take() }
"#;

#[test]
fn enum_guards_and_record_conditions_round_trip() {
    run_parity(
        GUARDED,
        1,
        &[
            (&[3, 0, 0, 7], &[]),
            (&[3, 1, 0, 7], &[]),
            (&[3, 0, 1, 7, 8], &[]),
        ],
    );
    let record = r#"edition "2028"
enum Value { One(u32), Pair { x: u32, z: u32 } }
region A {
    v: Value; a: u32
    fn put() { if let Value::Pair { x, z } = v { a += x + z; send q, a } else { send q, a } }
}
region B { y: u32; fn take() { recv q, y } }
channel q: Stream<u32, 1> from A to B
fn main() { cant A::put(); cant B::take() }
"#;
    let chain = record.replace(
        "if let Value::Pair",
        "if let Value::One(n) = v { a += n; send q, a } else if let Value::Pair",
    );
    for src in [record, &chain] {
        run_parity(src, 1, &[(&[0, 4, 0, 9], &[]), (&[1, 4, 5, 9], &[])]);
    }
}

#[test]
fn stream_capacity_and_range_expressions_round_trip() {
    let simple = crate::selfhost_ed2028_neg::SIMPLE;
    for expr in ["(1 << 2)", "(8 >> 1)"] {
        let src = simple.replace("u32, 1>", &format!("u32, {expr}>"));
        run_parity(&src, 4, &[(&[9], &[])]);
    }
    let loops = simple
        .replace("u32, 1>", "u32, 3>")
        .replace("send q, x", "for i in (0 + 1)..4 { x += 1; send q, x }")
        .replace("recv q, y", "for i in 0..3 { recv q, y; y -= 1 }");
    run_parity(&loops, 3, &[(&[], &[])]);
    for expr in ["C", "cap()"] {
        let src = loops
            .replace(
                "region A",
                "const fn cap() -> u32 { 1 + 2 }\nconst C = cap()\nregion A",
            )
            .replace("u32, 3>", &format!("u32, {expr}>"))
            .replace("0..3", &format!("0..{expr}"));
        run_parity(&src, 3, &[(&[], &[])]);
    }
}

#[test]
fn valid_trait_default_and_contextual_at_round_trip() {
    let src = crate::selfhost_ed2028_neg::SIMPLE.replace(
        "region A",
        "struct Boxed { v: u32 }\nat: u32\ntrait T1 { fn good(&mut self); fn inc(&mut self) { self.v += 1 } }\nimpl T1 for Boxed { fn good(&mut self) { skip } }\nregion A",
    );
    run_parity(&src, 1, &[(&[0, 6], &[])]);
}
