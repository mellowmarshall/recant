use crate::bindgen_native::{compile_with_c_flags, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_fn_records.rc");

fn engines(file: &Temp, expected: u32) {
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    for lang in ["c", "rust", "python"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        for name in [
            "make_point",
            "make_line",
            "divmod",
            "shift_point",
            "wrap_pair",
            "ORIGIN",
            "SHIFTED",
            "PAIR",
            "PTS",
            "PAIRS",
        ] {
            assert!(!binding.out.contains(name), "constant leaked: {name}");
        }
        if lang == "python" {
            let source = Temp::with(
                "const-fn-records.py",
                &format!(
                    "{}\nfrom copy import deepcopy\ns = KernelState()\nbefore = deepcopy(s)\nassert kernel_forward(s) is None\nassert s.out == {expected}\nassert kernel_backward(s) is None\nassert s == before\n",
                    binding.out
                ),
            );
            native(
                Command::new("python3")
                    .args(["-I", "-S", "-B"])
                    .arg(source.path()),
            );
            continue;
        }
        let body = if lang == "c" {
            format!(
                "KernelState s = {{0}}; KernelState before = s; assert(kernel_forward(&s) == 0); assert(s.out == {expected}); assert(kernel_backward(&s) == 0); assert(memcmp(&s, &before, sizeof(s)) == 0);"
            )
        } else {
            format!(
                "let mut s = KernelState::default(); let before = s.clone(); assert_eq!(kernel_forward(&mut s), Ok(())); assert_eq!(s.out, {expected}); assert_eq!(kernel_backward(&mut s), Ok(())); assert_eq!(s, before);"
            )
        };
        compile_with_c_flags(
            lang,
            &format!(
                "{}{}",
                if lang == "c" {
                    "#include <string.h>\n"
                } else {
                    ""
                },
                binding.out
            ),
            &body,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

#[test]
fn const_fn_records_five_engines_showcase() {
    engines(&Temp::with("const-fn-records.rc", SHOWCASE), 8);
}

#[test]
fn const_fn_records_five_engines_imports() {
    let library = Temp::with(
        "const-fn-records-lib.rc",
        "edition \"2027\"\nstruct Point { x: u32, y: u32 }\ntype Pair = (u32, u32)\ntype P = Point\nconst fn make_point(x: u32, y: u32) -> P { Point { x: x, y: y } }\nconst fn shift_point(a: P) -> P { let mut b = a; b.x += 1; b }\nconst fn divmod(n: u32, d: u32) -> Pair { (n / d, n % d) }\n",
    );
    let name = library.path().file_name().unwrap().to_str().unwrap();
    for alias in [false, true] {
        let (suffix, prefix) = if alias {
            (" as lib", "lib::")
        } else {
            ("", "")
        };
        let file = Temp::with(
            "const-fn-records-import.rc",
            &format!(
                "edition \"2027\"\nimport \"{name}\"{suffix}\nconst ORIGIN: {prefix}Point = {prefix}make_point(1, 2)\nconst PTS: [{prefix}P; 4] = [{prefix}shift_point({prefix}make_point(i, i + 1)) for i in 0..4]\nconst PAIR: {prefix}Pair = {prefix}divmod(17, 5)\nconst LITERAL: {prefix}Point = {prefix}shift_point({prefix}Point {{ x: 9, y: 4 }})\nout: u32\np: {prefix}Point\nt: {prefix}Pair\nfn main() {{ p ^= ORIGIN; p += PTS[2]; p -= PTS[2]; p ^= ORIGIN; t ^= PAIR; t ^= PAIR; out += {prefix}make_point(3, 4).x + {prefix}divmod(17, 5).1 + LITERAL.x }}\n// run: [0, 0, 0, 0, 0] -> [15, 0, 0, 0, 0]\n"
            ),
        );
        engines(&file, 15);
    }
}

#[test]
fn const_fn_records_tools() {
    let file = Temp::with("const-fn-records-tools.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["lint", path, "--json"],
        vec!["fmt", "--check", path],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        if args[0] == "doc" {
            assert!(
                result
                    .out
                    .contains("const fn make_point(x: u32, y: u32) -> Point"),
                "{result:?}"
            );
            assert!(
                result
                    .out
                    .contains("const fn divmod(n: u32, d: u32) -> Pair"),
                "{result:?}"
            );
        }
    }
}
