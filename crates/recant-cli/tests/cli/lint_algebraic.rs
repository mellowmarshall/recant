use crate::support::{Ran, Temp, recant};
use recant_cli::exit::Exit;
use std::fs;
use std::path::Path;

fn command(cmd: &str, path: &Path, flags: &[&str]) -> Ran {
    let mut args = vec![cmd, path.to_str().unwrap()];
    args.extend_from_slice(flags);
    recant(&args)
}

#[derive(Debug)]
enum JVal {
    Null,
    Bool(bool),
    Num(i64),
    Str,
    Arr(Vec<JVal>),
    Obj(Vec<(String, JVal)>),
}

impl JVal {
    fn get(&self, key: &str) -> Option<&JVal> {
        match self {
            JVal::Obj(fs) => fs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn as_bool(&self) -> bool {
        match *self {
            JVal::Bool(b) => b,
            _ => panic!("expected bool, got {self:?}"),
        }
    }
    fn as_i64(&self) -> i64 {
        match *self {
            JVal::Num(n) => n,
            _ => panic!("expected int, got {self:?}"),
        }
    }
    fn as_arr(&self) -> &[JVal] {
        match self {
            JVal::Arr(xs) => xs,
            _ => panic!("expected array, got {self:?}"),
        }
    }
}

fn parse_json(text: &str) -> JVal {
    let b = text.as_bytes();
    let mut i = 0usize;
    fn ws(b: &[u8], i: &mut usize) {
        while *i < b.len() && b[*i].is_ascii_whitespace() {
            *i += 1;
        }
    }
    fn str_lit(b: &[u8], i: &mut usize) -> String {
        assert_eq!(b[*i], b'"');
        *i += 1;
        let mut s = String::new();
        while *i < b.len() && b[*i] != b'"' {
            if b[*i] == b'\\' {
                *i += 1;
                s.push(b[*i] as char);
            } else {
                s.push(b[*i] as char);
            }
            *i += 1;
        }
        assert_eq!(b[*i], b'"');
        *i += 1;
        s
    }
    fn val(b: &[u8], i: &mut usize) -> JVal {
        ws(b, i);
        match b[*i] {
            b'{' => {
                *i += 1;
                let mut fs = Vec::new();
                ws(b, i);
                if b[*i] == b'}' {
                    *i += 1;
                    return JVal::Obj(fs);
                }
                loop {
                    ws(b, i);
                    let k = str_lit(b, i);
                    ws(b, i);
                    assert_eq!(b[*i], b':');
                    *i += 1;
                    let v = val(b, i);
                    fs.push((k, v));
                    ws(b, i);
                    if b[*i] == b',' {
                        *i += 1;
                    } else {
                        assert_eq!(b[*i], b'}');
                        *i += 1;
                        return JVal::Obj(fs);
                    }
                }
            }
            b'[' => {
                *i += 1;
                let mut xs = Vec::new();
                ws(b, i);
                if b[*i] == b']' {
                    *i += 1;
                    return JVal::Arr(xs);
                }
                loop {
                    xs.push(val(b, i));
                    ws(b, i);
                    if b[*i] == b',' {
                        *i += 1;
                    } else {
                        assert_eq!(b[*i], b']');
                        *i += 1;
                        return JVal::Arr(xs);
                    }
                }
            }
            b'"' => {
                let _ = str_lit(b, i);
                JVal::Str
            }
            b't' => {
                assert!(b[*i..].starts_with(b"true"));
                *i += 4;
                JVal::Bool(true)
            }
            b'f' => {
                assert!(b[*i..].starts_with(b"false"));
                *i += 5;
                JVal::Bool(false)
            }
            b'n' => {
                assert!(b[*i..].starts_with(b"null"));
                *i += 4;
                JVal::Null
            }
            _ => {
                let start = *i;
                if b[*i] == b'-' {
                    *i += 1;
                }
                while *i < b.len() && b[*i].is_ascii_digit() {
                    *i += 1;
                }
                let n: i64 = std::str::from_utf8(&b[start..*i]).unwrap().parse().unwrap();
                JVal::Num(n)
            }
        }
    }
    let out = val(b, &mut i);
    ws(b, &mut i);
    assert_eq!(i, b.len(), "trailing json: {text}");
    out
}

fn check_lint_json(result: &Ran, check: impl FnOnce(&JVal)) {
    let parsed = parse_json(&result.out);
    check(&parsed);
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
    check_lint_json(&result, |s| {
        assert!(s.get("ok").unwrap().as_bool(), "{result:?}");
        assert!(s.get("fixed_count").unwrap().as_i64() > 0, "{result:?}");
        assert!(
            s.get("lints")
                .unwrap()
                .as_arr()
                .iter()
                .all(|i| i.get("fixed").unwrap().as_bool()),
            "{result:?}"
        );
    });
    let after = command("test", file.path(), &["--engine", "both"]);
    assert_eq!(after.code, Exit::Ok, "{source}\n{after:?}");
    let text = fs::read_to_string(file.path()).unwrap();
    let again = command("lint", file.path(), &["--rule", rules, "--fix", "--json"]);
    assert_eq!(again.code, Exit::Ok, "{again:?}");
    check_lint_json(&again, |s| {
        assert!(s.get("lints").unwrap().as_arr().is_empty(), "{again:?}");
        assert_eq!(s.get("fixed_count").unwrap().as_i64(), 0, "{again:?}");
    });
    assert_eq!(fs::read_to_string(file.path()).unwrap(), text);
    text
}

#[test]
fn lint_algebraic_zero_updates_both_editions() {
    for modern in [false, true] {
        let rotations = ["rotl=", "rotr="];
        for op in ["+=", "-=", "^=", rotations[0], rotations[1]] {
            for zero in ["0", "0x0", "0b0", "(0)", "((0))"] {
                let source = format!(
                    "{}// run: [7, 3] -> [7, 3]\n",
                    program(modern, &format!("x {op} {zero} // retained"))
                );
                let text = fixed(&source, "zero-update");
                assert!(!text.contains(op), "{text}");
                assert!(text.contains("// retained"), "{text}");
                assert_eq!(text.contains("skip"), !modern, "{text}");
            }
        }
    }
}

#[test]
fn lint_algebraic_typed_zero_fields_and_tuples() {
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
        let source = if modern {
            format!("edition \"2027\"\n{header}fn main() {{ {body} }}\n")
        } else {
            format!("{header}procedure main\n {body}\n")
        };
        let source = format!("{source}// run: {state} -> {state}\n");
        let text = fixed(&source, "zero-update,inverse-pair");
        assert!(
            !text.contains("+=") && !text.contains("<=>") && !text.contains("-="),
            "{text}"
        );
    }
}

#[test]
fn lint_algebraic_inverse_pairs_and_separators() {
    for modern in [false, true] {
        let (left, right) = ("rotl=", "rotr=");
        for (a, b) in [
            ("x += y".to_owned(), "x -= y".to_owned()),
            ("x -= y".into(), "x += y".into()),
            ("x ^= (y + 1)".into(), "x ^= (y + 1)".into()),
            (format!("x {left} y"), format!("x {right} y")),
            (format!("x {right} y"), format!("x {left} y")),
            ("x <=> y".into(), "x <=> y".into()),
            ("x <=> y".into(), "y <=> x".into()),
        ] {
            let separators = if modern {
                vec!["; ", "\n", ";\n"]
            } else {
                vec!["; ", ";\n"]
            };
            for separator in separators {
                for (prefix, suffix) in [
                    ("", ""),
                    ("y += 1; ", ""),
                    ("", "; y += 1"),
                    ("y += 1; ", "; y += 1"),
                ] {
                    let body = format!("{prefix}{a}{separator}{b}{suffix}");
                    let end_y =
                        3 + usize::from(!prefix.is_empty()) + usize::from(!suffix.is_empty());
                    let source =
                        format!("{}// run: [7, 3] -> [7, {end_y}]\n", program(modern, &body));
                    let text = fixed(&source, "inverse-pair,double-swap");
                    assert!(!text.contains(&a) && !text.contains(&b), "{text}");
                }
            }
        }
        let body = "x += // operand\n y; // between\n x -= y // after";
        let source = format!("{}// run: [7, 3] -> [7, 3]\n", program(modern, body));
        let text = fixed(&source, "inverse-pair");
        for note in ["// operand", "// between", "// after"] {
            assert_eq!(text.matches(note).count(), 1, "{text}");
        }
    }
}

#[test]
fn lint_algebraic_partial_expressions_and_calls_remain() {
    for modern in [false, true] {
        for op in ["/", "%", "/$", "%$"] {
            let source = if modern {
                format!(
                    "edition \"2027\"\nx: u32\na: u32\nb: u32\nfn main() {{ x += a {op} b; x -= a {op} b }}\n"
                )
            } else {
                format!("x a b\nprocedure main\n x += a {op} b; x -= a {op} b\n")
            };
            let source = if modern && op.contains('$') {
                source.replace(": u32", ": i32")
            } else {
                source
            };
            let source = format!(
                "{source}// run: [7, 12, 3] -> [7, 12, 3]\n// run: [7, 12, 0] -> stop SAssert\n"
            );
            unchanged(&source);
        }
        let source = if modern {
            "edition \"2027\"\nx: u32\nfn f() { x += 1 }\nfn main() { cant f(); recant f() }\n"
        } else {
            "x\nprocedure f\n x += 1\nprocedure main\n call f; uncall f\n"
        };
        unchanged(&format!("{source}// run: [7] -> [7]\n"));
        let source = format!(
            "{}// run: [7, 3] -> [5, 3]\n",
            program(modern, "x += 1; x -= 3")
        );
        unchanged(&source);
    }
}

fn unchanged(source: &str) {
    let file = Temp::with("algebraic-unsafe.rc", source);
    let before = command("test", file.path(), &["--engine", "both"]);
    assert_eq!(before.code, Exit::Ok, "{source}\n{before:?}");
    let result = command(
        "lint",
        file.path(),
        &["--fix", "--json", "--rule", "zero-update,inverse-pair"],
    );
    assert_eq!(result.code, Exit::Ok, "{source}\n{result:?}");
    check_lint_json(&result, |s| {
        assert!(s.get("lints").unwrap().as_arr().is_empty(), "{result:?}");
        assert_eq!(s.get("fixed_count").unwrap().as_i64(), 0, "{result:?}");
    });
    assert_eq!(fs::read_to_string(file.path()).unwrap(), source);
    assert_eq!(command("test", file.path(), &["--engine", "both"]), before);
}

#[test]
fn lint_algebraic_indexed_access_keeps_bounds_checks() {
    for body in ["a[i] += 0", "a[i] <=> a[i]", "x += a[i]; x -= a[i]"] {
        let source =
            format!("edition \"2027\"\na: [u32; 2]\ni: u32\nx: u32\nfn main() {{ {body} }}\n");
        let file = Temp::with("indexed.rc", &source);
        let parsed = recant_syntax::parse_file_checked(file.path(), &source).unwrap();
        let mut start = vec![0; parsed.vars.len()];
        start[0] = 3;
        let source = format!("{source}// run: {start:?} m [0, 0] -> stop SAssert\n");
        unchanged(&source);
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
        check_lint_json(&result, |s| {
            assert_eq!(s.get("fixed_count").unwrap().as_i64(), 0, "{result:?}");
            let lints = s.get("lints").unwrap().as_arr();
            assert_eq!(lints.len(), 1, "{result:?}");
            assert!(!lints[0].get("fixed").unwrap().as_bool(), "{result:?}");
        });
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

#[test]
fn lint_algebraic_raw_memory_and_different_operands_remain() {
    for modern in [false, true] {
        for body in ["x <=> m[y]; x <=> m[y]", "x ^= m[y]; x ^= m[y]"] {
            let source = format!(
                "{}// run: [7, 3] m [0] -> stop SMem\n",
                program(modern, body).replace(": u32", "")
            );
            unchanged(&source);
        }
        let source = format!(
            "{}// run: [7, 3] -> [7, 3]\n",
            program(modern, "x += y; x -= (y)")
        );
        unchanged(&source);
    }
}

#[test]
fn lint_algebraic_blocks_and_comments_keep_boundaries() {
    for modern in [false, true] {
        let body = if modern {
            "if y != 0 { x += 0; // zero\n x += y; // pair\n x -= y }\n x += 1"
        } else {
            "if y then x += 0; // zero\n x += y; // pair\n x -= y fi;\n x += 1"
        };
        let source = format!(
            "{}// run: [7, 3] -> [8, 3]\n// run: [7, 0] -> [8, 0]\n",
            program(modern, body)
        );
        let text = fixed(&source, "zero-update,inverse-pair");
        assert!(text.contains("x += 1"));
        assert_eq!(text.matches("// zero").count(), 1);
        assert_eq!(text.matches("// pair").count(), 1);
        let body = if modern {
            "if y != 0 { x += y }\n x -= y"
        } else {
            "if y then x += y fi; x -= y"
        };
        unchanged(&format!(
            "{}// run: [7, 3] -> [7, 3]\n",
            program(modern, body)
        ));
    }
}
