#![doc = "Indexed scalar and multi-dimensional array borrow call checks and lowering (#1929)."]

use recant_ast::ast::{MemOp, Stmt, StmtKind};
use recant_ast::diag::Code;
use recant_syntax::parse_checked;

fn accepts(src: &str) {
    parse_checked(src).unwrap_or_else(|ds| panic!("expected pass:\n{src}\nerrors: {ds:#?}"));
}

fn refuses(src: &str, expected: Code) {
    let errors = parse_checked(src).expect_err(&format!("expected {expected:?}:\n{src}"));
    assert!(
        errors.iter().any(|d| d.code == expected),
        "expected {expected:?} for:\n{src}\ngot: {errors:#?}"
    );
    for d in &errors {
        assert!(
            d.span.start <= d.span.end && d.span.end <= src.len(),
            "invalid span {d:?} for:\n{src}"
        );
        assert!(
            !d.message.contains("$indexed") && !d.message.contains("$local"),
            "internal slot leaked in diagnostic {d:?}"
        );
    }
}

fn collect_mem_ops(stmts: &[Stmt], out: &mut Vec<MemOp>) {
    for st in stmts {
        match &st.kind {
            StmtKind::Mem { op, .. } => out.push(*op),
            StmtKind::If { t, f, .. } => {
                collect_mem_ops(t, out);
                collect_mem_ops(f, out);
            }
            StmtKind::Loop { b, r, .. } => {
                collect_mem_ops(b, out);
                collect_mem_ops(r, out);
            }
            _ => {}
        }
    }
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

fn l2_base(extra_procs: &str, body: &str) -> String {
    format!(
        r#"edition "2027"
struct Point {{ x: u32, y: u32 }}
struct Holder {{ buf: [u32; 4], idx: u32 }}
a: [u32; 4]
b: [u32; 4]
d: [u32; 4]
mat: [[u32; 4]; 3]
lanes: [u64; 5]
holder: Holder
pts: [Point; 4]
i: u32
j: u32
r: u32
c: u32
out: u32
fn mm(x: &mut u32, y: &mut u32) {{ x += y }}
fn mr(x: &mut u32, y: &u32) {{ x += y }}
fn rm(x: &u32, y: &mut u32) {{ y += x }}
fn rr(x: &u32, y: &u32) {{}}
fn noop_mr(x: &mut u32, y: &u32) {{}}
fn noop_mm(x: &mut u32, y: &mut u32) {{}}
fn noop_rm(x: &u32, y: &mut u32) {{}}
fn noop_m(x: &mut u32) {{}}
fn mm64(x: &mut u64, y: &mut u64) {{ x += y }}
fn mr64(x: &mut u64, y: &u64) {{ x += y }}
fn with_mut_arr(x: &mut u32, arr: &mut [u32; 4]) {{ x += arr[0] }}
fn with_ref_arr(x: &mut u32, arr: &[u32; 4]) {{ x += arr[0] }}
fn ref_with_mut_arr(x: &u32, arr: &mut [u32; 4]) {{ arr[0] += x }}
fn with_mut_holder(x: &mut u32, h: &mut Holder) {{ x += h.idx }}
fn with_ref_holder(x: &mut u32, h: &Holder) {{ x += h.idx }}
fn ref_with_mut_holder(x: &u32, h: &mut Holder) {{ h.idx += x }}
fn with_mut_point(x: &mut u32, p: &mut Point) {{ x += p.y }}
fn ref_with_mut_point(x: &u32, p: &mut Point) {{ p.y += x }}
fn with_ref_pts(x: &mut u32, ps: &[Point; 4]) {{ x += ps[0].x }}
fn touch_global_a_write(x: &mut u32) {{ a[0] += 1; x += 1 }}
fn touch_global_a_read(x: &mut u32) {{ out += a[0]; x += 1 }}
fn touch_global_a_from_shared(x: &u32) {{ out += a[0] + x }}
fn write_global_a_from_shared(x: &u32) {{ a[0] += x }}
fn write_global_i(x: &u32) {{ i += 1; out += x }}
fn write_global_i_indirect(x: &u32) {{ cant bump_i(); out += x }}
fn bump_i() {{ i += 1 }}
fn write_global_b(x: &u32) {{ b[0] += 1; out += x }}
fn write_global_holder_idx(x: &u32) {{ holder.idx += 1; out += x }}
fn read_global_holder_buf(x: &mut u32) {{ out += holder.buf[0]; x += 1 }}
{extra_procs}
fn main() {{
  {body}
}}
"#
    )
}

#[test]
fn indexed_scalar_calls_enforce_l2_aliasing_and_index_immutability() {
    for body in [
        "cant mm(&mut a[i], &mut a[j])",
        "cant mm(&mut a[0], &mut a[1])",
        "cant mm(&mut a[i], &mut a[i + 1])",
        "cant mr(&mut a[i], &a[j])",
        "cant rm(&a[i], &mut a[j])",
        "cant with_mut_arr(&mut a[i], &mut a)",
        "cant with_ref_arr(&mut a[i], &a)",
        "cant ref_with_mut_arr(&a[i], &mut a)",
        "cant mm(&mut mat[r][c], &mut mat[c][r])",
        "cant mr(&mut mat[r][c], &mat[0][0])",
        "cant mm64(&mut lanes[i], &mut lanes[j])",
        "cant mm64(&mut lanes[0], &mut lanes[1])",
        "cant mr64(&mut lanes[i], &lanes[j])",
        "cant mm(&mut holder.buf[i], &mut holder.buf[j])",
        "cant with_mut_holder(&mut holder.buf[i], &mut holder)",
        "cant with_ref_holder(&mut holder.buf[i], &holder)",
        "cant ref_with_mut_holder(&holder.buf[i], &mut holder)",
        "cant mm(&mut pts[i].x, &mut pts[j].x)",
        "cant mr(&mut pts[i].x, &pts[j].x)",
        "cant with_mut_point(&mut pts[i].x, &mut pts[j])",
        "cant ref_with_mut_point(&pts[i].x, &mut pts[j])",
        "cant with_ref_pts(&mut pts[i].x, &pts)",
        "cant touch_global_a_write(&mut a[i])",
        "cant touch_global_a_read(&mut a[i])",
        "cant touch_global_a_from_shared(&a[i])",
        "cant write_global_a_from_shared(&a[i])",
        "cant read_global_holder_buf(&mut holder.buf[i])",
        "cant mm(&mut a[i], &mut i)",
        "cant noop_mm(&mut a[i], &mut i)",
        "cant rm(&a[i], &mut i)",
        "cant noop_rm(&a[i], &mut i)",
        "cant mm(&mut mat[r][c], &mut c)",
        "cant rm(&mat[r][c], &mut r)",
        "cant write_global_i(&a[i])",
        "cant write_global_i_indirect(&a[i])",
        "cant write_global_b(&a[b[i]])",
        "cant write_global_holder_idx(&a[holder.idx])",
        "cant noop_m(&mut a[a[i]])",
        "cant noop_mm(&mut a[b[i]], &mut b[j])",
        "cant noop_mm(&mut a[b[d[i]]], &mut d[j])",
        "cant noop_mm(&mut a[b[i]], &mut i)",
        "cant ref_with_mut_arr(&a[b[i]], &mut b)",
        "cant with_mut_holder(&mut a[holder.idx], &mut holder)",
        "cant noop_mm(&mut a[holder.idx], &mut holder.idx)",
        "cant noop_mm(&mut pts[pts[0].y].x, &mut pts[0].y)",
        "cant rr(a[i], a[j])",
    ] {
        refuses(&l2_base("", body), Code::BorrowConflict);
        refuses(
            &l2_base("", &body.replace("cant ", "recant ")),
            Code::BorrowConflict,
        );
    }
    refuses(
        &l2_base(
            "fn via_param(arr: &mut [u32; 4], idx: &mut u32) { cant noop_mm(&mut arr[idx], idx) }",
            "cant via_param(&mut a, &mut i)",
        ),
        Code::BorrowConflict,
    );
    refuses(
        &l2_base(
            "fn via_local() { local loc: [u32; 4] { local k: u32 = 0 { cant noop_mm(&mut loc[k], &mut k) } delocal k = 0 } delocal loc }",
            "cant via_local()",
        ),
        Code::BorrowConflict,
    );
}

#[test]
fn indexed_scalar_calls_enforce_borrow_mutability_and_modes() {
    for (extra, call) in [
        (
            "fn bad_1d(arr: &[u32; 4], idx: &u32) { cant noop_m(&mut arr[idx]) }",
            "cant bad_1d(&a, &i)",
        ),
        (
            "fn bad_2d(grid: &[[u32; 4]; 3], rr: &u32, cc: &u32) { cant noop_m(&mut grid[rr][cc]) }",
            "cant bad_2d(&mat, &r, &c)",
        ),
        (
            "fn bad_64(ls: &[u64; 5], idx: &u32) { cant inc64(&mut ls[idx]) }\nfn inc64(x: &mut u64) { x += 1 }",
            "cant bad_64(&lanes, &i)",
        ),
        (
            "fn bad_field(h: &Holder, idx: &u32) { cant noop_m(&mut h.buf[idx]) }",
            "cant bad_field(&holder, &i)",
        ),
        (
            "fn bad_rec_field(ps: &[Point; 4], idx: &u32) { cant noop_m(&mut ps[idx].x) }",
            "cant bad_rec_field(&pts, &i)",
        ),
        (
            "fn bad_bare(arr: &[u32; 4], idx: &u32) { cant take_ref(arr[idx]) }\nfn take_ref(x: &u32) {}",
            "cant bad_bare(&a, &i)",
        ),
        ("", "cant noop_m(&a[i])"),
        ("fn take_ref(x: &u32) {}", "cant take_ref(&mut a[i])"),
    ] {
        refuses(&l2_base(extra, call), Code::BorrowMutation);
    }
}

#[test]
fn indexed_scalar_calls_enforce_l8_secret_rules() {
    let base = r#"edition "2027"
struct SecretHolder { secret buf: [u8; 4] }
struct SecretPoint { secret x: u32, y: u32 }
a: [u8; 4]
mat: [[u32; 4]; 3]
secret sa: [u8; 4]
secret slanes: [u64; 4]
sh: SecretHolder
pts: [SecretPoint; 4]
i: u32
secret si: u32
fn mut_u8(x: &mut u8) { x ^= 1 }
fn ref_u8(x: &u8) {}
fn mut_sec_u8(x: &mut secret u8) { x ^= 1 }
fn ref_sec_u8(x: &secret u8) {}
fn mut_u32(x: &mut u32) { x += 1 }
fn ref_u32(x: &u32) {}
fn mut_u64(x: &mut u64) { x += 1 }
fn main() {
  BODY
}
"#;
    for (body, code) in [
        ("cant ref_u8(&a[si])", Code::SecretAddress),
        ("cant mut_u8(&mut a[si])", Code::SecretAddress),
        ("cant mut_u32(&mut mat[si][i])", Code::SecretControl),
        ("cant ref_u32(&mat[i][si])", Code::SecretControl),
        ("cant mut_u8(&mut sa[i])", Code::SecretFlow),
        ("cant ref_u8(&sa[i])", Code::SecretFlow),
        ("cant mut_sec_u8(&mut a[i])", Code::SecretFlow),
        ("cant ref_sec_u8(&a[i])", Code::SecretFlow),
        ("cant mut_u64(&mut slanes[i])", Code::SecretFlow),
        ("cant mut_u8(&mut sh.buf[i])", Code::SecretFlow),
        ("cant mut_u32(&mut pts[i].x)", Code::SecretFlow),
    ] {
        refuses(&base.replace("BODY", body), code);
    }
}

#[test]
fn indexed_scalar_calls_enforce_types_shapes_and_with_or_fi_laws() {
    let base = r#"edition "2027"
struct Point { x: u32 }
struct Holder { x: u32 }
const CONST_ARR: [u32; 4] = [1, 2, 3, 4]
b_arr: [bool; 4]
u8_arr: [u8; 4]
i32_arr: [i32; 4]
u32_arr: [u32; 4]
u64_arr: [u64; 4]
mat: [[u32; 4]; 3]
pt: Point
holder: Holder
scalar: u32
i32_idx: i32
bool_idx: bool
u64_idx: u64
i: u32
fn want_u8(x: &mut u8) { x ^= 1 }
fn want_u32(x: &mut u32) { x += 1 }
fn want_i64(x: &mut i64) { x += 1 }
fn want_u64(x: &mut u64) { x += 1 }
fn want_arr(a: &mut [u32; 4]) { a[0] += 1 }
fn want_pt(p: &mut Point) { p.x += 1 }
fn main() {
  BODY
}
"#;
    for (body, code) in [
        ("cant want_u32(&mut u8_arr[i])", Code::TypeMismatch),
        ("cant want_u32(&mut i32_arr[i])", Code::TypeMismatch),
        ("cant want_u8(&mut b_arr[i])", Code::TypeMismatch),
        ("cant want_i64(&mut u64_arr[i])", Code::TypeMismatch),
        ("cant want_u32(&mut u64_arr[i])", Code::WrongArity),
        ("cant want_u64(&mut u32_arr[i])", Code::WrongArity),
        ("cant want_arr(&mut u32_arr[i])", Code::ArrayKind),
        ("cant want_pt(&mut u32_arr[i])", Code::StructKind),
        ("cant want_u32(&mut scalar[0])", Code::ArrayKind),
        ("cant want_u32(&mut pt[0])", Code::ArrayKind),
        ("cant want_u32(&mut holder.x[0])", Code::ArrayKind),
        ("cant want_u32(&mut u32_arr[0].bogus)", Code::ArrayKind),
        ("cant want_u32(&mut mat[0])", Code::ArrayKind),
        ("cant want_u32(&mut u32_arr[0][1])", Code::ArrayKind),
        ("cant want_u32(&mut missing[0])", Code::Undeclared),
        ("cant want_u32(&CONST_ARR[0])", Code::InvalidConst),
        ("cant want_u32(&mut u32_arr[i32_idx])", Code::TypeMismatch),
        ("cant want_u32(&mut u32_arr[bool_idx])", Code::TypeMismatch),
        ("cant want_u32(&mut u32_arr[u64_idx])", Code::TypeMismatch),
        (
            "with { let k: u32 = u32_arr[0] } do { cant want_u32(&mut u32_arr[i]) }",
            Code::WithUncompute,
        ),
        (
            "with { cant want_u32(&mut u32_arr[i]) } do { u32_arr[0] += 1 }",
            Code::WithUncompute,
        ),
        (
            "with { cant want_u32(&mut u32_arr[i]) } do { i += 1 }",
            Code::WithUncompute,
        ),
        (
            "with { let la: [u32; 4] = u32_arr } do { cant want_u32(&mut la[i]) }",
            Code::WithUncompute,
        ),
        (
            "if u32_arr[0] == 1 { cant want_u32(&mut u32_arr[i]) }",
            Code::IfConditionWrite,
        ),
    ] {
        refuses(&base.replace("BODY", body), code);
    }
}
