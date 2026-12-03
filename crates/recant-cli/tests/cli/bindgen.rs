use crate::support::{Temp, csv, example, examples_dir, recant};
use recant_cli::exit::Exit;
use recant_syntax::runs::{Outcome, outcome, runs};
use std::process::Command;

fn paths(file: &str) -> Vec<String> {
    let (scalars, slots, arrays): (&[&str], usize, &[(&str, usize)]) = match file {
        "with_feistel" => (&["b.l", "b.r"], 7, &[("keys", 4)]),
        "typed_packet" => (
            &[
                "pkt.hdr.ver",
                "pkt.hdr.seq",
                "pkt.hdr.valid",
                "pkt.body.trim",
                "pkt.body.delta",
                "pkt.body.accum",
                "pkt.body.crc",
                "out_seq",
                "out_half",
                "alert",
            ],
            4,
            &[("pkt.body.raw", 2)],
        ),
        "frame_struct" => (
            &["f.hdr.id", "f.hdr.checksum", "f.done", "key"],
            3,
            &[("f.hdr.tag", 2), ("f.payload", 4)],
        ),
        _ => panic!("unknown kernel"),
    };
    scalars
        .iter()
        .map(|s| s.to_string())
        .chain((0..slots).map(|i| format!("recant_slots[{i}]")))
        .chain(
            arrays
                .iter()
                .flat_map(|(a, n)| (0..*n).map(move |i| format!("{a}[{i}]"))),
        )
        .collect()
}

fn native(command: &mut Command) {
    recant_meter::charge(recant_meter::Unit::Child, 1);
    let result = command.output().expect("native tool available");
    assert!(
        result.status.success(),
        "{command:?}: {}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

fn golden(file: &str, words: &[u32], backward: bool, fuel: u32, budget: u32) -> Outcome {
    let store = csv(words);
    let fuel = fuel.to_string();
    let budget = budget.to_string();
    let mut args = vec!["run", file, "--engine", "emu", "--store", &store];
    if backward {
        args.push("--backward");
    }
    let emu = recant(&args);
    assert!(matches!(emu.code, Exit::Ok | Exit::Stop), "{emu:?}");
    let expected = outcome(emu.out.trim()).expect("emulator outcome");
    let engine = args.iter().position(|a| *a == "emu").expect("engine");
    args[engine] = "mir";
    args.extend(["--fuel", &fuel, "--budget", &budget]);
    let mir = recant(&args);
    assert_eq!(
        outcome(mir.out.trim()).expect("MIR outcome"),
        expected,
        "{file}: {mir:?}"
    );
    expected
}

fn case(lang: &str, paths: &[String], words: &[u32], expected: &Outcome, backward: bool) -> String {
    assert_eq!(paths.len(), words.len());
    let rust = lang == "rust";
    let mut text = if rust {
        "{ let mut s = KernelState::default();\n".to_string()
    } else {
        "{ KernelState s = {0};\n".to_string()
    };
    for (path, w) in paths.iter().zip(words) {
        text += &format!("s.{path} = {w}{};\n", if rust { "u32" } else { "u" });
    }
    let dir = if backward { "backward" } else { "forward" };
    if rust {
        text += "let before = s.clone();\n";
        text += &format!("let status = kernel_{dir}(&mut s);\n");
    } else {
        text += &format!("int status = kernel_{dir}(&s);\n");
    }
    let want = match expected {
        Outcome::Ok(ws) => {
            text += if rust {
                "assert_eq!(status, Ok(()));\n"
            } else {
                "assert(status == 0);\n"
            };
            ws
        }
        Outcome::Stop(stop) => {
            let code = match stop.as_str() {
                "SAssert" => 1,
                "SMem" => 2,
                "SHorizon" => 3,
                "SParked" => 4,
                "SNull" => 5,
                "SCheck" => 6,
                _ => panic!("unsupported expected stop {stop}"),
            };
            text += &if rust {
                format!("assert_eq!(status, Err(RecantStop::{stop}));\nassert_eq!(s, before);\n")
            } else {
                format!("assert(status == {code});\n")
            };
            words
        }
    };
    if rust && matches!(expected, Outcome::Ok(_)) {
        text += "let _ = before;\n";
    }
    for (path, w) in paths.iter().zip(want) {
        text += &if rust {
            format!("assert_eq!(s.{path}, {w}u32);\n")
        } else {
            format!("assert(s.{path} == {w}u);\n")
        };
    }
    text + "}\n"
}

fn compile(lang: &str, bindings: &str, body: &str) {
    let binary = Temp::new("bindgen-native");
    if lang == "c" {
        let header = Temp::with("bindings.h", bindings);
        let source = Temp::with(
            "host.c",
            &format!(
                "#include <assert.h>\n#include \"{}\"\nint main(void) {{\n{body}return 0;\n}}\n",
                header.path().display()
            ),
        );
        native(
            Command::new("cc")
                .args(["-std=c99", "-Wall", "-Wextra", "-Werror"])
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    } else {
        let source = Temp::with(
            "host.rs",
            &format!("#![forbid(unsafe_code)]\n{bindings}\nfn main() {{\n{body}}}\n"),
        );
        native(
            Command::new("rustc")
                .args([
                    "--edition",
                    "2024",
                    "-D",
                    "warnings",
                    "--crate-name",
                    "bindgen_host",
                ])
                .arg(source.path())
                .arg("-o")
                .arg(binary.path()),
        );
    }
    native(&mut Command::new(binary.path()));
}

#[test]
fn bindgen_committed_vectors_compile_and_match_both_engines() {
    for kernel in ["with_feistel", "typed_packet", "frame_struct"] {
        let path = examples_dir().join(format!("scoped/{kernel}.rc"));
        assert!(path.is_file());
        let path = path.to_str().expect("path");
        let src = example(&format!("scoped/{kernel}.rc"));
        let paths = paths(kernel);
        let mut bodies = [String::new(), String::new()];
        for run in runs(&src).expect("committed vectors") {
            let forward = golden(path, &run.start, false, run.fuel, run.budget);
            assert_eq!(forward, run.want, "{kernel}");
            let end = match &forward {
                Outcome::Ok(ws) => ws,
                Outcome::Stop(_) => &run.start,
            };
            let backward = golden(path, end, true, run.fuel, run.budget);
            if matches!(forward, Outcome::Ok(_)) {
                assert_eq!(backward, Outcome::Ok(run.start.clone()));
            }
            for (i, lang) in ["c", "rust"].iter().enumerate() {
                bodies[i] += &case(lang, &paths, &run.start, &forward, false);
                bodies[i] += &case(lang, &paths, end, &backward, true);
            }
        }
        for (i, lang) in ["c", "rust"].iter().enumerate() {
            let args = ["bindgen", path, "--lang", lang, "--name", "kernel"];
            let first = recant(&args);
            assert_eq!(first.code, Exit::Ok, "{first:?}");
            assert_eq!(recant(&args), first, "deterministic bindings");
            let output = Temp::new("bindings-out");
            let mut args = args.to_vec();
            args.extend(["--out", output.path().to_str().expect("path")]);
            let written = recant(&args);
            assert_eq!(
                (written.code, written.out.as_str()),
                (Exit::Ok, ""),
                "{written:?}"
            );
            assert_eq!(
                std::fs::read_to_string(output.path()).expect("output"),
                first.out
            );
            compile(
                lang,
                &first.out,
                &(layout_assertions(kernel, lang) + &bodies[i]),
            );
        }
    }
}

#[test]
fn bindgen_cli_errors() {
    let source = examples_dir().join("scoped/frame_struct.rc");
    let source = source.to_str().expect("path");
    for args in [
        vec!["bindgen", source, "--lang", "python"],
        vec!["bindgen", "--lang", "c"],
        vec!["bindgen", source],
        vec!["bindgen", source, "--lang", "c", "--lang", "c"],
        vec!["bindgen", source, "--lang", "c", "--name", "x;bad"],
        vec!["bindgen", source, "--lang", "rust", "--name", "match"],
        vec!["bindgen", source, "--lang", "c", "--out", source],
    ] {
        assert_eq!(recant(&args).code, Exit::Usage, "{args:?}");
    }
    let missing = Temp::new("missing.rc");
    assert_eq!(
        recant(&[
            "bindgen",
            missing.path().to_str().expect("path"),
            "--lang",
            "c"
        ])
        .code,
        Exit::Io
    );
    let broken = Temp::with(
        "broken.rc",
        &example("scoped/frame_struct.rc").replace("procedure main", "procedure {"),
    );
    let r = recant(&[
        "bindgen",
        broken.path().to_str().expect("path"),
        "--lang",
        "rust",
    ]);
    assert_eq!(r.code, Exit::Diagnostics);
    assert!(!r.err.is_empty());
    assert!(r.out.is_empty());
}

#[test]
fn bindgen_core_operators_calls_loops_parks_and_horizons() {
    for file in [
        "expressions.rc",
        "shift_rotate.rc",
        "call_swap.rc",
        "called_loop.rc",
        "dot_product.rc",
        "memory/burn.rc",
        "memory/park_wake.rc",
    ] {
        let path = examples_dir().join(file);
        let path = path.to_str().expect("path");
        let src = example(file);
        let paths: Vec<_> = recant_syntax::parse(&src)
            .expect("kernel")
            .vars
            .into_iter()
            .map(|v| v.text)
            .collect();
        let mut bodies = [String::new(), String::new()];
        for run in runs(&src).expect("vectors") {
            let forward = golden(path, &run.start, false, run.fuel, run.budget);
            assert_eq!(forward, run.want, "{file}");
            let end = match &forward {
                Outcome::Ok(ws) => ws,
                Outcome::Stop(_) => &run.start,
            };
            let backward = golden(path, end, true, run.fuel, run.budget);
            for (i, lang) in ["c", "rust"].iter().enumerate() {
                bodies[i] += &case(lang, &paths, &run.start, &forward, false);
                bodies[i] += &case(lang, &paths, end, &backward, true);
            }
        }
        for (i, lang) in ["c", "rust"].iter().enumerate() {
            let r = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
            assert_eq!(r.code, Exit::Ok, "{r:?}");
            compile(lang, &r.out, &bodies[i]);
        }
    }
}

#[test]
fn bindgen_unsupported_kernels_fail_without_output() {
    for (file, message) in [
        ("scoped/q16_import.rc", "import"),
        ("rec_in_loop.rc", "recursive"),
        ("memory/array_reverse.rc", "raw data memory"),
    ] {
        let path = examples_dir().join(file);
        let r = recant(&["bindgen", path.to_str().expect("path"), "--lang", "c"]);
        assert_ne!(r.code, Exit::Ok, "{r:?}");
        assert!(r.err.contains(message), "{r:?}");
        assert!(r.out.is_empty());
    }
}

#[test]
fn bindgen_disambiguates_struct_collisions_and_rejects_c_macros_and_hardlinks() {
    let dir = Temp::new("bindgen-r1");
    std::fs::create_dir_all(dir.path()).expect("mkdir");
    let cases = [
        (
            "scalar_before",
            "struct S { b }\na__b\nstruct S a\nprocedure main\n  a.b += 10;\n  a__b += 20\n",
            "s.a.b = 1; s.a__b = 2;\nassert(k_forward(&s) == 0);\nassert(s.a.b == 11 && s.a__b == 22 && s.recant_slots[0] == 0);\nassert(k_backward(&s) == 0);\nassert(s.a.b == 1 && s.a__b == 2);\n",
            "s.a.b = 1; s.a__b = 2;\nassert_eq!(k_forward(&mut s), Ok(()));\nassert_eq!((s.a.b, s.a__b, s.recant_slots[0]), (11, 22, 0));\nassert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!((s.a.b, s.a__b), (1, 2));\n",
        ),
        (
            "scalar_after",
            "struct S { b }\nstruct S a\na__b\nprocedure main\n  a.b += 10;\n  a__b += 20\n",
            "s.a.b = 1; s.a__b = 2;\nassert(k_forward(&s) == 0);\nassert(s.a.b == 11 && s.a__b == 22 && s.recant_slots[0] == 0);\nassert(k_backward(&s) == 0);\nassert(s.a.b == 1 && s.a__b == 2);\n",
            "s.a.b = 1; s.a__b = 2;\nassert_eq!(k_forward(&mut s), Ok(()));\nassert_eq!((s.a.b, s.a__b, s.recant_slots[0]), (11, 22, 0));\nassert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!((s.a.b, s.a__b), (1, 2));\n",
        ),
        (
            "nested_collision",
            "struct Inner { c }\nstruct Outer { struct Inner b, b__c }\nstruct Outer a\nprocedure main\n  a.b.c += 11;\n  a.b__c += 22\n",
            "s.a.b.c = 1; s.a.b__c = 2;\nassert(k_forward(&s) == 0);\nassert(s.a.b.c == 12 && s.a.b__c == 24 && s.recant_slots[0] == 0);\nassert(k_backward(&s) == 0);\nassert(s.a.b.c == 1 && s.a.b__c == 2);\n",
            "s.a.b.c = 1; s.a.b__c = 2;\nassert_eq!(k_forward(&mut s), Ok(()));\nassert_eq!((s.a.b.c, s.a.b__c, s.recant_slots[0]), (12, 24, 0));\nassert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!((s.a.b.c, s.a.b__c), (1, 2));\n",
        ),
        (
            "array_collision",
            "struct S { array b[2] }\nstruct S a\narray a__b[2]\nx y\nprocedure main\n  x ^= a.b[0];\n  y ^= a__b[1]\n",
            "s.a.b[0] = 7; s.a__b[1] = 9;\nassert(k_forward(&s) == 0);\nassert(s.x == 7 && s.y == 9);\nassert(k_backward(&s) == 0);\nassert(s.x == 0 && s.y == 0);\n",
            "s.a.b[0] = 7; s.a__b[1] = 9;\nassert_eq!(k_forward(&mut s), Ok(()));\nassert_eq!((s.x, s.y), (7, 9));\nassert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!((s.x, s.y), (0, 0));\n",
        ),
        (
            "param_collision",
            "struct S { b }\nstruct S a\nprocedure f(a__b)\n  a__b += 1\nprocedure main\n  call f(a.b)\n",
            "s.a.b = 5;\nassert(k_forward(&s) == 0);\nassert(s.a.b == 6 && s.recant_slots[0] == 0);\nassert(k_backward(&s) == 0);\nassert(s.a.b == 5);\n",
            "s.a.b = 5;\nassert_eq!(k_forward(&mut s), Ok(()));\nassert_eq!((s.a.b, s.recant_slots[0]), (6, 0));\nassert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!(s.a.b, 5);\n",
        ),
        (
            "param_local_collision",
            "struct S { b }\nstruct S a\nprocedure f(a__b)\n  a__b += 1\nprocedure main\n  local a__b = 0 do\n    a__b += 100\n  delocal a__b = 100;\n  a.b += 1\n",
            "s.a.b = 10;\nassert(k_forward(&s) == 0);\nassert(s.a.b == 11 && s.recant_slots[0] == 0);\nassert(k_backward(&s) == 0);\nassert(s.a.b == 10);\n",
            "s.a.b = 10;\nassert_eq!(k_forward(&mut s), Ok(()));\nassert_eq!((s.a.b, s.recant_slots[0]), (11, 0));\nassert_eq!(k_backward(&mut s), Ok(()));\nassert_eq!(s.a.b, 10);\n",
        ),
    ];
    for (label, src, c_body, rs_body) in cases {
        let rc = dir.path().join(format!("{label}.rc"));
        std::fs::write(&rc, src).expect("write rc");
        let h = dir.path().join(format!("{label}.h"));
        let r = recant(&[
            "bindgen",
            rc.to_str().unwrap(),
            "--lang",
            "c",
            "--name",
            "k",
            "--out",
            h.to_str().unwrap(),
        ]);
        assert_eq!(r.code, Exit::Ok, "{label} c: {r:?}");
        let c_driver = dir.path().join(format!("{label}.c"));
        let c_bin = dir.path().join(format!("{label}_c"));
        std::fs::write(
            &c_driver,
            format!("#include <assert.h>\n#include \"{label}.h\"\nint main(void) {{\nKState s = {{0}};\n{c_body}return 0;\n}}\n"),
        )
        .expect("write c driver");
        native(
            Command::new("cc")
                .args(["-std=c99", "-Wall", "-Wextra", "-Werror", "-pedantic"])
                .arg(&c_driver)
                .arg("-o")
                .arg(&c_bin),
        );
        native(&mut Command::new(&c_bin));

        let rs_mod = dir.path().join(format!("{label}.rs"));
        let r = recant(&[
            "bindgen",
            rc.to_str().unwrap(),
            "--lang",
            "rust",
            "--name",
            "k",
            "--out",
            rs_mod.to_str().unwrap(),
        ]);
        assert_eq!(r.code, Exit::Ok, "{label} rust: {r:?}");
        let rs_driver = dir.path().join(format!("{label}_main.rs"));
        let rs_bin = dir.path().join(format!("{label}_rs"));
        std::fs::write(
            &rs_driver,
            format!(
                "#![forbid(unsafe_code)]\n#[path = \"{label}.rs\"]\nmod gen;\nuse gen::*;\nfn main() {{\nlet mut s = KState::default();\n{rs_body}}}\n"
            ),
        )
        .expect("write rs driver");
        native(
            Command::new("rustc")
                .args(["--edition", "2021", "-D", "warnings"])
                .arg(&rs_driver)
                .arg("-o")
                .arg(&rs_bin),
        );
        native(&mut Command::new(&rs_bin));
    }

    for macro_name in [
        "SIZE_MAX",
        "INT32_MAX",
        "INT32_MIN",
        "UINT8_MAX",
        "PTRDIFF_MAX",
        "offsetof",
    ] {
        let rc = dir.path().join(format!("macro_{macro_name}.rc"));
        std::fs::write(
            &rc,
            format!("{macro_name}\nprocedure main\n  {macro_name} += 1\n"),
        )
        .expect("write macro rc");
        let r = recant(&["bindgen", rc.to_str().unwrap(), "--lang", "c"]);
        assert_ne!(r.code, Exit::Ok, "{macro_name}: {r:?}");
        assert!(r.err.contains("unsupported host identifier"), "{r:?}");
    }

    let orig = dir.path().join("orig.rc");
    let link = dir.path().join("hardlink.rc");
    std::fs::write(&orig, "x\nprocedure main\n  x += 1\n").expect("write orig");
    std::fs::hard_link(&orig, &link).expect("hardlink");
    let r = recant(&[
        "bindgen",
        orig.to_str().unwrap(),
        "--lang",
        "c",
        "--out",
        link.to_str().unwrap(),
    ]);
    assert_eq!(r.code, Exit::Usage, "{r:?}");
    assert_eq!(
        std::fs::read_to_string(&orig).expect("read orig"),
        "x\nprocedure main\n  x += 1\n"
    );
    let _ = std::fs::remove_dir_all(dir.path());
}

fn layout_assertions(kernel: &str, lang: &str) -> String {
    let (size, fields): (usize, &[(&str, usize)]) = match kernel {
        "with_feistel" => (
            88,
            &[
                ("b", 0),
                ("keys", 8),
                ("recant_slots", 24),
                ("recant_flags", 52),
            ],
        ),
        "typed_packet" => (
            120,
            &[
                ("pkt", 0),
                ("out_seq", 36),
                ("out_half", 40),
                ("alert", 44),
                ("recant_slots", 48),
                ("recant_flags", 64),
            ],
        ),
        "frame_struct" => (
            80,
            &[
                ("f", 0),
                ("key", 36),
                ("recant_slots", 40),
                ("recant_flags", 52),
            ],
        ),
        _ => unreachable!(),
    };
    let mut out = if lang == "c" {
        format!("assert(sizeof(KernelState) == {size});\n")
    } else {
        format!("assert_eq!(std::mem::size_of::<KernelState>(), {size});\n")
    };
    for (field, offset) in fields {
        out += &if lang == "c" {
            format!("assert(offsetof(KernelState, {field}) == {offset});\n")
        } else {
            format!("assert_eq!(std::mem::offset_of!(KernelState, {field}), {offset});\n")
        };
    }
    out
}
