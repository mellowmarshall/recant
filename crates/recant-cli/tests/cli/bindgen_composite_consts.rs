use crate::bindgen_native::native;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};
use std::process::Command;

const ENUMS: &str = "enum Color { Red, Green, Blue }
struct Tagged { c: Color, n: u8 }
const C: Color = Color::Green
const CS: [Color; 3] = [Color::Red, Color::Blue, Color::Green]
const TAGGED: [Tagged; 1] = [Tagged { c: Color::Blue, n: 9 }]
";

const BASE: &str = "struct Point { x: i16, y: bool }
struct Big { a: u32, on: bool, w: i64, arr: [u8; 2], p: Point, t: (u8, bool) }
const G2: [[i16; 3]; 2] = [[1, -2, 3], [-4, 5, -6]]
const G3: [[[u8; 2]; 2]; 2] = [[[1, 2], [3, 4]], [[5, 6], [7, 8]]]
const ORIGIN: Point = Point { x: -3, y: true }
const BIG: Big = Big { a: 4294967295, on: true, w: -9223372036854775808, arr: [9, 8], p: Point { x: -32768, y: false }, t: (255, true) }
const PTS: [Point; 2] = [Point { x: 1, y: true }, Point { x: -2, y: false }]
const T: (u32, i64, bool) = (7, -9, true)
const PAIRS: [(u8, i16); 2] = [(1, -1), (2, -2)]
const ONE: [[u32; 1]; 1] = [[42]]
const forward: [[u64; 1]; 2] = [[18446744073709551615], [0]]
x: u32
fn main() { x += 1 }
";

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

fn bindings(dir: &Dir, lang: &str, enums: bool) -> String {
    let src = format!("edition \"2027\"\n{}{BASE}", if enums { ENUMS } else { "" });
    let file = dir.write("kernel.rc", &src);
    let file = file.to_str().unwrap();
    let r = recant(&[
        "bindgen", file, "--lang", lang, "--name", "kernel", "--consts",
    ]);
    assert_eq!(r.code, Exit::Ok, "{lang}: {r:?}");
    r.out
}

fn compile(cmd: &str, args: &[&str], main: &Path, binary: &Path) {
    native(Command::new(cmd).args(args).arg(main).arg("-o").arg(binary));
    native(&mut Command::new(binary));
}

#[test]
fn bindgen_composite_consts_c99() {
    let dir = Dir::new("composite-consts-c");
    let out = bindings(&dir, "c", false);
    for line in [
        "#include <stdbool.h>\n",
        "static const int16_t kernel_G2[2][3] = { { 1, -2, 3 }, { -4, 5, -6 } };\n",
        "static const struct { int16_t x; bool y; } kernel_PTS[2] = { { 1, true }, { -2, false } };\n",
        "static const struct { uint32_t _0; int64_t _1; bool _2; } kernel_T = { 7u, -9LL, true };\n",
        "static const uint32_t kernel_ONE[1][1] = { { 42u } };\n",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    dir.write("kernel.h", &out);
    let main = dir.write("main.c", "#include <stdio.h>\n#include \"kernel.h\"\n#define CHECK(c) do { if (!(c)) { fprintf(stderr, \"line %d\\n\", __LINE__); return 1; } } while (0)\nint main(void) {\nint n = 1;\nCHECK(sizeof kernel_G2 == 6 * sizeof(int16_t) && sizeof kernel_G2[0] == 3 * sizeof(int16_t));\nCHECK(kernel_G2[0][0] == 1 && kernel_G2[0][1] == -2 && kernel_G2[0][2] == 3);\nCHECK(kernel_G2[1][0] == -4 && kernel_G2[1][1] == 5 && kernel_G2[1][2] == -6);\nfor (int i = 0; i < 2; i++) for (int j = 0; j < 2; j++) for (int k = 0; k < 2; k++) CHECK(kernel_G3[i][j][k] == n++);\nCHECK(sizeof kernel_G3 == 8);\nCHECK(kernel_ORIGIN.x == -3 && kernel_ORIGIN.y);\nCHECK(kernel_BIG.a == UINT32_MAX && kernel_BIG.on && kernel_BIG.w == INT64_MIN);\nCHECK(kernel_BIG.arr[0] == 9 && kernel_BIG.arr[1] == 8 && kernel_BIG.p.x == INT16_MIN && !kernel_BIG.p.y);\nCHECK(kernel_BIG.t._0 == 255 && kernel_BIG.t._1);\nCHECK(sizeof kernel_PTS / sizeof kernel_PTS[0] == 2 && kernel_PTS[0].x == 1 && kernel_PTS[0].y && kernel_PTS[1].x == -2 && !kernel_PTS[1].y);\nCHECK(kernel_T._0 == 7u && kernel_T._1 == -9 && kernel_T._2);\nCHECK(kernel_PAIRS[0]._0 == 1 && kernel_PAIRS[0]._1 == -1 && kernel_PAIRS[1]._0 == 2 && kernel_PAIRS[1]._1 == -2);\nCHECK(sizeof kernel_ONE == sizeof(uint32_t) && kernel_ONE[0][0] == 42u);\nCHECK(kernel_const_forward[0][0] == UINT64_MAX && kernel_const_forward[1][0] == 0u);\nreturn 0;\n}\n");
    let flags = ["-std=c99", "-Wall", "-Wextra", "-Werror"];
    compile("cc", &flags, &main, &dir.0.join("host-c"));
}

#[test]
fn bindgen_composite_consts_cpp20() {
    let dir = Dir::new("composite-consts-cpp");
    let out = bindings(&dir, "cpp", true);
    for line in [
        "inline constexpr std::array<std::array<std::int16_t, 3>, 2> G2 = { { { { 1, -2, 3 } }, { { -4, 5, -6 } } } };\n",
        "inline constexpr std::array<std::array<std::uint32_t, 1>, 1> ONE = { { { { 42u } } } };\n",
        "inline constexpr std::uint32_t C = 1u;\n",
        "inline constexpr std::array<std::uint32_t, 3> CS = { 0u, 2u, 1u };\n",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    assert!(out.contains(" const_T = { 7u, -9LL, true };\n") && out.contains(" const_forward = "));
    dir.write("kernel.hpp", &out);
    let main = dir.write("main.cpp", "#include <limits>\n#include \"kernel.hpp\"\nusing namespace kernel;\nstatic_assert(G2.size() == 2 && G2[0].size() == 3 && G2[0][0] == 1 && G2[0][1] == -2 && G2[0][2] == 3);\nstatic_assert(G2[1][0] == -4 && G2[1][1] == 5 && G2[1][2] == -6);\nconstexpr bool g3() { int n = 1; for (auto& a : G3) for (auto& b : a) for (auto v : b) if (v != n++) return false; return n == 9; }\nstatic_assert(g3());\nstatic_assert(ORIGIN.x == -3 && ORIGIN.y);\nstatic_assert(BIG.a == std::numeric_limits<std::uint32_t>::max() && BIG.on && BIG.w == std::numeric_limits<std::int64_t>::min());\nstatic_assert(BIG.arr[0] == 9 && BIG.arr[1] == 8 && BIG.p.x == std::numeric_limits<std::int16_t>::min() && !BIG.p.y);\nstatic_assert(BIG.t._0 == 255 && BIG.t._1);\nstatic_assert(PTS.size() == 2 && PTS[0].x == 1 && PTS[0].y && PTS[1].x == -2 && !PTS[1].y);\nstatic_assert(const_T._0 == 7u && const_T._1 == -9 && const_T._2);\nstatic_assert(PAIRS[0]._0 == 1 && PAIRS[0]._1 == -1 && PAIRS[1]._0 == 2 && PAIRS[1]._1 == -2);\nstatic_assert(ONE.size() == 1 && ONE[0].size() == 1 && ONE[0][0] == 42u);\nstatic_assert(const_forward[0][0] == std::numeric_limits<std::uint64_t>::max() && const_forward[1][0] == 0u);\nstatic_assert(C == 1u && CS[0] == 0u && CS[1] == 2u && CS[2] == 1u);\nstatic_assert(TAGGED.size() == 1 && TAGGED[0].c == 2u && TAGGED[0].n == 9u);\nint main() { return ORIGIN.x == -3 ? 0 : 1; }\n");
    let flags = ["-std=c++20", "-Wall", "-Wextra", "-Werror"];
    compile("c++", &flags, &main, &dir.0.join("host-cpp"));
}

#[test]
fn bindgen_composite_consts_rust() {
    let dir = Dir::new("composite-consts-rust");
    let out = bindings(&dir, "rust", false);
    for line in [
        "pub const G2: [[i16; 3]; 2] = [[1, -2, 3], [-4, 5, -6]];\n",
        "pub const T: (u32, i64, bool) = (7, -9, true);\n",
        "pub const PAIRS: [(u8, i16); 2] = [(1, -1), (2, -2)];\n",
        "#[derive(Clone, Copy, Debug, PartialEq, Eq)]\npub struct Point {\n    pub x: i16,\n    pub y: bool,\n}\n",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    assert_eq!(out.matches("pub struct Point ").count(), 1, "{out}");
    let lib = dir.write("kernel.rs", &out);
    let main = dir.write("main.rs", "#![forbid(unsafe_code)]\nuse kernel::*;\nfn main() {\nassert_eq!(G2, [[1i16, -2, 3], [-4, 5, -6]]);\nassert_eq!(G3, [[[1u8, 2], [3, 4]], [[5, 6], [7, 8]]]);\nassert_eq!(ORIGIN, Point { x: -3, y: true });\nassert_eq!(BIG, Big { a: u32::MAX, on: true, w: i64::MIN, arr: [9, 8], p: Point { x: i16::MIN, y: false }, t: (255, true) });\nassert_eq!(PTS, [Point { x: 1, y: true }, Point { x: -2, y: false }]);\nassert_eq!(T, (7u32, -9i64, true));\nassert_eq!(PAIRS, [(1u8, -1i16), (2, -2)]);\nassert_eq!(ONE, [[42u32]]);\nassert_eq!(forward, [[u64::MAX], [0]]);\n}\n");
    let rlib = dir.0.join("libkernel.rlib");
    let flags = ["--edition", "2021", "-D", "warnings"];
    native(
        Command::new("rustc")
            .args(flags)
            .args(["--crate-type", "rlib", "--crate-name", "kernel"])
            .arg(&lib)
            .arg("-o")
            .arg(&rlib),
    );
    let mut extern_arg = std::ffi::OsString::from("kernel=");
    extern_arg.push(&rlib);
    native(
        Command::new("rustc")
            .args(flags)
            .args(["--crate-name", "host", "--extern"])
            .arg(extern_arg)
            .arg(&main)
            .arg("-o")
            .arg(dir.0.join("host-rust")),
    );
    native(&mut Command::new(dir.0.join("host-rust")));
}

#[test]
fn bindgen_composite_consts_go() {
    let dir = Dir::new("composite-consts-go");
    let out = bindings(&dir, "go", true);
    for line in [
        "var KernelG2 = [2][3]int16{{1, -2, 3}, {-4, 5, -6}}\n",
        "var KernelPts = [2]struct { X int16; Y bool }{{X: 1, Y: true}, {X: -2, Y: false}}\n",
        "const KernelC uint32 = 1\n",
        "var KernelOne = [1][1]uint32{{42}}\n",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    dir.write("go.mod", "module host.test\n\ngo 1.20\n");
    dir.write("kernel/kernel.go", &out);
    dir.write("main.go", "package main\n\nimport (\n\t\"math\"\n\t\"os\"\n\n\tk \"host.test/kernel\"\n)\n\nfunc check(ok bool, line int) {\n\tif !ok {\n\t\tprintln(line)\n\t\tos.Exit(1)\n\t}\n}\n\nfunc main() {\n\tcheck(k.KernelG2 == [2][3]int16{{1, -2, 3}, {-4, 5, -6}}, 1)\n\tcheck(k.KernelG3 == [2][2][2]uint8{{{1, 2}, {3, 4}}, {{5, 6}, {7, 8}}}, 2)\n\tcheck(k.KernelOrigin.X == -3 && k.KernelOrigin.Y, 3)\n\tb := k.KernelBig\n\tcheck(b.A == math.MaxUint32 && b.On && b.W == math.MinInt64 && b.Arr == [2]uint8{9, 8}, 4)\n\tcheck(b.P.X == math.MinInt16 && !b.P.Y && b.T.F0 == 255 && b.T.F1, 5)\n\tcheck(len(k.KernelPts) == 2 && k.KernelPts[0].X == 1 && k.KernelPts[0].Y && k.KernelPts[1].X == -2 && !k.KernelPts[1].Y, 6)\n\tcheck(k.KernelT.F0 == 7 && k.KernelT.F1 == -9 && k.KernelT.F2, 7)\n\tcheck(k.KernelPairs[0].F0 == 1 && k.KernelPairs[0].F1 == -1 && k.KernelPairs[1].F0 == 2 && k.KernelPairs[1].F1 == -2, 8)\n\tcheck(k.KernelOne == [1][1]uint32{{42}}, 9)\n\tcheck(k.KernelForward == [2][1]uint64{{math.MaxUint64}, {0}}, 10)\n\tcheck(k.KernelC == 1 && k.KernelCs == [3]uint32{0, 2, 1}, 11)\n\tcheck(len(k.KernelTagged) == 1 && k.KernelTagged[0].C == 2 && k.KernelTagged[0].N == 9, 12)\n}\n");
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
fn bindgen_composite_consts_python() {
    let dir = Dir::new("composite-consts-python");
    let out = bindings(&dir, "python", true);
    for line in [
        "G2: tuple[tuple[int, ...], ...] = ((1, -2, 3), (-4, 5, -6))\n",
        "ONE: tuple[tuple[int, ...], ...] = ((42,),)\n",
        "T: tuple[int, int, bool] = (7, -9, True)\n",
        "from typing import NamedTuple as _recant_NamedTuple\nclass Tagged(_recant_NamedTuple):\n",
        "class Point(_recant_NamedTuple):\n    x: int\n    y: bool\nORIGIN: Point = Point(x=-3, y=True)\n",
        "C: int = 1\n",
    ] {
        assert!(out.contains(line), "{line}\n{out}");
    }
    assert_eq!(out.matches("import NamedTuple").count(), 1, "{out}");
    dir.write("kernel.py", &out);
    let main = dir.write("main.py", "import importlib.util, pathlib, sys, typing\nspec = importlib.util.spec_from_file_location('kernel', pathlib.Path(__file__).with_name('kernel.py'))\nk = importlib.util.module_from_spec(spec)\nsys.modules['kernel'] = k\nspec.loader.exec_module(k)\nhints = typing.get_type_hints(k)\nassert hints['G2'] == tuple[tuple[int, ...], ...] and hints['ORIGIN'] is k.Point and hints['PTS'] == tuple[k.Point, ...]\nassert k.G2 == ((1, -2, 3), (-4, 5, -6))\nassert k.G3 == (((1, 2), (3, 4)), ((5, 6), (7, 8)))\nassert k.ORIGIN.x == -3 and k.ORIGIN.y is True and k.ORIGIN == (-3, True)\nb = k.BIG\nassert (b.a, b.on, b.w, b.arr) == (2**32 - 1, True, -2**63, (9, 8))\nassert b.p == k.Point(x=-2**15, y=False) and b.t == (255, True)\nassert k.PTS == (k.Point(1, True), k.Point(-2, False)) and k.PTS[1].y is False\nassert k.T == (7, -9, True) and k.PAIRS == ((1, -1), (2, -2))\nassert k.ONE == ((42,),) and k.forward == ((2**64 - 1,), (0,))\nassert k.C == 1 and k.CS == (0, 2, 1) and k.TAGGED == (k.Tagged(c=2, n=9),)\ntry:\n    k.ORIGIN.x = 1\n    raise SystemExit('mutable')\nexcept AttributeError:\n    pass\n");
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
    let dir = Dir::new(&format!("composite-consts-{lang}"));
    let out = bindings(&dir, lang, true);
    let ts = lang == "ts";
    let lines: &[&str] = if ts {
        &[
            "export const G2: readonly (readonly number[])[] = Object.freeze([Object.freeze([1, -2, 3]), Object.freeze([-4, 5, -6])]);\n",
            "export const ORIGIN: { readonly x: number; readonly y: boolean } = Object.freeze({ x: -3, y: true });\n",
            "export const T: readonly [number, bigint, boolean] = Object.freeze([7, -9n, true] as const);\n",
            "export const PAIRS: readonly (readonly [number, number])[] = Object.freeze([Object.freeze([1, -1] as const), Object.freeze([2, -2] as const)]);\n",
            "export const PTS: readonly { readonly x: number; readonly y: boolean }[] = ",
            "export const C: number = 1;\n",
        ]
    } else {
        &[
            "export const ONE = Object.freeze([Object.freeze([42])]);\n",
            "export const PAIRS = Object.freeze([Object.freeze([1, -1]), Object.freeze([2, -2])]);\n",
        ]
    };
    for line in lines {
        assert!(out.contains(line), "{line}\n{out}");
    }
    dir.write("package.json", "{\"type\":\"module\"}");
    let kernel = dir.write(&format!("kernel.{ext}"), &out);
    if ts
        && Command::new("tsc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    {
        native(
            Command::new("tsc")
                .args([
                    "--noEmit", "--strict", "--target", "es2022", "--module", "nodenext",
                ])
                .arg(&kernel),
        );
    }
    let typed = if ts {
        "const g2: readonly (readonly number[])[] = k.G2;\nconst big: { readonly w: bigint; readonly t: readonly [number, boolean] } = k.BIG;\nassert.equal(g2.length + big.t.length, 4);\n"
    } else {
        ""
    };
    let main = dir.write(&format!("run.{ext}"), &format!(
        "import assert from 'node:assert/strict';\nimport * as k from './kernel.{ext}';\nconst frozen = (v) => typeof v !== 'object' || (Object.isFrozen(v) && Object.values(v).every(frozen));\nassert.deepEqual(k.G2, [[1, -2, 3], [-4, 5, -6]]);\nassert.deepEqual(k.G3, [[[1, 2], [3, 4]], [[5, 6], [7, 8]]]);\nassert.deepEqual(k.ORIGIN, {{ x: -3, y: true }});\nassert.deepEqual(k.BIG, {{ a: 4294967295, on: true, w: -9223372036854775808n, arr: [9, 8], p: {{ x: -32768, y: false }}, t: [255, true] }});\nassert.deepEqual(k.PTS, [{{ x: 1, y: true }}, {{ x: -2, y: false }}]);\nassert.deepEqual(k.T, [7, -9n, true]);\nassert.deepEqual(k.PAIRS, [[1, -1], [2, -2]]);\nassert.deepEqual(k.ONE, [[42]]);\nassert.deepEqual(k.forward, [[18446744073709551615n], [0n]]);\nassert.equal(k.C, 1); assert.deepEqual(k.CS, [0, 2, 1]); assert.deepEqual(k.TAGGED, [{{ c: 2, n: 9 }}]);\nfor (const v of [k.G2, k.G3, k.ORIGIN, k.BIG, k.PTS, k.T, k.PAIRS, k.ONE, k.forward, k.CS, k.TAGGED]) assert.ok(frozen(v));\nassert.throws(() => {{ 'use strict'; k.BIG.p.x = 1; }});\n{typed}"
    ));
    node(&main);
}

#[test]
fn bindgen_composite_consts_javascript() {
    javascript("js", "mjs");
}

#[test]
fn bindgen_composite_consts_typescript() {
    javascript("ts", "ts");
}
