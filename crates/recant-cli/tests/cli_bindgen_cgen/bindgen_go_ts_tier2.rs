#[cfg(feature = "opt-in")]
use crate::bindgen_native::native;
#[cfg(feature = "opt-in")]
use crate::bindgen_vectors::{COMMITTED, Dir, Lane, bindgen_ok, mir_module, mir_run};
#[cfg(feature = "opt-in")]
use crate::support::{Temp, examples_dir};
#[cfg(feature = "opt-in")]
use recant_ast::runs::{Outcome, runs};
#[cfg(feature = "opt-in")]
use std::path::Path;
#[cfg(feature = "opt-in")]
use std::process::Command;

#[cfg(feature = "opt-in")]
#[path = "bindgen_go_ts_cases.rs"]
mod cases;

#[cfg(feature = "opt-in")]
pub(super) struct GoSuite {
    pub(super) root: Dir,
    next: usize,
}

#[cfg(feature = "opt-in")]
impl GoSuite {
    fn new() -> Self {
        let root = Dir::new("go-tier2-module");
        root.write("go.mod", "module host.test\n\ngo 1.20\n");
        Self { root, next: 0 }
    }

    pub(super) fn add(&mut self, generated: &str, body: &str) {
        assert!(!generated.lines().any(|l| l.starts_with("import ")));
        assert!(!generated.contains("const fn"));
        let dir = format!("case{}", self.next);
        self.next += 1;
        self.root.write(&format!("{dir}/kernel.go"), generated);
        let test = format!(
            "package recant\nimport (\"testing\"; \"reflect\")\nfunc set(p any, bits uint64) {{\n\
             v := reflect.ValueOf(p).Elem()\nswitch v.Kind() {{\n\
             case reflect.Bool: v.SetBool(bits != 0)\n\
             case reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:\n\
             v.SetInt(int64(bits))\ndefault: v.SetUint(bits)\n}}\n}}\n\
             func word(x any) uint64 {{\nv := reflect.ValueOf(x)\nswitch v.Kind() {{\n\
             case reflect.Bool: if v.Bool() {{ return 1 }}; return 0\n\
             case reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64:\n\
             return uint64(v.Int())\ndefault: return v.Uint()\n}}\n}}\n\
             func TestKernel(t *testing.T) {{\n\
             check := func(ok bool) {{ t.Helper(); if !ok {{ t.Fatal(\"mismatch\") }} }}\n\
             {body}\n}}\n"
        );
        self.root.write(&format!("{dir}/kernel_test.go"), &test);
    }

    pub(super) fn source(&mut self, src: &str, body: &str) {
        let file = Temp::with("go-tier2-source.rc", src);
        self.add(&bindgen_ok(file.path(), "go", "recant", &[]), body);
    }

    fn verify(&self) {
        let go = if Command::new("go")
            .arg("version")
            .output()
            .is_ok_and(|o| o.status.success())
        {
            "go"
        } else {
            "/usr/local/go/bin/go"
        };
        native(
            Command::new(go)
                .args(["test", "./..."])
                .current_dir(self.root.path())
                .env("GOCACHE", crate::support::go_cache())
                .env("GOPATH", self.root.path().join("gopath"))
                .env("GOTMPDIR", self.root.path())
                .env("GOFLAGS", "")
                .env("GOWORK", "off")
                .env("GOTOOLCHAIN", "local"),
        );
    }
}

#[cfg(feature = "opt-in")]
fn go_path(raw: &str) -> String {
    raw.split('.')
        .map(|p| {
            if let Some(rest) = p.strip_prefix("recant_slots") {
                format!("RecantSlots{rest}")
            } else {
                let mut name = p.to_string();
                name[..1].make_ascii_uppercase();
                name
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

#[cfg(feature = "opt-in")]
fn assign(paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = "{ var s State\n".to_string();
    for (i, lane) in paths.iter().enumerate() {
        let Some(lane) = lane else { continue };
        if lane.low {
            continue;
        }
        let value = if lane.high.is_some() {
            words[i - 1] as u64 | ((words[i] as u64) << 32)
        } else {
            words[i] as u64
        };
        body += &format!("set(&s.{}, {value})\n", go_path(&lane.path));
    }
    body + "before := s\n"
}

#[cfg(feature = "opt-in")]
fn compare(paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let shift = if lane.high.is_some() { 32 } else { 0 };
        body += &format!(
            "check(uint32(word(s.{}) >> {shift}) == {want})\n",
            go_path(&lane.path)
        );
    }
    body
}

#[cfg(feature = "opt-in")]
fn case(
    checked: &recant_mir::wf::Checked<'_>,
    paths: &[Option<Lane>],
    start: &[u32],
    fuel: u32,
    budget: u32,
    want: Option<&Outcome>,
) -> String {
    let expected = mir_run(checked, start, false, fuel, budget);
    if let Some(w) = want {
        assert_eq!(&expected, w);
    }
    let mut body = assign(paths, start);
    body += "check(testing.AllocsPerRun(5, func() { copy := before; Forward(&copy) }) == 0)\n";
    match expected {
        Outcome::Ok(end) => {
            body += "check(Forward(&s).Ok())\n";
            body += &compare(paths, &end);
            body += "check(testing.AllocsPerRun(5, func() { copy := s; Backward(&copy) }) == 0)\n";
            match mir_run(checked, &end, true, fuel, budget) {
                Outcome::Ok(restored) => {
                    assert_eq!(restored, start);
                    body += "check(Backward(&s).Ok()); check(s == before)\n";
                    body += &compare(paths, start);
                }
                Outcome::Stop(stop) => {
                    body += &format!(
                        "before = s; check(Backward(&s) == Stop{stop}); check(s == before)\n"
                    );
                }
            }
        }
        Outcome::Stop(stop) => {
            body += &format!("check(Forward(&s) == Stop{stop}); check(s == before)\n");
            if let Outcome::Stop(stop) = mir_run(checked, start, true, fuel, budget) {
                body += &format!("check(Backward(&s) == Stop{stop}); check(s == before)\n");
            }
        }
    }
    body + "}\n"
}

#[cfg(feature = "opt-in")]
fn add_committed_file(suite: &mut GoSuite, file: &Path, forbidden: &[&str]) {
    let src = std::fs::read_to_string(file).unwrap();
    let (module, paths) = mir_module(file);
    let checked = recant_mir::wf::check(&module).unwrap();
    let mut body = String::new();
    for run in runs(&src).unwrap() {
        body += &case(
            &checked,
            &paths,
            &run.start,
            run.fuel,
            run.budget,
            Some(&run.want),
        );
    }
    assert!(!body.is_empty());
    let generated = bindgen_ok(file, "go", "recant", &[]);
    for item in forbidden {
        assert!(!generated.contains(item));
    }
    suite.add(&generated, &body);
}

#[cfg(feature = "opt-in")]
fn add_arithmetic_and_wide(suite: &mut GoSuite) {
    for (ty, ops) in [("u32", ["/", "%"]), ("i32", ["/$", "%$"])] {
        for op in ops {
            let src = format!(
                "edition \"2027\"\na: {ty}\nb: {ty}\nout: {ty}\n\
                 fn main() {{ out += 1; out += a {op} b; out += 2 }}"
            );
            let file = Temp::with("go-t2-div.rc", &src);
            let (module, paths) = mir_module(file.path());
            let checked = recant_mir::wf::check(&module).unwrap();
            let mut body = String::new();
            for (a, b) in [
                (0xffff_fff9, 2),
                (7, 0xffff_fffe),
                (0xffff_fff9, 0xffff_fffe),
                (0x8000_0000, 1),
                (0x8000_0000, 0xffff_ffff),
                (7, 0),
            ] {
                body += &case(&checked, &paths, &[a, b, 9], 200_000, 200_000, None);
            }
            suite.add(&bindgen_ok(file.path(), "go", "recant", &[]), &body);
        }
    }
    for ty in ["i32", "i64"] {
        let unsigned = if ty == "i64" { "u64" } else { "u32" };
        let division = if ty == "i32" {
            "quotient += a /$ b; remainder += a %$ b;"
        } else {
            "quotient += a + b; remainder -= a - b;"
        };
        let src = format!(
            "edition \"2027\"\na: {ty}\nb: {ty}\ncount: {unsigned}\nquotient: {ty}\n\
             remainder: {ty}\nleft: {ty}\nright: {unsigned}\nsigned_right: {ty}\n\
             wrapping: {ty}\nrotated: {ty}\n\
             fn main() {{ {division} left ^= a << count; right ^= (a as {unsigned}) >> count; \
             signed_right ^= a >>$ count; wrapping += a * b + (0 - b); rotated rotl= count }}"
        );
        let file = Temp::with("go-t2-arith.rc", &src);
        let (module, paths) = mir_module(file.path());
        let checked = recant_mir::wf::check(&module).unwrap();
        let min = if ty == "i64" {
            i64::MIN
        } else {
            i32::MIN as i64
        };
        let mut body = String::new();
        for (a, b, count) in [
            (-7, 2, 0),
            (7, -2, 1),
            (-7, -2, 31),
            (min, 1, 32),
            (min, 2, 33),
            (-1, 2, 63),
            (-1, 2, 64),
            (-1, 2, 65),
            (-1, 2, -1),
            (7, 0, 0),
            (min, -1, 0),
        ] {
            let mut start: Vec<u32> = [a, b, count, 0, 0, 0, 0, 0, 0, -1]
                .into_iter()
                .flat_map(|v| {
                    if ty == "i64" {
                        vec![v as u32, ((v as u64) >> 32) as u32]
                    } else {
                        vec![v as u32]
                    }
                })
                .collect();
            start.resize(module.vars.len(), 0);
            body += &case(&checked, &paths, &start, 200_000, 200_000, None);
        }
        suite.add(&bindgen_ok(file.path(), "go", "recant", &[]), &body);
    }
    let wide = "edition \"2027\"\na: u64\nb: u64\ncount: u64\nsum: u64\ndifference: u64\n\
                product: u64\nleft: u64\nright: u64\n\
                fn main() { sum += a + b; difference -= a - b; product ^= a * b; \
                left ^= a << count; right ^= a >> count }";
    let file = Temp::with("go-t2-wide.rc", wide);
    let (module, paths) = mir_module(file.path());
    let checked = recant_mir::wf::check(&module).unwrap();
    let mut body = String::new();
    for count in [0, 1, 31, 32, 63, 64, 65, 0x1_0000_0001] {
        let mut start: Vec<u32> = [u64::MAX, 2, count, 0, 0, 0, 0, 0]
            .into_iter()
            .flat_map(|v| [v as u32, (v >> 32) as u32])
            .collect();
        start.resize(module.vars.len(), 0);
        body += &case(&checked, &paths, &start, 200_000, 200_000, None);
    }
    suite.add(&bindgen_ok(file.path(), "go", "recant", &[]), &body);
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic Tier 2 workload sweep"]
fn bindgen_go_and_ts_hosts() {
    let mut suite = GoSuite::new();
    for relative in COMMITTED {
        add_committed_file(&mut suite, &examples_dir().join(relative), &[]);
    }
    add_arithmetic_and_wide(&mut suite);
    cases::add_types_stops_and_packages(&mut suite);
    for name in [
        "const_fn_while_control",
        "const_fn_arrays_match",
        "sort_showcase",
    ] {
        add_committed_file(
            &mut suite,
            &examples_dir().join(format!("../ed2027/{name}.rc")),
            &[
                "fib_table",
                "invert_perm",
                "matmul2",
                "classify",
                "PERM",
                "FIB",
                "INPUT",
                "SIGNED",
                "VALUES",
            ],
        );
    }
    cases::add_consts_and_tsc(&mut suite);
    suite.verify();
}
