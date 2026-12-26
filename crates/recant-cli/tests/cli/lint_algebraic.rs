use crate::lint_json::parse_json;
use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

fn command(cmd: &str, path: &Path, flags: &[&str]) -> Ran {
    let mut args = vec![cmd, path.to_str().unwrap()];
    args.extend_from_slice(flags);
    recant(&args)
}

fn program(modern: bool, body: &str) -> String {
    if modern {
        format!("edition \"2027\"\nx: u32\ny: u32\nfn main() {{\n  {body}\n}}\n")
    } else {
        format!("x y\nprocedure main\n  {body}\n")
    }
}

fn fixed(source: &str, rules: &str) -> String {
    let file = Temp::with("algebraic.rc", source);
    let before = command("test", file.path(), &["--engine", "both"]);
    assert_eq!(before.code, Exit::Ok, "{source}\n{before:?}");
    let detected = command("lint", file.path(), &["--rule", rules, "--json"]);
    assert_eq!(detected.code, Exit::Diagnostics, "{source}\n{detected:?}");
    let result = command("lint", file.path(), &["--rule", rules, "--fix", "--json"]);
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
    let s = parse_json(&result.out);
    assert!(s.field("ok").as_bool(), "{result:?}");
    assert!(s.field("fixed_count").as_i64() > 0, "{result:?}");
    assert!(
        s.field("lints")
            .as_arr()
            .iter()
            .all(|i| i.field("fixed").as_bool()),
        "{result:?}"
    );
    let after = command("test", file.path(), &["--engine", "both"]);
    assert_eq!(after.code, Exit::Ok, "{source}\n{after:?}");
    let text = fs::read_to_string(file.path()).unwrap();
    let again = command("lint", file.path(), &["--rule", rules, "--fix", "--json"]);
    assert_eq!(again.code, Exit::Ok, "{again:?}");
    let s = parse_json(&again.out);
    assert!(s.field("lints").as_arr().is_empty(), "{again:?}");
    assert_eq!(s.field("fixed_count").as_i64(), 0, "{again:?}");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), text);
    text
}

fn unchanged(source: &str) {
    let file = Temp::with("algebraic-kept.rc", source);
    let before = command("test", file.path(), &["--engine", "both"]);
    assert_eq!(before.code, Exit::Ok, "{source}\n{before:?}");
    let result = command(
        "lint",
        file.path(),
        &["--fix", "--json", "--rule", "zero-update,inverse-pair"],
    );
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
    let s = parse_json(&result.out);
    assert!(s.field("lints").as_arr().is_empty(), "{result:?}");
    assert_eq!(s.field("fixed_count").as_i64(), 0, "{result:?}");
    assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
    assert_eq!(command("test", file.path(), &["--engine", "both"]), before);
}

#[test]
fn lint_algebraic_zero_updates_typed_fields_and_tuples() {
    for modern in [false, true] {
        for op in ["+=", "-=", "^=", "rotl=", "rotr="] {
            let source = format!(
                "{}// run: [7, 3] -> [7, 3]\n",
                program(modern, &format!("x {op} 0 // retained"))
            );
            let text = fixed(&source, "zero-update");
            assert!(!text.contains(op), "{text}");
            assert!(text.contains("// retained"), "{text}");
            assert_eq!(text.contains("skip"), !modern, "{text}");
        }
        for zero in ["0x0", "0b0", "(0)", "((0))"] {
            let source = format!(
                "{}// run: [7, 3] -> [7, 3]\n",
                program(modern, &format!("x += {zero}"))
            );
            assert!(!fixed(&source, "zero-update").contains("+="));
        }
    }
    for (ty, zero, state) in [
        ("u8", "0 as u8", "[7]"),
        ("i8", "0 as i8", "[7]"),
        ("u16", "0 as u16", "[7]"),
        ("i16", "0 as i16", "[7]"),
        ("u32", "0 as u32", "[7]"),
        ("i32", "0 as i32", "[7]"),
        ("u64", "0 as u64", "[7, 0]"),
        ("i64", "0 as i64", "[7, 0]"),
    ] {
        let source = format!(
            "edition \"2027\"\nx: {ty}\nfn main() {{ x += ({zero}) }}\n// run: {state} -> {state}\n"
        );
        assert!(!fixed(&source, "zero-update").contains("+="));
    }
    for (header, place, modern, state) in [
        (
            "struct Pair { x: u32, y: u32 }\np: Pair\n",
            "p.x",
            true,
            "[7, 3]",
        ),
        ("p: ((u32, u32), u32)\n", "p.0.1", true, "[2, 7, 3]"),
        (
            "struct Pair { u32 x, u32 y }\nstruct Pair p\n",
            "p.x",
            false,
            "[7, 3]",
        ),
    ] {
        let body = format!("{place} += 0; {place} += 3; {place} -= 3");
        let base = if modern {
            format!("edition \"2027\"\n{header}fn main() {{ {body} }}\n")
        } else {
            format!("{header}procedure main\n {body}\n")
        };
        let src = format!("{base}// run: {state} -> {state}\n");
        let text = fixed(&src, "zero-update,inverse-pair");
        assert!(
            !text.contains("+=") && !text.contains("<=>") && !text.contains("-="),
            "{text}"
        );
    }
}

#[test]
fn lint_algebraic_inverse_pairs_blocks_and_comments() {
    for modern in [false, true] {
        for (a, b) in [
            ("x += y", "x -= y"),
            ("x -= y", "x += y"),
            ("x ^= (y + 1)", "x ^= (y + 1)"),
            ("x rotl= y", "x rotr= y"),
            ("x rotr= y", "x rotl= y"),
            ("x <=> y", "x <=> y"),
            ("x <=> y", "y <=> x"),
        ] {
            let source = format!(
                "{}// run: [7, 3] -> [7, 3]\n",
                program(modern, &format!("{a}; {b}"))
            );
            let text = fixed(&source, "inverse-pair,double-swap");
            assert!(!text.contains(a) && !text.contains(b), "{text}");
        }
        let separators: &[&str] = if modern {
            &["; ", "\n", ";\n"]
        } else {
            &["; ", ";\n"]
        };
        for sep in separators {
            for (prefix, suffix) in [("", ""), ("y += 1; ", ""), ("y += 1; ", "; y += 1")] {
                let end_y = 3 + usize::from(!prefix.is_empty()) + usize::from(!suffix.is_empty());
                let body = format!("{prefix}x += y{sep}x -= y{suffix}");
                let source = format!("{}// run: [7, 3] -> [7, {end_y}]\n", program(modern, &body));
                let text = fixed(&source, "inverse-pair");
                assert!(
                    !text.contains("x += y") && !text.contains("x -= y"),
                    "{text}"
                );
            }
        }
        let commented = "x += // operand\n y; // between\n x -= y // after";
        let src = format!("{}// run: [7, 3] -> [7, 3]\n", program(modern, commented));
        let text = fixed(&src, "inverse-pair");
        for note in ["// operand", "// between", "// after"] {
            assert_eq!(text.matches(note).count(), 1, "{text}");
        }
        let block = if modern {
            "if y != 0 { x += 0; // zero\n x += y; // pair\n x -= y }\n x += 1"
        } else {
            "if y then x += 0; // zero\n x += y; // pair\n x -= y fi;\n x += 1"
        };
        let src = format!(
            "{}// run: [7, 3] -> [8, 3]\n// run: [7, 0] -> [8, 0]\n",
            program(modern, block)
        );
        let text = fixed(&src, "zero-update,inverse-pair");
        assert!(text.contains("x += 1"));
        assert_eq!(text.matches("// zero").count(), 1);
        assert_eq!(text.matches("// pair").count(), 1);
        let cross = if modern {
            "if y != 0 { x += y }\n x -= y"
        } else {
            "if y then x += y fi; x -= y"
        };
        let src = format!("{}// run: [7, 3] -> [7, 3]\n", program(modern, cross));
        unchanged(&src);
    }
}

#[test]
fn lint_algebraic_partial_exprs_raw_memory_and_indexed_bounds_remain() {
    for modern in [false, true] {
        for op in ["/", "%", "/$", "%$"] {
            let base = if modern {
                format!(
                    "edition \"2027\"\nx: u32\na: u32\nb: u32\nfn main() {{ x += a {op} b; x -= a {op} b }}\n"
                )
            } else {
                format!("x a b\nprocedure main\n x += a {op} b; x -= a {op} b\n")
            };
            let base = if modern && op.contains('$') {
                base.replace(": u32", ": i32")
            } else {
                base
            };
            let src = format!(
                "{base}// run: [7, 12, 3] -> [7, 12, 3]\n// run: [7, 12, 0] -> stop SAssert\n"
            );
            unchanged(&src);
        }
        let call_src = if modern {
            "edition \"2027\"\nx: u32\nfn f() { x += 1 }\nfn main() { cant f(); recant f() }\n"
        } else {
            "x\nprocedure f\n x += 1\nprocedure main\n call f; uncall f\n"
        };
        let src = format!("{call_src}// run: [7] -> [7]\n");
        unchanged(&src);
        let src = format!(
            "{}// run: [7, 3] -> [5, 3]\n",
            program(modern, "x += 1; x -= 3")
        );
        unchanged(&src);
        for body in ["x <=> m[y]; x <=> m[y]", "x ^= m[y]; x ^= m[y]"] {
            let src = format!(
                "{}// run: [7, 3] m [0] -> stop SMem\n",
                program(modern, body).replace(": u32", "")
            );
            unchanged(&src);
        }
        let src = format!(
            "{}// run: [7, 3] -> [7, 3]\n",
            program(modern, "x += y; x -= (y)")
        );
        unchanged(&src);
    }
    for body in ["a[i] += 0", "a[i] <=> a[i]", "x += a[i]; x -= a[i]"] {
        let source =
            format!("edition \"2027\"\na: [u32; 2]\ni: u32\nx: u32\nfn main() {{ {body} }}\n");
        let file = Temp::with("indexed.rc", &source);
        let parsed = recant_syntax::parse_file_checked(file.path(), &source).unwrap();
        let mut start = vec![0; parsed.vars.len()];
        start[0] = 3;
        let src = format!("{source}// run: {start:?} m [0, 0] -> stop SAssert\n");
        unchanged(&src);
    }
}

#[test]
fn lint_algebraic_gate_rejects_bad_vectors() {
    for vector in ["[7, 3] -> [8, 3]", "[7, 3] -> [7, 3] with horizon"] {
        let source = format!("{}// run: {vector}\n", program(true, "x += 0"));
        let file = Temp::with("bad-vector.rc", &source);
        let result = command(
            "lint",
            file.path(),
            &["--rule", "zero-update", "--fix", "--json"],
        );
        assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
        let s = parse_json(&result.out);
        assert_eq!(s.field("fixed_count").as_i64(), 0, "{result:?}");
        let lints = s.field("lints").as_arr();
        assert_eq!(lints.len(), 1, "{result:?}");
        assert!(!lints[0].field("fixed").as_bool(), "{result:?}");
        assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
    }
    let source = program(true, "x += 0");
    let file = Temp::with("default-vector.rc", &source);
    assert_eq!(command("lint", file.path(), &["--fix"]).code, Exit::Ok);
    assert!(!fs::read_to_string(file.path()).unwrap().contains("+="));
}

#[test]
fn lint_self_swap_stays_a_well_formedness_error() {
    for modern in [false, true] {
        let source = program(modern, "x <=> x");
        let file = Temp::with("self-swap.rc", &source);
        for cmd in ["check", "lint"] {
            let flags: &[&str] = if cmd == "lint" {
                &["--fix", "--json"]
            } else {
                &[]
            };
            let result = command(cmd, file.path(), flags);
            assert_eq!(result.code, Exit::Diagnostics, "{result:?}");
            assert!(result.err.contains("R-WF-005"), "{result:?}");
            assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
        }
    }
}
