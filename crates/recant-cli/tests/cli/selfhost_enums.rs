use crate::cgen::{padded, width};
use crate::selfhost::{Main, root, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, csv, recant};
use recant_ast::runs::{IoRun, Outcome, runs_with_io};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";

fn mir_nvars(path: &std::path::Path) -> usize {
    let r = recant(&["mir".as_ref(), path.as_os_str()]);
    assert_eq!(r.code, Exit::Ok, "{}", r.err);
    let first = r.out.lines().next().expect("vars line");
    assert!(first.starts_with("vars "), "{first}");
    first.split_whitespace().count() - 1
}

fn c_nvars(c: &str) -> usize {
    let line = c
        .lines()
        .find(|l| l.starts_with("#define RC_NVARS "))
        .expect("RC_NVARS");
    line.strip_prefix("#define RC_NVARS ((size_t)")
        .expect("RC_NVARS format")
        .strip_suffix(')')
        .expect("RC_NVARS end")
        .parse()
        .expect("nvars usize")
}

fn check_ok(src: &str, stores: &[&[u32]]) {
    let f = Temp::with("enums_ok.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let want_nvars = mir_nvars(f.path());
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    assert_eq!(
        c_nvars(&part),
        want_nvars,
        "RC_NVARS mismatch:\n{src}\n{part}"
    );
    let n = native(&part);
    let w = width(&part);
    let path = f.path().to_str().expect("path");
    for ws in stores {
        let mut s = ws.to_vec();
        s.resize(w, 0);
        let c = csv(&s);
        let r = recant(&[
            "run", path, "--fuel", "2000", "--budget", "2000", "--store", &c,
        ]);
        let want = r.out.trim_end().to_owned();
        let (code, got) = exec(n.bin.path(), &["--store", &c]);
        assert_eq!(
            (code == Some(0), got.clone()),
            (r.code == Exit::Ok, want),
            "{src}\nstore={c}"
        );
        if code == Some(0) {
            let end = got.replace("] m [", ",").replace(['[', ']', ' '], "");
            let back = recant(&[
                "run",
                path,
                "--backward",
                "--fuel",
                "2000",
                "--budget",
                "2000",
                "--store",
                &end,
            ]);
            assert_eq!(
                exec(n.bin.path(), &["--backward", "--store", &end]),
                (Some(0), back.out.trim_end().to_owned()),
                "{src}\nback={end}"
            );
        }
    }
}

fn assert_refused_cleanly(path: &std::path::Path, src: &str) {
    let o = run(stage1(Main::Emit), path);
    assert_ne!(o.status.code(), Some(0), "stage 1 accepted:\n{src}");
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        out.starts_with("refused "),
        "missing refused line for:\n{src}\nstdout={out:?}\nstderr={:?}",
        String::from_utf8_lossy(&o.stderr)
    );
}

fn check_refuse_both(src: &str, code: &str) {
    let f = Temp::with("enums_bad.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Diagnostics, "{src}\n{}", chk.err);
    assert!(
        chk.err.contains(code),
        "expected {code} in:\n{}\nsrc:\n{src}",
        chk.err
    );
    assert_refused_cleanly(f.path(), src);
}

fn check_fail_closed(src: &str) {
    let f = Temp::with("enums_defer.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    assert_refused_cleanly(f.path(), src);
}

#[test]
fn stage1_compiles_pipeline_spec_unmodified() {
    let file = root().join("spec/lang/ed2027/pipeline.rc");
    let src = std::fs::read_to_string(&file).expect("read pipeline.rc");
    let io = runs_with_io(&src).expect("runs");
    assert_eq!(io.len(), 3);
    let want_nvars = mir_nvars(&file);
    let part = emitted(&file).expect("stage 1 emits pipeline.rc");
    assert_eq!(c_nvars(&part), want_nvars);
    let n = native(&part);
    let w = width(&part);
    for IoRun { run, input, output } in io {
        let s = csv(&run.start);
        let mut args = vec!["--store", s.as_str()];
        let inp = csv(&input);
        if !input.is_empty() {
            args.push("--input");
            args.push(inp.as_str());
        }
        let (code, got) = exec(n.bin.path(), &args);
        let want_out = padded(&run.want, w);
        let want = match output.as_slice() {
            [] => want_out.to_string(),
            out => format!("{want_out} out {out:?}"),
        };
        assert_eq!(
            (code == Some(0), got),
            (matches!(run.want, Outcome::Ok(_)), want)
        );
    }
}

#[test]
fn stage1_compiles_ed26_and_ed27_enums_and_payload_match() {
    let cases: &[(&str, &[&[u32]])] = &[
        (
            "enum State { Idle, Value(u64), Pair { u32 a, u32 b } }\n\
             enum State state\n\
             u64 total\n\
             procedure main\n\
               match state {\n\
                 State::Idle => { total += 5 },\n\
                 State::Value(v) => { v += 1; total += v },\n\
                 State::Pair { a, b } => { a += 1; b ^= 2 }\n\
               }\n",
            &[
                &[0, 0, 0, 0, 0],
                &[1, 4294967295, 1, 0, 0],
                &[2, 5, 7, 0, 0],
                &[3, 0, 0, 0, 0],
            ],
        ),
        (
            &format!(
                "{E}enum Wide {{ A(u64), B {{ x: i16, y: u8 }}, C, }}\n\
                 s: Wide\n\
                 out: u64\n\
                 fn main() {{\n\
                   match s {{\n\
                     Wide::A(v) => {{ v += 3; out += v }},\n\
                     Wide::B {{ x, y }} => {{ x += 1; y ^= 2 }},\n\
                     Wide::C => {{}},\n\
                   }}\n\
                 }}\n"
            ),
            &[
                &[0, 4294967295, 0, 0, 0],
                &[1, 10, 5, 0, 0],
                &[2, 0, 0, 0, 0],
                &[3, 0, 0, 0, 0],
            ],
        ),
        (
            &format!(
                "{E}enum Mode {{ Idle, Pair(u32, u8), Rec {{ a: u32, b: i8, }} }}\n\
                 type M = Mode\n\
                 mode: M\n\
                 acc: u32\n\
                 fn step(v: &mut M, out: &mut u32) {{\n\
                   match v {{\n\
                     M::Idle => {{ out += 1 }},\n\
                     M::Pair(a, _) => {{ a += 2; out += a }},\n\
                     M::Rec {{ a, b }} => {{ a += 3; b += 1; out += a }},\n\
                   }}\n\
                 }}\n\
                 fn main() {{\n\
                   cant step(&mut mode, &mut acc)\n\
                 }}\n"
            ),
            &[&[0, 0, 0, 0], &[1, 9, 7, 0], &[2, 4, 2, 0], &[5, 0, 0, 0]],
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B(u32), C }}\n\
                 e: E\n\
                 out: u32\n\
                 fn main() {{\n\
                   match e {{\n\
                     E::A(x) => {{ out += x }},\n\
                     _ => {{ out += 9 }},\n\
                   }}\n\
                 }}\n"
            ),
            &[&[0, 7, 0], &[1, 3, 0], &[2, 0, 0], &[9, 0, 0]],
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B }}\n\
                 e: E\n\
                 out: u32\n\
                 fn main() {{\n\
                   match e {{\n\
                     _ => {{ out += e.tag + 1 }},\n\
                   }}\n\
                 }}\n"
            ),
            &[&[0, 0, 0], &[1, 0, 0], &[7, 0, 0]],
        ),
        (
            &format!(
                "{E}enum A {{ X(u32), Y }}\n\
                 enum B {{ P(u32), Q }}\n\
                 a: A\n\
                 b: B\n\
                 out: u32\n\
                 fn main() {{\n\
                   match a {{\n\
                     A::X(n) => {{\n\
                       match b {{\n\
                         B::P(k) => {{ out += n + k }},\n\
                         B::Q => {{ out += n }},\n\
                       }}\n\
                     }},\n\
                     A::Y => {{ out += 1 }},\n\
                   }}\n\
                 }}\n"
            ),
            &[&[0, 4, 0, 6, 0], &[0, 4, 1, 0, 0], &[1, 0, 0, 5, 0]],
        ),
        (
            &format!(
                "{E}enum S {{ A(u32), B {{ x: secret u32 }} }}\n\
                 s: S\n\
                 sec: secret u32\n\
                 fn main() {{\n\
                   match s {{\n\
                     S::A(v) => {{ sec += v }},\n\
                     S::B {{ x }} => {{ sec += x }},\n\
                   }}\n\
                 }}\n"
            ),
            &[&[0, 5, 0], &[1, 8, 0]],
        ),
        (
            &format!(
                "{E}enum C {{ One, Two }}\n\
                 c: C\n\
                 out: u32\n\
                 fn read_c(v: &C, o: &mut u32) {{\n\
                   o += v.tag\n\
                 }}\n\
                 fn main() {{\n\
                   cant read_c(&c, &mut out)\n\
                 }}\n"
            ),
            &[&[0, 0], &[1, 0]],
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B(u32) }}\n\
                 e: E\n\
                 out: u32\n\
                 fn main() {{\n\
                   match e {{\n\
                     E::A(v) => {{ out += v }},\n\
                     E::B(v) => {{ out ^= v }},\n\
                   }}\n\
                 }}\n"
            ),
            &[&[0, 5, 0], &[1, 6, 0]],
        ),
        (
            "enum E { A, B, }\n\
             enum E e\n\
             u32 out\n\
             procedure main\n\
               match e {\n\
                 E::A => { out += 1 },\n\
                 E::B => { out += 2 },\n\
               }\n",
            &[&[0, 0], &[1, 0]],
        ),
        (
            "enum E { A(u32) }\n\
             enum E e\n\
             u32 out\n\
             procedure main\n\
               match e { E::A(_) => { out += 1 } }\n",
            &[&[0, 5, 0]],
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B }}\n\
                 e: E\n\
                 f: u32\n\
                 o: u32\n\
                 fn main() {{\n\
                   if f == 0 {{\n\
                     match e {{\n\
                       E::A(x) => {{ o += x }},\n\
                       E::B => {{}},\n\
                     }}\n\
                   }} else {{\n\
                     o += 9\n\
                   }}\n\
                   for i in 0..2 {{\n\
                     with {{ let k: u32 = 1 }} {{\n\
                       match e {{\n\
                         E::A(x) => {{ o += k }},\n\
                         E::B => {{}},\n\
                       }}\n\
                     }}\n\
                   }}\n\
                 }}\n"
            ),
            &[&[0, 4, 0, 0], &[0, 4, 1, 0], &[1, 0, 0, 0]],
        ),
        (
            &format!(
                "{E}enum E {{ A(bool, u8, i8), B(u16, i16), C(i32, i64) }}\n\
                 e: E\n\
                 o: i64\n\
                 fn main() {{\n\
                   match e {{\n\
                     E::A(b, u, i) => {{ u += 1; i += 1 }},\n\
                     E::B(u, i) => {{ u += 1; i += 1 }},\n\
                     E::C(x, y) => {{ o += y }},\n\
                   }}\n\
                 }}\n"
            ),
            &[
                &[0, 1, 2, 3, 0, 0],
                &[1, 5, 6, 0, 0, 0],
                &[2, 0, 7, 0, 0, 0],
            ],
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B(u64) }}\n\
                 e: E\n\
                 o: u64\n\
                 fn main() {{\n\
                   match e {{\n\
                     E::A(x) => {{ o += x as u64 }},\n\
                     E::B(x) => {{ o += x }},\n\
                   }}\n\
                 }}\n"
            ),
            &[&[0, 5, 0, 0, 0], &[1, 3, 1, 0, 0]],
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B }}\n\
                 e: E\n\
                 o: u32\n\
                 fn f(v: &E, k: &mut u32) {{\n\
                   match v {{\n\
                     E::A(x) => {{ k += x }},\n\
                     E::B => {{}},\n\
                   }}\n\
                 }}\n\
                 fn main() {{\n\
                   cant f(&e, &mut o)\n\
                 }}\n"
            ),
            &[&[0, 7, 0], &[1, 0, 0]],
        ),
        (
            &format!(
                "{E}enum E {{ A(u64), B {{ a: u32, b: secret u32 }} }}\n\
                 e: E\n\
                 out: secret u64\n\
                 fn main() {{\n\
                   match e {{\n\
                     E::A(v) => {{ out += v }},\n\
                     E::B {{ a, b }} => {{ out += a as u64; out += b as u64 }},\n\
                   }}\n\
                 }}\n"
            ),
            &[&[0, 1, 2, 0, 0], &[1, 3, 4, 0, 0]],
        ),
    ];
    for (src, stores) in cases {
        check_ok(src, stores);
    }
}

#[test]
fn stage1_matches_recant_check_on_enum_and_match_errors() {
    let cases: &[(&str, &str)] = &[
        (&format!("{E}enum E {{}}\nfn main() {{}}\n"), "R-WF-029"),
        (
            &format!("{E}enum E {{ A, A }}\nfn main() {{}}\n"),
            "R-WF-001",
        ),
        (
            &format!("{E}enum E {{ A {{ x: u32, x: u32 }} }}\nfn main() {{}}\n"),
            "R-WF-001",
        ),
        (
            &format!("{E}enum E {{ A }}\nenum E {{ B }}\nfn main() {{}}\n"),
            "R-WF-001",
        ),
        (
            &format!("{E}type E = u32;\nenum E {{ A }}\nfn main() {{}}\n"),
            "R-WF-001",
        ),
        (
            &format!("{E}enum E {{ A }}\ne: E\nfn main() {{ match e {{}} }}\n"),
            "R-WF-030",
        ),
        (
            &format!("{E}enum E {{ A, B }}\ne: E\nfn main() {{ match e {{ E::A => {{}} }} }}\n"),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A, B }}\ne: E\nfn main() {{ match e {{ E::A => {{}}, E::A => {{}}, E::B => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A, B }}\ne: E\nfn main() {{ match e {{ _ => {{}}, E::A => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A }}\nenum F {{ A }}\ne: E\nfn main() {{ match e {{ F::A => {{}} }} }}\n"
            ),
            "R-WF-019",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\ne: E\nfn main() {{ match e {{ E::A => {{}} }} }}\n"),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32) }}\ne: E\nfn main() {{ match e {{ E::A(x, y) => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A {{ x: u32, y: u32 }} }}\ne: E\nfn main() {{ match e {{ E::A {{ x, x }} => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A {{ x: u32 }} }}\ne: E\nfn main() {{ match e {{ E::A {{ z }} => {{}} }} }}\n"
            ),
            "R-WF-030",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32) }}\ne: E\nx: u32\nfn main() {{ match e {{ E::A(x) => {{}} }} }}\n"
            ),
            "R-WF-007",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32) }}\ne: E\nout: u32\nfn main() {{ match e {{ E::A(v) => {{ with {{ let v: u32 = 0 }} {{ out += 1 }} }} }} }}\n"
            ),
            "R-WF-007",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32) }}\ne: E\nfn f(v: &E) {{ match v {{ E::A(x) => {{ x += 1 }} }} }}\nfn main() {{ cant f(&e) }}\n"
            ),
            "R-CHG-009",
        ),
        (
            &format!(
                "{E}enum E {{ A, B }}\nsecret e: E\nout: u32\nfn main() {{ match e {{ E::A => {{ out += 1 }}, E::B => {{}} }} }}\n"
            ),
            "R-SEC-001",
        ),
        (
            &format!(
                "{E}enum E {{ A, B }}\nsecret e: E\nout: u32\nfn main() {{ match e {{ _ => {{ out += 1 }} }} }}\n"
            ),
            "R-SEC-001",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B(secret u32) }}\ne: E\nout: u32\nfn main() {{ match e {{ E::A(x) => {{ out += x }}, E::B(y) => {{}} }} }}\n"
            ),
            "R-SYN-001",
        ),
        (
            &format!(
                "{E}enum E {{ A(u32), B {{ y: secret u32 }} }}\ne: E\nout: u32\nfn main() {{ match e {{ E::A(x) => {{ out += x }}, E::B {{ y }} => {{}} }} }}\n"
            ),
            "R-SEC-004",
        ),
        (
            &format!(
                "{E}enum E {{ A(u64), B {{ a: u32, b: secret u32 }} }}\ne: E\nout: u64\nfn main() {{ match e {{ E::A(x) => {{ out += x }}, E::B {{ a, b }} => {{}} }} }}\n"
            ),
            "R-SEC-004",
        ),
        (
            &format!("{E}enum E {{ A {{ secret x: u32 }} }}\nfn main() {{}}\n"),
            "R-SYN-001",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\ne: E\nout: u32\nfn main() {{ out += e.p0 }}\n"),
            "R-WF-019",
        ),
        (
            &format!(
                "{E}enum E {{ A }}\ne: E\nfn main() {{ match e {{ _ => {{ e.tag += 1 }} }} }}\n"
            ),
            "R-WF-026",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\ne: E\nfn main() {{ match e {{ 0 => {{}} }} }}\n"),
            "R-WF-030",
        ),
        (
            &format!("{E}enum E {{ A }}\nfn main() {{ for E in 0..1 {{}} }}\n"),
            "R-WF-007",
        ),
        (
            "enum E { A(u32, u32) }\nenum E e\nprocedure main\n  match e { E::A(_, _) => { skip } }\n",
            "R-WF-007",
        ),
        (
            &format!(
                "{E}enum E {{ {} }}\nfn main() {{}}\n",
                (0..257)
                    .map(|i| format!("V{i}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            "R-WF-029",
        ),
        (
            &format!(
                "{E}enum E {{ A({}) }}\ne: E\nfn main() {{}}\n",
                vec!["u32"; 1024].join(", ")
            ),
            "R-SYN-002",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\nstruct E s\nfn main() {{}}\n"),
            "R-WF-018",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\nx: struct E\nfn main() {{}}\n"),
            "R-WF-018",
        ),
        (
            &format!("{E}enum E {{ A(u32) }}\nfn f(v: struct E) {{}}\nfn main() {{}}\n"),
            "R-WF-018",
        ),
        (
            &format!(
                "{E}enum E {{ A, B(u32) }}\ns: E\n#[budget(control <= 1)]\nfn main() {{ match s {{ E::A => {{}}, E::B(v) => {{ v += 1 }} }} }}\n"
            ),
            "R-NRG-003",
        ),
        (
            &format!(
                "{E}enum E {{ A, B(u32) }}\ns: E\n#[budget(control <= 2)]\nfn main() {{ match s {{ E::A => {{}}, E::B(v) => {{ v += 1 }} }} }}\n"
            ),
            "R-NRG-003",
        ),
    ];
    for (src, code) in cases {
        if *code == "R-SYN-001" {
            let f = Temp::with("enums_syn.rc", src);
            let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
            assert_eq!(chk.code, Exit::Diagnostics, "{src}\n{}", chk.err);
            assert_refused_cleanly(f.path(), src);
        } else {
            check_refuse_both(src, code);
        }
    }
}

#[test]
fn stage1_fails_closed_on_deferred_enum_forms() {
    let cases = [
        format!("{E}struct P {{ x: u32 }}\nenum E {{ A(P) }}\nfn main() {{}}\n"),
        format!("{E}enum E {{ A, B }}\nstruct S {{ e: E }}\nfn main() {{}}\n"),
        format!("{E}enum E {{ A, B }}\ne: E\nfn main() {{ match e {{ E::A | E::B => {{}} }} }}\n"),
        format!(
            "{E}enum E {{ A(u32), B }}\ne: E\nfn main() {{ match e {{ E::A(x) if x == 0 => {{}}, _ => {{}} }} }}\n"
        ),
        format!(
            "{E}enum E {{ A {{ x: u32, y: u32 }} }}\ne: E\nfn main() {{ match e {{ E::A {{ x, .. }} => {{}} }} }}\n"
        ),
        format!(
            "{E}enum E {{ A(u32) }}\ne: E\nout: u32\nfn main() {{ if let E::A(x) = e {{ out += x }} }}\n"
        ),
        format!(
            "{E}enum E<const N: u32> {{ A, B }}\nimpl<const N: u32> E<N> {{ fn f(v: &E<N>) {{}} }}\nfn main() {{}}\n"
        ),
        format!("{E}enum E {{ A, B }}\no: u32\nfn main() {{ o += E::A }}\n"),
        format!(
            "{E}enum E {{ A, B(u32) }}\ns: E\n#[budget(control <= 10)]\nfn main() {{ match s {{ E::A => {{}}, E::B(v) => {{ v += 1 }} }} }}\n"
        ),
        format!(
            "{E}enum E {{ A, B(u32) }}\ns: E\nfn g() {{ match s {{ E::A => {{}}, E::B(v) => {{ v += 1 }} }} }}\n#[budget(control <= 20)]\nfn main() {{ call g() }}\n"
        ),
    ];
    for src in &cases {
        check_fail_closed(src);
    }
    let vars256 = format!(
        "{E}enum E {{ {} }}\ne: E\nfn main() {{ match e {{ _ => {{}} }} }}\n",
        (0..256)
            .map(|i| format!("V{i}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let f256 = Temp::with("enums_256.rc", &vars256);
    assert!(emitted(f256.path()).is_some());
    let w1023 = format!(
        "{E}enum E {{ A({}) }}\ne: E\nfn main() {{}}\n",
        vec!["u32"; 1023].join(", ")
    );
    let f1023 = Temp::with("enums_1023.rc", &w1023);
    assert!(emitted(f1023.path()).is_some());
}
