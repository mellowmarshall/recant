//! `spec/apps/vibration_monitor.rc` (#2201), App 3, on the real `recant`
//! binary. One inference is more than 2 million PISA-T steps, so no test
//! runs it whole: each test runs one layer, one block of a convolution or
//! the FIR in a program that is the app's source with `main` replaced by
//! that one call (the layer procedures and the store are the app's own),
//! with `--steps 2000000`. Each layer's input is the output of the layer
//! before it in `Cnn::trace` (the first one's is `qcnn::input()`), and its
//! output must equal the trace's, word for word, on R-MIR and PISA-T,
//! forward and back (fc also with `--opt`). The blocks of each convolution are the blocks that
//! the app's layer procedure runs, and they cover every output position
//! once; `main` calls the layers in order on the globals that these tests
//! check. Thus the inference equals `Cnn::fixed().forward` without one
//! whole run. The constants of the app (weights, biases, multipliers,
//! shifts, zero points, taps, geometry) are checked against
//! `Cnn::fixed()` and the report's FIR. Each `recant` call that compiles
//! the app takes about a second or more, so Tier 1 checks only the seams
//! and the geometry of the calls in Rust and the format; Tier 2 runs every
//! block and layer, the FIR, the I/O procedures and their stops, and
//! checks the constants, docs, lint and erasure.

use crate::stdlib_fips::erased;
use crate::support::{Temp, csv, recant};
use crate::tiers::root;
use recant_cli::exit::Exit;
use recant_engine::cases_baseline::{FIR_TAPS, SIGNAL};
use recant_workloads::fir;
use recant_workloads::qcnn::{
    self, CONV1_PARAMS, CONV1_QUANT, CONV2_PARAMS, CONV2_QUANT, Cnn, ConvPath, INPUT_QUANT,
    LOGIT_QUANT, Layer, Trace,
};
use recant_workloads::qconv::{Conv2dParams, max_pool_2x2};
use recant_workloads::quant::Activation;

/// Every run is at most 2 million PISA-T steps.
const LIMITS: [&str; 6] = [
    "--steps", "2000000", "--fuel", "2000000", "--budget", "2000000",
];

fn app() -> String {
    let path = root().join("spec/apps/vibration_monitor.rc");
    path.to_str().expect("a UTF-8 path").to_owned()
}

fn source() -> String {
    std::fs::read_to_string(app()).expect("the app")
}

/// The app with `main` (and its docs and attribute) replaced by a `main`
/// with `body`.
fn part(body: &str) -> Temp {
    let src = source();
    let at = src.find("\nfn main() {").expect("main");
    let cut = src[..at].rfind("\n\n").expect("a blank line before main") + 2;
    let text = format!("{}fn main() {{\n{body}\n}}\n", &src[..cut]);
    Temp::with("vibration_monitor.rc", &text)
}

/// The value of `const NAME: u32 = V` in the app.
fn const_u32(name: &str) -> usize {
    let src = source();
    let head = format!("const {name}: u32 = ");
    let line = src
        .lines()
        .find_map(|l| l.strip_prefix(&head))
        .unwrap_or_else(|| panic!("{name}"));
    line.parse().expect("a number")
}

fn ints(v: &[i8]) -> Vec<i32> {
    v.iter().map(|&b| i32::from(b)).collect()
}

/// `--set name[k]=v` for each nonzero word of `v`.
fn sets(name: &str, v: &[i32]) -> Vec<String> {
    v.iter()
        .enumerate()
        .filter(|(_, w)| **w != 0)
        .map(|(k, w)| format!("{name}[{k}]={w}"))
        .collect()
}

/// The signed words of the line `name = [...]` that `recant run --named`
/// printed.
fn named(out: &str, name: &str) -> Vec<i32> {
    let line = out
        .lines()
        .find_map(|l| l.strip_prefix(&format!("{name} = [")))
        .unwrap_or_else(|| panic!("{name} in {out}"));
    let list = line.strip_suffix(']').expect("a list");
    list.split(", ")
        .map(|w| w.parse().expect("a word"))
        .collect()
}

/// `recant run` of the part `body` from the store `sets` with `extra`
/// flags.
fn run_part(body: &str, sets: &[String], extra: &[&str]) -> crate::support::Ran {
    let file = part(body);
    let path = file.path().to_str().expect("a UTF-8 path");
    let mut args = vec!["run", path, "--engine", "both", "--named"];
    args.extend(LIMITS);
    for s in sets {
        args.extend(["--set", s]);
    }
    args.extend(extra);
    recant(&args)
}

/// The part `body` from the store `sets` on both engines, forward and
/// back, with `extra` flags: the named results of the forward run.
fn run(body: &str, sets: &[String], extra: &[&str]) -> String {
    let mut flags = vec!["--round-trip"];
    flags.extend(extra);
    let result = run_part(body, sets, &flags);
    assert_eq!(result.code, Exit::Ok, "{body}: {}", result.err);
    let out = result.out;
    assert!(out.contains("engines: match"), "{body}: {out}");
    assert_eq!(out.matches("roundtrip: ok").count(), 2, "{body}: {out}");
    out
}

/// The fixed network and its trace on the documented input.
fn trace() -> (Cnn, Trace) {
    let cnn = Cnn::fixed();
    let tr = cnn.trace(&qcnn::input(), ConvPath::Im2col);
    (cnn, tr)
}

/// One convolution block of the app: its procedure, padding procedure,
/// input and output globals, output width and channels.
struct Conv {
    block: &'static str,
    pad: &'static str,
    input: &'static str,
    output: &'static str,
    wo: usize,
    n: usize,
}

const CONV1: Conv = Conv {
    block: "conv1_block",
    pad: "conv1_pad",
    input: "image",
    output: "conv1_out",
    wo: 16,
    n: 4,
};

const CONV2: Conv = Conv {
    block: "conv2_block",
    pad: "conv2_pad",
    input: "pool1_out",
    output: "conv2_out",
    wo: 4,
    n: 8,
};

/// The blocks `(oy, ox)` of a layer with output `ho x wo` in blocks of `r`
/// positions, in the order of the app's layer procedure: each output row,
/// then `ox = h r` for `h < wo / r`.
fn blocks(ho: usize, wo: usize, r: usize) -> Vec<(usize, usize)> {
    (0..ho)
        .flat_map(|oy| (0..wo / r).map(move |h| (oy, h * r)))
        .collect()
}

/// The block `(oy, ox)` of `c` with `r` positions from the input `x`, run
/// as the app runs it (pad, then the block, in a `with`): the output words
/// of the block must be `want`'s and every other word zero, and the input
/// must be kept. `extra` flags go to `recant run`.
fn conv_block(c: &Conv, x: &[i32], want: &[i32], r: usize, at: (usize, usize), extra: &[&str]) {
    let (oy, ox) = at;
    let body = format!(
        "  with {{\n    let pad: [i32; 324]\n    cant {}(&{}, &mut pad)\n    let oy: u32 = {oy}\n    let ox: u32 = {ox}\n  }} do {{\n    cant {}(&pad, &oy, &ox, &mut {})\n  }}",
        c.pad, c.input, c.block, c.output
    );
    let out = run(&body, &sets(c.input, x), extra);
    let first = (oy * c.wo + ox) * c.n;
    let mut expect = vec![0; want.len()];
    expect[first..first + r * c.n].copy_from_slice(&want[first..first + r * c.n]);
    assert_eq!(named(&out, c.output), expect, "{} ({oy}, {ox})", c.block);
    assert_eq!(named(&out, c.input), x, "{} ({oy}, {ox})", c.block);
}

/// A one-call layer `name(&input, &mut output)` from `x` gives `want` and
/// keeps `x`, with `extra` flags to `recant run`.
fn layer(name: &str, (input, output): (&str, &str), x: &[i32], want: &[i32], extra: &[&str]) {
    let body = format!("  cant {name}(&{input}, &mut {output})");
    let out = run(&body, &sets(input, x), extra);
    assert_eq!(named(&out, output), want, "{name}");
    assert_eq!(named(&out, input), x, "{name}");
}

/// The seams of the inference, in Rust: each layer's test input is the
/// trace's output of the layer before it, with that layer's shape and zero
/// point; pool2's NHWC words are the fc row verbatim; `main` passes each
/// output global to the next layer; and the forward pass equals the trace.
fn seams(cnn: &Cnn, tr: &Trace) {
    let x = qcnn::input();
    assert_eq!((x.shape, x.zero_point), ([1, 16, 16, 1], INPUT_QUANT.1));
    assert_eq!(tr.conv1.shape, [1, 16, 16, 4]);
    assert_eq!(tr.conv1.zero_point, CONV1_QUANT.1);
    assert_eq!(tr.pool1, max_pool_2x2(&tr.conv1));
    assert_eq!(tr.conv2.shape, [1, 4, 4, 8]);
    assert_eq!(tr.conv2.zero_point, CONV2_QUANT.1);
    assert_eq!(tr.pool2, max_pool_2x2(&tr.conv2));
    assert_eq!(tr.pool2.shape, [1, 2, 2, 8]);
    assert_eq!(cnn.fc.filter.shape, [4, 1, 1, tr.pool2.data.len()]);
    assert_eq!(tr.logits, cnn.forward(&x, ConvPath::Direct));
    let src = source();
    let main = &src[src.find("\nfn main() {").expect("main")..];
    let calls = [
        "cant read_input(&mut samples, &mut image)",
        "cant front(&samples, &mut filtered)",
        "cant conv1(&image, &mut conv1_out)",
        "cant pool1(&conv1_out, &mut pool1_out)",
        "cant conv2(&pool1_out, &mut conv2_out)",
        "cant pool2(&conv2_out, &mut pool2_out)",
        "cant fc(&pool2_out, &mut logits)",
        "cant send(&logits)",
    ];
    let mut at = 0;
    for call in calls {
        let found = main[at..].find(call).unwrap_or_else(|| panic!("{call}"));
        at += found + call.len();
    }
    for (name, len) in [
        ("image", x.data.len()),
        ("conv1_out", tr.conv1.data.len()),
        ("pool1_out", tr.pool1.data.len()),
        ("conv2_out", tr.conv2.data.len()),
        ("pool2_out", tr.pool2.data.len()),
        ("logits", tr.logits.len()),
    ] {
        let decl = format!("\n{name}: [i32; ");
        let rest = &src[src.find(&decl).unwrap_or_else(|| panic!("{name}")) + decl.len()..];
        let n = rest.split(']').next().expect("a length");
        let n = if n == "PIX" { "256" } else { n };
        assert_eq!(n, len.to_string(), "{name}");
    }
}

/// `B, H, W, C, KH, KW, SH, SW, PT, PB, PL, PR` of a convolution of the
/// `[1, h, w, c]` input with `layer`'s filters.
fn geometry([_, h, w, c]: [usize; 4], layer: &Layer, p: &Conv2dParams) -> String {
    let [_, kh, kw, _] = layer.filter.shape;
    let [sh, sw] = p.stride;
    let [t, b, l, r] = p.pad;
    format!("1, {h}, {w}, {c}, {kh}, {kw}, {sh}, {sw}, {t}, {b}, {l}, {r}")
}

/// `v` as a Recant array constant.
fn list(v: &[i32]) -> String {
    let words: Vec<String> = v.iter().map(i32::to_string).collect();
    format!("[{}]", words.join(", "))
}

/// The app's weights, biases, multipliers, shifts, zero points and taps
/// equal `Cnn::fixed()`'s and the report's: `recant check` of the app with
/// one `const assert` for each.
fn constants(cnn: &Cnn) {
    let mut src = String::new();
    for (k, l) in [cnn.conv1.clone(), cnn.conv2.clone(), cnn.fc.clone()]
        .iter()
        .enumerate()
    {
        let (m, s): (Vec<i32>, Vec<i32>) =
            l.requant.iter().map(|r| (r.multiplier, r.shift)).unzip();
        let n = k + 1;
        src += &format!("const assert W{n} == {}\n", list(&ints(&l.filter.data)));
        src += &format!("const assert B{n} == {}\n", list(&l.bias));
        if n == 3 {
            assert_eq!(m.len(), 1);
            src += &format!("const assert M3 == {} && S3 == {}\n", m[0], s[0]);
        } else {
            src += &format!("const assert M{n} == {}\n", list(&m));
            src += &format!("const assert S{n} == {}\n", list(&s));
        }
    }
    let zs = [INPUT_QUANT.1, CONV1_QUANT.1, CONV2_QUANT.1, LOGIT_QUANT.1];
    for (n, z) in zs.iter().enumerate() {
        src += &format!("const assert Z{n} == {z}\n");
    }
    let taps: Vec<i32> = FIR_TAPS.iter().map(|&t| i32::from(t)).collect();
    src += &format!("const assert TAPS == {}\n", list(&taps));
    let mut text = source();
    let last = text
        .rfind("\nconst assert ")
        .expect("the app's const asserts")
        + 1;
    let end = last + text[last..].find('\n').expect("a line end") + 1;
    text.insert_str(end, &src);
    let file = Temp::with("vibration_monitor_consts.rc", &text);
    let result = recant(&["check", file.path().to_str().expect("a UTF-8 path")]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

/// The app's im2col, pooling and GEMM calls have the trace's geometry and
/// activations, its blocks divide the output rows, and the loops of `conv1`
/// and `conv2` run their blocks over the trace's whole output, in the
/// order of `blocks`.
fn calls(cnn: &Cnn, tr: &Trace) {
    for (z, act) in [
        (CONV1_QUANT.1, Activation::relu(CONV1_QUANT.1)),
        (CONV2_QUANT.1, Activation::relu(CONV2_QUANT.1)),
    ] {
        assert_eq!((act.min, act.max), (z, 127));
    }
    assert_eq!((Activation::NONE.min, Activation::NONE.max), (-128, 127));
    let (r1, r2) = (const_u32("R1"), const_u32("R2"));
    let g1 = geometry(qcnn::input().shape, &cnn.conv1, &CONV1_PARAMS);
    let g2 = geometry(tr.pool1.shape, &cnn.conv2, &CONV2_PARAMS);
    let src = source();
    for call in [
        "qc::qconv_pad::<1, 16, 16, 1, 1, 1, 1, 1>(x, &z, pad)".to_owned(),
        "qc::qconv_pad::<1, 8, 8, 4, 0, 1, 0, 1>(x, &z, pad)".to_owned(),
        format!("qc::qconv_im2col_rows::<{g1}, R1>(pad, &b, oy, ox, &mut cols)"),
        format!("qc::qconv_im2col_rows::<{g2}, R2>(pad, &b, oy, ox, &mut cols)"),
        "qg::qgemm::<R1, 9, 4>(&cols, &w, &bias, &mu, &sh, &p, &mut c)".to_owned(),
        "qg::qgemm::<R2, 36, 8>(&cols, &w, &bias, &mu, &sh, &p, &mut c)".to_owned(),
        "qc::qconv_max_pool_2x2::<1, 16, 16, 4>(x, y)".to_owned(),
        "qc::qconv_max_pool_2x2::<1, 4, 4, 8>(x, y)".to_owned(),
        "qg::qgemm_per_tensor::<1, 32, 4>(a, &w, &bias, &mu, &sh, &p, y)".to_owned(),
        "p.act_min += Z1".to_owned(),
        "p.act_min += Z2".to_owned(),
        "p.act_min -= 128".to_owned(),
    ] {
        assert!(src.contains(&call), "{call}");
    }
    assert_eq!(src.matches("p.act_max += 127").count(), 3);
    assert!(16 % r1 == 0 && 4 % r2 == 0, "{r1} {r2}");
    for (block, r, [_, ho, wo, _]) in [
        ("conv1_block", "R1", tr.conv1.shape),
        ("conv2_block", "R2", tr.conv2.shape),
    ] {
        let want = format!(
            "    for r in 0..{ho} {{\n      for h in 0..({wo} / {r}) {{\n        with {{\n          let oy: u32 = r as u32\n          let ox: u32 = (h as u32) * {r}\n        }} do {{\n          cant {block}(&pad, &oy, &ox, y)\n"
        );
        assert_eq!(src.matches(&want).count(), 1, "{want}");
    }
    let pad = |[_, h, w, c]: [usize; 4], p: &Conv2dParams| {
        (h + p.pad[0] + p.pad[1]) * (w + p.pad[2] + p.pad[3]) * c
    };
    assert_eq!(pad(qcnn::input().shape, &CONV1_PARAMS), 324);
    assert_eq!(pad(tr.pool1.shape, &CONV2_PARAMS), 324);
}

/// The seams and the geometry of the calls, in Rust, and the format: no
/// `recant` call here compiles the app, which takes about a second.
#[test]
fn app_vibration_monitor_seams_and_calls_match_cnn_trace() {
    let (cnn, tr) = trace();
    seams(&cnn, &tr);
    calls(&cnn, &tr);
    let result = recant(&["fmt", "--check", &app()]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
}

/// The constants against `Cnn::fixed()`, then docs, lint and the erased
/// bits of every procedure.
#[test]
#[ignore = "tier2"]
fn tier2_app_vibration_monitor_constants_docs_and_erasure() {
    let _budget = recant_meter_budgets::budget!();
    constants(&Cnn::fixed());
    let app = app();
    let app = app.as_str();
    for args in [
        vec!["doc", app, "--check", "--deny-missing-docs"],
        vec!["lint", app, "--json"],
    ] {
        let result = recant(&args);
        assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    }
    let procedures = erased(app);
    for name in [
        "main",
        "read_input",
        "front",
        "conv1_pad",
        "conv1_block",
        "conv1",
        "pool1",
        "conv2_pad",
        "conv2_block",
        "conv2",
        "pool2",
        "fc",
        "send",
    ] {
        assert!(
            procedures
                .iter()
                .any(|(p, _)| p.split("__").next() == Some(name)),
            "{name}"
        );
    }
    assert!(
        procedures.iter().all(|(_, bits)| *bits == 0),
        "{procedures:?}"
    );
}

/// Every block of conv1 and conv2 (the blocks of the app's layer
/// procedures, which cover each output position once), pool1, pool2 and
/// fc, each from the trace's output of the layer before it; then fc again
/// with `--opt` (about 30 s; a convolution block with `--opt` takes
/// minutes).
#[test]
#[ignore = "tier2"]
fn tier2_app_vibration_monitor_every_layer_matches_cnn_trace() {
    let _budget = recant_meter_budgets::budget!();
    let (cnn, tr) = trace();
    seams(&cnn, &tr);
    let convs = [
        (
            &CONV1,
            ints(&qcnn::input().data),
            ints(&tr.conv1.data),
            16,
            const_u32("R1"),
        ),
        (
            &CONV2,
            ints(&tr.pool1.data),
            ints(&tr.conv2.data),
            4,
            const_u32("R2"),
        ),
    ];
    for (c, x, want, ho, r) in &convs {
        let all = blocks(*ho, c.wo, *r);
        let mut covered: Vec<usize> = all
            .iter()
            .flat_map(|&(oy, ox)| (ox..ox + r).map(move |x| oy * c.wo + x))
            .collect();
        covered.sort_unstable();
        assert_eq!(covered, (0..ho * c.wo).collect::<Vec<_>>(), "{}", c.block);
        for at in all {
            conv_block(c, x, want, *r, at, &[]);
        }
    }
    let pools = [
        ("pool1", ("conv1_out", "pool1_out"), &tr.conv1, &tr.pool1),
        ("pool2", ("conv2_out", "pool2_out"), &tr.conv2, &tr.pool2),
    ];
    for (name, globals, x, y) in pools {
        layer(name, globals, &ints(&x.data), &ints(&y.data), &[]);
    }
    let (a, logits) = (ints(&tr.pool2.data), ints(&tr.logits));
    for extra in [&[][..], &["--opt"]] {
        layer("fc", ("pool2_out", "logits"), &a, &logits, extra);
    }
}

/// The words that the `engine` line of `out` committed.
fn committed(out: &str, engine: &str) -> Vec<u32> {
    let line = out
        .lines()
        .find(|l| l.starts_with(&format!("{engine}: ")))
        .unwrap_or_else(|| panic!("{engine} in {out}"));
    let list = line.split(" out [").nth(1).expect("an out list");
    list.trim_end_matches(']')
        .split(", ")
        .map(|w| w.parse().expect("a word"))
        .collect()
}

/// The FIR front end on the report's signal equals `fir::filter` with the
/// report's taps; `read_input` reads the signal and the input image, and
/// `send` commits the trace's logits, on both engines. `read_input` stops
/// with SAssert on a sample or a pixel out of range and on a nonzero
/// target word, and with SIn on a short input.
#[test]
#[ignore = "tier2"]
fn tier2_app_vibration_monitor_front_end_and_io_match() {
    let _budget = recant_meter_budgets::budget!();
    let samples: Vec<i32> = SIGNAL.iter().map(|&s| i32::from(s)).collect();
    let want: Vec<i32> = fir::filter(&FIR_TAPS, &SIGNAL)
        .iter()
        .map(|&y| i32::from(y))
        .collect();
    layer("front", ("samples", "filtered"), &samples, &want, &[]);
    let image = ints(&qcnn::input().data);
    let words: Vec<u32> = samples.iter().chain(&image).map(|&w| w as u32).collect();
    let read = "  cant read_input(&mut samples, &mut image)";
    let result = run_part(read, &[], &["--input", &csv(&words)]);
    assert_eq!(result.code, Exit::Ok, "{}", result.err);
    assert!(result.out.contains("engines: match"), "{}", result.out);
    assert_eq!(named(&result.out, "samples"), samples);
    assert_eq!(named(&result.out, "image"), image);
    let (_, tr) = trace();
    let logits = ints(&tr.logits);
    let result = run_part("  cant send(&logits)", &sets("logits", &logits), &[]);
    assert_eq!(result.code, Exit::Ok, "{}", result.err);
    let sent: Vec<u32> = logits.iter().map(|&w| w as u32).collect();
    for engine in ["mir", "emu"] {
        assert_eq!(committed(&result.out, engine), sent, "{engine}");
    }
    let bad = |k: usize, w: i32| {
        let mut v = words.clone();
        v[k] = w as u32;
        csv(&v)
    };
    for (input, set, stop) in [
        (bad(5, 32768), None, "SAssert"),
        (bad(64 + 9, 128), None, "SAssert"),
        (bad(64 + 255, -129), None, "SAssert"),
        (csv(&words), Some("image[3]=1"), "SAssert"),
        (csv(&words[..300]), None, "SIn"),
    ] {
        let sets: Vec<String> = set.iter().map(|s| s.to_string()).collect();
        let result = run_part(read, &sets, &["--input", &input]);
        assert_ne!(result.code, Exit::Ok, "{set:?}: {result:?}");
        for engine in ["mir", "emu"] {
            let line = format!("{engine}: stop {stop}");
            assert!(result.out.contains(&line), "{set:?}: {result:?}");
        }
    }
}
