use crate::bindgen_native::native;
use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::Command;

#[path = "bindgen_go_vectors.rs"]
mod vectors;

struct Suite {
    root: Temp,
    next: usize,
}

impl Suite {
    fn new() -> Self {
        let root = Temp::new("go-module");
        std::fs::create_dir(root.path()).unwrap();
        std::fs::write(root.path().join("go.mod"), "module host.test\n\ngo 1.20\n").unwrap();
        Self { root, next: 0 }
    }

    fn add(&mut self, generated: &str, body: &str) {
        assert!(!generated.lines().any(|l| l.starts_with("import ")));
        assert!(!generated.contains("const fn"));
        let dir = self.root.path().join(format!("case{}", self.next));
        self.next += 1;
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("kernel.go"), generated).unwrap();
        let test = format!(
            "package recant\nimport (\"testing\"; \"reflect\")\nfunc set(p any, bits uint64) {{\nv := reflect.ValueOf(p).Elem()\nswitch v.Kind() {{\ncase reflect.Bool: v.SetBool(bits != 0)\ncase reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64: v.SetInt(int64(bits))\ndefault: v.SetUint(bits)\n}}\n}}\nfunc word(x any) uint64 {{\nv := reflect.ValueOf(x)\nswitch v.Kind() {{\ncase reflect.Bool: if v.Bool() {{ return 1 }}; return 0\ncase reflect.Int8, reflect.Int16, reflect.Int32, reflect.Int64: return uint64(v.Int())\ndefault: return v.Uint()\n}}\n}}\nfunc TestKernel(t *testing.T) {{\ncheck := func(ok bool) {{ t.Helper(); if !ok {{ t.Fatal(\"host result mismatch\") }} }}\n{body}\n}}\n"
        );
        std::fs::write(dir.join("kernel_test.go"), test).unwrap();
    }

    fn source(&mut self, src: &str, body: &str) {
        let file = Temp::with("go-source.rc", src);
        self.add(&bindings(file.path(), "recant"), body);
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
        for args in [
            vec!["build", "./..."],
            vec!["vet", "./..."],
            vec!["test", "-race", "./..."],
        ] {
            native(
                Command::new(go)
                    .args(args)
                    .current_dir(self.root.path())
                    .env("GOCACHE", self.root.path().join("cache"))
                    .env("GOPATH", self.root.path().join("gopath"))
                    .env("GOTMPDIR", self.root.path())
                    .env("GOFLAGS", "")
                    .env("GOWORK", "off")
                    .env("GOTOOLCHAIN", "local"),
            );
        }
    }
}

impl Drop for Suite {
    fn drop(&mut self) {
        std::fs::remove_dir_all(self.root.path()).unwrap();
    }
}

fn bindings(file: &Path, package: &str) -> String {
    let result = recant(&[
        "bindgen",
        file.to_str().unwrap(),
        "--lang",
        "go",
        "--name",
        package,
    ]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    result.out
}

#[test]
fn bindgen_go_real_compiler_and_engines() {
    let mut suite = Suite::new();
    vectors::committed(&mut suite);
    vectors::arithmetic(&mut suite);
    vectors::wide(&mut suite);
    native_types(&mut suite);
    stops(&mut suite);
    showcases(&mut suite);
    packages(&suite);
    suite.verify();
}

fn native_types(suite: &mut Suite) {
    let types = [
        "bool", "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "word",
    ];
    let mut src = "edition \"2027\"\n".to_string();
    let mut body = "var s State\n".to_string();
    for (ty, value) in types.iter().zip([
        "true",
        "255",
        "-128",
        "65535",
        "-32768",
        "4294967295",
        "-2147483648",
        "18446744073709551615",
        "-9223372036854775808",
        "4294967295",
    ]) {
        src += &format!("src_{ty}: {ty}\ndst_{ty}: {ty}\na_{ty}: [{ty}; 2]\n");
        body += &format!("s.Src_{ty} = {value}\n");
    }
    src += "fn main() {\n";
    for ty in types {
        src += &format!("dst_{ty} ^= src_{ty}\na_{ty}[1] ^= src_{ty}\n");
    }
    src += "}\n";
    body += "before := s\ncheck(Forward(&s).Ok())\n";
    for ty in types {
        body += &format!("check(s.Dst_{ty} == s.Src_{ty} && s.A_{ty}[1] == s.Src_{ty})\n");
    }
    body += "check(Backward(&s).Ok() && s == before)\n";
    suite.source(&src, &body);
    suite.source("edition \"2027\"\nstruct Tuple287533322C69363429 { x: u32 }\nuser: Tuple287533322C69363429\npair: (u32, i64)\nenum Mode { Idle, Add(u32) }\nmode: Mode\nout: u32\ngrid: [[i64; 2]; 2]\nfn main() { user.x += 3; pair.0 += 7; pair.1 -= 1; grid[1][1] -= 1; match mode { Mode::Idle => {}, Mode::Add(x) => { out += x } } }",
        "var s State\ns.Mode.Tag = 1; s.Mode.P0 = 11; s.Grid[0][0] = -9223372036854775808\nbefore := s\ncheck(Forward(&s).Ok())\ncheck(s.User.X == 3 && s.Pair.F0 == 7 && s.Pair.F1 == -1 && s.Out == 11)\ncheck(s.Grid[0][0] == -9223372036854775808 && s.Grid[1][1] == -1)\ncheck(Backward(&s).Ok() && s == before)");
    let file = Temp::with(
        "go-order.rc",
        "edition \"2027\"\nstruct Zebra { x: i32 }\nstruct Alpha { item: Zebra }\nstruct Beta { Alpha: Alpha }\nitem: Beta\nfn main() { item.Alpha.item.x -= 1 }",
    );
    let generated = bindings(file.path(), "recant");
    assert!(generated.find("type Zebra").unwrap() < generated.find("type Alpha").unwrap());
    assert!(generated.find("type Alpha").unwrap() < generated.find("type Beta").unwrap());
    suite.add(&generated, "var s State\nbefore := s\ncheck(Forward(&s).Ok() && s.Item.Alpha.Item.X == -1)\ncheck(Backward(&s).Ok() && s == before)");
}

fn stops(suite: &mut Suite) {
    for (src, init) in [
        (
            "edition \"2027\"\nstruct Box { data: [u32; 2] }\nrecord: Box\nx: u32\ngate: u32\nfn main() { x += 1; record.data[0] += 3; assert gate == 0; record.data[1] += 4; x += 2 }",
            "s.X = 9; s.Gate = 1; s.Record.Data = [2]uint32{7, 8}",
        ),
        (
            "array data[2]\nx address\nprocedure main\nx += 1; x <=> data[address]; x += 2",
            "s.X = 9; s.Address = 2; s.Data = [2]uint32{7, 8}",
        ),
    ] {
        suite.source(src, &format!("for _, run := range []func(*State) Stop{{Forward, Backward}} {{ var s State; {init}; before := s; check(run(&s) == StopSAssert); check(s == before) }}"));
    }
    for src in ["x\nprocedure main\nx += 1", "procedure main\nskip"] {
        suite.source(
            src,
            r#"
for _, run := range []func(*State) Stop{Forward, Backward} {
    check(run(nil) == StopSCheck)
    for _, flag := range []uint32{3, 0xffffffff} {
        var s State
        s.RecantFlags[len(s.RecantFlags)-1] = flag
        before := s
        check(run(&s) == StopSCheck && s == before)
    }
}
for i, label := range []string{"Ok", "SAssert", "SMem", "SHorizon", "SParked", "SNull", "SCheck"} {
    var err error = Stop(i)
    check(err.Error() == label && Stop(i).Ok() == (i == 0))
}
check(Stop(-1).Error() == "SCheck" && Stop(99).Error() == "SCheck")
var s State
check(testing.AllocsPerRun(100, func() { Forward(&s); Backward(&s) }) == 0)
"#,
        );
    }
}

fn showcases(suite: &mut Suite) {
    for name in [
        "const_fn_while_control",
        "const_fn_arrays_match",
        "sort_showcase",
    ] {
        let file = examples_dir().join(format!("../ed2027/{name}.rc"));
        let result = recant(&["test", file.to_str().unwrap()]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let src = std::fs::read_to_string(&file).unwrap();
        let mut body = String::new();
        for run in recant_ast::runs::runs(&src).unwrap() {
            body += &vectors::case(&file, &run.start, run.fuel, run.budget);
        }
        assert!(!body.is_empty());
        let generated = bindings(&file, "recant");
        for forbidden in [
            "fib_table",
            "invert_perm",
            "matmul2",
            "classify",
            "PERM",
            "FIB",
            "INPUT",
            "SIGNED",
            "VALUES",
        ] {
            assert!(!generated.contains(forbidden));
        }
        suite.add(&generated, &body);
    }
    let library = Temp::with(
        "go-library.rc",
        "edition \"2027\"\nstruct Packet { value: i64 }\nfn bump(p: &mut Packet) { p.value += 1 }",
    );
    suite.source(&format!("edition \"2027\"\nimport \"{}\" as lib\np: lib::Packet\nfn main() {{ cant lib::bump(&mut p) }}", library.path().file_name().unwrap().to_str().unwrap()),
        "var s State\ns.P.Value = 9223372036854775807\nbefore := s\ncheck(Forward(&s).Ok() && s.P.Value == -9223372036854775808)\ncheck(Backward(&s).Ok() && s == before)");
}

fn packages(suite: &Suite) {
    let file = Temp::with("go-output.rc", "x\nprocedure main\nx += 1");
    for package in ["alpha", "beta"] {
        let dir = suite.root.path().join(package);
        std::fs::create_dir(&dir).unwrap();
        let output = dir.join("kernel.go");
        let result = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            "go",
            "--name",
            package,
            "--out",
            output.to_str().unwrap(),
        ]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.is_empty());
        assert_eq!(
            std::fs::read_to_string(output).unwrap(),
            bindings(file.path(), package)
        );
    }
    std::fs::write(
        suite.root.path().join("packages_test.go"),
        r#"package host_test
import ("testing"; "host.test/alpha"; "host.test/beta")
func TestPackages(t *testing.T) {
var a alpha.State
var b beta.State
if !alpha.Forward(&a).Ok() || a.X != 1 || b.X != 0 { t.Fatal("alpha") }
if !beta.Forward(&b).Ok() || b.X != 1 { t.Fatal("beta") }
if !alpha.Backward(&a).Ok() || a != (alpha.State{}) { t.Fatal("alpha reverse") }
if !beta.Backward(&b).Ok() || b != (beta.State{}) { t.Fatal("beta reverse") }
}
"#,
    )
    .unwrap();
    assert!(recant(&["--help"]).out.contains("cpp|c++|go"));
    for shell in ["bash", "zsh", "fish"] {
        assert!(recant(&["completions", shell]).out.contains("cpp c++ go"));
    }
    assert!(recant(&["man"]).out.contains("cpp or c++, go"));
}

#[path = "bindgen_go_reject.rs"]
mod reject;
