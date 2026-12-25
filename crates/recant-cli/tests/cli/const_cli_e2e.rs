use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::{Path, PathBuf};

struct Dir(PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let dir = Temp::new(tag).0.clone();
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn spec(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../spec/lang/ed2027")
        .join(name)
}

fn ok(args: &[&str]) -> String {
    let result = recant(args);
    assert_eq!(result.code, Exit::Ok, "{args:?}: {result:?}");
    result.out
}

fn expect_all(out: &str, needles: &[&str]) {
    for needle in needles {
        assert!(out.contains(needle), "missing `{needle}` in:\n{out}");
    }
}

fn run_const_array(source: &str, stop: bool) {
    let parsed =
        recant_syntax::contracts::parse(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    let store = vec![0; parsed.program.vars.len()];
    let words = parsed
        .arrays
        .iter()
        .map(|a| a.base + a.len)
        .max()
        .unwrap_or(0);
    let mem = vec![0; words as usize];
    let end = if stop {
        "stop SAssert".into()
    } else {
        format!("{store:?} m {mem:?}")
    };
    let run = format!(
        "{source}\n// run: {store:?} m {mem:?} -> {end} with fuel 100000 with budget 100000\n"
    );
    let file = Temp::with("const-arrays.rc", &run);
    ok(&["test", file.path().to_str().unwrap(), "--engine", "both"]);
}

#[test]
fn const_arrays_lowering_bulk_and_oob() {
    run_const_array(
        include_str!("../../../../spec/lang/ed2027/const_arrays.rc"),
        false,
    );
    for (ty, values) in [
        ("u8", "255, 0, 42"),
        ("i8", "-128, 127, -1"),
        ("bool", "true, false, true"),
        ("u64", "18446744073709551615, 4294967297, 0"),
        ("i64", "i64::MIN, -1, 9223372036854775807"),
    ] {
        let src = format!(
            "edition \"2027\"\nconst K: [{ty}; 3] = [{values}]\nout: {ty}\ni: word\n#[budget(erased_bits <= 0)]\nfn step() {{ out ^= K[i] }}\nfn main() {{ for j in 0..3 {{ i += j; cant step(); recant step(); with {{ let x: {ty} = K[i] }} do {{ out ^= x; out ^= x }}; i -= j }} }}"
        );
        run_const_array(&src, false);
        run_const_array(&src.replace("for j in 0..3", "for j in 0..4"), true);
    }
    for ty in ["u8", "u64"] {
        let src = format!(
            "edition \"2027\"\nconst K: [{ty}; 3] = [1; 3]\na: [{ty}; 3]\nout: {ty}\ni: u32\nfn bulk(buf: &mut [{ty}; 3]) {{ buf ^= K }}\n#[budget(erased_bits <= 0)]\nfn step() {{ a ^= K; cant bulk(&mut a); local b: [{ty}; 3] {{ b ^= K; b ^= K }} delocal b; local x: {ty} = K[i] {{ out ^= x; out ^= x }} delocal x = K[i] }}\nfn main() {{ cant step(); recant step() }}"
        );
        run_const_array(&src, false);
        run_const_array(
            &src.replace("a ^= K; cant bulk(&mut a)", "a += K; a -= K"),
            false,
        );
    }
    run_const_array(
        "edition \"2027\"\nconst K: [u32; 2] = [2, 5]\ni: u32\nout: u32\nfn main() { out += K[i] + 1; out -= K[i] + 1; if K[i] == 2 { out += 1; out -= 1 } fi K[i] == 2; for j in 0..K[i] { out += j; out -= j } }",
        false,
    );
    let dir = Dir::new("const-array-import");
    dir.write("lib.rc", "edition \"2027\"\nconst K: [u32; 2] = [3, 5]\n");
    let src = "edition \"2027\"\nimport \"lib.rc\" as lib\na: [u32; len(lib::K)]\nout: u32\ni: u32\nfn step() { out ^= lib::K[i]; a ^= lib::K }\nfn main() { cant step(); recant step() }\n";
    let main = dir.write("main.rc", src);
    let parsed = recant_syntax::contracts::parse_file(&main, src).unwrap();
    let store = vec![0; parsed.program.vars.len()];
    let run = format!(
        "{src}// run: {store:?} m [0, 0] -> {store:?} m [0, 0] with fuel 4096 with budget 4096\n"
    );
    std::fs::write(&main, run).unwrap();
    ok(&["test", main.to_str().unwrap(), "--engine", "both"]);
}

#[test]
fn const_builtins_v1_showcase_on_both_engines() {
    let showcase = concat!(
        "edition \"2027\"\nstruct P { x: u32, y: u32 }\nconst A8: u8 = 0x81\nconst S8: i8 = -1\nconst N8: i8 = -5\n",
        "const A16: u16 = 0x1234\nconst S16: i16 = -300\nconst A32: u32 = 0x80000001\nconst S32: i32 = -7\n",
        "const A64: u64 = 0x0102030405060708\nconst S64: i64 = -9\nconst W = 0xff\nconst Z8: u8 = 0\nconst Z64: u64 = 0\n",
        "const Q: P = P { x: 3, y: 4 }\nconst GRID: [[u32; 3]; 2] = [[1, 2, 3], [4, 5, 6]]\nconst BYTES = b\"hello\"\n",
        "const fn sum_len<const N: u32>(a: [u32; N]) -> u32 { a.len() }\nconst fn bitrev(i: u32) -> u32 { i.reverse_bits().rotate_right(29) }\n",
        "const fn wrap_check() -> u32 { let mut y: u8 = 255; y += 1; if y.count_ones() == 0 && y.clamp(2, 5) == 2 { 1 } else { 0 } }\n",
        "const BITREV: [u32; 8] = [bitrev(i) for i in 0..8]\nconst POP: [u32; 16] = [i.count_ones() for i in 0..16]\n",
        "const assert A8.count_ones() == 2 && A8.count_zeros() == 6 && S8.leading_zeros() == 0 && N8.abs() == 5\n",
        "const assert A8.rotate_left(9) == 0x03 && A8.rotate_right(1) == 0xc0 && Z8.trailing_zeros() == 8 && Z64.leading_zeros() == 64\n",
        "const assert A16.swap_bytes() == 0x3412 && S16.abs() == 300 && S32.min(3) == -7 && S32.max(3) == 3\n",
        "const assert A64.swap_bytes() == 0x0807060504030201 && S64.abs() == 9 && S64.clamp(-3, 3) == -3 && W.rotate_left(28) == 0xf000000f\n",
        "const assert Q.x.rotate_left(3) == 24 && wrap_check() == 1 && GRID.len() == 2 && GRID[0].len() == 3 && BYTES.len() == 5 && sum_len([1, 2, 3]) == 3\n",
        "const assert A32.rotate_left(7).reverse_bits().swap_bytes().count_ones() == 2\n",
        "const K: u32 = A32.rotate_left(5)\nout: u32\nfn main() { out += K + BITREV[1] + POP[7] }\n// run: [0] -> [55]\n",
    );
    let file = Temp::with("const-builtins-v1.rc", showcase);
    let path = file.path().to_str().unwrap();
    ok(&["check", path]);
    ok(&["test", path, "--engine", "both"]);
    for (expr, msg) in [
        (
            "A32.abs()",
            "requires a signed i8, i16, i32, or i64 receiver",
        ),
        ("A32.clamp(10, 5)", "requires lo <= hi"),
    ] {
        let bad = Temp::with(
            "const-builtins-bad.rc",
            &format!(
                "edition \"2027\"\nconst A32: u32 = 5\nconst K: u32 = {expr}\nout: u32\nfn main() {{ out += 1 }}\n"
            ),
        );
        let r = recant(&["check", bad.path().to_str().unwrap()]);
        assert_eq!(r.code, Exit::Diagnostics, "{expr}: {r:?}");
        assert!(r.err.contains("R-WF-017") && r.err.contains(msg), "{r:?}");
    }
}

#[test]
fn const_exprs_showcase_doc_and_padded_import_spans() {
    let showcase = spec("const_exprs.rc");
    ok(&["test", showcase.to_str().unwrap(), "--engine", "both"]);
    let doc_src = std::fs::read_to_string(&showcase).unwrap()
        + "\nfn words<const N: u32>(buf: &[u32; N * 2]) {}\n";
    let doc_file = Temp::with("const-exprs-doc.rc", &doc_src);
    let dp = doc_file.path().to_str().unwrap();
    for args in [
        ["doc", dp, "--json"].as_slice(),
        &["doc", dp, "--format", "md"],
        &["doc", dp, "--format", "html"],
    ] {
        let out = ok(args);
        expect_all(&out, &["[Point; N * 2]", "[u32; N * 2]", "N * 16"]);
        assert!(!out.contains("N*2"), "{out}");
    }
    let dir = Dir::new("const-exprs-padded-spans");
    let leaf = "edition \"2027\"\nconst N = 2\nstruct Point { x: u32 }\n";
    dir.write("leaf.rc", leaf);
    let padding = format!("// {}\n", "x".repeat(72)).repeat(80);
    for (mid, body, code) in [
        (
            "type Bad = [u32; leaf::N / 0]",
            "a: mid::Bad\nfn main() {}",
            "R-WF-017",
        ),
        (
            "type Bad = [leaf::Point; 2 - 2]",
            "a: mid::Bad\nfn main() {}",
            "R-WF-014",
        ),
        (
            "type Bad = [u32; leaf::N / 0]",
            "type Local = mid::Bad\nfn main() {}",
            "R-WF-017",
        ),
    ] {
        let mid_src = format!("edition \"2027\"\nimport \"leaf.rc\" as leaf\n{padding}{mid}\n");
        dir.write("mid.rc", &mid_src);
        let main_src = format!("edition \"2027\"\nimport \"mid.rc\" as mid\n{body}\n");
        let main = dir.write("main.rc", &main_src);
        let res = recant(&["check", main.to_str().unwrap(), "--json"]);
        assert_eq!(res.code, Exit::Diagnostics, "{mid}: {res:?}");
        assert!(res.out.contains(code), "{res:?}");
        let diags = recant_syntax::parse_file_checked(&main, &main_src).unwrap_err();
        assert!(!diags.is_empty(), "{mid}");
        for d in &diags {
            assert!(d.span.start <= d.span.end && d.span.end <= main_src.len());
        }
        let (mut rest, mut spans) = (res.out.as_str(), 0);
        while let Some(at) = rest.find("\"span\":{\"start\":") {
            rest = &rest[at + "\"span\":{\"start\":".len()..];
            let (s, tail) = rest.split_once(",\"end\":").unwrap();
            let (e, tail) = tail.split_once('}').unwrap();
            let (start, end): (usize, usize) = (s.parse().unwrap(), e.parse().unwrap());
            assert!(start <= end && end <= main_src.len(), "{start}..{end}");
            (rest, spans) = (tail, spans + 1);
        }
        assert!(spans >= diags.len(), "{mid}: {}", res.out);
    }
}

#[test]
fn const_generic_types_enum_payload_showcase_and_doc() {
    let showcase = spec("const_generic_types.rc");
    let sp = showcase.to_str().unwrap();
    ok(&["test", sp, "--engine", "both"]);
    let enum_file = Temp::with(
        "generic-enum.rc",
        concat!(
            "edition \"2027\"\nstruct Pair<const N: u32> { x: u32, y: u32 }\n",
            "enum Packet<const N: u32> { Empty, Data(Pair<N>) }\np: Packet<2>\n",
            "impl<const N: u32> Packet<N> { fn add(&mut self) { match self { Packet::Empty => {}, Packet::Data(value) => { value.x += N } } } }\n",
            "fn main() { cant p.add() }\n// run: [1, 9, 3] -> [1, 11, 3] with fuel 32 with budget 32\n",
        ),
    );
    let ep = enum_file.path().to_str().unwrap();
    ok(&["test", ep, "--engine", "both"]);
    for (fmt, args) in [
        ("json", ["doc", sp, "--json"].as_slice()),
        ("md", &["doc", sp, "--format", "md"]),
        ("html", &["doc", sp, "--format", "html"]),
    ] {
        let out = ok(args);
        for sig in [
            "struct Ring<const N: u32>",
            "enum Choice<const N: u32>",
            "impl<const N: u32> Ring<N>",
            "fn repeat<const K: u32>",
        ] {
            let text = if fmt == "html" {
                sig.replace('<', "&lt;").replace('>', "&gt;")
            } else {
                sig.to_owned()
            };
            assert!(out.contains(&text), "{text}: {out}");
        }
        assert!(out.contains("erased_bits"), "{out}");
    }
}

#[test]
fn const_from_bytes_and_typed_array_refs_export_and_lowering() {
    let from_bytes = Temp::with(
        "const-from-bytes.rc",
        concat!(
            "edition \"2027\"\nconst B4: [u8; 4] = [0x78, 0x56, 0x34, 0x12]\nconst WORD: u32 = u32::from_le_bytes(B4)\n",
            "const MAGIC: u32 = u32::from_be_bytes(b\"\\xde\\xad\\xbe\\xef\")\nconst ROUNDTRIP: i64 = i64::from_le_bytes((-42 as i64).to_le_bytes())\n",
            "const LOW: i16 = i16::from_be_bytes([0xFF, 0xFE])\nconst TINY: i8 = i8::from_le_bytes([0x80])\n",
            "const SIGMA: [u32; 4] = [u32::from_le_bytes(w) for w in b\"expand 32-byte k\".chunks::<4>()]\n",
            "const Z: [u32; u32::from_le_bytes([4, 0, 0, 0])] = [7; 4]\nconst fn load<const N: u32>(b: [u8; N]) -> u32 { u32::from_be_bytes(b) }\n",
            "out: u32\ntotal: u32\nfn main() { out ^= u32::from_le_bytes(b\"expa\"); total += load::<4>(B4) + u32::from_be_bytes(B4).swap_bytes() + Z[0] }\n",
            "// run: [0, 0] -> [1634760805, 2324335249]\n",
        ),
    );
    let fb = from_bytes.path().to_str().unwrap();
    ok(&["test", fb, "--engine", "both"]);
    expect_all(
        &ok(&["bindgen", fb, "--lang", "c", "--name", "kernel", "--consts"]),
        &[
            "static const uint32_t kernel_WORD = 305419896u;",
            "static const uint32_t kernel_MAGIC = 3735928559u;",
            "static const int64_t kernel_ROUNDTRIP = -42LL;",
            "static const int16_t kernel_LOW = -2;",
            "static const int8_t kernel_TINY = -128;",
            "static const uint32_t kernel_SIGMA[4] = { 1634760805u, 857760878u, 2036477234u, 1797285236u };",
        ],
    );
    expect_all(
        &ok(&[
            "bindgen", fb, "--lang", "rust", "--name", "kernel", "--consts",
        ]),
        &[
            "pub const WORD: u32 = 305419896;",
            "pub const ROUNDTRIP: i64 = -42;",
            "pub const SIGMA: [u32; 4] = [1634760805, 857760878, 2036477234, 1797285236];",
        ],
    );

    let typed = Temp::with(
        "const-typed-array-refs.rc",
        concat!(
            "edition \"2027\"\ntype Key = [u8; 3]\nconst N = 2\nconst S = b\"abc\"\nconst T = b\"ab\"\nconst K: Key = S\n",
            "const A: [u8; 3] = [1, 2, 3]\nconst B: [u8; 3] = A\nconst WIDE: [u64; 2] = [0x100000000, 5]\nconst WIDE2: [u64; 2] = WIDE\n",
            "const NEG: [i16; 2] = [-1, 2]\nconst NEG2: [i16; 2] = NEG\nconst ROW: [u32; 2] = [10, 20]\nconst MAT: [[u32; 2]; N] = [ROW; N]\n",
            "const G: [[u8; 2]; 2] = [T, [1, 2]]\nconst CUBE: [[[u8; 2]; 2]; 2] = [G, G]\nconst M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\n",
            "const R: [u32; 2] = M[0]\nconst PLANE: [[u8; 2]; 2] = CUBE[1]\nconst X: u32 = M[0][1]\nconst Y = M[1][1]\nout: u32\ntotal: u32\n",
            "fn main() { out += K[0] as u32 + B[2] as u32 + R[1] + MAT[1][0] + X + Y; total += G[0][1] as u32 + CUBE[1][1][0] as u32 + PLANE[0][0] as u32 + WIDE2[1] as u32 + NEG2[1] as u32 }\n",
            "// run: [0, 0] -> [118, 203]\n",
        ),
    );
    let tp = typed.path().to_str().unwrap();
    ok(&["test", tp, "--engine", "both"]);
    expect_all(
        &ok(&["mir", tp]),
        &["+= (((((97 + 3) + 2) + 10) + 2) + 4)", "vars out total"],
    );
    expect_all(
        &ok(&["bindgen", tp, "--lang", "c", "--name", "kernel", "--consts"]),
        &[
            "static const uint8_t kernel_K[3] = { 97u, 98u, 99u };\n",
            "static const uint32_t kernel_MAT[2][2] = { { 10u, 20u }, { 10u, 20u } };\n",
            "static const uint8_t kernel_PLANE[2][2] = { { 97u, 98u }, { 1u, 2u } };\n",
        ],
    );
    expect_all(
        &ok(&[
            "bindgen", tp, "--lang", "rust", "--name", "kernel", "--consts",
        ]),
        &[
            "pub const K: [u8; 3] = [97, 98, 99];\n",
            "pub const CUBE: [[[u8; 2]; 2]; 2] = [[[97, 98], [1, 2]], [[97, 98], [1, 2]]];\n",
        ],
    );
}

#[test]
fn const_fn_infer_holes_and_offset_comprehensions_mir_parity() {
    let fir = |decls: &str| {
        format!(
            "edition \"2027\"\nconst H: [i32; 16] = [-300, -200, 0, 500, 1300, 2300, 3200, 3700, 3700, 3200, 2300, 1300, 500, 0, -200, -300]\n{decls}\nx: [i32; 16]\ny: i32\nacc: i32\n#[budget(erased_bits <= 0)]\nfn accumulate() {{ for i in 0..5 {{ acc += x[15 - 3 * i] * A[i]; acc += x[14 - 3 * i] * B[i]; acc += x[13 - 3 * i] * C[i] }}; acc += x[0] * A[5] }}\n#[budget(erased_bits <= 0)]\nfn main() {{ cant accumulate(); y += (acc + 16384) >>$ 15; recant accumulate() }}\n"
        )
    };
    let phase = "const fn phase<const N: u32, const P: u32, const S: u32>(bank: [i32; N]) -> [i32; (N - P + S - 1) / S] { [bank[i] for i in (P..N).step_by(S)] }\n";
    let fixed_decls = concat!(
        "const A: [i32; 6] = [H[i] for i in (0..16).step_by(3)]\n",
        "const B: [i32; 5] = [H[i] for i in (1..16).step_by(3)]\n",
        "const C: [i32; 5] = [H[i] for i in (2..16).step_by(3)]",
    );
    let explicit_decls = format!(
        "{phase}const A: [i32; 6] = phase::<16, 0, 3>(H)\nconst B: [i32; 5] = phase::<16, 1, 3>(H)\nconst C: [i32; 5] = phase::<16, 2, 3>(H)"
    );
    let inferred_decls = format!(
        "{phase}const A: [i32; 6] = phase::<_, 0, 3>(H)\nconst B: [i32; 5] = phase::<_, 1, 3>(H)\nconst C: [i32; 5] = phase::<_, 2, 3>(H)"
    );
    let fixed = Temp::with("fir-fixed.rc", &fir(fixed_decls));
    let explicit = Temp::with("fir-explicit.rc", &fir(&explicit_decls));
    let inferred = Temp::with("fir-inferred.rc", &fir(&inferred_decls));
    let fp = fixed.path().to_str().unwrap();
    let (fix_mir, fix_build) = (ok(&["mir", fp]), ok(&["build", fp, "--zero-burn"]));
    for file in [&explicit, &inferred] {
        let p = file.path().to_str().unwrap();
        assert_eq!(ok(&["check", p, "--zero-burn", "--json"]).trim(), "[]");
        assert_eq!(ok(&["mir", p]), fix_mir, "{p} mir");
        assert_eq!(ok(&["build", p, "--zero-burn"]), fix_build, "{p} build");
    }
    let bad = Temp::with(
        "word-frame-bad.rc",
        "edition \"2027\"\nconst LAST: word = 256\nconst fn pos<const START: u32>() -> [u8; 16] { [i for i in (START as u8)..=LAST] }\nconst P: [u8; 16] = pos::<241>()\nx: u32\nfn main() { x += P[15] as u32 }\n",
    );
    let r = recant(&["check", bad.path().to_str().unwrap()]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(
        r.err.contains("R-WF-017") && r.err.contains("outside the scalar type range"),
        "{r:?}"
    );
}

#[test]
fn const_length_and_strided_comprehensions_mir_parity() {
    let fir_len = |range_expr: &str| {
        format!(
            "edition \"2027\"\nconst fn fir<const K: u32>(w: [i32; K], h: [i32; K]) -> i32 {{ let mut a: i32 = 0; for j in 0..K {{ a += w[j] * h[K - 1 - j] }}; (a + 16384) >>$ 15 }}\nconst fn ch<const N: u32, const K: u32, const P: u32, const S: u32>(x: [i32; N], h: [i32; K]) -> [i32; (N - K + S - P) / S] {{ let f = x.windows::<K>(); [fir::<_>(f[i], h) for i in {range_expr}] }}\nconst S: [i32; 16] = [-11400, -2700, -7800, 900, -4200, -9300, -600, -5700, 3000, -2100, -7200, 1500, -3600, 5100, 0, -5100]\nconst H: [i32; 4] = [-300, 500, 1300, -300]\nconst A = ch::<_, _, 0, 3>(S, H)\ny: [i32; 5]\n#[budget(erased_bits <= 0)]\nfn main() {{ for i in 0..5 {{ y[i] += A[i] }} }}\n"
        )
    };
    let exp_f = Temp::with("len-exp.rc", &fir_len("(P..(N - K + 1)).step_by(S)"));
    let len_f = Temp::with("len-fn.rc", &fir_len("(P..len(f)).step_by(S)"));
    let mtd_f = Temp::with("len-mtd.rc", &fir_len("(P..f.len()).step_by(S)"));
    let exp_mir = ok(&["mir", exp_f.path().to_str().unwrap()]);
    for file in [&len_f, &mtd_f] {
        let p = file.path().to_str().unwrap();
        ok(&["check", p, "--zero-burn"]);
        assert_eq!(ok(&["mir", p]), exp_mir);
    }
    let crc = |range_expr: &str| {
        format!(
            "edition \"2027\"\nimport \"std/checksum.rc\" as crc\nconst fn checks<const N: u32, const K: u32, const P: u32, const S: u32>(d: [u8; N]) -> [u16; (N - K + S - P) / S] {{ let f = d.windows::<K>(); [crc::crc16_ccitt_slice::<_>(f[i], K) for i in {range_expr}] }}\nconst DATA: [u8; 35] = [114, 101, 99, 97, 110, 116, 44, 32, 114, 101, 99, 97, 110, 116, 44, 32, 114, 101, 99, 97, 110, 116, 58, 32, 116, 105, 110, 121, 32, 116, 101, 120, 116, 46, 10]\nconst SUMS = checks::<_, 8, 1, 5>(DATA)\nconst assert SUMS == [34982, 65297, 57721, 44055, 52156, 38961]\nout: [u16; 6]\n#[budget(erased_bits <= 0)]\nfn main() {{ out ^= SUMS }}\n"
        )
    };
    let crc_exp = Temp::with("crc-exp.rc", &crc("(P..(N - K + 1)).rev().step_by(S)"));
    let crc_len = Temp::with("crc-len.rc", &crc("(P..len(f)).rev().step_by(S)"));
    assert_eq!(
        ok(&["mir", crc_len.path().to_str().unwrap()]),
        ok(&["mir", crc_exp.path().to_str().unwrap()])
    );

    let strided = Temp::with(
        "const-strided.rc",
        concat!(
            "edition \"2027\"\nconst PROTO: [u32; 9] = [3, 5, 7, 11, 13, 17, 19, 23, 29]\nconst CAL: [u32; 8] = [2, 4, 6, 8, 10, 12, 14, 16]\n",
            "const fn dec<const N: u32, const S: u32>(a: [u32; N]) -> [u32; (N - 1) / S + 1] { [x for x in a.step_by(S)] }\n",
            "const fn rev_step<const N: u32, const S: u32>(a: [u32; N]) -> [u32; (N - 1) / S + 1] { [x for x in a.rev().step_by(S)] }\n",
            "const TAPS: [u32; 5] = dec::<9, 2>(PROTO)\nconst TAIL: [u32; 4] = rev_step::<8, 2>(CAL)\n",
            "const assert TAPS == [3, 7, 13, 19, 29] && TAIL == [16, 12, 8, 4]\nout: u32\n#[budget(erased_bits <= 0)]\n",
            "fn main() { for i in 0..5 { out += TAPS[i] }; for i in 0..4 { out += TAIL[i] } }\n// run: { out = 0 } -> { out = 111 }\n",
        ),
    );
    let sp = strided.path().to_str().unwrap();
    let st_out = ok(&["test", sp, "--engine", "both", "--zero-burn"]);
    assert!(st_out.contains("1/1 vectors passed"), "{st_out}");
    let plain = Temp::with(
        "const-strided-plain.rc",
        "edition \"2027\"\nconst TAPS: [u32; 5] = [3, 7, 13, 19, 29]\nconst TAIL: [u32; 4] = [16, 12, 8, 4]\nout: u32\n#[budget(erased_bits <= 0)]\nfn main() { for i in 0..5 { out += TAPS[i] }; for i in 0..4 { out += TAIL[i] } }\n",
    );
    let pp = plain.path().to_str().unwrap();
    assert_eq!(ok(&["mir", sp]), ok(&["mir", pp]));
}

#[test]
fn const_compile_time_items_erase_before_mir_and_bindgen() {
    let showcase = include_str!("../../../../spec/lang/ed2027/const_assert_showcase.rc");
    let plain = "edition \"2027\"\nout: u32\nfn main() { out += 8 }\n";
    assert_eq!(
        recant_syntax::parse_checked(showcase).unwrap().unspanned(),
        recant_syntax::parse_checked(plain).unwrap().unspanned()
    );
    let file = Temp::with("const-erase.rc", showcase);
    let path = file.path().to_str().unwrap();
    ok(&["test", path, "--engine", "both"]);
    let erased = [
        "const assert",
        "const fn",
        "permutation",
        "small power",
        "untaken branch",
        "TABLE",
        "PERM",
    ];
    let mir = ok(&["mir", path]);
    for token in erased {
        assert!(!mir.contains(token), "mir leaked {token}");
    }
    for lang in ["c", "rust", "cpp", "python", "go", "js", "ts"] {
        let out = ok(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        for token in erased {
            assert!(!out.contains(token), "{lang} bindgen leaked {token}");
        }
    }
    let dir = Dir::new("const-assert-fail");
    let lib_src = "edition \"2027\"\nconst assert false, \"library invariant\"\n";
    dir.write("lib.rc", lib_src);
    let main_src = "edition \"2027\"\nimport \"lib.rc\"\nfn main() {}\n";
    let main = dir.write("main.rc", main_src);
    let mp = main.to_str().unwrap();
    for args in [["check", mp].as_slice(), &["bindgen", mp, "--lang", "c"]] {
        let res = recant(args);
        assert_ne!(res.code, Exit::Ok, "{args:?}: {res:?}");
        assert!(
            format!("{}{}", res.out, res.err).contains("const assert failed: library invariant"),
            "{res:?}"
        );
    }
}

#[test]
fn const_array_param_pattern_lint_unused_mut_and_fix() {
    let src = concat!(
        "edition \"2027\"\n\n",
        "const V: u32 = d([1, 2]) + f([2, 3])\n",
        "out: u32\n",
        "const fn d([mut s, n]: [u32; 2]) -> u32 {\n  s + n\n}\n",
        "const fn f([mut g, h]: [u32; 2]) -> u32 {\n  g += h\n  g\n}\n",
        "fn main() {\n  out += V\n}\n",
        "// run: [0] -> [8]\n",
    );
    let file = Temp::with("const-array-param-lint.rc", src);
    let path = file.path().to_str().unwrap();
    assert!(ok(&["run", path]).contains("[8]"));
    let lint = recant(&["lint", path]);
    assert_ne!(lint.code, Exit::Ok, "{lint:?}");
    assert_eq!(lint.out.matches("LINT-009 unused-const-mut").count(), 1);
    assert!(lint.out.contains("changes s."), "{lint:?}");
    assert!(!lint.out.contains("changes g."), "{lint:?}");
    ok(&["lint", "--fix", path]);
    let fixed = std::fs::read_to_string(file.path()).unwrap();
    assert!(fixed.contains("const fn d([s, n]: [u32; 2]) -> u32 {"));
    assert!(fixed.contains("const fn f([mut g, h]: [u32; 2]) -> u32 {"));
    ok(&["lint", path]);
    ok(&["fmt", "--check", path]);
    ok(&["test", path, "--engine", "both"]);
}
