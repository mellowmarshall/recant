use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_emu::machine::{Dir, Res, Trap};

const LARGE_LIMITS: [&str; 6] = [
    "--fuel", "50000000", "--budget", "50000000", "--steps", "50000000",
];

fn run_full_pipeline(name: &str, src: &str, expected_lines: &[String]) {
    let file = Temp::with(&format!("{name}.rc"), src);
    let path = file.path().to_str().unwrap();

    let check = recant(&["check", path, "--zero-burn", "--json"]);
    assert_eq!(check.code, Exit::Ok, "{name} check: {check:?}");
    assert_eq!(check.out.trim(), "[]", "{name} check json: {check:?}");

    let fmt = recant(&["fmt", "--check", path]);
    assert_eq!(fmt.code, Exit::Ok, "{name} fmt --check: {fmt:?}");

    for opt in [false, true] {
        let mut args = vec![
            "run",
            path,
            "--engine",
            "both",
            "--round-trip",
            "--zero-burn",
            "--named",
        ];
        if opt {
            args.push("--opt");
        }
        args.extend(LARGE_LIMITS);
        let run = recant(&args);
        assert_eq!(run.code, Exit::Ok, "{name} run opt={opt}: {run:?}");
        assert_eq!(
            run.out.matches("roundtrip: ok").count(),
            2,
            "{name} roundtrip opt={opt}: {run:?}"
        );
        assert!(
            run.out.contains("engines: match"),
            "{name} engines match opt={opt}: {run:?}"
        );
        for line in expected_lines {
            assert!(
                run.out.lines().any(|got| got == line),
                "{name} opt={opt}: missing `{line}` in:\n{}",
                run.out
            );
        }

        let mut build_args = vec!["build", path];
        if opt {
            build_args.push("--opt");
        }
        let built = recant(&build_args);
        assert_eq!(built.code, Exit::Ok, "{name} build opt={opt}: {built:?}");
        let assembled = recant_emu::asm::assemble(&built.out)
            .unwrap_or_else(|e| panic!("{name} assemble opt={opt}: {e:?}\n{}", built.out));
        let initial = assembled.machine.clone();
        let code = assembled.code();
        let fwd = recant_emu::step::run_code(50_000_000, Res::Run(initial.clone()), code, |_| {});
        let Res::Stop(Trap::THalt, mut end) = fwd else {
            panic!("{name} emu forward opt={opt}: {fwd:?}");
        };
        end.dir = Dir::Backward;
        let bwd = recant_emu::step::run_code(50_000_000, Res::Run(end), code, |_| {});
        let Res::Stop(Trap::TPc, mut back) = bwd else {
            panic!("{name} emu backward opt={opt}: {bwd:?}");
        };
        back.dir = Dir::Forward;
        assert_eq!(
            back, initial,
            "{name} emu backward did not restore initial machine opt={opt}"
        );
    }
}

fn gf256_xtime(x: u8) -> u8 {
    (x << 1) ^ if (x & 0x80) != 0 { 0x1b } else { 0 }
}

fn gf256_mul(mut a: u8, b: u8) -> u8 {
    let mut p = 0u8;
    for i in 0..8 {
        if ((b >> i) & 1) != 0 {
            p ^= a;
        }
        a = gf256_xtime(a);
    }
    p
}

fn gf256_inv(a: u8) -> u8 {
    let mut acc = 1u8;
    for _ in 0..254 {
        acc = gf256_mul(acc, a);
    }
    if a == 0 { 0 } else { acc }
}

fn aes_sbox(x: u8) -> u8 {
    let z = gf256_inv(x);
    z ^ z.rotate_left(1) ^ z.rotate_left(2) ^ z.rotate_left(3) ^ z.rotate_left(4) ^ 0x63
}

#[test]
fn crc8_block_and_aes_subbytes_with_secret_state() {
    let crc_src = r#"edition "2027"

import "std/checksum.rc" as lib

const CHECK: [u8; 9] = [49, 50, 51, 52, 53, 54, 55, 56, 57]

data: [u8; 9]
crc: u8
chk: u8

#[budget(erased_bits <= 0)]
fn crc8_block<const N: u32>(acc: &mut u8, buf: &[u8; N]) {
  for i in 0..N {
    cant lib::crc8_smbus_byte(acc, &buf[i])
  }
}

#[budget(erased_bits <= 0)]
fn main() {
  data ^= CHECK
  cant crc8_block::<_>(&mut crc, &data)
  cant crc8_block::<_>(&mut chk, &data)
  recant crc8_block::<_>(&mut chk, &data)
  data ^= CHECK
}
"#;
    run_full_pipeline(
        "indexed-crc8",
        crc_src,
        &["crc = 244".to_string(), "chk = 0".to_string()],
    );

    let inputs: [u8; 16] = [
        0x00, 0x01, 0x02, 0x10, 0x53, 0x7f, 0x80, 0xff, 0x19, 0x3d, 0xe3, 0xbe, 0xa0, 0xf4, 0xe2,
        0x2b,
    ];
    let expected_sub: Vec<u8> = inputs.iter().map(|&b| aes_sbox(b)).collect();
    let expected_sec: Vec<u8> = inputs
        .iter()
        .map(|&b| {
            let x = b ^ 0x63;
            x.rotate_left(1) ^ 0x1b
        })
        .collect();
    let aes_src = format!(
        r#"edition "2027"

import "std/galois.rc" as galois

const INPUT: [u8; 16] = {inputs:?}

state: [u8; 16]
secret sec_state: [u8; 16]

#[budget(erased_bits <= 0)]
fn sec_affine(b: &mut secret u8) {{
  b ^= 0x63
  local next: secret u8 = 0 {{
    next ^= (((b << 1) | (b >> 7)) & 255) ^ 0x1b
    b <=> next
    next ^= (((b ^ 0x1b) >> 1) | (((b ^ 0x1b) & 1) << 7)) & 255
  }} delocal next = 0
}}

#[budget(erased_bits <= 0)]
fn main() {{
  state ^= INPUT
  for i in 0..16 {{
    cant galois::aes_sub_byte(&mut state[i])
  }}
  for i in 0..16 {{
    sec_state[i] ^= INPUT[i]
    cant sec_affine(&mut sec_state[i])
  }}
}}
"#
    );
    run_full_pipeline(
        "indexed-aes-subbytes",
        &aes_src,
        &[
            format!("state = {expected_sub:?}"),
            format!("sec_state = {expected_sec:?}"),
        ],
    );
}

#[test]
fn ycocg_r_pixel_and_64bit_lane_workloads() {
    let r_in = [10i32, 200, -40, 255];
    let g_in = [20i32, 100, 15, 128];
    let b_in = [30i32, 50, -100, 0];
    let mut co_exp = [0i32; 4];
    let mut cg_exp = [0i32; 4];
    let mut y_exp = [0i32; 4];
    for i in 0..4 {
        let co = r_in[i].wrapping_sub(b_in[i]);
        let t = b_in[i].wrapping_add(co >> 1);
        let cg = g_in[i].wrapping_sub(t);
        let y = t.wrapping_add(cg >> 1);
        co_exp[i] = co;
        cg_exp[i] = cg;
        y_exp[i] = y;
    }
    let ycocg_src = format!(
        r#"edition "2027"

const R0: [i32; 4] = {r_in:?}
const G0: [i32; 4] = {g_in:?}
const B0: [i32; 4] = {b_in:?}

r: [i32; 4]
g: [i32; 4]
b: [i32; 4]
r_chk: [i32; 4]
g_chk: [i32; 4]
b_chk: [i32; 4]

#[budget(erased_bits <= 0)]
fn ycocg_r_pixel(cr: &mut i32, cg: &mut i32, cb: &mut i32) {{
  cr -= cb
  cb += cr >>$ 1
  cg -= cb
  cb += cg >>$ 1
}}

#[budget(erased_bits <= 0)]
fn main() {{
  r ^= R0
  g ^= G0
  b ^= B0
  r_chk ^= R0
  g_chk ^= G0
  b_chk ^= B0
  for i in 0..4 {{
    cant ycocg_r_pixel(&mut r[i], &mut g[i], &mut b[i])
    cant ycocg_r_pixel(&mut r_chk[i], &mut g_chk[i], &mut b_chk[i])
    recant ycocg_r_pixel(&mut r_chk[i], &mut g_chk[i], &mut b_chk[i])
  }}
}}
"#
    );
    run_full_pipeline(
        "indexed-ycocg-r",
        &ycocg_src,
        &[
            format!("r = {co_exp:?}"),
            format!("g = {cg_exp:?}"),
            format!("b = {y_exp:?}"),
            format!("r_chk = {r_in:?}"),
            format!("g_chk = {g_in:?}"),
            format!("b_chk = {b_in:?}"),
        ],
    );

    let lanes_in: [u64; 5] = [
        0x0123_4567_89ab_cdef,
        0xfedc_ba98_7654_3210,
        0x0000_0001_0000_0002,
        0x8000_0000_0000_0001,
        0xdead_beef_cafe_babe,
    ];
    let key_in: [u64; 5] = [
        0x1111_2222_3333_4444,
        0x5555_6666_7777_8888,
        0x9999_aaaa_bbbb_cccc,
        0xdddd_eeee_ffff_0001,
        0x0102_0304_0506_0708,
    ];
    let signed_in: [i64; 4] = [-5_000_000_000, 4_294_967_297, -1, 123_456_789_012];
    let mut lanes_exp = lanes_in;
    for (i, lane) in lanes_exp.iter_mut().enumerate() {
        let j = (i + 2) % 5;
        *lane = lane.wrapping_add(key_in[j]).rotate_left(19) ^ key_in[j];
    }
    let self_acc_exp = (lanes_exp[2] ^ (lanes_exp[2] >> 1)).wrapping_add(lanes_exp[2]);
    let mut signed_exp = signed_in;
    for i in 0..4 {
        signed_exp[i] = signed_exp[i].wrapping_add(signed_in[(i + 1) & 3]);
    }
    let wide_src = format!(
        r#"edition "2027"

const LANES0: [u64; 5] = {lanes_in:?}
const KEY0: [u64; 5] = {key_in:?}
const SIGNED0: [i64; 4] = {signed_in:?}

lanes: [u64; 5]
key: [u64; 5]
signed_dst: [i64; 4]
signed_src: [i64; 4]
self_acc: u64

#[budget(erased_bits <= 0)]
fn mix_lane(lane: &mut u64, k: &u64) {{
  lane += k
  lane rotl= 19
  lane ^= k
}}

#[budget(erased_bits <= 0)]
fn self_combine64(out: &mut u64, a: &u64, b: &u64) {{
  out += (a ^ (b >> 1)) + b
}}

#[budget(erased_bits <= 0)]
fn add_i64(dst: &mut i64, src: &i64) {{
  dst += src
}}

#[budget(erased_bits <= 0)]
fn main() {{
  lanes ^= LANES0
  key ^= KEY0
  signed_dst ^= SIGNED0
  signed_src ^= SIGNED0
  for i in 0..5 {{
    cant mix_lane(&mut lanes[i], &key[(i + 2) % 5])
  }}
  cant self_combine64(&mut self_acc, &lanes[2], &lanes[2])
  for i in 0..4 {{
    cant add_i64(&mut signed_dst[i], &signed_src[(i + 1) & 3])
  }}
}}
"#
    );
    run_full_pipeline(
        "indexed-wide64-lanes",
        &wide_src,
        &[
            format!("lanes = {lanes_exp:?}"),
            format!("self_acc = {self_acc_exp}"),
            format!("signed_dst = {signed_exp:?}"),
        ],
    );
}

#[test]
fn matrix_2d_struct_fields_record_fields_shared_self_and_with_uncompute() {
    let a = [[1u32, 2, 3, 4], [5, 6, 7, 8], [2, 0, 1, 3], [4, 1, 2, 0]];
    let b = [[2u32, 1, 0, 3], [1, 3, 2, 0], [4, 0, 1, 2], [0, 2, 3, 1]];
    let mut c_exp = [[0u32; 4]; 4];
    for r in 0..4 {
        for k in 0..4 {
            for m in 0..4 {
                c_exp[r][k] = c_exp[r][k].wrapping_add(a[r][m].wrapping_mul(b[m][k]));
            }
        }
    }
    let mat_src = format!(
        r#"edition "2027"

const A: [[u32; 4]; 4] = {a:?}
const B: [[u32; 4]; 4] = {b:?}

ma: [[u32; 4]; 4]
mb: [[u32; 4]; 4]
mc: [[u32; 4]; 4]

#[budget(erased_bits <= 0)]
fn scale_add(dst: &mut u32, lhs: &u32, rhs: &u32) {{
  dst += lhs * rhs
}}

#[budget(erased_bits <= 0)]
fn main() {{
  ma ^= A
  mb ^= B
  for r in 0..4 {{
    for k in 0..4 {{
      for p in 0..4 {{
        cant scale_add(&mut mc[r][k], &ma[r][p], &mb[p][k])
      }}
    }}
  }}
  ma ^= A
  mb ^= B
}}
"#
    );
    run_full_pipeline("indexed-matrix-2d", &mat_src, &[format!("mc = {c_exp:?}")]);

    let poly_a = [12u32, 34, 56, 78, 91, 102, 203, 304];
    let poly_b = [7u32, 19, 43, 89, 131, 211, 5, 17];
    let q = 3329u32;
    let mut conv_exp = [0u32; 8];
    for (i, &av) in poly_a.iter().enumerate() {
        for (j, &bv) in poly_b.iter().enumerate() {
            let k = (i + j) % 8;
            conv_exp[k] = (conv_exp[k] + (av * bv) % q) % q;
        }
    }
    let ntt_src = format!(
        r#"edition "2027"

import "std/number.rc" as num

const PA: [u32; 8] = {poly_a:?}
const PB: [u32; 8] = {poly_b:?}

fa: [u32; 8]
fb: [u32; 8]
fc: [u32; 8]
md: u32

#[budget(erased_bits <= 0)]
fn main() {{
  fa ^= PA
  fb ^= PB
  md ^= 3329
  cant num::ntt_kyber8(&mut fa)
  cant num::ntt_kyber8(&mut fb)
  for i in 0..8 {{
    cant num::mod_mul_add(&mut fc[i], &fa[i], &fb[i], &md)
  }}
  recant num::ntt_kyber8(&mut fc)
  recant num::ntt_kyber8(&mut fb)
  recant num::ntt_kyber8(&mut fa)
  md ^= 3329
  fb ^= PB
  fa ^= PA
}}
"#
    );
    run_full_pipeline(
        "indexed-ntt-pointwise",
        &ntt_src,
        &[format!("fc = {conv_exp:?}")],
    );

    let fields_src = r#"edition "2027"

struct Bag { buf: [u32; 4] }
struct Point { x: u32, y: u32 }

bag: Bag
pts: [Point; 4]
arr: [u32; 4]
same_out: u32
diff_out: u32
with_out: u32
snap_out: u32
i: u32
j: u32

#[budget(erased_bits <= 0)]
fn add_into(dst: &mut u32, src: &u32) {
  dst += src
}

#[budget(erased_bits <= 0)]
fn combine(out: &mut u32, x: &u32, y: &u32) {
  out += x + (y << 1)
}

#[budget(erased_bits <= 0)]
fn add_all<const N: u32>(dst: &mut [u32; N], delta: &u32) {
  for k in 0..N {
    cant add_into(&mut dst[k], delta)
  }
}

#[budget(erased_bits <= 0)]
fn main() {
  bag.buf[2] += 10
  pts[2].x += 5
  pts[2].y += 7
  arr[1] += 11
  arr[2] += 13
  arr[3] += 17
  i += 2
  j += 2
  cant add_into(&mut bag.buf[i], &pts[i].y)
  cant add_into(&mut pts[i].x, &pts[i].y)
  cant add_all::<_>(&mut bag.buf, &pts[i].x)
  cant combine(&mut same_out, &arr[i], &arr[j])
  j += 1
  cant combine(&mut diff_out, &arr[i], &arr[j])
  with {
    cant add_into(&mut arr[2], &pts[2].x)
  } do {
    with_out += arr[2]
  }
  with {
    let snap: u32 = arr[1]
  } do {
    cant combine(&mut snap_out, &arr[2], &snap)
  }
  local scratch: [u32; 4] {
    cant add_into(&mut scratch[2], &arr[2])
    recant add_into(&mut scratch[2], &arr[2])
  } delocal scratch
}
"#;
    run_full_pipeline(
        "indexed-fields-shared-with",
        fields_src,
        &[
            "same_out = 39".to_string(),
            "diff_out = 47".to_string(),
            "with_out = 25".to_string(),
            "snap_out = 35".to_string(),
            "arr = [0, 11, 13, 17]".to_string(),
            "bag = { buf: [12, 12, 29, 12] }".to_string(),
            "pts = [{ x: 0, y: 0 }, { x: 0, y: 0 }, { x: 12, y: 7 }, { x: 0, y: 0 }]".to_string(),
        ],
    );
}

#[test]
fn indexed_scalar_calls_stop_cleanly_on_1d_and_2d_oob_in_both_engines() {
    let oob_1d = r#"edition "2027"
a: [u32; 4]
b: [u64; 4]
i: u32
out: u64
fn bump(x: &mut u32) { x += 1 }
fn read64(dst: &mut u64, src: &u64) { dst += src }
fn main() {
  cant bump(&mut a[i])
  cant read64(&mut out, &b[i])
}
"#;
    let oob_2d = r#"edition "2027"
mat: [[u32; 4]; 3]
r: u32
c: u32
fn bump(x: &mut u32) { x += 1 }
fn main() {
  cant bump(&mut mat[r][c])
}
"#;
    let f1 = Temp::with("indexed-oob-1d.rc", oob_1d);
    let f2 = Temp::with("indexed-oob-2d.rc", oob_2d);
    for (path, sets) in [
        (f1.path().to_str().unwrap(), vec!["--set", "i=4"]),
        (
            f2.path().to_str().unwrap(),
            vec!["--set", "r=0", "--set", "c=4"],
        ),
    ] {
        for engine in ["mir", "emu"] {
            for flags in [
                &[][..],
                &["--opt"],
                &["--backward"],
                &["--opt", "--backward"],
            ] {
                let mut args = vec!["run", path, "--engine", engine];
                args.extend(sets.iter().copied());
                args.extend(flags.iter().copied());
                let run = recant(&args);
                assert_eq!(run.code, Exit::Stop, "{args:?}: {run:?}");
                assert_eq!(run.out.trim(), "stop SAssert", "{args:?}: {run:?}");
            }
        }
    }
}
