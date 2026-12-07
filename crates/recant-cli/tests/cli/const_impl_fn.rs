use crate::bindgen_native::native;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

fn erased(output: &str) {
    for name in [
        "const fn", "Point::", "norm2", "shifted", "origin", "repeat", "__const_",
    ] {
        assert!(
            !output.contains(name),
            "constant function leaked: {name}\n{output}"
        );
    }
}

fn engines(file: &Temp, expected: u32) {
    let path = file.path().to_str().unwrap();
    for args in [vec!["test", path, "--engine", "both"], vec!["mir", path]] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        erased(&result.out);
    }
    for lang in ["c", "cpp", "rust", "python", "go", "js", "ts"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        erased(&binding.out);
        if lang == "python" {
            let host = Temp::with(
                "const-impl.py",
                &format!(
                    "{}\nfrom copy import deepcopy\ns = KernelState()\nbefore = deepcopy(s)\nassert kernel_forward(s) is None\nassert s.x == {expected}\nassert kernel_backward(s) is None\nassert s == before\n",
                    binding.out
                ),
            );
            native(
                Command::new("python3")
                    .args(["-I", "-S", "-B"])
                    .arg(host.path()),
            );
        } else if matches!(lang, "js" | "ts") {
            let host = Temp::with(
                if lang == "js" {
                    "const-impl.mjs"
                } else {
                    "const-impl.ts"
                },
                &format!(
                    "{}\nimport assert from 'node:assert/strict';\nconst s = createKernelState(); const before = structuredClone(s);\nkernel_forward(s); assert.equal(s.x, {expected});\nkernel_backward(s); assert.deepEqual(s, before);\n",
                    binding.out
                ),
            );
            native(
                Command::new("node")
                    .arg("--experimental-strip-types")
                    .arg(host.path()),
            );
        }
    }
}

#[test]
fn const_impl_fn_engines_and_tools() {
    let source = include_str!("../../../../spec/lang/ed2027/const_impl_fn_showcase.rc");
    let file = Temp::with("const-impl.rc", source);
    engines(&file, 36);
    let path = file.path().to_str().unwrap();
    for args in [
        vec!["fmt", "--check", path],
        vec!["lint", path, "--json"],
        vec!["doc", path, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
        if args[0] == "doc" {
            assert!(result.out.contains("Point::norm2"), "{result:?}");
        }
    }
    let library = Temp::with(
        "const-impl-lib.rc",
        "edition \"2027\"\nstruct Point { x: u32, y: u32 }\nimpl Point { const fn new(x: u32, y: u32) -> Self { Self { x: x, y: y } } const fn norm2(self) -> u32 { self.x * self.x + self.y * self.y } }\n",
    );
    let imported = Temp::with(
        "const-impl-import.rc",
        &format!(
            "edition \"2027\"\nimport \"{}\" as lib\nconst N: u32 = lib::Point::new(1, 2).norm2()\nx: u32\nfn main() {{ x += N }}\n// run: [0] -> [5]\n",
            library.path().file_name().unwrap().to_str().unwrap()
        ),
    );
    engines(&imported, 5);
}
