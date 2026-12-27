use crate::bindgen_native::native;
use crate::bindgen_vectors::bindgen_ok;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

#[path = "bindgen_cpp_cases.rs"]
mod cases;

const RESERVED_NS: &str = "class namespace concept requires co_await co_yield co_return and or \
xor bitand bitor compl not and_eq or_eq xor_eq not_eq foo__bar _X __x State Stop detail forward \
backward ok recant_slots recant_flags recant_empty INT32_MAX UINT64_C NULL EOF INT_MAX SEEK_SET \
stdin errno assert offsetof prefix_ std";

const RESERVED_SRC: &str = "class and requires co_await foo__bar _X State Stop detail forward \
backward ok recant_slots INT32_MAX EOF INT_MAX errno recant_RECANT_BINDINGS_HPP";

fn compile_with(headers: &[String], body: &str, flags: &[&str]) {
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
        &format!("{includes}#include <cassert>\n#include <limits>\nint main() {{\n{body}\n}}\n"),
    );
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
            bindgen_ok(file.path(), "cpp", &ns, &[]),
            &body.replace("kernel::", &format!("{ns}::")),
        );
    }

    fn finish(self) {
        if !self.headers.is_empty() {
            compile_with(
                &self.headers,
                &self.body,
                &[
                    "-Wpedantic",
                    "-Wconversion",
                    "-fsanitize=undefined",
                    "-fno-sanitize-recover=all",
                ],
            );
        }
    }
}

fn push_scalars_and_stops(batch: &mut CppBatch) {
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
    batch.source(&src, &body);
    batch.source(
        "edition \"2027\"\nstruct Tuple287533322C69363429 { x: u32 }\n\
         user: Tuple287533322C69363429\npair: (u32, i64)\nenum Mode { Idle, Add(u32) }\n\
         mode: Mode\nout: u32\ngrid: [[i64; 2]; 2]\n\
         fn main() { user.x += 3; pair.0 += 7; pair.1 -= 1; grid[1][1] -= 1; \
         match mode { Mode::Idle => {}, Mode::Add(x) => { out += x } } }",
        "kernel::State s;\ns.mode.tag = 1; s.mode.p0 = 11; s.grid[0][0] = INT64_MIN;\n\
         const auto before = s;\nassert(kernel::ok(kernel::forward(s)));\n\
         assert(s.user.x == 3 && s.pair.f0 == 7 && s.pair.f1 == -1 && s.out == 11);\n\
         assert(s.grid[0][0] == INT64_MIN && s.grid[1][1] == -1);\n\
         assert(kernel::ok(kernel::backward(s)) && s == before);",
    );
    for (s, init, stop) in [
        (
            "edition \"2027\"\nstruct Box { data: [u32; 2] }\nrecord: Box\nx: u32\ngate: u32\n\
             fn main() { x += 1; record.data[0] += 3; assert gate == 0; \
             record.data[1] += 4; x += 2 }",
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
            s,
            &format!(
                "for (auto run : {{kernel::forward, kernel::backward}}) {{ \
                 kernel::State s; {init} const auto before = s; \
                 assert(run(s) == kernel::Stop::{stop}); assert(s == before); }}"
            ),
        );
    }
    batch.source(
        "x\nprocedure main\nx += 1",
        "for (auto run : {kernel::forward, kernel::backward}) {\n\
         kernel::State s; s.x = 9; s.recant_flags[0] = 3; const auto before = s;\n\
         assert(run(s) == kernel::Stop::SCheck && s == before);\n}",
    );
    batch.source(
        "procedure main\nskip",
        "kernel::State s; s.recant_flags[0] = 3; const auto before = s; \
         assert(kernel::forward(s) == kernel::Stop::SCheck && s == before);",
    );
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_cpp_batch() {
    let file = Temp::with("cpp-output.rc", "x\nprocedure main\nx += 1");
    let alpha = bindgen_ok(file.path(), "cpp", "alpha", &[]);
    assert_eq!(alpha, bindgen_ok(file.path(), "c++", "alpha", &[]));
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
    assert_eq!(
        (result.code, result.out.as_str()),
        (Exit::Ok, ""),
        "{result:?}"
    );
    assert_eq!(std::fs::read_to_string(output.path()).unwrap(), alpha);
    compile_with(
        &[
            alpha,
            bindgen_ok(file.path(), "cpp", "Alpha", &[]),
            bindgen_ok(file.path(), "cpp", "beta", &[]),
        ],
        "alpha::State a; Alpha::State A; beta::State b;\n\
         static_assert(noexcept(alpha::forward(a)) && noexcept(Alpha::forward(A)) && \
         noexcept(beta::backward(b)));\n\
         static_assert(alpha::ok(alpha::Stop::Ok));\n\
         assert(alpha::ok(alpha::forward(a)) && a.x == 1 && A.x == 0 && b.x == 0);\n\
         assert(Alpha::ok(Alpha::forward(A)) && A.x == 1 && b.x == 0);\n\
         assert(beta::ok(beta::forward(b)) && b.x == 1);\n\
         assert(alpha::ok(alpha::backward(a)) && a == alpha::State{});\n\
         assert(Alpha::ok(Alpha::backward(A)) && A == Alpha::State{});\n\
         assert(beta::ok(beta::backward(b)) && b == beta::State{});",
        &["-fno-exceptions", "-fno-rtti"],
    );

    let mut batch = CppBatch::default();
    cases::push_vectors(&mut batch);
    push_scalars_and_stops(&mut batch);
    cases::push_showcases_and_consts(&mut batch);
    batch.finish();
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_cpp_rejects_reserved_identifiers_and_input_replacement() {
    let file = Temp::with("cpp-names.rc", "x\nprocedure main\nx += 1");
    let out = Temp::with("untouched.hpp", "sentinel");
    for name in RESERVED_NS.split_whitespace() {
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
    for name in RESERVED_SRC.split_whitespace() {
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
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_cpp_refuses_wide_division_high_products_and_raw_memory() {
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
