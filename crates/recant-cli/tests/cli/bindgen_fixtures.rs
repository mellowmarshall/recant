use crate::bindgen_vectors::{Dir, bindgen_ok, bindgen_ok_no_tools};
#[cfg(feature = "opt-in")]
use crate::stdlib_prng_ecc_transform::{correct, haar, mix, secded, shuffle, weyl, xs32, xs64};

pub(crate) const OPT_CONSTS_SRC: &str = r#"edition "2027"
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

pub(crate) const OPT_CONSTS_VECTORS: [[u32; 5]; 3] = [
    [0, 0, 0, 7, 7],
    [5, 9, 123, 12, 21],
    [4_294_967_295, 1, 3_735_928_559, 6, 7],
];

const COMP_ENUMS: &str = "enum Color { Red, Green, Blue }
struct Tagged { c: Color, n: u8 }
const C: Color = Color::Green
const CS: [Color; 3] = [Color::Red, Color::Blue, Color::Green]
const TAGGED: [Tagged; 1] = [Tagged { c: Color::Blue, n: 9 }]
";

const COMP_BASE: &str = "struct Point { x: i16, y: bool }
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

#[cfg(feature = "opt-in")]
pub(crate) const PRNG_ECC_TR_KERNEL: &str = "edition \"2027\"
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

#[cfg(feature = "opt-in")]
pub(crate) const PRNG_ECC_TR_PRIVATE: [&str; 8] = [
    "const fn",
    "const assert",
    "std/",
    "unxorshift32",
    "secded84_table_ok",
    "syndrome74",
    "haar_even",
    "feistel_f",
];

#[cfg(feature = "opt-in")]
pub(crate) type HostState = Vec<(&'static str, String)>;

pub(crate) fn comp_consts_src(enums: bool) -> String {
    format!(
        "edition \"2027\"\n{}{COMP_BASE}",
        if enums { COMP_ENUMS } else { "" }
    )
}

fn kept<'a>(lang: &str, text: &'a str) -> &'a str {
    match lang {
        "c" => text.strip_suffix("#endif\n").unwrap(),
        "cpp" => text.strip_suffix("}\n#endif\n").unwrap(),
        _ => text,
    }
}

pub(crate) fn opt_consts_pair(
    dir: &Dir,
    lang: &str,
    plain_name: &str,
    opt_name: &str,
    no_tools_opt: bool,
) -> (String, String) {
    let file = dir.write("opt-consts.rc", OPT_CONSTS_SRC);
    let run = |name: &str, extra: &[&str]| {
        if no_tools_opt && extra.contains(&"--opt") {
            bindgen_ok_no_tools(&file, lang, name, extra)
        } else {
            bindgen_ok(&file, lang, name, extra)
        }
    };
    let plain = run(plain_name, &[]);
    let opt = run(opt_name, &["--opt", "--consts"]);
    let bare = run(opt_name, &[]);
    let consts = run(opt_name, &["--consts"]);
    let optimized = run(opt_name, &["--opt"]);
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

#[cfg(feature = "opt-in")]
pub(crate) fn prng_ecc_tr_states() -> Vec<(HostState, HostState)> {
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
        let u = |v: &[u32]| {
            format!(
                "[{}]",
                v.iter().map(u32::to_string).collect::<Vec<_>>().join(", ")
            )
        };
        let iv = |v: &[i32]| {
            format!(
                "[{}]",
                v.iter().map(i32::to_string).collect::<Vec<_>>().join(", ")
            )
        };
        let mk = |vals: (u32, u64, u32, u32, u32, u32, u32, u32, u32),
                  ds: &[u32],
                  hs: &[i32]|
         -> HostState {
            vec![
                ("s", vals.0.to_string()),
                ("w", format!("{}@", vals.1)),
                ("lo", vals.2.to_string()),
                ("hi", vals.3.to_string()),
                ("key", key.to_string()),
                ("a", vals.4.to_string()),
                ("b", vals.5.to_string()),
                ("data", data.to_string()),
                ("code8", vals.6.to_string()),
                ("pos", vals.7.to_string()),
                ("status", vals.8.to_string()),
                ("d", u(ds)),
                ("h", iv(hs)),
            ]
        };
        out.push((
            mk((s, w, lo, hi, a, b, noisy, 0, 0), &d, &h),
            mk(
                (xs32(s), xs64(w), lo2, hi2, a2, b2, fixed, pos, status),
                &d2,
                &[h0, h1, h2, h3],
            ),
        ));
    }
    out
}

#[cfg(feature = "opt-in")]
pub(crate) fn host_assignments(state: &HostState, target: &str, bigint: &str, sep: &str) -> String {
    state
        .iter()
        .map(|(field, value)| format!("{target}.{field} = {}{sep}", value.replace('@', bigint)))
        .collect()
}
