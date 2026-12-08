use crate::bindgen_native::native;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

const KERNEL: &str = r#"edition "2027"
const ROUNDS: u32 = 16;
const MASK: u8 = 255;
const LOW: i8 = -128;
const NEG: i32 = -2147483648;
const WIDE: u64 = 0xffffffffffffffff;
const MOST: i64 = -9223372036854775808;
const ON: bool = true;
const OFF: bool = false;
const ONE: [u32; 1] = [7];
const fn square(i: u32) -> u8 { (i * i + 1) as u8 }
const SBOX: [u8; 4] = [square(0), square(1), square(2), square(3)];
const TAG = b"OK";
const forward: u32 = 5;
struct Pair { a: u32, b: u32 }
const PAIR: Pair = Pair { a: 1, b: 2 };
const GRID: [[u32; 2]; 2] = [[1, 2], [3, 4]];
x: u32
y: u32
a: u32
fn main() { x += 3; x += 4; x ^= 0; y += a ^ a; y += x }
"#;

const VECTORS: [[u32; 5]; 3] = [
    [0, 0, 0, 7, 7],
    [5, 9, 123, 12, 21],
    [4294967295, 1, 3735928559, 6, 7],
];

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = Temp::new(tag).0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn bindings(file: &Path, lang: &str, name: &str, extra: &[&str]) -> String {
    let file = file.to_str().unwrap();
    let mut args = vec!["bindgen", file, "--lang", lang, "--name", name];
    args.extend(extra);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{args:?}: {r:?}");
    r.out
}

fn kept<'a>(lang: &str, text: &'a str) -> &'a str {
    match lang {
        "c" => text.strip_suffix("#endif\n").unwrap(),
        "cpp" => text.strip_suffix("}\n#endif\n").unwrap(),
        _ => text,
    }
}

fn pair(dir: &Dir, lang: &str) -> (String, String) {
    let file = dir.write("kernel.rc", KERNEL);
    let plain = bindings(&file, lang, "plain", &[]);
    let opt = bindings(&file, lang, "kernel", &["--opt", "--consts"]);
    let bare = bindings(&file, lang, "kernel", &[]);
    let consts = bindings(&file, lang, "kernel", &["--consts"]);
    let optimized = bindings(&file, lang, "kernel", &["--opt"]);
    assert!(!bare.contains("SBOX") && !bare.contains("Sbox"));
    assert!(consts.starts_with(kept(lang, &bare)), "{lang}");
    assert!(consts.len() > bare.len());
    assert!(!optimized.contains("SBOX") && !optimized.contains("Sbox"));
    assert!(
        optimized.len() < bare.len(),
        "{lang}: --opt does not shrink"
    );
    assert!(opt.starts_with(kept(lang, &optimized)), "{lang}");
    (plain, opt)
}

fn vectors(each: impl Fn(&[u32; 5]) -> String) -> String {
    VECTORS.iter().map(each).collect()
}

#[test]
fn bindgen_opt_consts_c99() {
    let dir = Dir::new("opt-consts-c");
    let (plain, opt) = pair(&dir, "c");
    assert!(plain.contains("UINT32_C(3)") && plain.contains("UINT32_C(0)"));
    assert!(opt.contains("UINT32_C(7)") && !opt.contains("UINT32_C(3)"));
    assert!(opt.contains("static const int64_t kernel_MOST = (-9223372036854775807LL - 1);"));
    dir.write("plain.h", &plain);
    dir.write("kernel.h", &opt);
    let body = vectors(|v| {
        format!(
            "{{ PlainState p = {{0}}; KernelState o = {{0}};\np.x = o.x = {}u; p.y = o.y = {}u; p.a = o.a = {}u;\nCHECK(plain_forward(&p) == plain_OK && kernel_forward(&o) == kernel_OK);\nCHECK(p.x == o.x && p.y == o.y && p.a == o.a && o.x == {}u && o.y == {}u);\nCHECK(plain_backward(&p) == plain_OK && kernel_backward(&o) == kernel_OK);\nCHECK(o.x == {}u && o.y == {}u && p.x == o.x && p.y == o.y); }}\n",
            v[0], v[1], v[2], v[3], v[4], v[0], v[1]
        )
    });
    let main = dir.write("main.c", &format!(
        "#include <stdio.h>\n#include \"plain.h\"\n#include \"kernel.h\"\n#define CHECK(c) do {{ if (!(c)) {{ fprintf(stderr, \"line %d\\n\", __LINE__); return 1; }} }} while (0)\nint main(void) {{\nCHECK(kernel_ROUNDS == 16u && kernel_LOW == -128 && kernel_NEG == INT32_MIN);\nCHECK(kernel_WIDE == UINT64_MAX && kernel_MOST == INT64_MIN && kernel_ON && !kernel_OFF);\nCHECK(sizeof kernel_ONE / sizeof kernel_ONE[0] == 1 && kernel_ONE[0] == 7u);\nCHECK(sizeof kernel_SBOX == 4 && kernel_SBOX[0] == 1u && kernel_SBOX[1] == 2u && kernel_SBOX[2] == 5u && kernel_SBOX[3] == 10u);\nCHECK(sizeof kernel_TAG == 2 && kernel_TAG[0] == 'O' && kernel_TAG[1] == 'K' && kernel_const_forward == 5u);\n{body}return 0;\n}}\n"
    ));
    let binary = dir.0.join("host-c");
    native(
        Command::new("cc")
            .args(["-std=c99", "-Wall", "-Wextra", "-Werror"])
            .arg(&main)
            .arg("-o")
            .arg(&binary),
    );
    native(&mut Command::new(&binary));
}

#[test]
fn bindgen_opt_consts_cpp20() {
    let dir = Dir::new("opt-consts-cpp");
    let (plain, opt) = pair(&dir, "cpp");
    assert!(
        opt.contains("inline constexpr std::array<std::uint8_t, 4> SBOX = { 1u, 2u, 5u, 10u };")
    );
    dir.write("plain.hpp", &plain);
    dir.write("kernel.hpp", &opt);
    let body = vectors(|v| {
        format!(
            "{{ plain::State p{{}}; kernel::State o{{}};\np.x = o.x = {}u; p.y = o.y = {}u; p.a = o.a = {}u;\nCHECK(plain::ok(plain::forward(p)) && kernel::ok(kernel::forward(o)));\nCHECK(p.x == o.x && p.y == o.y && p.a == o.a && o.x == {}u && o.y == {}u);\nCHECK(plain::ok(plain::backward(p)) && kernel::ok(kernel::backward(o)));\nCHECK(o.x == {}u && o.y == {}u && p.x == o.x && p.y == o.y); }}\n",
            v[0], v[1], v[2], v[3], v[4], v[0], v[1]
        )
    });
    let main = dir.write("main.cpp", &format!(
        "#include <cstdio>\n#include <limits>\n#include \"plain.hpp\"\n#include \"kernel.hpp\"\n#define CHECK(c) do {{ if (!(c)) {{ std::fprintf(stderr, \"line %d\\n\", __LINE__); return 1; }} }} while (0)\nstatic_assert(kernel::ROUNDS == 16u && kernel::LOW == -128);\nstatic_assert(kernel::NEG == std::numeric_limits<std::int32_t>::min());\nstatic_assert(kernel::WIDE == std::numeric_limits<std::uint64_t>::max());\nstatic_assert(kernel::MOST == std::numeric_limits<std::int64_t>::min());\nstatic_assert(kernel::ON && !kernel::OFF && kernel::ONE.size() == 1 && kernel::ONE[0] == 7u);\nstatic_assert(kernel::SBOX == std::array<std::uint8_t, 4>{{1, 2, 5, 10}});\nstatic_assert(kernel::TAG[0] == 'O' && kernel::TAG[1] == 'K' && kernel::const_forward == 5u);\nint main() {{\n{body}return 0;\n}}\n"
    ));
    let binary = dir.0.join("host-cpp");
    native(
        Command::new("c++")
            .args(["-std=c++20", "-Wall", "-Wextra", "-Werror"])
            .arg(&main)
            .arg("-o")
            .arg(&binary),
    );
    native(&mut Command::new(&binary));
}

#[test]
fn bindgen_opt_consts_rust() {
    let dir = Dir::new("opt-consts-rust");
    let (plain, opt) = pair(&dir, "rust");
    assert!(opt.contains("pub const MOST: i64 = -9223372036854775808;"));
    dir.write("plain.rs", &plain);
    dir.write("kernel.rs", &opt);
    let body = vectors(|v| {
        format!(
            "{{ let mut p = plain::PlainState::default(); let mut o = kernel::KernelState::default();\np.x = {0}; o.x = {0}; p.y = {1}; o.y = {1}; p.a = {2}; o.a = {2};\nassert!(plain::plain_forward(&mut p).is_ok() && kernel::kernel_forward(&mut o).is_ok());\nassert_eq!((p.x, p.y, p.a), (o.x, o.y, o.a));\nassert_eq!((o.x, o.y), ({3}, {4}));\nassert!(plain::plain_backward(&mut p).is_ok() && kernel::kernel_backward(&mut o).is_ok());\nassert_eq!((p.x, p.y, o.x, o.y), ({0}, {1}, {0}, {1})); }}\n",
            v[0], v[1], v[2], v[3], v[4]
        )
    });
    let main = dir.write("main.rs", &format!(
        "#![forbid(unsafe_code)]\nmod plain;\nmod kernel;\nconst _: () = assert!(kernel::ROUNDS == 16 && kernel::LOW == i8::MIN && kernel::NEG == i32::MIN);\nfn main() {{\nassert_eq!(kernel::WIDE, u64::MAX);\nassert_eq!(kernel::MOST, i64::MIN);\nassert!(kernel::ON && !kernel::OFF);\nassert_eq!(kernel::ONE, [7u32]);\nassert_eq!(kernel::SBOX, [1u8, 2, 5, 10]);\nassert_eq!(&kernel::TAG, b\"OK\");\nassert_eq!(kernel::forward, 5u32);\nlet _ = (plain::PlainPair {{ a: 1, b: 2 }}, kernel::KernelPair {{ a: 1, b: 2 }});\n{body}}}\n"
    ));
    let binary = dir.0.join("host-rust");
    native(
        Command::new("rustc")
            .args([
                "--edition",
                "2024",
                "-D",
                "warnings",
                "--crate-name",
                "host",
            ])
            .arg(&main)
            .arg("-o")
            .arg(&binary),
    );
    native(&mut Command::new(&binary));
}

#[test]
fn bindgen_opt_consts_go() {
    let dir = Dir::new("opt-consts-go");
    let (plain, opt) = pair(&dir, "go");
    assert!(opt.contains("var KernelSbox = [4]uint8{1, 2, 5, 10}"));
    dir.write("go.mod", "module host.test\n\ngo 1.20\n");
    dir.write("plain/plain.go", &plain);
    dir.write("kernel/kernel.go", &opt);
    let body = vectors(|v| {
        format!(
            "{{\np := plain.State{{X: {0}, Y: {1}, A: {2}}}\no := kernel.State{{X: {0}, Y: {1}, A: {2}}}\ncheck(plain.Forward(&p).Ok() && kernel.Forward(&o).Ok())\ncheck(p.X == o.X && p.Y == o.Y && p.A == o.A && o.X == {3} && o.Y == {4})\ncheck(plain.Backward(&p).Ok() && kernel.Backward(&o).Ok())\ncheck(p.X == {0} && p.Y == {1} && o.X == {0} && o.Y == {1})\n}}\n",
            v[0], v[1], v[2], v[3], v[4]
        )
    });
    dir.write("main.go", &format!(
        "package main\n\nimport (\n\t\"math\"\n\t\"os\"\n\n\t\"host.test/kernel\"\n\t\"host.test/plain\"\n)\n\nfunc check(ok bool) {{\n\tif !ok {{\n\t\tos.Exit(1)\n\t}}\n}}\n\nfunc main() {{\ncheck(kernel.KernelRounds == 16 && kernel.KernelLow == math.MinInt8 && kernel.KernelNeg == math.MinInt32)\ncheck(kernel.KernelWide == math.MaxUint64 && kernel.KernelMost == math.MinInt64 && kernel.KernelOn && !kernel.KernelOff)\ncheck(kernel.KernelOne == [1]uint32{{7}} && kernel.KernelSbox == [4]uint8{{1, 2, 5, 10}})\ncheck(string(kernel.KernelTag[:]) == \"OK\" && kernel.KernelForward == 5)\n{body}}}\n"
    ));
    let go = if Command::new("go")
        .arg("version")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        "go"
    } else {
        "/usr/local/go/bin/go"
    };
    for args in [vec!["vet", "./..."], vec!["run", "."]] {
        native(
            Command::new(go)
                .args(args)
                .current_dir(&dir.0)
                .env("GOCACHE", crate::support::go_cache())
                .env("GOPATH", dir.0.join("gopath"))
                .env("GOTMPDIR", &dir.0)
                .env("GOFLAGS", "")
                .env("GOWORK", "off")
                .env("GOTOOLCHAIN", "local"),
        );
    }
}

#[test]
fn bindgen_opt_consts_python() {
    let dir = Dir::new("opt-consts-python");
    let (plain, opt) = pair(&dir, "python");
    assert!(opt.contains("ONE: tuple[int, ...] = (7,)\n") && opt.contains("ON: bool = True\n"));
    dir.write("plain.py", &plain);
    dir.write("kernel.py", &opt);
    let body = vectors(|v| {
        format!(
            "p = plain.PlainState(); o = kernel.KernelState()\np.x = o.x = {0}; p.y = o.y = {1}; p.a = o.a = {2}\nplain.plain_forward(p); kernel.kernel_forward(o)\nassert (p.x, p.y, p.a) == (o.x, o.y, o.a) and (o.x, o.y) == ({3}, {4})\nplain.plain_backward(p); kernel.kernel_backward(o)\nassert (p.x, p.y, o.x, o.y) == ({0}, {1}, {0}, {1})\n",
            v[0], v[1], v[2], v[3], v[4]
        )
    });
    let main = dir.write("main.py", &format!(
        "import importlib.util, pathlib, sys\ndef load(name):\n    spec = importlib.util.spec_from_file_location(name, pathlib.Path(__file__).with_name(name + '.py'))\n    module = importlib.util.module_from_spec(spec)\n    sys.modules[name] = module\n    spec.loader.exec_module(module)\n    return module\nplain = load('plain')\nkernel = load('kernel')\nassert kernel.ROUNDS == 16 and kernel.MASK == 255 and kernel.LOW == -128 and kernel.NEG == -2**31\nassert kernel.WIDE == 2**64 - 1 and kernel.MOST == -2**63\nassert kernel.ON is True and kernel.OFF is False\nassert kernel.ONE == (7,) and kernel.SBOX == (1, 2, 5, 10) and bytes(kernel.TAG) == b'OK'\nassert kernel.forward == 5\n{body}"
    ));
    native(Command::new("python3").args(["-I", "-B"]).arg(&main));
}

fn node(path: &Path) {
    let version = Command::new("node")
        .arg("--version")
        .output()
        .expect("Node.js 22.6+");
    let version = String::from_utf8(version.stdout).unwrap();
    let parts: Vec<u32> = version
        .trim()
        .trim_start_matches('v')
        .split('.')
        .map(|s| s.parse().unwrap())
        .collect();
    let mut node = Command::new("node");
    if (parts[0], parts[1]) < (23, 6) {
        node.arg("--experimental-strip-types");
    }
    native(node.arg(path));
}

fn javascript(lang: &str, ext: &str) {
    let dir = Dir::new(&format!("opt-consts-{lang}"));
    let (plain, opt) = pair(&dir, lang);
    let ts = lang == "ts";
    if ts {
        assert!(opt.contains("export const WIDE: bigint = 18446744073709551615n;"));
        assert!(
            opt.contains("export const SBOX: readonly number[] = Object.freeze([1, 2, 5, 10]);")
        );
    } else {
        assert!(opt.contains("export const MOST = -9223372036854775808n;"));
    }
    dir.write("package.json", "{\"type\":\"module\"}");
    dir.write(&format!("plain.{ext}"), &plain);
    dir.write(&format!("kernel.{ext}"), &opt);
    let body = vectors(|v| {
        format!(
            "{{ const p = plain.createPlainState(); const o = kernel.createKernelState();\np.x = o.x = {0}; p.y = o.y = {1}; p.a = o.a = {2};\nplain.plain_forward(p); kernel.kernel_forward(o);\nassert.deepEqual([p.x, p.y, p.a], [o.x, o.y, o.a]); assert.deepEqual([o.x, o.y], [{3}, {4}]);\nplain.plain_backward(p); kernel.kernel_backward(o);\nassert.deepEqual([p.x, p.y, o.x, o.y], [{0}, {1}, {0}, {1}]); }}\n",
            v[0], v[1], v[2], v[3], v[4]
        )
    });
    let typed = if ts {
        "const wide: bigint = kernel.WIDE;\nconst sbox: readonly number[] = kernel.SBOX;\nconst on: boolean = kernel.ON;\nassert.equal(wide, 18446744073709551615n);\nassert.equal(sbox.length + Number(on), 5);\n"
    } else {
        ""
    };
    let main = dir.write(&format!("run.{ext}"), &format!(
        "import assert from 'node:assert/strict';\nimport * as plain from './plain.{ext}';\nimport * as kernel from './kernel.{ext}';\nassert.equal(kernel.ROUNDS, 16); assert.equal(kernel.LOW, -128); assert.equal(kernel.NEG, -2147483648);\nassert.equal(kernel.WIDE, 18446744073709551615n); assert.equal(kernel.MOST, -9223372036854775808n);\nassert.equal(kernel.ON, true); assert.equal(kernel.OFF, false);\nassert.deepEqual(kernel.ONE, [7]); assert.deepEqual(kernel.SBOX, [1, 2, 5, 10]); assert.deepEqual(kernel.TAG, [79, 75]);\nassert.ok(Object.isFrozen(kernel.SBOX) && Object.isFrozen(kernel.ONE)); assert.equal(kernel.forward, 5);\n{typed}{body}"
    ));
    node(&main);
}

#[test]
fn bindgen_opt_consts_javascript() {
    javascript("js", "mjs");
}

#[test]
fn bindgen_opt_consts_typescript() {
    javascript("ts", "ts");
}

#[test]
fn bindgen_opt_consts_cli_discovery_and_duplicates() {
    let dir = Dir::new("opt-consts-cli");
    let file = dir.write("kernel.rc", KERNEL);
    let file = file.to_str().unwrap();
    for flag in ["--opt", "--consts"] {
        let r = recant(&["bindgen", file, "--lang", "c", flag, flag]);
        assert_eq!(r.code, Exit::Usage, "{r:?}");
        assert!(r.out.is_empty());
    }
    assert!(recant(&["--help"]).out.contains("[--opt] [--consts]"));
    assert!(recant(&["man"]).out.contains(".B \\-\\-consts"));
    for shell in ["bash", "zsh"] {
        let out = recant(&["completions", shell]).out;
        assert!(
            out.contains("--opt --consts") || out.contains("'--consts["),
            "{shell}"
        );
    }
    let fish = recant(&["completions", "fish"]).out;
    for flag in ["opt", "consts"] {
        assert!(
            fish.contains(&format!("from bindgen' -l {flag} ")),
            "{flag}"
        );
    }
}
