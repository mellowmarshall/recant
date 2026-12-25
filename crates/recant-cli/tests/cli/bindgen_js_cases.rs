use super::Suite;
use crate::bindgen_fixtures::{
    OPT_CONSTS_VECTORS, PRNG_ECC_TR_KERNEL, comp_consts_src, host_assignments, opt_consts_pair,
    prng_ecc_tr_states,
};
use crate::bindgen_vectors::{COMMITTED, Dir, Lane, bindgen_ok, mir_layout, mir_run, scalar_type};
use crate::support::{Temp, examples_dir, recant};
use recant_ast::runs::{Outcome, runs};
use recant_cli::exit::Exit;
use recant_syntax::host_layout::Layout;

fn assign(paths: &[Option<Lane>], words: &[u32], layout: &Layout) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = "{ const s = createKernelState();\n".to_string();
    for (i, lane) in paths.iter().enumerate() {
        let Some(lane) = lane else { continue };
        if lane.low {
            continue;
        }
        let value = if lane.high.is_some() {
            words[i - 1] as u64 | ((words[i] as u64) << 32)
        } else {
            words[i] as u64
        };
        let value = match scalar_type(&lane.path, layout) {
            "bool" => (value != 0).to_string(),
            "i8" => (value as i8).to_string(),
            "i16" => (value as i16).to_string(),
            "i32" => (value as i32).to_string(),
            "i64" => format!("{}n", value as i64),
            "u64" => format!("{value}n"),
            _ => value.to_string(),
        };
        body += &format!("s.{} = {value};\n", lane.path);
    }
    body + "let before = structuredClone(s);\n"
}

fn compare(paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let shift = if lane.high.is_some() { 32 } else { 0 };
        body += &format!(
            "assert.equal(Number(BigInt.asUintN(32, BigInt(s.{}) >> {shift}n)), {want});\n",
            lane.path
        );
    }
    body
}

fn js_case(
    checked: &recant_mir::wf::Checked<'_>,
    layout: &Layout,
    paths: &[Option<Lane>],
    start: &[u32],
    fuel: u32,
    budget: u32,
    want: Option<&Outcome>,
) -> String {
    let expected = mir_run(checked, start, false, fuel, budget);
    if let Some(w) = want {
        assert_eq!(&expected, w);
    }
    let mut body = assign(paths, start, layout);
    match expected {
        Outcome::Ok(end) => {
            body += "kernel_forward(s);\n";
            body += &compare(paths, &end);
            match mir_run(checked, &end, true, fuel, budget) {
                Outcome::Ok(restored) => {
                    assert_eq!(restored, start);
                    body += "kernel_backward(s); assert.deepEqual(s, before);\n";
                    body += &compare(paths, start);
                }
                Outcome::Stop(stop) => {
                    body += &format!("stopped(kernel_backward, s, RecantStop.{stop});\n");
                }
            }
        }
        Outcome::Stop(stop) => {
            body += &format!("stopped(kernel_forward, s, RecantStop.{stop});\n");
            if let Outcome::Stop(stop) = mir_run(checked, start, true, fuel, budget) {
                body += &format!("stopped(kernel_backward, s, RecantStop.{stop});\n");
            }
        }
    }
    body + "}\n"
}

pub(super) fn vectors(suite: &mut Suite) {
    for relative in COMMITTED {
        let file = examples_dir().join(relative);
        let src = std::fs::read_to_string(&file).unwrap();
        let (module, layout, paths) = mir_layout(&file);
        let checked = recant_mir::wf::check(&module).unwrap();
        let mut body = String::new();
        for run in runs(&src).unwrap() {
            body += &js_case(
                &checked,
                &layout,
                &paths,
                &run.start,
                run.fuel,
                run.budget,
                Some(&run.want),
            );
        }
        suite.add(&file, &body);
    }
    for (ty, ops) in [("u32", ["/", "%"]), ("i32", ["/$", "%$"])] {
        for op in ops {
            let src = format!(
                "edition \"2027\"\na: {ty}\nb: {ty}\nout: {ty}\n\
                 fn main() {{ out += 1; out += a {op} b; out += 2 }}"
            );
            let file = Temp::with("js-division.rc", &src);
            let (module, layout, paths) = mir_layout(file.path());
            let checked = recant_mir::wf::check(&module).unwrap();
            let mut body = String::new();
            for (a, b) in [
                (0xffff_fff9, 2),
                (7, 0xffff_fffe),
                (0xffff_fff9, 0xffff_fffe),
                (0x8000_0000, 1),
                (0x8000_0000, 2),
                (0x8000_0000, 0xffff_ffff),
                (7, 0),
            ] {
                body += &js_case(
                    &checked,
                    &layout,
                    &paths,
                    &[a, b, 9],
                    200_000,
                    200_000,
                    None,
                );
            }
            suite.add(file.path(), &body);
        }
    }
    for ty in ["i32", "i64"] {
        let unsigned = if ty == "i64" { "u64" } else { "u32" };
        let division = if ty == "i32" {
            "quotient += a /$ b; remainder += a %$ b;"
        } else {
            "quotient += a + b; remainder -= a - b;"
        };
        let src = format!(
            "edition \"2027\"\na: {ty}\nb: {ty}\ncount: {unsigned}\nquotient: {ty}\n\
             remainder: {ty}\nleft: {ty}\nright: {unsigned}\nsigned_right: {ty}\n\
             wrapping: {ty}\nrotated: {ty}\nrotated_back: {ty}\n\
             fn main() {{ {division} left ^= a << count; right ^= (a as {unsigned}) >> count; \
             signed_right ^= a >>$ count; wrapping += a * b + (0 - b); \
             rotated rotl= count; rotated_back rotr= count }}"
        );
        let file = Temp::with("js-arithmetic.rc", &src);
        let (module, layout, paths) = mir_layout(file.path());
        let checked = recant_mir::wf::check(&module).unwrap();
        let min = if ty == "i64" {
            i64::MIN
        } else {
            i32::MIN as i64
        };
        let mut body = String::new();
        for (a, b, count) in [
            (-7, 2, 0),
            (-7, 2, 7),
            (-7, 2, 37),
            (7, -2, 1),
            (-7, -2, 31),
            (min, 1, 32),
            (min, 2, 33),
            (-1, 2, 63),
            (-1, 2, 64),
            (-1, 2, 65),
            (-1, 2, -1),
            (7, 0, 0),
            (min, -1, 0),
        ] {
            let mut start: Vec<u32> = [a, b, count, 0, 0, 0, 0, 0, 0, -1, -1]
                .into_iter()
                .flat_map(|v| {
                    if ty == "i64" {
                        vec![v as u32, ((v as u64) >> 32) as u32]
                    } else {
                        vec![v as u32]
                    }
                })
                .collect();
            start.resize(module.vars.len(), 0);
            body += &js_case(&checked, &layout, &paths, &start, 200_000, 200_000, None);
        }
        suite.add(file.path(), &body);
    }
    let wide = "edition \"2027\"\na: u64\nb: u64\ncount: u64\nsum: u64\ndifference: u64\n\
                product: u64\nleft: u64\nright: u64\n\
                fn main() { sum += a + b; difference -= a - b; product ^= a * b; \
                left ^= a << count; right ^= a >> count }";
    let file = Temp::with("js-wide-wrap.rc", wide);
    let (module, layout, paths) = mir_layout(file.path());
    let checked = recant_mir::wf::check(&module).unwrap();
    let mut body = String::new();
    for count in [0, 1, 31, 32, 63, 64, 65, 0x1_0000_0001] {
        let mut start: Vec<u32> = [u64::MAX, 2, count, 0, 0, 0, 0, 0]
            .into_iter()
            .flat_map(|v| [v as u32, (v >> 32) as u32])
            .collect();
        start.resize(module.vars.len(), 0);
        body += &js_case(&checked, &layout, &paths, &start, 200_000, 200_000, None);
    }
    suite.add(file.path(), &body);
}

pub(super) fn showcases_consts_and_stdlib(suite: &mut Suite) {
    for name in [
        "const_assert_showcase",
        "const_fn_while_control",
        "sort_showcase",
    ] {
        let file = examples_dir().join(format!("../ed2027/{name}.rc"));
        let result = recant(&["test", file.to_str().unwrap()]);
        assert_eq!(result.code, Exit::Ok, "{result:?}");
        let src = std::fs::read_to_string(&file).unwrap();
        let (module, layout, paths) = mir_layout(&file);
        let checked = recant_mir::wf::check(&module).unwrap();
        let mut body = String::new();
        for run in runs(&src).unwrap() {
            body += &js_case(
                &checked, &layout, &paths, &run.start, run.fuel, run.budget, None,
            );
        }
        assert!(!body.is_empty());
        suite.add_checked(
            &file,
            &body,
            &[
                "fib_table",
                "invert_perm",
                "matmul2",
                "classify",
                "PERM",
                "FIB",
                "INPUT",
                "SIGNED",
                "VALUES",
            ],
        );
    }
    let library = Temp::with(
        "js-library.rc",
        "edition \"2027\"\nstruct Packet { value: i64 }\n\
         fn bump(p: &mut Packet) { p.value += 1 }",
    );
    suite.source(
        &format!(
            "edition \"2027\"\nimport \"{}\" as lib\np: lib::Packet\n\
             fn main() {{ cant lib::bump(&mut p) }}",
            library.path().file_name().unwrap().to_str().unwrap()
        ),
        "const s = createKernelState(); s.p.value = 9223372036854775807n;\n\
         const before = structuredClone(s); kernel_forward(s);\n\
         assert.equal(s.p.value, -9223372036854775808n);\n\
         kernel_backward(s); assert.deepEqual(s, before);",
    );

    let out_rc = Temp::with("js-output.rc", "x\nprocedure main\nx += 1");
    let cdir = Dir::new("js-consts");
    let comp_rc = cdir.write("comp.rc", &comp_consts_src(true));
    let prng_rc = Temp::with("js-prng-ecc-tr.rc", PRNG_ECC_TR_KERNEL);
    let prng_states = prng_ecc_tr_states();
    for (idx, (lang, ext)) in [("js", "mjs"), ("ts", "ts")].into_iter().enumerate() {
        for prefix in ["alpha", "beta"] {
            let output = suite.root.path().join(format!("{prefix}.{ext}"));
            let result = recant(&[
                "bindgen",
                out_rc.path().to_str().unwrap(),
                "--lang",
                lang,
                "--name",
                prefix,
                "--out",
                output.to_str().unwrap(),
            ]);
            assert_eq!(
                (result.code, result.out.as_str()),
                (Exit::Ok, ""),
                "{result:?}"
            );
            assert_eq!(
                std::fs::read_to_string(output).unwrap(),
                bindgen_ok(out_rc.path(), lang, prefix, &[])
            );
        }
        let mod_runner = format!("modules.{ext}");
        suite.root.write(
            &mod_runner,
            &format!(
                "import assert from 'node:assert/strict';\n\
                 import * as alpha from './alpha.{ext}';\nimport * as beta from './beta.{ext}';\n\
                 const a = alpha.createAlphaState(), b = beta.createBetaState();\n\
                 alpha.alpha_forward(a); assert.equal(a.x, 1); assert.equal(b.x, 0);\n\
                 beta.beta_forward(b); assert.equal(b.x, 1);\n\
                 alpha.alpha_backward(a); beta.beta_backward(b);\n\
                 assert.equal(a.x, 0); assert.equal(b.x, 0);"
            ),
        );
        suite.runners[idx].push(mod_runner);

        let (plain, opt) = opt_consts_pair(&cdir, lang, "plain", "kernel", false);
        let ts = lang == "ts";
        if ts {
            assert!(opt.contains("export const WIDE: bigint = 18446744073709551615n;"));
            assert!(
                opt.contains(
                    "export const SBOX: readonly number[] = Object.freeze([1, 2, 5, 10]);"
                )
            );
        } else {
            assert!(opt.contains("export const MOST = -9223372036854775808n;"));
        }
        suite.root.write(&format!("opt_plain.{ext}"), &plain);
        suite.root.write(&format!("opt_kernel.{ext}"), &opt);
        let mut opt_vecs = String::new();
        for v in OPT_CONSTS_VECTORS {
            opt_vecs += &format!(
                "{{ const p = plain.createPlainState(); const o = kernel.createKernelState();\n\
                 p.x = o.x = {0}; p.y = o.y = {1}; p.a = o.a = {2};\n\
                 plain.plain_forward(p); kernel.kernel_forward(o);\n\
                 assert.deepEqual([p.x, p.y, p.a], [o.x, o.y, o.a]);\n\
                 assert.deepEqual([o.x, o.y], [{3}, {4}]);\n\
                 plain.plain_backward(p); kernel.kernel_backward(o);\n\
                 assert.deepEqual([p.x, p.y, o.x, o.y], [{0}, {1}, {0}, {1}]); }}\n",
                v[0], v[1], v[2], v[3], v[4]
            );
        }
        let opt_typed = if ts {
            "const wide: bigint = kernel.WIDE; const sbox: readonly number[] = kernel.SBOX;\n\
             const on: boolean = kernel.ON; assert.equal(wide, 18446744073709551615n);\n\
             assert.equal(sbox.length + Number(on), 5);\n"
        } else {
            ""
        };
        let opt_runner = format!("run_opt.{ext}");
        suite.root.write(
            &opt_runner,
            &format!(
                "import assert from 'node:assert/strict';\n\
                 import * as plain from './opt_plain.{ext}';\n\
                 import * as kernel from './opt_kernel.{ext}';\n\
                 assert.equal(kernel.ROUNDS, 16); assert.equal(kernel.LOW, -128);\n\
                 assert.equal(kernel.NEG, -2147483648);\n\
                 assert.equal(kernel.WIDE, 18446744073709551615n);\n\
                 assert.equal(kernel.MOST, -9223372036854775808n);\n\
                 assert.equal(kernel.ON, true); assert.equal(kernel.OFF, false);\n\
                 assert.deepEqual(kernel.ONE, [7]); assert.deepEqual(kernel.SBOX, [1, 2, 5, 10]);\n\
                 assert.deepEqual(kernel.TAG, [79, 75]);\n\
                 assert.ok(Object.isFrozen(kernel.SBOX) && Object.isFrozen(kernel.ONE));\n\
                 assert.equal(kernel.forward, 5);\n{opt_typed}{opt_vecs}"
            ),
        );
        suite.runners[idx].push(opt_runner);

        let comp = bindgen_ok(&comp_rc, lang, "kernel", &["--consts"]);
        let lines: &[&str] = if ts {
            &[
                "export const G2: readonly (readonly number[])[] = \
                 Object.freeze([Object.freeze([1, -2, 3]), Object.freeze([-4, 5, -6])]);\n",
                "export const ORIGIN: { readonly x: number; readonly y: boolean } = \
                 Object.freeze({ x: -3, y: true });\n",
                "export const T: readonly [number, bigint, boolean] = \
                 Object.freeze([7, -9n, true] as const);\n",
                "export const PAIRS: readonly (readonly [number, number])[] = \
                 Object.freeze([Object.freeze([1, -1] as const), Object.freeze([2, -2] as const)]);\n",
                "export const PTS: readonly { readonly x: number; readonly y: boolean }[] = ",
                "export const C: number = 1;\n",
            ]
        } else {
            &[
                "export const ONE = Object.freeze([Object.freeze([42])]);\n",
                "export const PAIRS = \
                 Object.freeze([Object.freeze([1, -1]), Object.freeze([2, -2])]);\n",
            ]
        };
        for line in lines {
            assert!(comp.contains(line), "{line}\n{comp}");
        }
        suite.root.write(&format!("comp_kernel.{ext}"), &comp);
        let comp_typed = if ts {
            "const g2: readonly (readonly number[])[] = k.G2;\n\
             const big: { readonly w: bigint; readonly t: readonly [number, boolean] } = k.BIG;\n\
             assert.equal(g2.length + big.t.length, 4);\n"
        } else {
            ""
        };
        let comp_runner = format!("run_comp.{ext}");
        suite.root.write(
            &comp_runner,
            &format!(
                "import assert from 'node:assert/strict';\n\
                 import * as k from './comp_kernel.{ext}';\n\
                 const frozen = (v) => typeof v !== 'object' || \
                 (Object.isFrozen(v) && Object.values(v).every(frozen));\n\
                 assert.deepEqual(k.G2, [[1, -2, 3], [-4, 5, -6]]);\n\
                 assert.deepEqual(k.G3, [[[1, 2], [3, 4]], [[5, 6], [7, 8]]]);\n\
                 assert.deepEqual(k.ORIGIN, {{ x: -3, y: true }});\n\
                 assert.deepEqual(k.BIG, {{ a: 4294967295, on: true, w: -9223372036854775808n, \
                 arr: [9, 8], p: {{ x: -32768, y: false }}, t: [255, true] }});\n\
                 assert.deepEqual(k.PTS, [{{ x: 1, y: true }}, {{ x: -2, y: false }}]);\n\
                 assert.deepEqual(k.T, [7, -9n, true]);\n\
                 assert.deepEqual(k.PAIRS, [[1, -1], [2, -2]]);\n\
                 assert.deepEqual(k.ONE, [[42]]);\n\
                 assert.deepEqual(k.forward, [[18446744073709551615n], [0n]]);\n\
                 assert.equal(k.C, 1); assert.deepEqual(k.CS, [0, 2, 1]);\n\
                 assert.deepEqual(k.TAGGED, [{{ c: 2, n: 9 }}]);\n\
                 for (const v of [k.G2, k.G3, k.ORIGIN, k.BIG, k.PTS, k.T, k.PAIRS, \
                 k.ONE, k.forward, k.CS, k.TAGGED]) assert.ok(frozen(v));\n\
                 assert.throws(() => {{ 'use strict'; k.BIG.p.x = 1; }});\n{comp_typed}"
            ),
        );
        suite.runners[idx].push(comp_runner);

        let prng_mod = format!("prng_kernel.{ext}");
        suite
            .root
            .write(&prng_mod, &bindgen_ok(prng_rc.path(), lang, "kernel", &[]));
        let mut prng_script = format!(
            "import assert from 'node:assert/strict';\n\
             import {{ createKernelState, kernel_forward, kernel_backward }} from './{prng_mod}';\n"
        );
        for (before, after) in &prng_states {
            prng_script += &format!(
                "{{\nconst s = createKernelState();\n{}const start = structuredClone(s);\n\
                 const want = createKernelState();\n{}kernel_forward(s);\n\
                 assert.deepEqual(s, want);\nkernel_backward(s);\n\
                 assert.deepEqual(s, start);\n}}\n",
                host_assignments(before, "s", "n", ";\n"),
                host_assignments(after, "want", "n", ";\n")
            );
        }
        let prng_runner = format!("run_prng.{ext}");
        suite.root.write(&prng_runner, &prng_script);
        suite.runners[idx].push(prng_runner);
    }
}
