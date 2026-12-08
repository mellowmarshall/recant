use super::{correct, haar, mix, secded, shuffle, weyl, xs32, xs64};
use crate::bindgen_native::native;
use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const KERNEL: &str = "edition \"2027\"
import \"std/prng.rc\" as prng
import \"std/ecc.rc\" as ecc
import \"std/transform.rc\" as tr
s: u32
w: u64
lo: u32
hi: u32
key: u32
a: u32
b: u32
data: u32
code8: u32
pos: u32
status: u32
d: [u32; 4]
h: [i32; 4]
#[budget(erased_bits <= 0)]
fn main() {
  cant prng::xorshift32_step(&mut s)
  cant prng::xorshift64_step(&mut w)
  cant prng::weyl_feistel_step(&mut lo, &mut hi, &key)
  cant prng::mix32(&mut a, &mut b)
  cant ecc::secded84_correct(&mut code8, &mut pos, &mut status)
  cant tr::delta_encode(&mut d)
  cant tr::feistel_shuffle(&mut d, &key)
  cant tr::haar_lift_array(&mut h)
}
";

const PRIVATE: [&str; 8] = [
    "const fn",
    "const assert",
    "std/",
    "unxorshift32",
    "secded84_table_ok",
    "syndrome74",
    "haar_even",
    "feistel_f",
];

/// One state as `(field, value)` pairs, in a host-language literal syntax.
type State = Vec<(&'static str, String)>;

fn states() -> Vec<(State, State)> {
    let mut out = Vec::new();
    for (s, w, lo, hi, key, a, b, data, flip, d, h) in [
        (
            1u32,
            88_172_645_463_325_252u64,
            0u32,
            0u32,
            0u32,
            0u32,
            0u32,
            0xBu32,
            0x10u32,
            [10u32, 7, 7, 0],
            [5i32, 8, -5, -8],
        ),
        (
            0xFFFF_FFFF,
            u64::MAX,
            7,
            9,
            0x9E37_79B9,
            3,
            0x8000_0000,
            0x6,
            0x81,
            [0xFFFF_FFFF, 0, 1, 2],
            [i32::MIN, i32::MAX, -1, 0],
        ),
    ] {
        let noisy = secded(data) ^ flip;
        let (fixed, pos, status) = correct(noisy);
        let mut d2 = d;
        for i in (1..4).rev() {
            d2[i] = d[i].wrapping_sub(d[i - 1]);
        }
        shuffle(&mut d2, key);
        let (h0, h1) = haar(h[0], h[1]);
        let (h2, h3) = haar(h[2], h[3]);
        let (lo2, hi2) = weyl(lo, hi, key);
        let (a2, b2) = mix(a, b);
        let list = |v: &[String]| format!("[{}]", v.join(", "));
        let u = |v: &[u32]| list(&v.iter().map(u32::to_string).collect::<Vec<_>>());
        let i = |v: &[i32]| list(&v.iter().map(i32::to_string).collect::<Vec<_>>());
        let state = |s: u32,
                     w: u64,
                     lo: u32,
                     hi: u32,
                     a: u32,
                     b: u32,
                     code: u32,
                     pos: u32,
                     status: u32,
                     d: &[u32],
                     h: &[i32]| {
            vec![
                ("s", s.to_string()),
                ("w", format!("{w}@")),
                ("lo", lo.to_string()),
                ("hi", hi.to_string()),
                ("key", key.to_string()),
                ("a", a.to_string()),
                ("b", b.to_string()),
                ("data", data.to_string()),
                ("code8", code.to_string()),
                ("pos", pos.to_string()),
                ("status", status.to_string()),
                ("d", u(d)),
                ("h", i(h)),
            ]
        };
        out.push((
            state(s, w, lo, hi, a, b, noisy, 0, 0, &d, &h),
            state(
                xs32(s),
                xs64(w),
                lo2,
                hi2,
                a2,
                b2,
                fixed,
                pos,
                status,
                &d2,
                &[h0, h1, h2, h3],
            ),
        ));
    }
    out
}

fn assignments(state: &State, target: &str, bigint: &str, sep: &str) -> String {
    state
        .iter()
        .map(|(field, value)| format!("{target}.{field} = {}{sep}", value.replace('@', bigint)))
        .collect()
}

fn python(bindings: &str) -> String {
    let mut script = format!("{bindings}\nfrom copy import deepcopy\n");
    for (before, after) in states() {
        script += &format!(
            "s = KernelState()\n{}start = deepcopy(s)\nwant = KernelState()\n{}assert kernel_forward(s) is None\nassert s == want, (s, want)\nassert kernel_backward(s) is None\nassert s == start\n",
            assignments(&before, "s", "", "\n"),
            assignments(&after, "want", "", "\n")
        );
    }
    script
}

fn node(module: &str) -> String {
    let mut script = format!(
        "import assert from 'node:assert/strict';\nimport {{ createKernelState, kernel_forward, kernel_backward }} from './{module}';\n"
    );
    for (before, after) in states() {
        script += &format!(
            "{{\nconst s = createKernelState();\n{}const start = structuredClone(s);\nconst want = createKernelState();\n{}kernel_forward(s);\nassert.deepEqual(s, want);\nkernel_backward(s);\nassert.deepEqual(s, start);\n}}\n",
            assignments(&before, "s", "n", ";\n"),
            assignments(&after, "want", "n", ";\n")
        );
    }
    script
}

#[test]
fn stdlib_prng_ecc_transform_bindings_execute_in_python_and_node_and_hide_library_internals() {
    let file = Temp::with("std-prng-ecc-transform-kernel.rc", KERNEL);
    let path = file.path().to_str().unwrap();
    let scoped = examples_dir().join("scoped");
    let mut generated = Vec::new();
    for lang in ["c", "cpp", "rust", "python", "go", "ts", "js"] {
        let result = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(result.code, Exit::Ok, "{lang}: {result:?}");
        for leak in PRIVATE
            .iter()
            .copied()
            .chain([path, scoped.to_str().unwrap()])
        {
            assert!(!result.out.contains(leak), "{lang} leaks {leak}");
        }
        let entry = match lang {
            "cpp" => "Stop forward(State& state)",
            "go" => "func Forward(s *State) Stop",
            _ => "kernel_forward",
        };
        assert!(result.out.contains(entry), "{lang}");
        generated.push((lang, result.out));
    }
    let source = |lang: &str| {
        generated
            .iter()
            .find(|(l, _)| *l == lang)
            .unwrap()
            .1
            .as_str()
    };
    let script = Temp::with("std-prng-ecc-transform.py", &python(source("python")));
    native(
        Command::new("python3")
            .args(["-I", "-S", "-B"])
            .arg(script.path()),
    );
    let root = Temp::new("std-prng-ecc-transform-node");
    std::fs::create_dir(root.path()).unwrap();
    for (lang, ext) in [("js", "mjs"), ("ts", "ts")] {
        std::fs::write(root.path().join(format!("kernel.{ext}")), source(lang)).unwrap();
        let runner = root.path().join(format!("run.{ext}"));
        std::fs::write(&runner, node(&format!("kernel.{ext}"))).unwrap();
        native(Command::new("node").arg(&runner));
    }
    std::fs::remove_dir_all(root.path()).unwrap();
}
