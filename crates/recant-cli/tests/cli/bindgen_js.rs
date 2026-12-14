use crate::bindgen_native::native;
use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::Command;

#[path = "bindgen_js_vectors.rs"]
mod vectors;

struct Suite {
    root: Temp,
    next: usize,
    strip: bool,
    runners: [Vec<String>; 2],
}

impl Suite {
    fn new() -> Self {
        let version = Command::new("node")
            .arg("--version")
            .output()
            .expect("Node.js 22.6+ is required for bindgen tests");
        assert!(version.status.success());
        let version = String::from_utf8(version.stdout).unwrap();
        let parts: Vec<u32> = version
            .trim()
            .trim_start_matches('v')
            .split('.')
            .map(|s| s.parse().unwrap())
            .collect();
        assert!(
            (parts[0], parts[1]) >= (22, 6),
            "Node.js 22.6+ required: {version}"
        );
        let root = Temp::new("js-modules");
        std::fs::create_dir(root.path()).unwrap();
        std::fs::write(root.path().join("package.json"), "{\"type\":\"module\"}").unwrap();
        Self {
            root,
            next: 0,
            strip: (parts[0], parts[1]) < (23, 6),
            runners: [Vec::new(), Vec::new()],
        }
    }

    fn run(&self, path: &Path) {
        let mut node = Command::new("node");
        if self.strip {
            node.arg("--experimental-strip-types");
        }
        native(node.arg(path));
    }

    fn finish(&self) {
        for (idx, ext) in [(0, "mjs"), (1, "ts")] {
            if self.runners[idx].is_empty() {
                continue;
            }
            let entry = self.root.path().join(format!("all.{ext}"));
            let script = self.runners[idx]
                .iter()
                .map(|r| format!("await import('./{r}');\n"))
                .collect::<String>();
            std::fs::write(&entry, script).unwrap();
            self.run(&entry);
        }
    }

    fn add(&mut self, file: &Path, body: &str) {
        for (idx, (lang, alias, ext)) in [("js", "javascript", "mjs"), ("ts", "typescript", "ts")]
            .into_iter()
            .enumerate()
        {
            let generated = bindings(file, lang, "kernel");
            assert_eq!(generated, bindings(file, alias, "kernel"));
            assert!(
                !generated
                    .lines()
                    .any(|l| l.trim_start().starts_with("import "))
            );
            for forbidden in [
                "const fn",
                "const assert",
                "export enum",
                "constructor(readonly",
            ] {
                assert!(!generated.contains(forbidden));
            }
            let module = format!("kernel{}.{}", self.next, ext);
            std::fs::write(self.root.path().join(&module), &generated).unwrap();
            let runner_name = format!("run{}.{}", self.next, ext);
            let runner = self.root.path().join(&runner_name);
            let script = format!(
                "import assert from 'node:assert/strict';\nimport {{ createKernelState, kernel_forward, kernel_backward, RecantStop, RecantError }} from './{module}';\nfunction stopped(run, state, code) {{\nconst before = structuredClone(state);\nassert.throws(() => run(state), e => e instanceof RecantError && e.name === 'RecantError' && e.stop === code && e.message.includes(Object.keys(RecantStop)[code]));\nassert.deepEqual(state, before);\n}}\n{body}"
            );
            std::fs::write(&runner, script).unwrap();
            self.runners[idx].push(runner_name);
        }
        self.next += 1;
    }

    fn source(&mut self, src: &str, body: &str) {
        let file = Temp::with("js-source.rc", src);
        self.add(file.path(), body);
    }
}

impl Drop for Suite {
    fn drop(&mut self) {
        std::fs::remove_dir_all(self.root.path()).unwrap();
    }
}

fn bindings(file: &Path, lang: &str, prefix: &str) -> String {
    let result = recant(&[
        "bindgen",
        file.to_str().unwrap(),
        "--lang",
        lang,
        "--name",
        prefix,
    ]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    result.out
}

#[test]
fn bindgen_js_real_node_and_engines() {
    let mut suite = Suite::new();
    vectors::committed(&mut suite);
    vectors::arithmetic(&mut suite);
    vectors::wide(&mut suite);
    native_types(&mut suite);
    stops(&mut suite);
    showcases(&mut suite);
    modules(&mut suite);
    suite.finish();
}

fn native_types(suite: &mut Suite) {
    let types = [
        "bool", "u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "word",
    ];
    let mut src = "edition \"2027\"\n".to_string();
    let mut body = "const s = createKernelState();\n".to_string();
    for (ty, value) in types.iter().zip([
        "true",
        "255",
        "-128",
        "65535",
        "-32768",
        "4294967295",
        "-2147483648",
        "18446744073709551615n",
        "-9223372036854775808n",
        "4294967295",
    ]) {
        src += &format!("src_{ty}: {ty}\ndst_{ty}: {ty}\na_{ty}: [{ty}; 2]\n");
        body += &format!("s.src_{ty} = {value};\n");
    }
    src += "fn main() {\n";
    for ty in types {
        src += &format!("dst_{ty} ^= src_{ty}\na_{ty}[1] ^= src_{ty}\n");
    }
    src += "}\n";
    body += "const before = structuredClone(s); kernel_forward(s);\n";
    for ty in types {
        body += &format!(
            "assert.equal(s.dst_{ty}, s.src_{ty}); assert.equal(s.a_{ty}[1], s.src_{ty});\n"
        );
    }
    body += "kernel_backward(s); assert.deepEqual(s, before);\n";
    suite.source(&src, &body);
    suite.source("edition \"2027\"\nstruct Tuple287533322C69363429 { x: u32 }\nuser: Tuple287533322C69363429\npair: (u32, i64)\nenum Mode { Idle, Add(u32) }\nmode: Mode\nout: u32\ngrid: [[i64; 2]; 2]\nfn main() { user.x += 3; pair.0 += 7; pair.1 -= 1; grid[1][1] -= 1; match mode { Mode::Idle => {}, Mode::Add(x) => { out += x } } }",
        "const s = createKernelState(), t = createKernelState();\ns.mode.tag = 1; s.mode.p0 = 11; s.grid[0][0] = -9223372036854775808n;\nassert.deepEqual(t, createKernelState()); assert.equal(s.grid[1][0], 0n);\nconst before = structuredClone(s); kernel_forward(s);\nassert.equal(s.user.x, 3); assert.equal(s.pair.f0, 7); assert.equal(s.pair.f1, -1n); assert.equal(s.out, 11);\nassert.equal(s.grid[0][0], -9223372036854775808n); assert.equal(s.grid[1][1], -1n);\nkernel_backward(s); assert.deepEqual(s, before);\ns.grid[1].push(0n); stopped(kernel_forward, s, RecantStop.SMem);");
    let file = Temp::with(
        "js-order.rc",
        "edition \"2027\"\nstruct Zebra { x: i32 }\nstruct Alpha { item: Zebra }\nstruct Beta { member: Alpha }\nitem: Beta\nfn main() { item.member.item.x -= 1 }",
    );
    let generated = bindings(file.path(), "ts", "kernel");
    assert!(
        generated.find("interface Zebra").unwrap() < generated.find("interface Alpha").unwrap()
    );
    assert!(generated.find("interface Alpha").unwrap() < generated.find("interface Beta").unwrap());
    suite.add(file.path(), "const s = createKernelState(); const before = structuredClone(s); kernel_forward(s); assert.equal(s.item.member.item.x, -1); kernel_backward(s); assert.deepEqual(s, before);");
    suite.add(
        &examples_dir().join("../ed2027/record_arrays.rc"),
        r#"
const s = createKernelState(), t = createKernelState();
s.pts[0].x = 5; s.segs[0].a.y = 8; s.scene.pts[0].wide = 99n;
s.recant_slots[0] = 13; s.recant_flags[0] = 1;
assert.deepEqual(t, createKernelState());
assert.equal(s.pts[1].x, 0); assert.equal(s.segs[1].a.y, 0);
for (const mutate of [s => s.pts.pop(), s => s.scene.pts.push(s.pt), s => s.recant_slots.pop()]) {
    const s = createKernelState(); mutate(s);
    stopped(kernel_forward, s, RecantStop.SMem); stopped(kernel_backward, s, RecantStop.SMem);
}
"#,
    );
}

fn stops(suite: &mut Suite) {
    for (src, init) in [
        (
            "edition \"2027\"\nstruct Box { data: [u32; 2] }\nrecord: Box\nx: u32\ngate: u32\nfn main() { x += 1; record.data[0] += 3; assert gate == 0; record.data[1] += 4; x += 2 }",
            "s.x = 9; s.gate = 1; s.record.data = [7, 8];",
        ),
        (
            "array data[2]\nx address\nprocedure main\nx += 1; x <=> data[address]; x += 2",
            "s.x = 9; s.address = 2; s.data = [7, 8];",
        ),
    ] {
        suite.source(src, &format!("for (const run of [kernel_forward, kernel_backward]) {{ const s = createKernelState(); {init} stopped(run, s, RecantStop.SAssert); }}"));
    }
    suite.source("edition \"2027\"\nstruct Item { value: i8, bits: u8, signed: i16, unsigned: u16, large: u64, small: i64, flag: bool }\nitem: Item\nitems: [Item; 2]\nwide: u32\nnarrow: i32\ngrid: [[u32; 2]; 2]\nfn main() { wide += 1 }", r#"
for (const run of [kernel_forward, kernel_backward]) {
    for (const invalid of [null, undefined, [], 1, new Date()]) {
        assert.throws(() => run(invalid), e => e instanceof RecantError && e.stop === RecantStop.SCheck);
    }
    for (const mutate of [
        s => s.item = null, s => s.item = [], s => s.items[1] = null,
        s => s.recant_flags.pop(), s => s.recant_flags.push(0), s => s.recant_flags = null,
        s => s.recant_flags[0] = 3, s => s.recant_flags[0] = 1.5, s => s.recant_flags[0] = true, s => s.recant_flags[0] = -0,
        s => s.wide = NaN, s => s.wide = Infinity, s => s.wide = 1.5, s => s.wide = -0,
        s => s.wide = 4294967296, s => s.wide = -1, s => s.wide = 1n, s => s.wide = '1',
        s => s.narrow = 2147483648, s => s.narrow = -2147483649, s => s.narrow = -0,
        s => s.item.value = -129, s => s.item.value = 128, s => s.item.bits = 256,
        s => s.item.signed = -32769, s => s.item.unsigned = 65536,
        s => s.item.large = 18446744073709551616n, s => s.item.large = -1n,
        s => s.item.small = -9223372036854775809n, s => s.item.small = 9223372036854775808n,
        s => s.item.large = 0, s => s.item.flag = 1,
        s => s.grid[0][0] = NaN, s => s.grid[0][0] = -0, s => s.items[0].value = false,
        s => s.recant_slots[0] = -1, s => s.recant_slots[0] = -0, s => delete s.grid[0][0],
    ]) {
        const s = createKernelState(); mutate(s); stopped(run, s, RecantStop.SCheck);
    }
    for (const mutate of [s => s.grid.pop(), s => s.grid[1].pop(), s => s.items.pop(), s => s.recant_slots.pop(), s => s.grid = null, s => s.grid[0] = new Uint32Array(2)]) {
        const s = createKernelState(); mutate(s); stopped(run, s, RecantStop.SMem);
    }
    const s = createKernelState(); s.item = Object.assign(Object.create(null), s.item); run(s);
}
assert.deepEqual(Object.values(RecantStop), [0,1,2,3,4,5,6]); assert(Object.isFrozen(RecantStop));
"#);
    suite.source("procedure main\nskip", "const s = createKernelState(); kernel_forward(s); kernel_backward(s); s.recant_flags[0] = 3; stopped(kernel_forward, s, RecantStop.SCheck);");
}

fn showcases(suite: &mut Suite) {
    for name in [
        "const_assert_showcase",
        "const_fn_while_control",
        "sort_showcase",
    ] {
        let file = examples_dir().join(format!("../ed2027/{name}.rc"));
        let result = recant(&["test", file.to_str().unwrap()]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let src = std::fs::read_to_string(&file).unwrap();
        let mut body = String::new();
        for run in recant_ast::runs::runs(&src).unwrap() {
            body += &vectors::case(&file, &run.start, run.fuel, run.budget);
        }
        assert!(!body.is_empty());
        for lang in ["ts", "js"] {
            let generated = bindings(&file, lang, "kernel");
            for forbidden in [
                "fib_table",
                "invert_perm",
                "matmul2",
                "classify",
                "PERM",
                "FIB",
                "INPUT",
                "SIGNED",
                "VALUES",
            ] {
                assert!(!generated.contains(forbidden));
            }
        }
        suite.add(&file, &body);
    }
    let library = Temp::with(
        "js-library.rc",
        "edition \"2027\"\nstruct Packet { value: i64 }\nfn bump(p: &mut Packet) { p.value += 1 }",
    );
    suite.source(&format!("edition \"2027\"\nimport \"{}\" as lib\np: lib::Packet\nfn main() {{ cant lib::bump(&mut p) }}", library.path().file_name().unwrap().to_str().unwrap()), "const s = createKernelState(); s.p.value = 9223372036854775807n; const before = structuredClone(s); kernel_forward(s); assert.equal(s.p.value, -9223372036854775808n); kernel_backward(s); assert.deepEqual(s, before);");
}

fn modules(suite: &mut Suite) {
    let file = Temp::with("js-output.rc", "x\nprocedure main\nx += 1");
    for (idx, (lang, ext)) in [("js", "mjs"), ("ts", "ts")].into_iter().enumerate() {
        for prefix in ["alpha", "beta"] {
            let output = suite.root.path().join(format!("{prefix}.{ext}"));
            let result = recant(&[
                "bindgen",
                file.path().to_str().unwrap(),
                "--lang",
                lang,
                "--name",
                prefix,
                "--out",
                output.to_str().unwrap(),
            ]);
            assert_eq!(result.code, Exit::Ok, "{result:?}");
            assert!(result.out.is_empty());
            assert_eq!(
                std::fs::read_to_string(output).unwrap(),
                bindings(file.path(), lang, prefix)
            );
        }
        let runner_name = format!("modules.{ext}");
        let runner = suite.root.path().join(&runner_name);
        std::fs::write(&runner, format!("import assert from 'node:assert/strict';\nimport * as alpha from './alpha.{ext}';\nimport * as beta from './beta.{ext}';\nconst a = alpha.createAlphaState(), b = beta.createBetaState();\nalpha.alpha_forward(a); assert.equal(a.x, 1); assert.equal(b.x, 0);\nbeta.beta_forward(b); assert.equal(b.x, 1);\nalpha.alpha_backward(a); beta.beta_backward(b); assert.equal(a.x, 0); assert.equal(b.x, 0);")).unwrap();
        suite.runners[idx].push(runner_name);
    }
}

#[test]
fn bindgen_js_cli_names_and_rejections() {
    let file = Temp::with("js-names.rc", "x\nprocedure main\nx += 1");
    let out = Temp::with("js-untouched.mjs", "sentinel");
    let reserved = "break case catch class const continue debugger default delete do else enum export extends false finally for function if import in instanceof new null return super switch this throw true try typeof var void while with yield let static implements interface package private protected public await arguments eval any bigint boolean never number object string symbol undefined unknown type namespace readonly as from of async declare abstract override satisfies __proto__ constructor prototype toString valueOf hasOwnProperty RecantStop RecantStopCode RecantError State recant_slots recant_flags recant_empty recant_custom _x 1x x-y café";
    for lang in ["ts", "js"] {
        for name in reserved.split_whitespace() {
            let result = recant(&[
                "bindgen",
                file.path().to_str().unwrap(),
                "--lang",
                lang,
                "--name",
                name,
                "--out",
                out.path().to_str().unwrap(),
            ]);
            assert_eq!(result.code, Exit::Usage, "{result:?}");
            assert!(result.out.is_empty());
            assert_eq!(std::fs::read_to_string(out.path()).unwrap(), "sentinel");
        }
        for name in reserved.split_whitespace().chain([
            "KernelState",
            "createKernelState",
            "kernel_forward",
            "kernel_backward",
        ]) {
            for src in [
                format!("{name}\nprocedure main\nskip"),
                format!("struct Record {{ {name} }}\nstruct Record item\nprocedure main\nskip"),
                format!("struct {name} {{ x }}\nstruct {name} item\nprocedure main\nskip"),
                format!(
                    "edition \"2027\"\nenum {name} {{ Idle, Add(u32) }}\nitem: {name}\nfn main() {{ skip }}"
                ),
            ] {
                rejected(&src, lang, &out, None);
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
            rejected(src, lang, &out, Some(diagnostic));
        }
        for (ty, ops) in [("u64", ["/", "%", "*^"]), ("i64", ["/$", "%$", "*^$"])] {
            for op in ops {
                rejected(
                    &format!(
                        "edition \"2027\"\na: {ty}\nb: {ty}\nout: {ty}\nfn main() {{ out += a {op} b }}"
                    ),
                    lang,
                    &out,
                    Some("64-bit division and high products are not supported in host bindings"),
                );
            }
        }
        let original = std::fs::read_to_string(file.path()).unwrap();
        let link = Temp::new("js-link.rc");
        std::fs::hard_link(file.path(), link.path()).unwrap();
        for target in [file.path(), link.path()] {
            let result = recant(&[
                "bindgen",
                file.path().to_str().unwrap(),
                "--lang",
                lang,
                "--out",
                target.to_str().unwrap(),
            ]);
            assert_eq!(result.code, Exit::Usage);
            assert_eq!(std::fs::read_to_string(file.path()).unwrap(), original);
        }
    }
    assert!(
        recant(&["--help"])
            .out
            .contains("ts|typescript|js|javascript")
    );
    for shell in ["bash", "zsh", "fish"] {
        assert!(
            recant(&["completions", shell])
                .out
                .contains("ts typescript js javascript")
        );
    }
    assert!(
        recant(&["man"])
            .out
            .contains("ts or typescript, js or javascript")
    );
}

fn rejected(src: &str, lang: &str, out: &Temp, diagnostic: Option<&str>) {
    let bad = Temp::with("js-invalid.rc", src);
    let result = recant(&[
        "bindgen",
        bad.path().to_str().unwrap(),
        "--lang",
        lang,
        "--name",
        "kernel",
        "--out",
        out.path().to_str().unwrap(),
    ]);
    assert_ne!(result.code, Exit::Ok, "{src}: {result:?}");
    assert!(result.out.is_empty());
    if let Some(want) = diagnostic {
        assert!(result.err.contains(want), "{result:?}");
    }
    assert_eq!(std::fs::read_to_string(out.path()).unwrap(), "sentinel");
}
