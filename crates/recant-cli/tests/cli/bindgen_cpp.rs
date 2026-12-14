use crate::bindgen_native::native;
use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::Command;

fn bindings(path: &Path, lang: &str, prefix: &str) -> String {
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

fn compile(headers: &[String], body: &str) {
    let headers: Vec<_> = headers
        .iter()
        .map(|h| Temp::with("bindings.hpp", h))
        .collect();
    let includes = headers
        .iter()
        .map(|h| {
            format!(
                "#include \"{}\"\n#include \"{}\"\n",
                h.path().display(),
                h.path().display()
            )
        })
        .collect::<String>();
    let source = Temp::with(
        "host.cpp",
        &format!("{includes}#include <cassert>\nint main() {{\n{body}\n}}\n"),
    );
    for flags in [
        vec![
            "-Wpedantic",
            "-Wconversion",
            "-fsanitize=undefined",
            "-fno-sanitize-recover=all",
        ],
        vec!["-fno-exceptions", "-fno-rtti"],
    ] {
        let binary = Temp::new("cpp-host");
        native(
            Command::new("g++")
                .args(["-std=c++20", "-Wall", "-Wextra", "-Werror"])
                .args(flags)
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
        native(&mut Command::new(binary.path()));
    }
}

#[derive(Default)]
pub(super) struct CppBatch {
    count: usize,
    headers: Vec<String>,
    body: String,
}

impl CppBatch {
    pub(super) fn next_ns(&mut self) -> String {
        let ns = format!("k{}", self.count);
        self.count += 1;
        ns
    }

    pub(super) fn push(&mut self, header: String, body: &str) {
        self.headers.push(header);
        self.body += "{\n";
        self.body += body;
        self.body += "\n}\n";
    }

    pub(super) fn source(&mut self, src: &str, body: &str) {
        let ns = self.next_ns();
        let file = Temp::with("cpp.rc", src);
        self.push(
            bindings(file.path(), "cpp", &ns),
            &body.replace("kernel::", &format!("{ns}::")),
        );
    }

    pub(super) fn finish(self) {
        if !self.headers.is_empty() {
            compile(&self.headers, &self.body);
        }
    }
}

#[test]
fn bindgen_cpp_cli_alias_and_multiple_headers() {
    let file = Temp::with("cpp-output.rc", "x\nprocedure main\nx += 1");
    let alpha = bindings(file.path(), "cpp", "alpha");
    assert_eq!(alpha, bindings(file.path(), "c++", "alpha"));
    assert!(alpha.starts_with(
        "#pragma once\n#ifndef alpha_RECANT_BINDINGS_HPP\n#define alpha_RECANT_BINDINGS_HPP"
    ));
    assert_eq!(
        alpha
            .lines()
            .filter(|l| l.starts_with("#include"))
            .collect::<Vec<_>>(),
        [
            "#include <array>",
            "#include <cstddef>",
            "#include <cstdint>"
        ]
    );
    let output = Temp::new("output.hpp");
    let result = recant(&[
        "bindgen",
        file.path().to_str().unwrap(),
        "--lang",
        "c++",
        "--name",
        "alpha",
        "--out",
        output.path().to_str().unwrap(),
    ]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    assert!(result.out.is_empty());
    assert_eq!(std::fs::read_to_string(output.path()).unwrap(), alpha);
    compile(
        &[
            alpha,
            bindings(file.path(), "cpp", "Alpha"),
            bindings(file.path(), "cpp", "beta"),
        ],
        r#"
alpha::State a; Alpha::State A; beta::State b;
static_assert(noexcept(alpha::forward(a)) && noexcept(Alpha::forward(A)) && noexcept(beta::backward(b)));
static_assert(alpha::ok(alpha::Stop::Ok));
assert(alpha::ok(alpha::forward(a)) && a.x == 1 && A.x == 0 && b.x == 0);
assert(Alpha::ok(Alpha::forward(A)) && A.x == 1 && b.x == 0);
assert(beta::ok(beta::forward(b)) && b.x == 1);
assert(alpha::ok(alpha::backward(a)) && a == alpha::State{});
assert(Alpha::ok(Alpha::backward(A)) && A == Alpha::State{});
assert(beta::ok(beta::backward(b)) && b == beta::State{});
"#,
    );
    assert!(recant(&["--help"]).out.contains("cpp|c++"));
    for shell in ["bash", "zsh", "fish"] {
        assert!(recant(&["completions", shell]).out.contains("cpp c++"));
    }
    assert!(recant(&["man"]).out.contains("cpp or c++"));
}

#[test]
fn bindgen_cpp_rejects_reserved_identifiers_and_input_replacement() {
    let file = Temp::with("cpp-names.rc", "x\nprocedure main\nx += 1");
    let out = Temp::with("untouched.hpp", "sentinel");
    for name in [
        "class",
        "namespace",
        "concept",
        "requires",
        "co_await",
        "co_yield",
        "co_return",
        "and",
        "or",
        "xor",
        "bitand",
        "bitor",
        "compl",
        "not",
        "and_eq",
        "or_eq",
        "xor_eq",
        "not_eq",
        "foo__bar",
        "_X",
        "__x",
        "State",
        "Stop",
        "detail",
        "forward",
        "backward",
        "ok",
        "recant_slots",
        "recant_flags",
        "recant_empty",
        "INT32_MAX",
        "UINT64_C",
        "NULL",
        "EOF",
        "INT_MAX",
        "SEEK_SET",
        "stdin",
        "errno",
        "assert",
        "offsetof",
        "prefix_",
        "std",
    ] {
        let result = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            "cpp",
            "--name",
            name,
            "--out",
            out.path().to_str().unwrap(),
        ]);
        assert_eq!(result.code, Exit::Usage, "{name}: {result:?}");
        assert!(result.out.is_empty());
        assert_eq!(std::fs::read_to_string(out.path()).unwrap(), "sentinel");
    }
    for name in [
        "class",
        "and",
        "requires",
        "co_await",
        "foo__bar",
        "_X",
        "State",
        "Stop",
        "detail",
        "forward",
        "backward",
        "ok",
        "recant_slots",
        "INT32_MAX",
        "EOF",
        "INT_MAX",
        "errno",
        "recant_RECANT_BINDINGS_HPP",
    ] {
        for src in [
            format!("{name}\nprocedure main\nskip"),
            format!("struct Record {{ {name} }}\nstruct Record item\nprocedure main\nskip"),
            format!("struct {name} {{ x }}\nstruct {name} item\nprocedure main\nskip"),
            format!(
                "edition \"2027\"\nenum {name} {{ Idle, Value(u32) }}\nitem: {name}\nfn main() {{}}"
            ),
        ] {
            let bad = Temp::with("cpp-invalid.rc", &src);
            let result = recant(&[
                "bindgen",
                bad.path().to_str().unwrap(),
                "--lang",
                "cpp",
                "--out",
                out.path().to_str().unwrap(),
            ]);
            assert_ne!(result.code, Exit::Ok, "{name}: {result:?}");
            assert!(result.out.is_empty());
            assert_eq!(std::fs::read_to_string(out.path()).unwrap(), "sentinel");
        }
    }
    let original = std::fs::read_to_string(file.path()).unwrap();
    let hardlink = Temp::new("cpp-link.rc");
    std::fs::hard_link(file.path(), hardlink.path()).unwrap();
    for target in [file.path(), hardlink.path()] {
        let result = recant(&[
            "bindgen",
            file.path().to_str().unwrap(),
            "--lang",
            "c++",
            "--out",
            target.to_str().unwrap(),
        ]);
        assert_eq!(result.code, Exit::Usage, "{result:?}");
        assert_eq!(std::fs::read_to_string(file.path()).unwrap(), original);
    }
    let bad = Temp::with(
        "cpp-constructor.rc",
        "struct Box { Box }\nstruct Box b\nprocedure main\nskip",
    );
    assert_ne!(
        recant(&["bindgen", bad.path().to_str().unwrap(), "--lang", "cpp"]).code,
        Exit::Ok
    );
}

#[test]
fn bindgen_cpp_native_scalar_types_arrays_and_tuples() {
    let types = [
        "bool", "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "word",
    ];
    let mut src = "edition \"2027\"\n".to_string();
    let mut body = "kernel::State s;\n".to_string();
    for (ty, value) in types.iter().zip([
        "true",
        "255",
        "-128",
        "65535",
        "-32768",
        "UINT32_MAX",
        "INT32_MIN",
        "UINT64_MAX",
        "INT64_MIN",
        "UINT32_MAX",
    ]) {
        src += &format!("src_{ty}: {ty}\ndst_{ty}: {ty}\na_{ty}: [{ty}; 2]\n");
        body += &format!("s.src_{ty} = {value};\n");
    }
    src += "fn main() {\n";
    for ty in types {
        src += &format!("dst_{ty} ^= src_{ty}\na_{ty}[1] ^= src_{ty}\n");
    }
    src += "}\n";
    body += "const auto before = s;\nassert(kernel::ok(kernel::forward(s)));\n";
    for ty in types {
        body += &format!("assert(s.dst_{ty} == s.src_{ty} && s.a_{ty}[1] == s.src_{ty});\n");
    }
    body += "assert(kernel::ok(kernel::backward(s)) && s == before);\n";
    let mut batch = CppBatch::default();
    batch.source(&src, &body);
    batch.source(
        "edition \"2027\"\nstruct Tuple287533322C69363429 { x: u32 }\nuser: Tuple287533322C69363429\npair: (u32, i64)\nenum Mode { Idle, Add(u32) }\nmode: Mode\nout: u32\ngrid: [[i64; 2]; 2]\nfn main() { user.x += 3; pair.0 += 7; pair.1 -= 1; grid[1][1] -= 1; match mode { Mode::Idle => {}, Mode::Add(x) => { out += x } } }",
        r#"
kernel::State s;
s.mode.tag = 1; s.mode.p0 = 11; s.grid[0][0] = INT64_MIN;
const auto before = s;
assert(kernel::ok(kernel::forward(s)));
assert(s.user.x == 3 && s.pair.f0 == 7 && s.pair.f1 == -1 && s.out == 11);
assert(s.grid[0][0] == INT64_MIN && s.grid[1][1] == -1);
assert(kernel::ok(kernel::backward(s)) && s == before);
"#,
    );
    batch.finish();
}

#[test]
fn bindgen_cpp_atomic_stops_in_both_directions() {
    let mut batch = CppBatch::default();
    for (src, init, stop) in [
        (
            "edition \"2027\"\nstruct Box { data: [u32; 2] }\nrecord: Box\nx: u32\ngate: u32\nfn main() { x += 1; record.data[0] += 3; assert gate == 0; record.data[1] += 4; x += 2 }",
            "s.x = 9; s.gate = 1; s.record.data = {7, 8};",
            "SAssert",
        ),
        (
            "array data[2]\nx address\nprocedure main\nx += 1; x <=> data[address]; x += 2",
            "s.x = 9; s.address = 2; s.data = {7, 8};",
            "SAssert",
        ),
    ] {
        batch.source(
            src,
            &format!(
                "for (auto run : {{kernel::forward, kernel::backward}}) {{ kernel::State s; {init} const auto before = s; assert(run(s) == kernel::Stop::{stop}); assert(s == before); }}"
            ),
        );
    }
    batch.source(
        "x\nprocedure main\nx += 1",
        r#"
for (auto run : {kernel::forward, kernel::backward}) {
  kernel::State s; s.x = 9; s.recant_flags[0] = 3;
  const auto before = s;
  assert(run(s) == kernel::Stop::SCheck && s == before);
}
"#,
    );
    batch.source(
        "procedure main\nskip",
        "kernel::State s; s.recant_flags[0] = 3; const auto before = s; assert(kernel::forward(s) == kernel::Stop::SCheck && s == before);",
    );
    batch.finish();
}

#[test]
fn bindgen_cpp_showcases_and_imported_records() {
    let mut batch = CppBatch::default();
    for (name, expected, forbidden) in [
        (
            "const_fn_arrays_match",
            68,
            vec![
                "fib_table",
                "invert_perm",
                "matmul2",
                "classify",
                "PERM",
                "FIB",
                "INV",
                "PROD",
            ],
        ),
        ("sort_showcase", 5, vec!["INPUT", "SIGNED", "VALUES"]),
    ] {
        let path = examples_dir().join(format!("../ed2027/{name}.rc"));
        let test = recant(&["test", path.to_str().unwrap()]);
        assert_eq!(test.code, Exit::Ok, "{test:?}");
        let ns = batch.next_ns();
        let header = bindings(&path, "cpp", &ns);
        for name in forbidden {
            assert!(!header.contains(name), "leaked {name}");
        }
        batch.push(
            header,
            &format!(
                "{ns}::State s; const auto before = s; assert({ns}::ok({ns}::forward(s))); assert(s.out == {expected}); assert({ns}::ok({ns}::backward(s)) && s == before);"
            ),
        );
    }
    let library = Temp::with(
        "cpp-library.rc",
        "edition \"2027\"\nstruct Packet { value: i64 }\nfn bump(p: &mut Packet) { p.value += 1 }",
    );
    let src = format!(
        "edition \"2027\"\nimport \"{}\" as lib\np: lib::Packet\nfn main() {{ cant lib::bump(&mut p) }}",
        library.path().file_name().unwrap().to_str().unwrap()
    );
    batch.source(
        &src,
        "kernel::State s; s.p.value = INT64_MAX; const auto before = s; assert(kernel::ok(kernel::forward(s)) && s.p.value == INT64_MIN); assert(kernel::ok(kernel::backward(s)) && s == before);",
    );
    batch.finish();
}

#[path = "bindgen_cpp_vectors.rs"]
pub(crate) mod vectors;

#[test]
fn bindgen_cpp_refuses_wide_division_and_high_products() {
    for (ty, ops) in [("u64", ["/", "%", "*^"]), ("i64", ["/$", "%$", "*^$"])] {
        for op in ops {
            let src = format!(
                "edition \"2027\"\na: {ty}\nb: {ty}\nout: {ty}\nfn main() {{ out += a {op} b }}"
            );
            let file = Temp::with("cpp-wide-division.rc", &src);
            let checked = recant(&["check", file.path().to_str().unwrap()]);
            assert_eq!(checked.code, Exit::Ok, "{checked:?}");
            let result = recant(&["bindgen", file.path().to_str().unwrap(), "--lang", "cpp"]);
            assert_ne!(result.code, Exit::Ok, "{result:?}");
            assert!(result.out.is_empty());
            assert!(
                result.err.contains(
                    "64-bit division and high products are not supported in host bindings"
                ),
                "{result:?}"
            );
        }
    }
}

#[test]
fn bindgen_cpp_preserves_raw_memory_rejection() {
    for (src, diagnostic) in [
        (
            "x address\nprocedure main\nx <=> m[address]",
            "raw data memory needs declared fixed arrays",
        ),
        (
            "array data[2]\nx address\nprocedure main\nx <=> m[address]",
            "raw-memory-mix",
        ),
    ] {
        let file = Temp::with("cpp-raw-memory.rc", src);
        let result = recant(&["bindgen", file.path().to_str().unwrap(), "--lang", "cpp"]);
        assert_ne!(result.code, Exit::Ok, "{result:?}");
        assert!(result.out.is_empty());
        assert!(result.err.contains(diagnostic), "{result:?}");
    }
}

#[test]
fn bindgen_cpp_records_keep_source_order_and_type_scope() {
    let file = Temp::with(
        "cpp-order.rc",
        "edition \"2027\"\nstruct Zebra { x: i32 }\nstruct Alpha { item: Zebra }\nstruct Beta { Alpha: Alpha }\nstate: Beta\nfn main() { state.Alpha.item.x -= 1 }",
    );
    let header = bindings(file.path(), "cpp", "kernel");
    assert!(header.find("struct Zebra").unwrap() < header.find("struct Alpha").unwrap());
    assert!(header.find("struct Alpha").unwrap() < header.find("struct Beta").unwrap());
    compile(
        &[header],
        "kernel::State s; const auto before = s; assert(kernel::ok(kernel::forward(s)) && s.state.Alpha.item.x == -1); assert(kernel::ok(kernel::backward(s)) && s == before);",
    );
}
