#![doc = "Indexed scalar and multi-dimensional array borrow call checks and lowering (#1929)."]

use crate::check_harness::{check_ok, collect_mem_ops};
use recant_ast::ast::MemOp;
use recant_syntax::parse_checked;

fn accepts(src: &str) {
    check_ok(src);
}

#[test]
fn indexed_scalar_calls_lower_shared_via_xor_and_exclusive_via_exch() {
    let src = r#"edition "2027"
a: [u32; 4]
b: [u32; 4]
i: u32
j: u32
fn add_into(dst: &mut u32, src: &u32) {
  dst += src
}
fn main() {
  cant add_into(&mut a[i], &b[j])
}
"#;
    let prog = parse_checked(src).expect("valid");
    let main = prog.procs.iter().find(|p| p.name.text == "main").unwrap();
    let mut ops = Vec::new();
    collect_mem_ops(&main.body, &mut ops);
    assert_eq!(ops, [MemOp::Exch, MemOp::Xor, MemOp::Xor, MemOp::Exch]);
}

#[test]
fn indexed_scalar_calls_support_all_places_widths_dims_and_generics() {
    let src = r#"edition "2027"
type Byte = u8
type Lane = u64
enum Mode { A, B }
struct Point { x: u32, y: u32, wide: u64 }
struct Seg { a: Point, b: Point }
struct Holder { buf: [u16; 4], grid: [[i32; 3]; 2] }

b_dst: [bool; 4]
b_src: [bool; 4]
u8_dst: [Byte; 4]
u8_src: [Byte; 4]
i8_dst: [i8; 4]
i8_src: [i8; 4]
u16_dst: [u16; 4]
u16_src: [u16; 4]
i16_dst: [i16; 4]
i16_src: [i16; 4]
u32_dst: [u32; 4]
u32_src: [u32; 4]
i32_dst: [i32; 4]
i32_src: [i32; 4]
u64_dst: [Lane; 4]
u64_src: [Lane; 4]
i64_dst: [i64; 4]
i64_src: [i64; 4]
mat: [[u32; 4]; 3]
cube: [[[i16; 2]; 3]; 2]
mat64: [[u64; 2]; 2]
holder_dst: Holder
holder_src: Holder
pts_dst: [Point; 4]
pts_src: [Point; 4]
segs: [Seg; 2]
pairs: [(u32, u64); 4]
modes: [Mode; 4]
i: u32
j: u32
k: u32
acc8: u8
acc32: u32
acc64: u64

fn flip_bool(x: &mut bool, y: &bool) { x ^= y }
fn step_u8(x: &mut u8, y: &u8) { x ^= y }
fn step_i8(x: &mut i8, y: &i8) { x += y }
fn step_u16(x: &mut u16, y: &u16) { x ^= y }
fn step_i16(x: &mut i16, y: &i16) { x += y }
fn step_u32(x: &mut u32, y: &u32) { x += y }
fn step_i32(x: &mut i32, y: &i32) { x += y }
fn step_u64(x: &mut u64, y: &u64) { x += y }
fn step_i64(x: &mut i64, y: &i64) { x += y }
fn combine32(out: &mut u32, a: &u32, b: &u32) { out += a ^ b }
fn combine64(out: &mut u64, a: &u64, b: &u64) { out += a ^ b }
fn with_whole(out: &mut u32, elem: &u32, whole: &[u32; 4]) { out += elem + whole[0] }
fn with_index(x: &mut u32, idx: &u32) { x += idx }
fn swap_xy(x: &mut u32, y: &mut u32) { x <=> y }
fn touch_mode(mode: &mut Mode) { mode.tag ^= 1 }
fn touch_holder(h: &mut Holder, rh: &Holder, idx: &u32) {
  cant step_u16(&mut h.buf[idx], &rh.buf[idx])
  cant step_i32(&mut h.grid[0][idx], &rh.grid[1][idx])
}
fn shared_param(data: &[u8; 4], out: &mut u8) {
  for p in 0..4 {
    cant step_u8(out, &data[p])
  }
}
fn mut_param(dst: &mut [u32; 4], src: &[u32; 4]) {
  for p in 0..4 {
    cant step_u32(&mut dst[p], &src[p])
  }
}
fn infer_step<const N: u32>(dst: &mut [u32; N], delta: &u32) {
  for p in 0..N {
    cant step_u32(&mut dst[p], delta)
  }
}
fn add_const<const K: u32>(x: &mut u32) { x += K }
fn record_param(ps: &mut [Point; 4], rps: &[Point; 4], idx: &u32) {
  cant step_u32(&mut ps[idx].x, &rps[idx].y)
  cant step_u64(&mut ps[idx].wide, &rps[idx].wide)
}

fn main() {
  cant flip_bool(&mut b_dst[i], &b_src[j])
  recant flip_bool(&mut b_dst[i], &b_src[j])
  cant step_u8(&mut u8_dst[i], &u8_src[j])
  cant step_i8(&mut i8_dst[i], &i8_src[j])
  cant step_u16(&mut u16_dst[i], &u16_src[j])
  cant step_i16(&mut i16_dst[i], &i16_src[j])
  cant step_u32(&mut u32_dst[i], &u32_src[j])
  cant step_i32(&mut i32_dst[i], &i32_src[j])
  cant step_u64(&mut u64_dst[i], &u64_src[j])
  cant step_i64(&mut i64_dst[i], &i64_src[j])
  cant step_u32(&mut mat[i][j], &u32_src[k])
  cant step_i16(&mut cube[i][j][k], &i16_src[0])
  cant step_u64(&mut mat64[i][j], &u64_src[k])
  cant step_u16(&mut holder_dst.buf[i], &u16_src[j])
  cant step_i32(&mut holder_dst.grid[i][j], &i32_src[k])
  cant step_u32(&mut pts_dst[i].x, &pts_dst[i].y)
  cant swap_xy(&mut pts_dst[i].x, &mut pts_dst[i].y)
  cant step_u64(&mut segs[i].a.wide, &segs[i].b.wide)
  cant step_u32(&mut pairs[i].0, &u32_src[j])
  cant step_u64(&mut pairs[i].1, &u64_src[j])
  cant touch_mode(&mut modes[i])
  cant step_u32(&mut modes[i].tag, &u32_src[j])
  cant combine32(&mut acc32, &u32_src[i], &u32_src[i])
  cant combine32(&mut acc32, &mat[i][j], &mat[j][i])
  cant combine64(&mut acc64, &u64_src[i], &u64_src[i])
  cant combine64(&mut acc64, &mat64[i][j], &mat64[j][i])
  cant with_whole(&mut acc32, &u32_src[i], &u32_src)
  cant with_index(&mut u32_dst[i], &i)
  cant step_u32(&mut acc32, &u32_src[u32_src[i]])
  cant step_u32(&mut u32_dst[u32_src[i]], &mat[j][k])
  cant infer_step::<_>(&mut u32_dst, &mat[i][j])
  cant infer_step(&mut u32_dst, &pts_src[i].x)
  cant add_const::<7>(&mut u32_dst[i])
  recant add_const::<7>(&mut u32_dst[i])
  cant shared_param(&u8_src, &mut acc8)
  cant mut_param(&mut u32_dst, &u32_src)
  cant touch_holder(&mut holder_dst, &holder_src, &i)
  cant record_param(&mut pts_dst, &pts_src, &i)
  local loc: [u32; 4] {
    cant step_u32(&mut loc[i], &u32_src[j])
    recant step_u32(&mut loc[i], &u32_src[j])
  } delocal loc
  local loc2d: [[u64; 2]; 2] {
    cant step_u64(&mut loc2d[i][j], &u64_src[k])
    recant step_u64(&mut loc2d[i][j], &u64_src[k])
  } delocal loc2d
  local lh: Holder {
    cant step_u16(&mut lh.buf[i], &u16_src[j])
    recant step_u16(&mut lh.buf[i], &u16_src[j])
  } delocal lh
  with {
    cant step_u32(&mut u32_dst[i], &mat[j][k])
  } do {
    acc32 += u32_dst[i]
  }
  with {
    let snap: u32 = u32_src[0]
  } do {
    cant combine32(&mut acc32, &u32_src[i], &snap)
  }
}
"#;
    accepts(src);
}

#[test]
fn indexed_scalar_calls_support_secret_arrays_with_secret_params() {
    let src = r#"edition "2027"
struct SecretHolder { secret buf: [u8; 4], pub_buf: [u8; 4] }
struct SecretPoint { secret x: u32, y: u32 }
secret state: [u8; 16]
secret lanes: [u64; 5]
secret key: [u64; 5]
sh: SecretHolder
pts: [SecretPoint; 4]
i: u32
j: u32
secret acc64: u64
fn sub_secret(x: &mut secret u8) { x ^= 0x63 }
fn mix_secret(x: &mut secret u64, k: &secret u64) { x ^= k }
fn read_two_secret(out: &mut secret u64, a: &secret u64, b: &secret u64) { out += a ^ b }
fn inc_secret32(x: &mut secret u32) { x += 1 }
fn inc_pub32(x: &mut u32) { x += 1 }
fn main() {
  for idx in 0..16 {
    cant sub_secret(&mut state[idx])
  }
  cant mix_secret(&mut lanes[i], &key[j])
  cant read_two_secret(&mut acc64, &lanes[i], &lanes[i])
  cant sub_secret(&mut sh.buf[i])
  cant inc_secret32(&mut pts[i].x)
  cant inc_pub32(&mut pts[i].y)
}
"#;
    accepts(src);
}
