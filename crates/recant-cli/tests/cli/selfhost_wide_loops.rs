use crate::selfhost::{Main, run, stage1};
use crate::selfhost_cgen::refuse_all;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::refused_at;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\nn: u32\nk: u32\nx: u32\ny: u32\nj: i32\na: u64\nb: u64\nq: u64\ns: i64\nt: i64\nw: [u32; 4]\n";

const L: &str = "a0 a1 b0 b1 q r\nu64 w\narray z[2]\n";

const WORDS: [u32; 12] = [
    0, 1, 2, 3, 5, 7, 9, 4294967295, 4294967294, 2147483648, 2147483647, 12345,
];

fn e(body: &str) -> String {
    format!("{E}fn main() {{\n  {body}\n}}\n")
}

fn ef(fns: &str, body: &str) -> String {
    format!("{E}{fns}\nfn main() {{\n  {body}\n}}\n")
}

fn l(body: &str) -> String {
    format!("{L}\nprocedure main\n  {body}\n")
}

fn rust(path: &str, args: &[&str]) -> Option<(bool, String)> {
    let mut all = vec!["run", path];
    all.extend(args);
    all.extend(["--fuel", "1000000", "--budget", "1000000"]);
    let r = recant(&all);
    let out = r.out.trim_end().to_owned();
    (!out.contains("SFuel")).then_some((r.code == Exit::Ok, out))
}

fn runs_match(src: &str) -> usize {
    let f = Temp::with("wide-loops.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refuses {src}"));
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    let vars = recant(&["mir", path]).out;
    let width = vars.lines().next().expect("vars").split(' ').count() - 1;
    let mut compared = 0;
    for seed in 0..24 {
        let word = |i: usize| WORDS[(i * 5 + seed * 3 + i * seed) % WORDS.len()];
        let store: Vec<String> = (0..width).map(|i| word(i).to_string()).collect();
        let store = store.join(",");
        let args = ["--store", store.as_str()];
        let Some(want) = rust(path, &args) else {
            continue;
        };
        let (code, out) = exec(n.bin.path(), &args);
        assert_eq!((code == Some(0), out.clone()), want, "{src}\n{args:?}");
        compared += 1;
        if code == Some(0) {
            let end = out.replace(['[', ']', ' '], "");
            let back = ["--backward", "--store", end.as_str()];
            let want = rust(path, &back).expect("a backward run within fuel");
            let (code, got) = exec(n.bin.path(), &back);
            assert_eq!((code == Some(0), got), want, "{src}\n{end}");
            compared += 1;
        }
    }
    compared
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_runtime_for_errors_where_check_does() {
    refuse_all(&[
        e("for i in @0..n {\n    n += 1\n  }"),
        e("for i in @0..=n {\n    x += i;\n    n <=> y\n  }"),
        e("for i in 0..n {\n    @i += 1\n  }"),
        ef(
            "fn g() {\n  n += 1\n}",
            "for i in @(k & 3)..n {\n    cant g()\n  }",
        ),
        ef(
            "fn p(v: &mut u32) {\n  v += 1\n}",
            "for i in @0..n {\n    cant p(&mut n)\n  }",
        ),
        ef(
            "fn p(v: &mut u32) {\n  v += 1\n}",
            "for i in 0..n {\n    cant p(&mut @i)\n  }",
        ),
        ef(
            "fn f(c: &u32) {\n  for i in @c..=k {\n    c += 1\n  }\n}",
            "cant f(&n)",
        ),
        e("for i in 0..@j {\n    x += i\n  }"),
        e("for i in 0..@a {\n    x += i\n  }"),
        e("for i in @-1..n {\n    x += i\n  }"),
        e("for i in 0..@0x100000000 {\n    x += n\n  }"),
        e("for i in 0..@(n < k) {\n    x += i\n  }"),
        e("for r in 0..4 {\n    for c in @(r + 1)..n {\n      x += c\n    }\n  }"),
        e("for @x in 0..n {\n    y += x\n  }"),
        e("for i in 0..n {\n    x += i\n  }\n  n += @i"),
        "n x\nprocedure main\n  for i = 0 to @n do\n    skip\n  rof\n".to_string(),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_budget_procedures_with_runtime_loops() {
    for budget in ["control <= 64", "data <= 64"] {
        let src = ef(
            &format!(
                "#[budget({budget})]\nfn f(c: &u32) {{\n  for i in 0..c {{\n    x += i\n  }}\n}}"
            ),
            "cant f(&n)",
        );
        assert!(refused_at(&src).is_some(), "{src}");
    }
    let erased_ok = ef(
        "#[budget(erased_bits <= 0)]\nfn f(c: &u32) {\n  for i in 0..c {\n    x += i\n  }\n}",
        "cant f(&n)",
    );
    let f_ok = Temp::with("budget_ok.rc", &erased_ok);
    assert_eq!(
        recant(&["check".as_ref(), f_ok.path().as_os_str()]).code,
        Exit::Ok,
        "{erased_ok}"
    );
    assert!(emitted(f_ok.path()).is_some(), "{erased_ok}");
    let src = ef(
        "#[budget(control <= 64)]\nfn f(c: &u32) {\n  for i in (c + 2)..(n + 1) {\n    x += i\n  }\n}",
        "cant f(&k)",
    );
    let f = Temp::with("budget.rc", &src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Diagnostics, "{src}");
    assert!(refused_at(&src).is_some(), "{src}");
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_wide_division_and_cast_errors_where_check_does() {
    refuse_all(&[
        e("q ^= @a /$ b"),
        e("s ^= @t / s"),
        e("q ^= @a *^$ b"),
        e("s ^= @t *^ s"),
        e("q ^= @a % k"),
        e("q ^= @a *^ x"),
        e("x ^= @a / b"),
        e("q ^= @q / b"),
        e("a += (@a as i64) as u64"),
        e("@k ^= x as u8"),
        e("@j ^= a as u32"),
        e("x ^= @y as u64"),
        "u64 a\nu64 b\nu64 q\nprocedure main\n  q ^= @a / b\n".to_string(),
        "u64 a\nu64 b\nu64 q\nprocedure main\n  q ^= a @*^ b\n".to_string(),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_lane_errors_where_check_does() {
    refuse_all(&[
        l("q ^= udiv64.@mid(a0, a1, b0, b1)"),
        l("q ^= udiv64.lo(a0, a1, b0@)"),
        l("q ^= udiv64@(a0, a1, b0, b1)"),
        l("q ^= udiv64.lo(a0, a1, @w, b1)"),
        l("q ^= urem64.hi(a0, a1, b0, b1@, a0)"),
        l("q ^= udiv64.lo(@q, a1, b0, b1)"),
        l("q ^= udiv64.lo(@z[0], a1, b0, b1)"),
        "@udiv64 q\nprocedure main\n  q += udiv64\n".to_string(),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_runtime_for_loops_and_matches_runs_forward_and_backward() {
    let programs = [
        e("for i in 0..(n & 7) {\n    x += i;\n    w[i & 3] += i * 3\n  }"),
        e("for i in (k & 3)..=(n & 7) {\n    x ^= i + k;\n    y += x\n  }"),
        e("for r in 0..(n & 3) {\n    for c in (r + 1)..(k & 7) {\n      x += c * r\n    }\n  }"),
        e("for i in n..(n + 3) {\n    x += i\n  }"),
        e("for i in (n | 4294967292)..=(k | 4294967293) {\n    y += i\n  }"),
        e("for i in (n & 7)..2 {\n    y += i\n  }"),
        ef(
            "fn f(c: &u32) {\n  for i in 0..(c & 7) {\n    x += i ^ c\n  }\n}",
            "cant f(&n);\n  recant f(&k);\n  uncall f(&n)",
        ),
        ef(
            "fn rd(v: &u32) {\n  y += v\n}\nfn bump(v: &mut u32) {\n  v += 1\n}",
            "for i in 0..(n & 7) {\n    cant rd(&k);\n    cant bump(&mut x)\n  }",
        ),
        e(
            "for i in 0..(n & 7) {\n    q += (i as u64) *^ b;\n    s += (a as i64) >>$ (i & 31)\n  }",
        ),
    ];
    let compared: usize = programs.iter().map(|p| runs_match(p)).sum();
    assert!(compared >= 250, "only {compared} runs compared");
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_wide_division_casts_and_lanes_and_matches_runs_forward_and_backward() {
    let programs = [
        e("q ^= a / b;\n  q += a % (b | 1);\n  a ^= b *^ q"),
        e("s ^= t /$ (t | 1);\n  s += t %$ 7;\n  t ^= s *^$ -1"),
        e("q ^= a *^ 0xFFFFFFFFFFFFFFFF;\n  s ^= t *^$ t"),
        e("x ^= a as u32;\n  y ^= (a >> 32) as u32;\n  s ^= (b as i64) >>$ 63;\n  q += k as u64"),
        e("x += ((a *^ b) >> 32) as u32;\n  t -= (a as i64) /$ 3"),
        l("q ^= udiv64.lo(a0, a1, b0, b1);\n  r ^= udiv64.hi(a0, a1, b0, b1)"),
        l("q ^= urem64.lo(a0 + 1, a1, b0, b1 ^ 1) + sdiv64.hi(a0, a1, b0, b1)"),
        l(
            "q ^= srem64.lo(a0, a1, b0 | 1, b1);\n  r += umulhi64.hi(a0, a1, b0, b1) ^ smulhi64.lo(b0, b1, a0, a1)",
        ),
        l(
            "if udiv64.lo(a0, a1, b0 | 1, b1) == 0 then\n    q += 1\n  else\n    r += 1\n  fi udiv64.lo(a0, a1, b0 | 1, b1) == 0",
        ),
        format!(
            "{L}\nprocedure p(v)\n  v ^= smulhi64.hi(a0, a1, b0, b1)\nprocedure main\n  call p(q);\n  uncall p(r)\n"
        ),
    ];
    let compared: usize = programs.iter().map(|p| runs_match(p)).sum();
    assert!(compared >= 250, "only {compared} runs compared");
}

fn c_nvars(c: &str) -> usize {
    let line = c
        .lines()
        .find(|l| l.starts_with("#define RC_NVARS "))
        .expect("RC_NVARS");
    line.strip_prefix("#define RC_NVARS ((size_t)")
        .expect("RC_NVARS format")
        .strip_suffix(')')
        .expect("RC_NVARS end")
        .parse()
        .expect("nvars usize")
}

fn refuse_both(src: &str) {
    let f = Temp::with("wide-bool-bad.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Diagnostics, "{src}: {checked:?}");
    let out = run(stage1(Main::Emit), f.path());
    assert_ne!(out.status.code(), Some(0), "stage 1 accepted:\n{src}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.starts_with("refused "),
        "missing refused line:\n{src}\nstdout={stdout:?}"
    );
}

fn mrec_matches(src: &str, want_nvars: Option<usize>) -> usize {
    let f = Temp::with("wide-mrec.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let path = f.path().to_str().expect("path");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{src}: {}", mir.err);
    let vars = mir.out.lines().next().expect("vars");
    assert!(
        vars.split_whitespace().any(|v| v == "_frame_sp"),
        "expected _frame_sp in {vars}\n{src}"
    );
    let width = vars.split_whitespace().count() - 1;
    if let Some(want) = want_nvars {
        assert_eq!(width, want, "mir vars mismatch ({vars}):\n{src}");
    }
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refuses:\n{src}"));
    assert_eq!(c_nvars(&part), width, "RC_NVARS mismatch ({vars}):\n{src}");
    let n = native(&part);
    let mut compared = 0;
    let zero_store = vec!["0"; width].join(",");
    let seeds: Vec<String> = std::iter::once(zero_store)
        .chain((0..8).map(|seed| {
            (0..width)
                .map(|i| WORDS[(i * 5 + seed * 3 + i * seed) % WORDS.len()].to_string())
                .collect::<Vec<_>>()
                .join(",")
        }))
        .collect();
    for store in seeds {
        let args = ["--store", store.as_str()];
        let Some(want) = rust(path, &args) else {
            continue;
        };
        let (code, out) = exec(n.bin.path(), &args);
        assert_eq!((code == Some(0), out.clone()), want, "{src}\n{args:?}");
        compared += 1;
        if code == Some(0) {
            let end = out.replace(['[', ']', ' '], "");
            let back = ["--backward", "--store", end.as_str()];
            let want = rust(path, &back).expect("a backward run within fuel");
            let (code, got) = exec(n.bin.path(), &back);
            assert_eq!((code == Some(0), got), want, "{src}\n{end}");
            compared += 1;
        }
    }
    compared
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_bool_runtime_for_bounds() {
    for src in [
        e("for i in false..true {\n    x += 1\n  }"),
        e("for i in false..=true {\n    x += 1\n  }"),
        e("for i in (false..true).step_by(1) {\n    x += 1\n  }"),
        e("for i in (false..0).step_by(1) {\n    x += 1\n  }"),
        e("for i in (false..true).rev() {\n    x += 1\n  }"),
        e("for i in (0..true).step_by(2) {\n    x += 1\n  }"),
        e("for i in (false + 1)..2 {\n    x += 1\n  }"),
        e("for i in 0..(!false) {\n    x += 1\n  }"),
        e("for i in false..n {\n    x += 1\n  }"),
        e("for i in (0..4).step_by(true) {\n    x += 1\n  }"),
        e("for i in (0..4).step_by(false) {\n    x += 1\n  }"),
    ] {
        refuse_both(&src);
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_frames_runtime_for_in_mutual_recursion() {
    let mrec_2loop = "\
edition \"2027\"
n: u32
q: u32
b: u32
acc: u32
fn main() { for i in 0..(n & 3) { cant ma() } }
fn ma() { if b == 0 { b += 1; cant mb() } fi b == 1 }
fn mb() { for i in 0..(q & 3) { acc += i; cant ma() } }
";
    let mrec_oneloop = "\
edition \"2027\"
n: u32
b: u32
acc: u32
fn main() { cant ma() }
fn ma() { if b == 0 { b += 1; cant mb() } fi b == 1 }
fn mb() { for i in 0..(n & 3) { acc += i; cant ma() } }
";
    let mrec_depth2 = "\
edition \"2027\"
d: u32
n: u32
q: u32
acc: u32
fn main() {
  for i in 0..(n & 3) {
    acc += i
    cant ma()
  }
}
fn ma() {
  local t: u32 = 0 {
    t += d & 3
    if t != 0 {
      d -= 1
      cant mb()
      d += 1
    } fi t != 0
    t -= d & 3
  } delocal t = 0
}
fn mb() {
  for i in 0..(q & 3) {
    acc += i + 1
    cant ma()
  }
}
";
    let mrec_local_and_for = "\
edition \"2027\"
d: u32
q: u32
acc: u32
fn main() { cant ma() }
fn ma() {
  if (d & 3) != 0 {
    d -= 1
    cant mb()
    d += 1
  } fi (d & 3) != 0
}
fn mb() {
  local t: u32 = 1 {
    for i in 0..(q & 3) {
      t += i
      acc += t
      cant ma()
      t -= i
    }
  } delocal t = 1
}
";
    let mrec_wide_local_and_for = "\
edition \"2027\"
d: u32
q: u32
acc: u64
fn main() { cant ma() }
fn ma() {
  if (d & 3) != 0 {
    d -= 1
    cant mb()
    d += 1
  } fi (d & 3) != 0
}
fn mb() {
  local w: u64 = 1 {
    for i in 0..(q & 3) {
      acc += w
      w ^= (i as u64) | ((i as u64) << 33)
      cant ma()
      w ^= (i as u64) | ((i as u64) << 33)
    }
  } delocal w = 1
}
";
    let compared = mrec_matches(mrec_2loop, Some(7))
        + mrec_matches(mrec_oneloop, Some(5))
        + mrec_matches(mrec_depth2, None)
        + mrec_matches(mrec_local_and_for, None)
        + mrec_matches(mrec_wide_local_and_for, None);
    assert!(compared >= 40, "only {compared} runs compared");
}
