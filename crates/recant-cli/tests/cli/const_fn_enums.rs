use crate::bindgen_native::native;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_fn_enums.rc");

fn erased(text: &str) {
    for name in [
        "const fn",
        "Option::",
        "Op::",
        "Self::",
        "unwrap_or",
        "map_add",
        "make_opt",
        "shade",
        "TABLE",
        "SLOT",
        "PAIR",
        "__const_",
    ] {
        assert!(!text.contains(name), "constant leaked: {name}\n{text}");
    }
}

fn hosts(path: &str, x: u32, y: u32) {
    for lang in ["c", "cpp", "rust", "python", "go", "ts", "js"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{lang}: {binding:?}");
        erased(&binding.out);
        match lang {
            "python" => {
                let script = Temp::with(
                    "const-fn-enums.py",
                    &format!(
                        "{}\nfrom copy import deepcopy\ns = KernelState()\nbefore = deepcopy(s)\nassert kernel_forward(s) is None\nassert s.x == {x}\nassert s.y == {y}\nassert kernel_backward(s) is None\nassert s == before\n",
                        binding.out
                    ),
                );
                native(
                    Command::new("python3")
                        .args(["-I", "-S", "-B"])
                        .arg(script.path()),
                );
            }
            "js" | "ts" => {
                let ext = if lang == "js" { "mjs" } else { "ts" };
                let script = Temp::with(
                    &format!("const-fn-enums.{ext}"),
                    &format!(
                        "{}\nimport assert from 'node:assert/strict';\nconst s = createKernelState(); const before = structuredClone(s); assert.equal(kernel_forward(s), undefined); assert.equal(s.x, {x}); assert.equal(s.y, {y}); assert.equal(kernel_backward(s), undefined); assert.deepEqual(s, before);\n",
                        binding.out
                    ),
                );
                native(
                    Command::new("node")
                        .arg("--experimental-strip-types")
                        .arg(script.path()),
                );
            }
            _ => {}
        }
    }
}

#[test]
fn const_fn_enums_showcase_engines_and_bindings() {
    let file = Temp::with("const-fn-enums.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for args in [vec!["mir", path], vec!["build", path]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        erased(&result.out);
    }
    let run = recant(&["run", path, "--engine", "emu"]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    hosts(path, 89, 50);
    for args in [vec!["fmt", "--check", path], vec!["lint", path, "--json"]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
}

#[test]
fn const_fn_enums_cross_imports() {
    let library = Temp::with(
        "const-fn-enums-lib.rc",
        "edition \"2027\"\nenum Option { None, Some(u32) }\nenum Op { Nop, Add { a: u32, b: u32 } }\nconst fn make(n: u32) -> Option { if n == 0 { Option::None } else { Option::Some(n) } }\nimpl Option {\n const fn some(v: u32) -> Self { Self::Some(v) }\n const fn unwrap_or(self, d: u32) -> u32 { match self { Self::Some(v) => v, Self::None => d } }\n}\n",
    );
    let imported = Temp::with(
        "const-fn-enums-import.rc",
        &format!(
            "edition \"2027\"\nimport \"{}\" as lib\nconst A: lib::Option = lib::Option::Some(4 + 1)\nconst B: lib::Option = lib::Option::None\nconst C: lib::Op = lib::Op::Add {{ a: 3, b: 4 }}\nconst fn sum(op: lib::Op) -> u32 {{ match op {{ lib::Op::Add {{ a, b }} => a + b, lib::Op::Nop => 0 }} }}\nconst N: u32 = sum(C) + lib::Option::some(5).unwrap_or(0) + lib::make(9).unwrap_or(1) + A.unwrap_or(0) + B.unwrap_or(2)\nconst assert A != B && lib::make(5) == A\nx: u32\ny: u32\nfn main() {{\n  local o: lib::Option = lib::make(3) {{\n    if let lib::Option::Some(v) = o {{ y += v }}\n  }} delocal o = lib::Option::Some(3)\n  x += N\n}}\n// run: [0, 0, 0, 0] -> [28, 3, 0, 0]\n",
            library.path().file_name().unwrap().to_str().unwrap()
        ),
    );
    let path = imported.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    erased(&mir.out);
    hosts(path, 28, 3);
}

#[test]
fn const_fn_enums_reject_invalid_values_and_patterns() {
    for (declaration, message) in [
        (
            "const A: Option = Option::Nope(1)",
            "unknown variant `Nope`",
        ),
        ("const A: Option = Option::None(1)", "takes no payload"),
        ("const A: Option = Option::Some", "requires its payload"),
        (
            "const A: Option = Option::Some(1, 2)",
            "expects 1 payload values",
        ),
        (
            "const A: Op = Op::Add { a: 1 }",
            "missing variant field `b`",
        ),
        (
            "const A: Op = Op::Add { a: 1, b: 2, c: 3 }",
            "unknown variant field",
        ),
        (
            "const A: Op = Op::Add { a: 1, a: 2, b: 3 }",
            "duplicate or unknown",
        ),
        ("const A: Option = Option::Some(true)", "type mismatch"),
        ("const A: Option = Color::Red", "mismatched enum types"),
        ("const A: Option = 1", "expected a value of enum `Option`"),
        ("const A: Sec = Sec::A { v: 1 }", "secret constant fields"),
        (
            "const A: Option = Option { tag: 1, p0: 3 }",
            "is not a struct",
        ),
        (
            "const A: Option = Option::Some(1)\nconst B: u32 = A.p0",
            "has no fields",
        ),
        (
            "const A: Option = Option::Some(1)\nconst B: bool = A == 1",
            "non-enum value",
        ),
        (
            "const A: Option = Option::Some(1)\nconst B: bool = A == Color::Red",
            "cannot compare enum `Option` with enum `Color`",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => v } }",
            "missing variants None",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => v, Option::Some(w) => w, Option::None => 0 } }",
            "already matched",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Color::Red => 1, _ => 0 } }",
            "not a variant of the matched enum",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(a, b) => a, _ => 0 } }",
            "the pattern has 2",
        ),
        (
            "const fn f(o: Op) -> u32 { match o { Op::Add { a, z } => a, _ => 0 } }",
            "unknown variant field `z`",
        ),
        (
            "const fn f(o: Op) -> u32 { match o { Op::Add { a } => a, _ => 0 } }",
            "use `..` to discard",
        ),
        (
            "const fn f(o: Op) -> u32 { match o { Op::Add { a, a } => a, _ => 0 } }",
            "duplicate or unknown variant field `a`",
        ),
        (
            "const fn f(o: Op) -> u32 { match o { Op::Both(a, a) => a, _ => 0 } }",
            "duplicate",
        ),
        (
            "const fn f(o: Op, a: u32) -> u32 { match o { Op::Add { a, b } => a, _ => 0 } }",
            "shadow",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { Option::Some(v) => { let v = 1; v }, _ => 0 } }",
            "shadow",
        ),
        (
            "const fn f(o: Option) -> u32 { match o { _ => 1, Option::None => 2 } }",
            "unreachable",
        ),
        (
            "const fn f(n: u32) -> u32 { match n { Option::Some(v) => 1, _ => 0 } }",
            "requires an enum scrutinee",
        ),
    ] {
        let file = Temp::with(
            "const-fn-enums-reject.rc",
            &format!(
                "edition \"2027\"\nenum Color {{ Red, Green }}\nenum Option {{ None, Some(u32) }}\nenum Op {{ Nop, Add {{ a: u32, b: u32 }}, Both(u32, u32) }}\nenum Sec {{ A {{ v: secret u32 }} }}\n{declaration}\nx: u32\nfn main() {{ x += 1 }}\n"
            ),
        );
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(text.contains(message), "{declaration}: {text}");
    }
}

#[test]
fn const_fn_enums_keep_scalar_unit_tags() {
    let file = Temp::with(
        "const-fn-enums-tags.rc",
        "edition \"2027\"\nenum Color { Red, Green, Blue }\nenum Option { None, Some(u32) }\nconst T: u32 = Color::Green\nconst U: u32 = Option::Some\nconst Q = (Color::Blue, 3)\nconst Z = if T == 1 { Color::Blue } else { Color::Red }\nconst fn pick(tag: u32) -> u32 { match tag { Color::Red => 5, Color::Green => 6, _ => 7 } }\nconst fn next() -> u32 { let t = Color::Green; t + 1 }\nconst fn flip(c: Color) -> Color { let d = Color::Green; if c == d { Color::Red } else { d } }\nconst W: Color = flip(Color::Green)\nconst assert T == 1 && U == 1 && Q.0 == 2 && Z == 2 && W == Color::Red\nx: u32\nc: Color\nfn main() {\n  x += pick(T) + next() + Z\n  if c.tag == Color::Red { x += Color::Blue }\n}\n// run: [0, 0] -> [12, 0]\n",
    );
    let result = recant(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

#[test]
fn const_fn_enums_unit_variant_methods_and_cross_enum_tags() {
    let types =
        "edition \"2027\"\nenum Color { Red, Green, Blue }\nenum Option { None, Some(u32) }\n";
    let impls = "impl Option {\n const fn unwrap_or(self, d: u32) -> u32 { match self { Self::Some(v) => v, Self::None => d } }\n const fn or_else(self, d: u32) -> Self { match self { Self::None => Self::Some(d), _ => self } }\n const fn fallback() -> u32 { Self::None.unwrap_or(6) }\n}\nimpl Color { const fn code(self) -> u32 { match self { Self::Red => 1, Self::Green => 2, Self::Blue => 3 } } }\n";
    let file = Temp::with(
        "const-fn-enums-unit-methods.rc",
        &format!(
            "{types}const A: u32 = Option::None.unwrap_or(3)\nconst B: u32 = Color::Blue.code()\nconst C: u32 = Option::None.or_else(5).unwrap_or(0)\nconst T: u32 = Color::Red\nconst fn sum() -> u32 {{ Option::None.unwrap_or(7) + Color::Green.code() + Option::fallback() }}\nconst fn pick(t: u32) -> u32 {{ match t {{ Color::Red => 1, _ => 2 }} }}\nconst assert Color::Red == Color::Red && Color::Red == 0 && T == 0 && sum() == 15 && pick(T) == 1\nx: u32\ny: u32\n{impls}fn main() {{ x += A + B + C; y += sum() }}\n// run: [0, 0] -> [11, 15]\n"
        ),
    );
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    erased(&mir.out);
    for (declaration, message) in [
        (
            "const assert Color::Red == Option::None",
            "cannot compare enum `Color` with enum `Option`",
        ),
        (
            "const assert Color::Red != Option::None",
            "cannot compare enum `Color` with enum `Option`",
        ),
        (
            "const fn f() -> bool { let c = Color::Blue; c == Option::None }",
            "cannot compare enum `Color` with enum `Option`",
        ),
        (
            "const fn f() -> u32 { let c = Color::Blue; match c { Option::None => 1, _ => 2 } }",
            "pattern `Option::None` is not a variant of the matched enum `Color`",
        ),
    ] {
        let file = Temp::with(
            "const-fn-enums-cross-tags.rc",
            &format!("{types}{declaration}\nx: u32\n{impls}fn main() {{ x += 1 }}\n"),
        );
        let result = recant(&["check", file.path().to_str().unwrap()]);
        assert_ne!(result.code, Exit::Ok, "{declaration}: {result:?}");
        let text = format!("{}{}", result.out, result.err);
        assert!(
            text.contains("R-WF-017") && text.contains(message),
            "{declaration}: {text}"
        );
    }
}
