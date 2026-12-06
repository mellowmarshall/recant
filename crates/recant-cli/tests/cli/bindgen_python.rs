use crate::bindgen_native::{golden, native};
use crate::support::{Temp, examples_dir, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;
use std::process::Command;

fn bindings(path: &std::path::Path, lang: &str, prefix: &str) -> String {
    let result = recant(&[
        "bindgen",
        path.to_str().unwrap(),
        "--lang",
        lang,
        "--name",
        prefix,
    ]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    result.out
}

fn python(bindings: &str, body: &str) {
    let source = Temp::with(
        "bindings.py",
        &format!("{bindings}\nfrom copy import deepcopy\n{body}\n"),
    );
    native(
        Command::new("python3")
            .args(["-I", "-S", "-B"])
            .arg(source.path()),
    );
}

fn source(src: &str, body: &str) {
    let file = Temp::with("python.rc", src);
    python(&bindings(file.path(), "python", "kernel"), body);
}

#[test]
fn bindgen_python_scalar_types_and_wide_array_marshaling() {
    let types = [
        "bool", "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "word",
    ];
    let mut src = "edition \"2027\"\n".to_string();
    for ty in types {
        src += &format!("src_{ty}: {ty}\ndst_{ty}: {ty}\na_{ty}: [{ty}; 2]\n");
    }
    src += "fn main() {\n";
    for ty in types {
        src += &format!("dst_{ty} ^= src_{ty}\na_{ty}[1] ^= src_{ty}\n");
    }
    src += "}\n";
    source(
        &src,
        r#"
values = dict(bool=True, u8=255, i8=-128, u16=65535, i16=-32768,
              u32=4294967295, i32=-2147483648, u64=18446744073709551615,
              i64=-9223372036854775808, word=4294967295)
s = KernelState()
for ty, value in values.items():
    setattr(s, 'src_' + ty, value)
before = deepcopy(s)
assert kernel_forward(s) is None
for ty, value in values.items():
    assert getattr(s, 'dst_' + ty) == value, ty
    assert getattr(s, 'a_' + ty)[1] == value, ty
    assert type(getattr(s, 'dst_' + ty)) is type(value), ty
kernel_backward(s)
assert s == before
"#,
    );
}

#[test]
fn bindgen_python_arithmetic_matches_mir_and_emu_and_rolls_back() {
    let src = "a b count quotient remainder left right signed_right wrapping complement compare\nprocedure main\nquotient += a /$ b; remainder += a %$ b; left ^= a << count; right ^= a >> count; signed_right ^= a >>$ count; wrapping += (a * b) + (0 - b); complement ^= ~a; compare += (a <$ b) + (a <=$ b) + (a >$ b) + (a >=$ b)\n";
    let file = Temp::with("python-arithmetic.rc", src);
    let fields = [
        "a",
        "b",
        "count",
        "quotient",
        "remainder",
        "left",
        "right",
        "signed_right",
        "wrapping",
        "complement",
        "compare",
    ];
    let mut body = String::new();
    for (a, b, count) in [
        ((-7i32) as u32, 2, 0),
        (7, (-2i32) as u32, 1),
        (0x80000000, 1, 31),
        (0x80000000, 2, 32),
        (u32::MAX, 2, 33),
        (u32::MAX, 2, u32::MAX),
        (7, 0, 0),
        (0x80000000, u32::MAX, 0),
    ] {
        let mut start = vec![a, b, count];
        start.resize(fields.len(), 0);
        let want = golden(file.path().to_str().unwrap(), &start, false, 1000, 1000);
        body += "s = KernelState()\n";
        for (field, value) in fields.iter().zip(&start) {
            body += &format!("s.{field} = {value}\n");
        }
        body += "before = deepcopy(s)\n";
        match want {
            Outcome::Ok(words) => {
                body += "kernel_forward(s)\n";
                for (field, value) in fields.iter().zip(&words) {
                    body +=
                        &format!("assert s.{field} == {value}, ({field:?}, s.{field}, {value})\n");
                }
                body += "kernel_backward(s)\nassert s == before\n";
            }
            Outcome::Stop(stop) => {
                assert_eq!(stop, "SAssert");
                body += "for fn in (kernel_forward, kernel_backward):\n    try:\n        fn(s)\n        assert False\n    except RecantError as e:\n        assert e.stop == RecantStop.SAssert\n    assert s == before\n";
            }
        }
    }
    python(&bindings(file.path(), "python", "kernel"), &body);
    for op in ["/", "%", "/$", "%$"] {
        source(
            &format!("a b out\nprocedure main\nout += 1; out += a {op} b\n"),
            r#"
s = KernelState(a=7, b=0, out=9)
for fn in (kernel_forward, kernel_backward):
    before = deepcopy(s)
    try:
        fn(s)
        assert False
    except RecantError as e:
        assert e.stop == RecantStop.SAssert
    assert s == before
"#,
        );
    }
}

#[test]
fn bindgen_python_defaults_nested_records_arrays_and_invalid_lengths() {
    let path = examples_dir().join("../ed2027/record_arrays.rc");
    python(
        &bindings(&path, "python", "kernel"),
        r#"
s = KernelState()
t = KernelState()
s.pts[0].x = 5
s.segs[0].a.y = 8
s.scene.pts[0].wide = 99
s.recant_slots[0] = 13
s.recant_flags[0] = 1
assert t == KernelState()
assert s.pts[1].x == 0 and s.segs[1].a.y == 0
for index, expected in ((0, 44), (1, 38)):
    s = KernelState(index=index, out=6, wide=4294967295)
    s.pt.x = 99
    s.pt.wide = 18446744073709551615
    s.modes[index].p0 = 7
    before = deepcopy(s)
    kernel_forward(s)
    assert s.out == expected and s.wide == 8589934592
    assert s.pts[index].wide == 4294967297
    assert s.segs[index].a.y == 9 and s.scene.pts[index].x == 11
    assert s.modes[index].tag == 1 and s.modes[index].p0 == 7
    kernel_backward(s)
    assert s == before
for mutate in (lambda s: s.pts.pop(), lambda s: s.scene.pts.append(s.pt),
               lambda s: s.recant_slots.clear(), lambda s: s.recant_flags.append(0)):
    s = KernelState()
    mutate(s)
    before = deepcopy(s)
    for fn in (kernel_forward, kernel_backward):
        try:
            fn(s)
            assert False
        except RecantError as e:
            assert e.stop == RecantStop.SMem
        assert s == before
"#,
    );
    source(
        "edition \"2027\"\ngrid: [[i64; 2]; 2]\nfn main() { grid[1][1] -= 1 }",
        r#"
s = KernelState()
t = KernelState()
s.grid[0][0] = -9223372036854775808
before = deepcopy(s)
kernel_forward(s)
assert s.grid == [[-9223372036854775808, 0], [0, -1]]
assert t.grid == [[0, 0], [0, 0]]
kernel_backward(s)
assert s == before
s.grid[1].append(0)
before = deepcopy(s)
try:
    kernel_forward(s)
    assert False
except RecantError as e:
    assert e.stop == RecantStop.SMem
assert s == before
"#,
    );
}

#[test]
fn bindgen_python_tuples_enums_and_reserved_names() {
    source(
        "edition \"2027\"\nstruct Tuple287533322C69363429 { x: u32 }\nuser: Tuple287533322C69363429\npair: (u32, i64)\nenum Mode { Idle, Add(u32) }\nmode: Mode\nout: u32\nfn main() { user.x += 3; pair.0 += 7; pair.1 -= 1; match mode { Mode::Idle => {}, Mode::Add(x) => { out += x } } }",
        r#"
s = KernelState()
s.mode.tag = 1
s.mode.p0 = 11
before = deepcopy(s)
kernel_forward(s)
assert s.user.x == 3 and s.pair.f0 == 7 and s.pair.f1 == -1 and s.out == 11
assert type(s.user) is not type(s.pair)
kernel_backward(s)
assert s == before
"#,
    );
    let keywords = [
        "from", "def", "class", "in", "is", "pass", "lambda", "None", "True", "False", "match",
        "case",
    ];
    let file = Temp::with("python-keywords.rc", "x\nprocedure main\nx += 1");
    for keyword in keywords {
        let mut ty = keyword.to_owned();
        ty[..1].make_ascii_uppercase();
        python(
            &bindings(file.path(), "python", keyword),
            &format!(
                "s = {ty}State()\n{keyword}_forward(s)\nassert s.x == 1\n{keyword}_backward(s)\nassert s.x == 0\n"
            ),
        );
    }
    for keyword in ["from", "match"] {
        let invalid = Temp::with("reserved.rc", &format!("{keyword}\nprocedure main\nskip"));
        let result = recant(&[
            "bindgen",
            invalid.path().to_str().unwrap(),
            "--lang",
            "python",
        ]);
        assert_eq!(result.code, Exit::Diagnostics);
        assert!(result.out.is_empty());
    }
    source(
        "struct class { in, def, is, pass, lambda, None, True, False, case, field }\nstruct class data\nprocedure main\ndata.in += 1; data.def += 2; data.is += 3; data.pass += 4; data.lambda += 5; data.None += 6; data.True += 7; data.False += 8; data.case += 9; data.field += 10\n",
        r#"
s = KernelState()
before = deepcopy(s)
kernel_forward(s)
assert [getattr(s.data, '_recant_' + f) for f in ('in', 'def', 'is', 'pass', 'lambda', 'None', 'True', 'False', 'case')] == list(range(1, 10))
assert s.data.field == 10
kernel_backward(s)
assert s == before
"#,
    );
}

#[test]
fn bindgen_python_alias_output_and_cli_surfaces() {
    let file = Temp::with("python-output.rc", "x\nprocedure main\nx += 1");
    let full = bindings(file.path(), "python", "kernel");
    assert_eq!(full, bindings(file.path(), "py", "kernel"));
    let output = Temp::new("output.py");
    let result = recant(&[
        "bindgen",
        file.path().to_str().unwrap(),
        "--lang",
        "py",
        "--name",
        "kernel",
        "--out",
        output.path().to_str().unwrap(),
    ]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(result.out.is_empty());
    assert_eq!(std::fs::read_to_string(output.path()).unwrap(), full);
    native(
        Command::new("python3")
            .args([
                "-I",
                "-S",
                "-B",
                "-c",
                r#"
import importlib.util, sys
modules = []
for name in ('first', 'second'):
    spec = importlib.util.spec_from_file_location(name, sys.argv[1])
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    modules.append(module)
first, second = modules
a, b = first.KernelState(), second.KernelState()
first.kernel_forward(a)
assert a.x == 1 and b.x == 0
second.kernel_forward(b)
assert b.x == 1
first.kernel_backward(a)
second.kernel_backward(b)
assert a.x == b.x == 0
"#,
            ])
            .arg(output.path()),
    );
    python(
        &full,
        "s = KernelState()\nkernel_forward(s)\nassert s.x == 1",
    );
    assert!(recant(&["--help"]).out.contains("c|rust|python|py"));
    for shell in ["bash", "zsh", "fish"] {
        assert!(
            recant(&["completions", shell])
                .out
                .contains("c rust python py")
        );
    }
    assert!(recant(&["man"]).out.contains("python or py"));
}

#[test]
fn bindgen_python_showcases_and_standard_library() {
    for (name, expected, forbidden) in [
        (
            "const_fn_tables",
            0,
            vec!["CRC", "POP", "crc32_entry", "popcount", "fib"],
        ),
        (
            "const_records",
            20,
            vec!["ORIGIN", "LINE", "PTS", "PAIR", "offset"],
        ),
        (
            "strided_loops",
            0,
            vec!["TABLE", "REVERSE", "stride", "sum"],
        ),
    ] {
        let path = examples_dir().join(format!("../ed2027/{name}.rc"));
        let run = recant(&["test", path.to_str().unwrap(), "--engine", "mir"]);
        assert_eq!(run.code, Exit::Ok, "{run:?}");
        let generated = bindings(&path, "python", "kernel");
        for item in forbidden {
            assert!(!generated.contains(item), "leaked {item}");
        }
        let field = if name == "strided_loops" {
            "acc"
        } else {
            "out"
        };
        python(
            &generated,
            &format!(
                "s = KernelState()\nbefore = deepcopy(s)\nkernel_forward(s)\nassert s.{field} == {expected}\nkernel_backward(s)\nassert s == before"
            ),
        );
    }
    let src = "edition \"2027\"\nimport \"std/codec.rc\" as c\nimport \"std/galois.rc\" as g\nx: u32\ny: u32\na: u8\nb: u8\nproduct: u8\nfn main() { cant c::zigzag_encode_u32(&x, &mut y); cant g::gf256_mul_acc(&mut product, &a, &b) }";
    let file = Temp::with("python-libraries.rc", src);
    let parsed = recant_syntax::contracts::parse_file(file.path(), src).unwrap();
    let mut start = vec![4294967289, 0, 0x57, 0x83, 0];
    start.resize(parsed.program.vars.len(), 0);
    let mut end = start.clone();
    end[1] = 13;
    end[4] = 0xc1;
    assert_eq!(
        golden(file.path().to_str().unwrap(), &start, false, 10000, 10000),
        Outcome::Ok(end.clone())
    );
    assert_eq!(
        golden(file.path().to_str().unwrap(), &end, true, 10000, 10000),
        Outcome::Ok(start)
    );
    source(
        src,
        r#"
s = KernelState(x=4294967289, a=0x57, b=0x83)
before = deepcopy(s)
kernel_forward(s)
assert s.y == 13 and s.product == 0xc1
kernel_backward(s)
assert s == before
"#,
    );
    let path = examples_dir().join("scoped/q16_import.rc");
    python(
        &bindings(&path, "python", "kernel"),
        "s = KernelState()\nbefore = deepcopy(s)\nkernel_forward(s)\nkernel_backward(s)\nassert s == before",
    );
}

#[path = "bindgen_python_vectors.rs"]
mod vectors;

#[test]
fn bindgen_python_assert_rollback_in_both_directions() {
    source(
        "edition \"2027\"\nstruct Box { data: [u32; 2] }\nrecord: Box\nx: u32\ngate: u32\nfn main() { x += 1; record.data[0] += 3; assert gate == 0; record.data[1] += 4; x += 2 }",
        r#"
assert [int(s) for s in RecantStop] == [1, 2, 3, 4, 5, 6]
for fn in (kernel_forward, kernel_backward):
    s = KernelState(x=9, gate=1)
    s.record.data = [7, 8]
    before = deepcopy(s)
    try:
        fn(s)
        assert False
    except RecantError as e:
        assert e.stop == RecantStop.SAssert
    assert s == before
    assert s.record.data == [7, 8]
s = KernelState()
s.recant_flags[0] = 3
before = deepcopy(s)
try:
    kernel_forward(s)
    assert False
except RecantError as e:
    assert e.stop == RecantStop.SCheck
assert s == before
"#,
    );
    source(
        "edition \"2027\"\na: i32\nb: i32\nq: i32\nr: i32\nfn main() { q += a /$ b; r += a %$ b }",
        r#"
for a, b, q, r in [(-7, 2, -3, -1), (7, -2, -3, 1), (-2147483648, 1, -2147483648, 0)]:
    s = KernelState(a=a, b=b)
    before = deepcopy(s)
    kernel_forward(s)
    assert (s.q, s.r) == (q, r)
    kernel_backward(s)
    assert s == before
"#,
    );
}
