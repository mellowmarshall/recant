#![doc = "Statically disjoint same-array indexed borrow call checks and lowering (#1971)."]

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

fn harness(extra: &str, body: &str) -> String {
    format!(
        r#"edition "2027"
struct Point {{ x: u32, y: u32, wide: u64 }}
struct Seg {{ a: Point, b: Point }}
struct Holder {{ buf: [u32; 8], grid: [[u32; 4]; 3] }}
a: [u32; 16]
b: [u32; 16]
state: [u32; 16]
mat: [[u32; 4]; 3]
cube: [[[u32; 2]; 3]; 2]
mat64: [[u64; 2]; 2]
w64: [u64; 8]
s64: [i64; 8]
secret sec_arr: [u32; 8]
holder: Holder
pts: [Point; 8]
segs: [Seg; 4]
pairs: [(u32, u64); 8]
i: u32
j: u32
k: u32
r: u32
c: u32
out: u32
impl Point {{
  fn mix(&mut self, other: &Point) {{
    self.x += other.y
    self.y ^= other.x
    self.wide += other.wide
  }}
}}
fn mm(x: &mut u32, y: &mut u32) {{ x += y }}
fn mr(x: &mut u32, y: &u32) {{ x += y }}
fn rm(x: &u32, y: &mut u32) {{ y += x }}
fn mm3(x: &mut u32, y: &mut u32, z: &mut u32) {{ x += y; y ^= z }}
fn mm4(a0: &mut u32, a1: &mut u32, a2: &mut u32, a3: &mut u32) {{
  a0 += a1
  a2 ^= a3
  a1 += a2
  a3 ^= a0
}}
fn mm_idx(x: &mut u32, y: &mut u32, idx: &u32) {{ x += y + idx }}
fn mm_mut_idx(x: &mut u32, y: &mut u32, idx: &mut u32) {{ x += y; idx += 1 }}
fn mm64(x: &mut u64, y: &mut u64) {{ x += y }}
fn mr64(x: &mut u64, y: &u64) {{ x += y }}
fn mmi64(x: &mut i64, y: &mut i64) {{ x += y }}
fn sec_mm(x: &mut secret u32, y: &mut secret u32) {{ x ^= y }}
fn swap_pt(p: &mut Point, q: &mut Point) {{ p <=> q }}
fn mix_field_pt(x: &mut u32, p: &mut Point) {{ x += p.y }}
fn mix_wide_pt(x: &mut u64, p: &mut Point) {{ x += p.wide }}
fn read_field_pt(p: &mut Point, x: &u32) {{ p.x += x }}
fn with_mut_arr(x: &mut u32, arr: &mut [u32; 16]) {{ x += arr[0] }}
fn with_ref_arr(x: &mut u32, arr: &[u32; 16]) {{ x += arr[0] }}
fn ref_with_mut_arr(x: &u32, arr: &mut [u32; 16]) {{ arr[0] += x }}
fn with_ref_holder(x: &mut u32, h: &Holder) {{ x += h.buf[0] }}
fn with_ref_pts(x: &mut u32, ps: &[Point; 8]) {{ x += ps[0].x }}
fn with_ref_pts_pt(p: &mut Point, ps: &[Point; 8]) {{ p.x += ps[0].x }}
{extra}
fn main() {{
  {body}
}}
"#
    )
}

#[test]
fn disjoint_same_array_mem_ops_preserve_exch_and_xor_symmetry() {
    for (call, want) in [
        (
            "cant mm(&mut a[0], &mut a[1])",
            [MemOp::Exch, MemOp::Exch, MemOp::Exch, MemOp::Exch],
        ),
        (
            "recant mm(&mut a[i], &mut a[i + 1])",
            [MemOp::Exch, MemOp::Exch, MemOp::Exch, MemOp::Exch],
        ),
        (
            "cant mr(&mut a[i], &a[i ^ 1])",
            [MemOp::Exch, MemOp::Xor, MemOp::Xor, MemOp::Exch],
        ),
        (
            "cant rm(&a[2 * i], &mut a[2 * j + 1])",
            [MemOp::Xor, MemOp::Exch, MemOp::Exch, MemOp::Xor],
        ),
    ] {
        let prog = parse_checked(&harness("", call)).unwrap_or_else(|e| panic!("{call}: {e:#?}"));
        let main = prog.procs.iter().find(|p| p.name.text == "main").unwrap();
        let mut ops = Vec::new();
        collect_mem_ops(&main.body, &mut ops);
        assert_eq!(ops, want, "{call}");
    }
}

#[test]
fn accepts_disjoint_literals_affine_xor_known_bits_multidim_wide_and_records() {
    for call in [
        "cant mm(&mut a[0], &mut a[1])",
        "cant mm4(&mut state[0], &mut state[4], &mut state[8], &mut state[12])",
        "cant mm(&mut a[i], &mut a[i + 1])",
        "cant mm(&mut a[1 + i], &mut a[i + 2])",
        "cant mm(&mut a[i], &mut a[i - 1])",
        "cant mm(&mut a[2 * k], &mut a[2 * k + 1])",
        "cant mm(&mut a[k << 1], &mut a[(k << 1) + 1])",
        "cant mm4(&mut state[c], &mut state[4 + c], &mut state[8 + c], &mut state[12 + c])",
        "cant mm(&mut a[(i & 3) + 0], &mut a[(3 & i) + 4])",
        "cant mm(&mut a[i], &mut a[7 - i])",
        "cant mm(&mut a[2 * i + k], &mut a[2 * j + k + 1])",
        "cant mr(&mut a[i], &a[i + 1])",
        "cant rm(&a[i], &mut a[i + 1])",
        "cant mm_idx(&mut a[i], &mut a[i + 1], &i)",
        "cant mm(&mut a[i], &mut a[i ^ 1])",
        "cant mm(&mut a[i ^ 2], &mut a[3 ^ i])",
        "cant mm(&mut a[(i + 1) ^ 2], &mut a[(1 + i) ^ 3])",
        "cant mm(&mut a[~i], &mut a[i])",
        "cant mm(&mut a[2 * i], &mut a[2 * j + 1])",
        "cant mm(&mut a[4 * i + 1], &mut a[2 * j])",
        "cant mm(&mut a[(i << 1) | 1], &mut a[4 * j + 2])",
        "cant mm(&mut a[i % 4], &mut a[(j % 4) + 4])",
        "cant mm(&mut a[i + i + 1], &mut a[j << 1])",
        "cant mm(&mut mat[r][0], &mut mat[r][1])",
        "cant mm(&mut mat[0][c], &mut mat[1][c])",
        "cant mm(&mut mat[r][c], &mut mat[r + 1][c])",
        "cant mm(&mut cube[i][j][0], &mut cube[i][j][1])",
        "cant mm(&mut cube[0][j][k], &mut cube[1][j][k])",
        "cant mm(&mut holder.buf[i], &mut holder.buf[i + 1])",
        "cant mm(&mut holder.grid[r][0], &mut holder.grid[r][1])",
        "cant mm64(&mut w64[0], &mut w64[1])",
        "cant mm64(&mut w64[i], &mut w64[i + 1])",
        "cant mm64(&mut w64[2 * i], &mut w64[2 * j + 1])",
        "cant mr64(&mut w64[i], &w64[i ^ 1])",
        "cant mmi64(&mut s64[0], &mut s64[1])",
        "cant mmi64(&mut s64[i], &mut s64[i + 1])",
        "cant mm64(&mut mat64[r][0], &mut mat64[r][1])",
        "cant swap_pt(&mut pts[0], &mut pts[1])",
        "cant swap_pt(&mut pts[i], &mut pts[i + 1])",
        "cant mm(&mut pts[0].x, &mut pts[1].x)",
        "cant mm(&mut pts[0].x, &mut pts[0].y)",
        "cant mix_field_pt(&mut pts[0].x, &mut pts[1])",
        "cant mix_wide_pt(&mut pts[0].wide, &mut pts[1])",
        "cant read_field_pt(&mut pts[1], &pts[0].x)",
        "cant swap_pt(&mut segs[0].a, &mut segs[1].a)",
        "cant mm(&mut pairs[0].0, &mut pairs[1].0)",
        "cant mm64(&mut pairs[i].1, &mut pairs[i + 1].1)",
        "cant pts[0].mix(&pts[1])",
        "cant pts[i].mix(&pts[i ^ 1])",
        "cant segs[0].a.mix(&segs[1].a)",
        "cant sec_mm(&mut sec_arr[2 * i], &mut sec_arr[2 * j + 1])",
    ] {
        accepts(&harness("", call));
        accepts(&harness("", &call.replace("cant ", "recant ")));
    }
    accepts(&harness(
        r#"fn via_params(arr: &mut [u32; 16], grid: &mut [[u32; 4]; 3], ps: &mut [Point; 8], idx: &u32) {
  cant mm(&mut arr[idx], &mut arr[idx + 1])
  cant mm(&mut grid[idx][0], &mut grid[idx][1])
  cant swap_pt(&mut ps[idx], &mut ps[idx ^ 1])
  cant ps[idx].mix(&ps[idx + 1])
}"#,
        r#"cant via_params(&mut a, &mut mat, &mut pts, &i)
  recant via_params(&mut a, &mut mat, &mut pts, &i)
  local larr: [u32; 8] {
    cant mm(&mut larr[i], &mut larr[i + 1])
    recant mm(&mut larr[i], &mut larr[i + 1])
  } delocal larr
  local lpts: [Point; 4] {
    cant swap_pt(&mut lpts[0], &mut lpts[1])
    cant mix_field_pt(&mut lpts[0].x, &mut lpts[1])
    cant lpts[0].mix(&lpts[1])
  } delocal lpts
  with {
    cant mm(&mut a[0], &mut a[1])
  } do {
    out += a[0] + a[1]
  }"#,
    ));
}

#[test]
fn refuses_aliasing_unprovable_wrap_whole_record_and_nested_index_pairs() {
    for call in [
        "cant mm(&mut a[0], &mut a[0])",
        "cant mm(&mut a[i], &mut a[i])",
        "cant mm(&mut a[i], &mut a[i + 0])",
        "cant mm(&mut a[i], &mut a[i ^ 0])",
        "cant mm(&mut a[i], &mut a[j])",
        "cant mm(&mut a[i], &mut a[i + j])",
        "cant mm(&mut a[2 * i], &mut a[2 * j])",
        "cant mm(&mut a[2 * i], &mut a[2 * i + 0])",
        "cant mm(&mut a[0 * i + 1], &mut a[1])",
        "cant mm(&mut a[i << 32], &mut a[0])",
        "cant mm(&mut a[(i << 31) * 2], &mut a[0])",
        "cant mm(&mut a[i], &mut a[0 - i])",
        "cant mm(&mut a[i], &mut a[6 - i])",
        "cant mm(&mut a[2 * i], &mut a[3 * j + 1])",
        "cant mm(&mut a[i ^ i], &mut a[0])",
        "cant mm(&mut mat[r][c], &mut mat[c][r])",
        "cant mm(&mut mat[r][c], &mut mat[0][0])",
        "cant mm(&mut mat[0][4], &mut mat[1][0])",
        "cant with_mut_arr(&mut a[0], &mut a)",
        "cant with_ref_arr(&mut a[0], &a)",
        "cant ref_with_mut_arr(&a[0], &mut a)",
        "cant with_ref_holder(&mut holder.buf[0], &holder)",
        "cant with_ref_pts(&mut pts[0].x, &pts)",
        "cant with_ref_pts_pt(&mut pts[0], &pts)",
        "cant swap_pt(&mut pts[0], &mut pts[0])",
        "cant mix_field_pt(&mut pts[0].x, &mut pts[0])",
        "cant read_field_pt(&mut pts[0], &pts[0].x)",
        "cant mix_wide_pt(&mut pts[0].wide, &mut pts[0])",
        "cant pts[0].mix(&pts[0])",
        "cant pts[i].mix(&pts[j])",
        "cant mm3(&mut a[0], &mut a[1], &mut a[0])",
        "cant mm(&mut a[i], &mut i)",
        "cant mm_mut_idx(&mut a[i], &mut a[i + 1], &mut i)",
        "cant mm(&mut a[b[i]], &mut a[b[i]])",
        "cant mm(&mut a[b[i]], &mut a[b[i] + 1])",
        "cant mm(&mut a[2 * a[i]], &mut a[2 * a[j] + 1])",
        "cant mm64(&mut w64[0], &mut w64[0])",
        "cant mm64(&mut w64[i], &mut w64[j])",
        "cant mr64(&mut w64[i], &w64[i])",
    ] {
        refuses(&harness("", call), Code::BorrowConflict);
        refuses(
            &harness("", &call.replace("cant ", "recant ")),
            Code::BorrowConflict,
        );
    }
    for local_call in [
        "cant swap_pt(&mut lpts[0], &mut lpts[0])",
        "cant mix_field_pt(&mut lpts[0].x, &mut lpts[0])",
    ] {
        refuses(
            &harness(
                "",
                &format!("local lpts: [Point; 4] {{ {local_call} }} delocal lpts"),
            ),
            Code::BorrowConflict,
        );
    }
}

#[test]
fn prover_corpus_is_sound_symmetric_and_irreflexive_through_syntax_check() {
    type EvalFn = fn(u32, u32) -> Option<u32>;
    let corpus: &[(&str, EvalFn)] = &[
        ("0", |_, _| Some(0)),
        ("1", |_, _| Some(1)),
        ("i", |i, _| Some(i)),
        ("j", |_, j| Some(j)),
        ("i + 1", |i, _| Some(i.wrapping_add(1))),
        ("1 + i", |i, _| Some(1u32.wrapping_add(i))),
        ("i - 1", |i, _| Some(i.wrapping_sub(1))),
        ("0 - i", |i, _| Some(0u32.wrapping_sub(i))),
        ("1 - i", |i, _| Some(1u32.wrapping_sub(i))),
        ("6 - i", |i, _| Some(6u32.wrapping_sub(i))),
        ("2 * i", |i, _| Some(2u32.wrapping_mul(i))),
        ("2 * j + 1", |_, j| {
            Some(2u32.wrapping_mul(j).wrapping_add(1))
        }),
        ("(i << 1) | 1", |i, _| Some((i << 1) | 1)),
        ("4 * j + 2", |_, j| {
            Some(4u32.wrapping_mul(j).wrapping_add(2))
        }),
        ("i ^ 1", |i, _| Some(i ^ 1)),
        ("i ^ 0", |i, _| Some(i)),
        ("i ^ i", |_, _| Some(0)),
        ("~i", |i, _| Some(!i)),
        ("(i & 3) + 4", |i, _| Some((i & 3).wrapping_add(4))),
        ("j & 3", |_, j| Some(j & 3)),
        ("i << 32", |_, _| Some(0)),
        ("(i << 31) * 2", |_, _| Some(0)),
        ("0 * i + 1", |_, _| Some(1)),
        ("i % 4", |i, _| Some(i % 4)),
        ("(j % 4) + 4", |_, j| Some((j % 4).wrapping_add(4))),
        ("i + i + 1", |i, _| Some(i.wrapping_add(i).wrapping_add(1))),
    ];
    let samples: [u32; 12] = [
        0,
        1,
        2,
        3,
        4,
        5,
        6,
        7,
        0x7fff_ffff,
        0x8000_0000,
        0xffff_fffe,
        0xffff_ffff,
    ];
    let check_pair = |a: &str, b: &str| {
        let src = format!(
            "edition \"2027\"\na: [u32; 16]\ni: u32\nj: u32\nfn mm(x: &mut u32, y: &mut u32) {{ x += y }}\nfn main() {{ cant mm(&mut a[{a}], &mut a[{b}]) }}\n"
        );
        parse_checked(&src).is_ok()
    };
    for (ai, &(sa, fa)) in corpus.iter().enumerate() {
        assert!(!check_pair(sa, sa), "reflexive pass for `{sa}`");
        for &(sb, fb) in &corpus[ai + 1..] {
            let ab = check_pair(sa, sb);
            let ba = check_pair(sb, sa);
            assert_eq!(ab, ba, "asymmetry for `{sa}` vs `{sb}`");
            if ab {
                for &iv in &samples {
                    for &jv in &samples {
                        if let (Some(va), Some(vb)) = (fa(iv, jv), fb(iv, jv)) {
                            assert_ne!(va, vb, "unsound disjoint: `{sa}` == `{sb}` at ({iv},{jv})");
                        }
                    }
                }
            }
        }
    }
}
