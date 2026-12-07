use crate::bindgen_native::native;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SHOWCASE: &str = include_str!("../../../../spec/lang/ed2027/const_struct_assign.rc");

fn erased(text: &str) {
    for name in ["BASE", "RESULT", "combine", "const fn", "..seed", "rotl="] {
        assert!(!text.contains(name), "constant leaked: {name}\n{text}");
    }
}

#[test]
fn const_struct_assign_showcase_engines_and_bindings() {
    let file = Temp::with("const-struct-assign.rc", SHOWCASE);
    let path = file.path().to_str().unwrap();
    let result = recant(&["test", path, "--engine", "both"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    erased(&mir.out);
    for lang in ["c", "cpp", "rust", "python", "go", "ts", "js"] {
        let result = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(result.code, Exit::Ok, "{lang}: {result:?}");
        erased(&result.out);
        match lang {
            "python" => {
                let script = Temp::with(
                    "struct-assign.py",
                    &format!(
                        "{}\nfrom copy import deepcopy\ns = KernelState()\nbefore = deepcopy(s)\nassert kernel_forward(s) is None\nassert s.out == 27\nassert kernel_backward(s) is None\nassert s == before\n",
                        result.out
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
                    &format!("struct-assign.{ext}"),
                    &format!(
                        "{}\nimport assert from 'node:assert/strict';\nconst s = createKernelState(); const before = structuredClone(s); assert.equal(kernel_forward(s), undefined); assert.equal(s.out, 27); assert.equal(kernel_backward(s), undefined); assert.deepEqual(s, before);\n",
                        result.out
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
