#![doc = "Aliasing, mutability, secret, and type law enforcement for indexed scalar calls."]

use crate::check_harness::reject_clean;
use recant_ast::diag::Code;

fn refuses(src: &str, expected: Code) {
    reject_clean(src, expected);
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
        "cant mr(&mut a[i], &a[j])",
        "cant rm(&a[i], &mut a[j])",
        "cant with_mut_arr(&mut a[i], &mut a)",
        "cant with_ref_arr(&mut a[i], &a)",
        "cant ref_with_mut_arr(&a[i], &mut a)",
        "cant mm(&mut mat[r][c], &mut mat[c][r])",
        "cant mr(&mut mat[r][c], &mat[0][0])",
        "cant mm64(&mut lanes[i], &mut lanes[j])",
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
