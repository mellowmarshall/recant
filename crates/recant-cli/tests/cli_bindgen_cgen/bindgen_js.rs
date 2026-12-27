use crate::bindgen_native::native;
use crate::bindgen_vectors::{Dir, bindgen_ok};
use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::Command;

#[path = "bindgen_js_cases.rs"]
mod cases;

pub(super) struct Suite {
    pub(super) root: Dir,
    next: usize,
    strip: bool,
    pub(super) runners: [Vec<String>; 2],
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
        let root = Dir::new("js-modules");
        root.write("package.json", "{\"type\":\"module\"}");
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
            let script = self.runners[idx]
                .iter()
                .map(|r| format!("await import('./{r}');\n"))
                .collect::<String>();
            let entry = self.root.write(&format!("all.{ext}"), &script);
            self.run(&entry);
        }
    }

    pub(super) fn add(&mut self, file: &Path, body: &str) {
        self.add_checked(file, body, &[]);
    }

    pub(super) fn add_checked(&mut self, file: &Path, body: &str, extra_forbidden: &[&str]) {
        for (idx, (lang, alias, ext)) in [("js", "javascript", "mjs"), ("ts", "typescript", "ts")]
            .into_iter()
            .enumerate()
        {
            let generated = bindgen_ok(file, lang, "kernel", &[]);
            if self.next == 0 {
                assert_eq!(generated, bindgen_ok(file, alias, "kernel", &[]));
            }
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
            for forbidden in extra_forbidden {
                assert!(!generated.contains(forbidden));
            }
            let module = format!("kernel{}.{}", self.next, ext);
            self.root.write(&module, &generated);
            let runner_name = format!("run{}.{}", self.next, ext);
            let script = format!(
                "import assert from 'node:assert/strict';\n\
                 import {{ createKernelState, kernel_forward, kernel_backward, RecantStop, \
                 RecantError }} from './{module}';\n\
                 function stopped(run, state, code) {{\nconst before = structuredClone(state);\n\
                 assert.throws(() => run(state), e => e instanceof RecantError && \
                 e.name === 'RecantError' && e.stop === code && \
                 e.message.includes(Object.keys(RecantStop)[code]));\n\
                 assert.deepEqual(state, before);\n}}\n{body}"
            );
            self.root.write(&runner_name, &script);
            self.runners[idx].push(runner_name);
        }
        self.next += 1;
    }

    pub(super) fn source(&mut self, src: &str, body: &str) {
        let file = Temp::with("js-source.rc", src);
        self.add(file.path(), body);
    }
}

fn native_types_and_stops(suite: &mut Suite) {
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
    suite.source(
        "edition \"2027\"\nstruct Tuple287533322C69363429 { x: u32 }\n\
         user: Tuple287533322C69363429\npair: (u32, i64)\nenum Mode { Idle, Add(u32) }\n\
         mode: Mode\nout: u32\ngrid: [[i64; 2]; 2]\n\
         fn main() { user.x += 3; pair.0 += 7; pair.1 -= 1; grid[1][1] -= 1; \
         match mode { Mode::Idle => {}, Mode::Add(x) => { out += x } } }",
        "const s = createKernelState(), t = createKernelState();\n\
         s.mode.tag = 1; s.mode.p0 = 11; s.grid[0][0] = -9223372036854775808n;\n\
         assert.deepEqual(t, createKernelState()); assert.equal(s.grid[1][0], 0n);\n\
         const before = structuredClone(s); kernel_forward(s);\n\
         assert.equal(s.user.x, 3); assert.equal(s.pair.f0, 7);\n\
         assert.equal(s.pair.f1, -1n); assert.equal(s.out, 11);\n\
         assert.equal(s.grid[0][0], -9223372036854775808n); assert.equal(s.grid[1][1], -1n);\n\
         kernel_backward(s); assert.deepEqual(s, before);\n\
         s.grid[1].push(0n); stopped(kernel_forward, s, RecantStop.SMem);",
    );
    let file = Temp::with(
        "js-order.rc",
        "edition \"2027\"\nstruct Zebra { x: i32 }\nstruct Alpha { item: Zebra }\n\
         struct Beta { member: Alpha }\nitem: Beta\nfn main() { item.member.item.x -= 1 }",
    );
    let generated = bindgen_ok(file.path(), "ts", "kernel", &[]);
    assert!(
        generated.find("interface Zebra").unwrap() < generated.find("interface Alpha").unwrap()
    );
    assert!(generated.find("interface Alpha").unwrap() < generated.find("interface Beta").unwrap());
    suite.add(
        file.path(),
        "const s = createKernelState(); const before = structuredClone(s); kernel_forward(s);\n\
         assert.equal(s.item.member.item.x, -1); kernel_backward(s); assert.deepEqual(s, before);",
    );
    suite.add(
        &examples_dir().join("../ed2027/record_arrays.rc"),
        "const s = createKernelState(), t = createKernelState();\n\
         s.pts[0].x = 5; s.segs[0].a.y = 8; s.scene.pts[0].wide = 99n;\n\
         s.recant_slots[0] = 13; s.recant_flags[0] = 1;\n\
         assert.deepEqual(t, createKernelState());\n\
         assert.equal(s.pts[1].x, 0); assert.equal(s.segs[1].a.y, 0);\n\
         for (const mutate of [s => s.pts.pop(), s => s.scene.pts.push(s.pt), \
         s => s.recant_slots.pop()]) {\nconst s = createKernelState(); mutate(s);\n\
         stopped(kernel_forward, s, RecantStop.SMem);\n\
         stopped(kernel_backward, s, RecantStop.SMem);\n}\n",
    );
    for (s, init) in [
        (
            "edition \"2027\"\nstruct Box { data: [u32; 2] }\nrecord: Box\nx: u32\ngate: u32\n\
             fn main() { x += 1; record.data[0] += 3; assert gate == 0; \
             record.data[1] += 4; x += 2 }",
            "s.x = 9; s.gate = 1; s.record.data = [7, 8];",
        ),
        (
            "array data[2]\nx address\nprocedure main\nx += 1; x <=> data[address]; x += 2",
            "s.x = 9; s.address = 2; s.data = [7, 8];",
        ),
    ] {
        suite.source(
            s,
            &format!(
                "for (const run of [kernel_forward, kernel_backward]) {{ \
                 const s = createKernelState(); {init} stopped(run, s, RecantStop.SAssert); }}"
            ),
        );
    }
    suite.source(
        "edition \"2027\"\nstruct Item { value: i8, bits: u8, signed: i16, unsigned: u16, \
         large: u64, small: i64, flag: bool }\nitem: Item\nitems: [Item; 2]\nwide: u32\n\
         narrow: i32\ngrid: [[u32; 2]; 2]\nfn main() { wide += 1 }",
        "for (const run of [kernel_forward, kernel_backward]) {\n\
         for (const invalid of [null, undefined, [], 1, new Date()]) {\n\
         assert.throws(() => run(invalid), e => e instanceof RecantError && \
         e.stop === RecantStop.SCheck); }\nfor (const mutate of [\n\
         s => s.item = null, s => s.item = [], s => s.items[1] = null,\n\
         s => s.recant_flags.pop(), s => s.recant_flags.push(0), s => s.recant_flags = null,\n\
         s => s.recant_flags[0] = 3, s => s.recant_flags[0] = 1.5, s => s.recant_flags[0] = true,\n\
         s => s.recant_flags[0] = -0, s => s.wide = NaN, s => s.wide = Infinity,\n\
         s => s.wide = 1.5, s => s.wide = -0, s => s.wide = 4294967296, s => s.wide = -1,\n\
         s => s.wide = 1n, s => s.wide = '1', s => s.narrow = 2147483648,\n\
         s => s.narrow = -2147483649, s => s.narrow = -0, s => s.item.value = -129,\n\
         s => s.item.value = 128, s => s.item.bits = 256, s => s.item.signed = -32769,\n\
         s => s.item.unsigned = 65536, s => s.item.large = 18446744073709551616n,\n\
         s => s.item.large = -1n, s => s.item.small = -9223372036854775809n,\n\
         s => s.item.small = 9223372036854775808n, s => s.item.large = 0, s => s.item.flag = 1,\n\
         s => s.grid[0][0] = NaN, s => s.grid[0][0] = -0, s => s.items[0].value = false,\n\
         s => s.recant_slots[0] = -1, s => s.recant_slots[0] = -0, s => delete s.grid[0][0],\n\
         ]) { const s = createKernelState(); mutate(s); stopped(run, s, RecantStop.SCheck); }\n\
         for (const mutate of [s => s.grid.pop(), s => s.grid[1].pop(), s => s.items.pop(), \
         s => s.recant_slots.pop(), s => s.grid = null, s => s.grid[0] = new Uint32Array(2)]) {\n\
         const s = createKernelState(); mutate(s); stopped(run, s, RecantStop.SMem); }\n\
         const s = createKernelState(); s.item = Object.assign(Object.create(null), s.item);\n\
         run(s);\n}\nassert.deepEqual(Object.values(RecantStop), [0,1,2,3,4,5,6]);\n\
         assert(Object.isFrozen(RecantStop));",
    );
    suite.source(
        "procedure main\nskip",
        "const s = createKernelState(); kernel_forward(s); kernel_backward(s);\n\
         s.recant_flags[0] = 3; stopped(kernel_forward, s, RecantStop.SCheck);",
    );
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_js_real_node_and_engines() {
    let mut suite = Suite::new();
    cases::vectors(&mut suite);
    native_types_and_stops(&mut suite);
    cases::showcases_consts_and_stdlib(&mut suite);
    suite.finish();
}

#[test]
#[ignore = "audit: non-core bindgen host execution"]
fn bindgen_js_cli_names_and_rejections() {
    let file = Temp::with("js-names.rc", "x\nprocedure main\nx += 1");
    let out = Temp::with("js-untouched.mjs", "sentinel");
    let reserved = "break case catch class const continue debugger default delete do else enum \
        export extends false finally for function if import in instanceof new null return super \
        switch this throw true try typeof var void while with yield let static implements \
        interface package private protected public await arguments eval any bigint boolean never \
        number object string symbol undefined unknown type namespace readonly as from of async \
        declare abstract override satisfies __proto__ constructor prototype toString valueOf \
        hasOwnProperty RecantStop RecantStopCode RecantError State recant_slots recant_flags \
        recant_empty recant_custom _x 1x x-y café";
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
                    "edition \"2027\"\nenum {name} {{ Idle, Add(u32) }}\n\
                     item: {name}\nfn main() {{ skip }}"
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
                        "edition \"2027\"\na: {ty}\nb: {ty}\nout: {ty}\n\
                         fn main() {{ out += a {op} b }}"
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
