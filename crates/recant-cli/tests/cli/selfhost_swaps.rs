use crate::cgen::{padded, width};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, refused_at};
use crate::support::{Temp, csv, recant};
use recant_ast::runs::Outcome;
use recant_cli::exit::Exit;

const TYPES: [&str; 9] = ["bool", "i8", "u8", "i16", "u16", "i32", "u32", "i64", "u64"];

fn mir_vars(path: &std::path::Path) -> Vec<String> {
    let out = recant(&["mir".as_ref(), path.as_os_str()]);
    assert_eq!(out.code, Exit::Ok, "{}", out.err);
    out.out
        .lines()
        .find_map(|l| l.strip_prefix("vars"))
        .map(|s| s.split_whitespace().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn rc_nvars(c_part: &str) -> usize {
    let line = c_part
        .lines()
        .find_map(|l| l.strip_prefix("#define RC_NVARS "))
        .expect("RC_NVARS");
    line.trim_matches(|ch: char| !ch.is_ascii_digit())
        .parse()
        .expect("RC_NVARS int")
}

fn check_case(src: &str, stores: &[Vec<u32>]) {
    let f = Temp::with("swap.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Ok, "{src}\n{}", chk.err);
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    let vars = mir_vars(f.path());
    assert_eq!(rc_nvars(&part), vars.len(), "{src}\nvars={vars:?}");
    let n = native(&part);
    let w = width(&part);
    for ws in stores {
        let mut s = ws.clone();
        s.resize(w, 0);
        let c = csv(&s);
        let r = recant(&[
            "run".as_ref(),
            f.path().as_os_str(),
            "--fuel".as_ref(),
            "4096".as_ref(),
            "--budget".as_ref(),
            "4096".as_ref(),
            "--store".as_ref(),
            c.as_ref(),
        ]);
        let want_line = r.out.trim_end().to_owned();
        let (code, got_line) = exec(n.bin.path(), &["--store", &c]);
        let want_ok = r.code == Exit::Ok && want_line.starts_with('[');
        if want_ok {
            let parsed: Vec<u32> = want_line
                .trim_matches(|ch| ch == '[' || ch == ']')
                .split(',')
                .filter(|x| !x.trim().is_empty())
                .map(|x| x.trim().parse().expect("u32"))
                .collect();
            let want = padded(&Outcome::Ok(parsed.clone()), w).to_string();
            assert_eq!((code, got_line), (Some(0), want), "{src}\nstore={c}");
            let back_csv = csv(&parsed);
            let want_back = padded(&Outcome::Ok(s), w).to_string();
            assert_eq!(
                exec(n.bin.path(), &["--backward", "--store", &back_csv]),
                (Some(0), want_back),
                "{src}\nback_store={back_csv}"
            );
        } else {
            assert_eq!((code, got_line), (Some(3), want_line), "{src}\nstore={c}");
        }
    }
}

fn check_refused_exact(src: &str) {
    let want_off = first_diagnostic(src);
    let got_off = refused_at(src);
    assert!(want_off.is_some(), "{src}");
    assert_eq!(got_off, want_off, "{src}");
}

fn check_refused_both(src: &str) {
    let f = Temp::with("refuse_both.rc", src);
    let chk = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(chk.code, Exit::Diagnostics, "{src}");
    assert_eq!(emitted(f.path()), None, "{src}");
}

#[test]
fn stage1_matches_recant_run_on_all_scalar_types_and_indexed_swap_shapes() {
    for ty in TYPES {
        let hi = if ty == "bool" { 1 } else { 7 };
        let hi2 = if ty == "bool" { 0 } else { 9 };
        let wide = matches!(ty, "i64" | "u64");
        let w = if wide { 2 } else { 1 };
        let mut s_diff = vec![0u32; 4 + if wide { 2 } else { 1 } + 2 + 4 * w];
        s_diff[0] = 0;
        s_diff[1] = 2;
        s_diff[2] = hi2;
        let mem = 4 + if wide { 2 } else { 1 } + 2;
        s_diff[mem] = hi;
        if wide {
            s_diff[mem + 1] = 3;
            s_diff[mem + 2 * w] = 5;
            s_diff[mem + 2 * w + 1] = 4;
        } else {
            s_diff[mem + 2 * w] = hi2;
        }
        let mut s_same = s_diff.clone();
        s_same[1] = 0;
        let mut s_oob = s_diff.clone();
        s_oob[1] = 4;
        let src_same = format!(
            "edition \"2027\"\na: [{ty}; 4]\ni: u32\nj: u32\nx: {ty}\nfn main() {{\n  a[i] <=> a[j]\n}}\n"
        );
        check_case(&src_same, &[s_diff.clone(), s_same, s_oob]);

        let src_cross = format!(
            "edition \"2027\"\na: [{ty}; 3]\nb: [{ty}; 3]\ni: u32\nj: u32\nx: {ty}\nfn main() {{\n  a[i] <=> b[j]\n}}\n"
        );
        let mem_c = 2 + if wide { 2 } else { 1 } + if wide { 2 } else { 1 };
        let mut sc = vec![0u32; mem_c + 6 * w];
        sc[0] = 1;
        sc[1] = 2;
        sc[mem_c + w] = hi;
        sc[mem_c + 5 * w] = hi2;
        let mut sc_oob = sc.clone();
        sc_oob[1] = 3;
        check_case(&src_cross, &[sc, sc_oob]);

        let src_lx = format!(
            "edition \"2027\"\na: [{ty}; 3]\ni: u32\nx: {ty}\nfn main() {{\n  a[i] <=> x\n}}\n"
        );
        let mem_x = 1 + if wide { 2 } else { 1 };
        let mut sx = vec![0u32; mem_x + 3 * w];
        sx[0] = 2;
        sx[1] = hi2;
        sx[mem_x + 2 * w] = hi;
        if wide {
            sx[2] = 6;
            sx[mem_x + 2 * w + 1] = 8;
        }
        let mut sx_oob = sx.clone();
        sx_oob[0] = 3;
        check_case(&src_lx, &[sx.clone(), sx_oob.clone()]);

        let src_rx = format!(
            "edition \"2027\"\na: [{ty}; 3]\ni: u32\nx: {ty}\nfn main() {{\n  x <=> a[i]\n}}\n"
        );
        check_case(&src_rx, &[sx, sx_oob]);
    }
}

#[test]
fn stage1_matches_bounds_before_skip_and_temp_zero_checks() {
    let same = "edition \"2027\"\na: [u32; 4]\ni: u32\nj: u32\nfn main() {\n  a[i] <=> a[j]\n}\n";
    check_case(
        same,
        &[
            vec![1, 1, 9, 10, 20, 30, 40],
            vec![0, 2, 9, 10, 20, 30, 40],
            vec![4, 4, 0, 10, 20, 30, 40],
            vec![0, 4, 0, 10, 20, 30, 40],
            vec![4, 0, 0, 10, 20, 30, 40],
        ],
    );
    let oob_const = "edition \"2027\"\na: [u32; 4]\nfn main() {\n  a[99] <=> a[99]\n}\n";
    check_case(oob_const, &[vec![0, 1, 2, 3, 4]]);
    let cross = "edition \"2027\"\na: [u32; 3]\nb: [u32; 3]\ni: u32\nj: u32\nfn main() {\n  a[i] <=> b[j]\n}\n";
    check_case(cross, &[vec![0, 1, 7, 1, 2, 3, 4, 5, 6]]);
    let wide = "edition \"2027\"\na: [u64; 3]\ni: u32\nj: u32\nfn main() {\n  a[i] <=> a[j]\n}\n";
    check_case(
        wide,
        &[
            vec![1, 1, 9, 8, 1, 2, 3, 4, 5, 6],
            vec![0, 2, 9, 0, 1, 2, 3, 4, 5, 6],
            vec![0, 2, 0, 8, 1, 2, 3, 4, 5, 6],
            vec![3, 3, 0, 0, 1, 2, 3, 4, 5, 6],
        ],
    );
}

#[test]
fn stage1_handles_records_params_and_control_flow_with_indexed_swaps() {
    let rec = "edition \"2027\"
struct Inner { d: [u32; 4], x: u32 }
struct Outer { inner: Inner, w: [u64; 2], y: u64 }
v1: Outer
v2: Outer
i: u32
j: u32
fn main() {
  v1.inner.d[i] <=> v1.inner.d[j]
  v1.inner.d[i] <=> v1.inner.x
  v1.inner.x <=> v2.inner.d[j]
  v1.w[i] <=> v2.w[j]
  v1.w[j] <=> v1.y
}
";
    let mut s = vec![0u32; 22];
    s[0] = 0;
    s[1] = 1;
    s[2] = 11;
    s[4] = 22;
    s[5] = 33;
    s[6] = 44;
    s[9] = 100;
    s[10] = 101;
    s[13] = 200;
    s[15] = 300;
    s[17] = 400;
    check_case(rec, &[s]);

    let params = "edition \"2027\"
struct S { d: [u32; 4], x: u32, w: [i64; 2], y: i64 }
a: [u32; 4]
b: [u32; 4]
s: S
k: u32
i: u32
j: u32
fn sw_arr(p: &mut [u32; 4], q: &mut [u32; 4], r: &mut u32) {
  p[i] <=> p[j]
  p[i] <=> q[j]
  p[j] <=> r
}
fn sw_rec(p: &mut S) {
  p.d[i] <=> p.d[j]
  p.d[j] <=> p.x
  p.w[i] <=> p.w[j]
  p.w[i] <=> p.y
}
fn main() {
  cant sw_arr(&mut a, &mut b, &mut k)
  cant sw_rec(&mut s)
}
";
    let mut sp = vec![0u32; 26];
    sp[0] = 1;
    sp[1] = 2;
    sp[2] = 3;
    sp[3] = 4;
    sp[4] = 5;
    sp[5] = 0;
    sp[6] = 1;
    for (idx, slot) in sp.iter_mut().enumerate().skip(10) {
        *slot = (idx as u32) * 3;
    }
    check_case(params, &[sp]);

    let ctl = "edition \"2027\"
a: [u32; 4]
i: u32
f: u32
t: u32
fn main() {
  a[i] <=> a[i + 1]
  for k in 0..4 {
    a[k] <=> a[3 - k]
  }
  if f != 0 {
    a[0] <=> a[2]
  } fi f != 0
  with {
    t ^= f
  } do {
    a[1] <=> a[3]
  }
}
";
    check_case(
        ctl,
        &[
            vec![1, 1, 0, 0, 0, 0, 0, 0, 10, 20, 30, 40],
            vec![0, 0, 0, 0, 0, 0, 0, 0, 5, 6, 7, 8],
        ],
    );

    let folded_indices = "edition \"2027\"
const fn idx() -> u32 { 1 }
struct S { d: [u32; 4] }
g: [u32; 3]
v: S
a: [u32; 4]
b: u8
x: u32
fn main() {
  x <=> a[len(g) - 1]
  x <=> a[idx()]
  x <=> a[b as u32]
  a[len(g) - 1] <=> a[0]
  a[len(v.d) - 1] <=> a[0]
  a[idx()] <=> a[0]
  a[b as u32] <=> a[0]
}
";
    let mut sf = vec![0u32; 17];
    sf[0] = 2;
    sf[1] = 99;
    sf[13] = 10;
    sf[14] = 20;
    sf[15] = 30;
    sf[16] = 40;
    check_case(folded_indices, &[sf]);

    let seq_u32 = "edition \"2027\"
a: [u32; 4]
x: u32
fn main() {
  a[0] <=> x
  a[1] <=> a[2]
}
";
    check_case(seq_u32, &[vec![7, 0, 1, 2, 3, 4]]);

    let seq_u32_two = "edition \"2027\"
a: [u32; 4]
x: u32
fn main() {
  a[0] <=> x
  a[1] <=> x
}
";
    check_case(seq_u32_two, &[vec![7, 1, 2, 3, 4]]);

    let seq_u64 = "edition \"2027\"
a: [u64; 4]
x: u64
fn main() {
  a[0] <=> x
  a[1] <=> a[2]
}
";
    check_case(seq_u64, &[vec![7, 8, 0, 0, 1, 2, 3, 4, 5, 6, 9, 10]]);

    let seq_u64_two = "edition \"2027\"
a: [u64; 4]
x: u64
fn main() {
  a[0] <=> x
  a[1] <=> x
}
";
    check_case(seq_u64_two, &[vec![7, 8, 1, 2, 3, 4, 5, 6, 9, 10]]);
}

#[test]
fn stage1_matches_budget_and_refusal_parity_for_indexed_swaps() {
    for src in [
        "edition \"2027\"\na: [u32; 4]\nx: u32\n#[budget(data <= 0, memory <= 1, control <= 3)]\nfn main() {\n  a[0] <=> x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\n#[budget(data <= 0, memory <= 1, control <= 3)]\nfn main() {\n  x <=> a[0]\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\ni: u32\n#[budget(data <= 0, memory <= 1, control <= 7)]\nfn main() {\n  a[i] <=> x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\ni: u32\n#[budget(data <= 0, memory <= 1, control <= 7)]\nfn main() {\n  x <=> a[i]\n}\n",
    ] {
        check_case(src, &[vec![0; 7]]);
    }
    for src in [
        "edition \"2027\"\na: [u32; 4]\nx: u32\n#[budget(data <= 0, memory <= 1, control <= 2)]\nfn main() {\n  a[0] <=> x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\n#[budget(data <= 0, memory <= 0, control <= 10)]\nfn main() {\n  a[0] <=> x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\ni: u32\n#[budget(data <= 0, memory <= 1, control <= 6)]\nfn main() {\n  a[i] <=> x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\ni: u32\n#[budget(data <= 0, memory <= 1, control <= 6)]\nfn main() {\n  x <=> a[i]\n}\n",
    ] {
        check_refused_both(src);
    }

    for src in [
        "edition \"2027\"\na: [u32; 4]\nx: u32\nfn main() {\n  a[x] <=> x\n}\n",
        "edition \"2027\"\nstruct S { d: [u32; 4], x: u32 }\nv: S\nfn main() {\n  v.d[v.x] <=> v.x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\nfn main() {\n  a[x as u32] <=> x\n}\n",
        "edition \"2027\"\na: [u64; 4]\nx: u64\nfn main() {\n  a[x as u32] <=> x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\nfn main() {\n  a[x + 1] <=> x\n}\n",
        "edition \"2027\"\nstruct S { d: [u32; 4], x: u32 }\nv: S\nfn main() {\n  v.d[v.x & 3] <=> v.x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\nfn main() {\n  x <=> a[x]\n}\n",
        "edition \"2027\"\nstruct S { d: [u32; 4], x: u32 }\nv: S\nfn main() {\n  v.x <=> v.d[v.x]\n}\n",
    ] {
        check_refused_exact(src);
    }

    for src in [
        "edition \"2027\"\na: [u8; 4]\nb: [u32; 4]\nfn main() {\n  a[0] <=> b[0]\n}\n",
        "edition \"2027\"\na: [u32; 4]\nb: [i32; 4]\nfn main() {\n  a[0] <=> b[0]\n}\n",
        "edition \"2027\"\na: [u64; 4]\nb: [i64; 4]\nfn main() {\n  a[0] <=> b[0]\n}\n",
        "edition \"2027\"\na: [bool; 4]\nx: u32\nfn main() {\n  a[0] <=> x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nfn sw(s: &mut [u32]) {\n  s[0] <=> s[1]\n}\nfn main() {\n  cant sw(&mut a[0..2])\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\nfn sw(s: &mut [u32], y: &mut u32) {\n  s[0] <=> y\n}\nfn main() {\n  cant sw(&mut a[0..2], &mut x)\n}\n",
        "edition \"2027\"\nconst C: [u32; 4] = [1, 2, 3, 4]\nfn main() {\n  C[0] <=> C[1]\n}\n",
        "edition \"2027\"\nconst C: [u32; 4] = [1, 2, 3, 4]\nx: u32\nfn main() {\n  C[0] <=> x\n}\n",
        "edition \"2027\"\nm: [[u32; 2]; 2]\nfn main() {\n  m[0][1] <=> m[1][0]\n}\n",
        "x\narray a[4]\nprocedure main\n  a[0] <=> a[1]\n",
        "x\narray a[4]\nprocedure main\n  a[0] <=> x\n",
        "edition \"2027\"\na: [u32; 4]\ni: u32\nj: u32\nfn main() {\n  park i\n  a[i] <=> a[j]\n  wake i\n}\n",
        "edition \"2027\"\na: [u32; 4]\ni: u32\nx: u32\nfn main() {\n  park x\n  a[i] <=> x\n  wake x\n}\n",
        "edition \"2027\"\na: [u32; 4]\nx: u32\nt: u32\nfn main() {\n  with {\n    t ^= x\n  } do {\n    a[0] <=> x\n  }\n}\n",
        "edition \"2027\"\na: [u32; 4]\nfn main() {\n  local x: u32 = 0 {\n    a[x] <=> x\n  } delocal x = 0\n}\n",
    ] {
        check_refused_both(src);
    }

    for src in [
        "edition \"2027\"\nstruct P { x: u32 }\np: P\nq: P\nfn main() {\n  p <=> q\n}\n",
        "edition \"2027\"\nstruct P { x: u32 }\ncells: [P; 2]\nfn main() {\n  cells[0] <=> cells[1]\n}\n",
        "edition \"2027\"\na: [u32; 4]\nb: [u32; 4]\n#[budget(data <= 0, memory <= 3, control <= 23)]\nfn main() {\n  a[0] <=> a[1]\n}\n",
        "edition \"2027\"\na: [u32; 4]\nb: [u32; 4]\n#[budget(data <= 0, memory <= 3, control <= 21)]\nfn main() {\n  a[0] <=> b[1]\n}\n",
        "edition \"2027\"\na: [u32; 4]\nb: [u32; 4]\nfn main() {\n  a[b[0]] <=> a[1]\n}\n",
        "edition \"2027\"\na: [u32; 4]\nb: [u32; 4]\nfn main() {\n  a[b[0] as u32] <=> a[1]\n}\n",
        "edition \"2027\"\na: [u32; 4]\nb: [u32; 4]\nx: u32\nfn main() {\n  x <=> a[b[0]]\n}\n",
    ] {
        let f = Temp::with("fail_closed.rc", src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src}"
        );
        assert_eq!(emitted(f.path()), None, "{src}");
    }
}
