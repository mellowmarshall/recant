use crate::selfhost_cgen::{accept_all, refuse_all};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";

const WORDS: [u32; 8] = [0, 1, 7, 255, 65536, 2147483648, 4294967294, 4294967295];

fn rust(path: &str, args: &[&str]) -> (bool, String) {
    let mut all = vec!["run", path];
    all.extend(args);
    all.extend(["--fuel", "1000000", "--budget", "1000000"]);
    let r = recant(&all);
    (r.code == Exit::Ok, r.out.trim_end().to_owned())
}

fn width(part: &str) -> usize {
    let at = part.find("RC_NVARS ((size_t)").expect("a store width") + 18;
    let digits: String = part[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().expect("a number")
}

fn runs_match(src: &str) -> (usize, usize) {
    let f = Temp::with("cagg.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refuses {src}"));
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    let (mut forward, mut backward) = (0, 0);
    for seed in 0..12 {
        let store: Vec<String> = (0..width(&part))
            .map(|i| WORDS[(i * 3 + seed * 5 + i * seed) % WORDS.len()].to_string())
            .collect();
        let store = store.join(",");
        let args = ["--store", store.as_str()];
        let want = rust(path, &args);
        assert!(want.1.starts_with('['), "{src}\n{want:?}");
        let (code, out) = exec(n.bin.path(), &args);
        assert_eq!((code == Some(0), out.clone()), want, "{src}\n{args:?}");
        forward += 1;
        let end = out.replace(['[', ']', ' '], "");
        let back = ["--backward", "--store", end.as_str()];
        let (code, got) = exec(n.bin.path(), &back);
        assert_eq!((code == Some(0), got), rust(path, &back), "{src}\n{end}");
        backward += 1;
    }
    (forward, backward)
}

const SEARCH: &str = "const fn search(a: [u32; 4], needle: u32) -> u32 {\n  let mut found: u32 = 4\n  for i in 0..4 {\n    if a[i] == needle {\n      found = i\n      break\n    }\n  }\n  found\n}\n";

fn spin_arr(n: u32) -> String {
    format!(
        "{E}const P: [u32; 4] = [1, 2, 3, 4]\nconst fn g(a: [u32; 3], n: u32) -> u32 {{\n  let mut s: u32 = 0\n  let mut k: u32 = 0\n  while k < n {{\n    s += a[k % 3] + P[k % 4]\n    k += 1\n  }}\n  s\n}}\nconst A: u32 = g([5, 6, 7], {n})\nout: u32\nfn main() {{\n  out += 1\n}}\n"
    )
}

const CLASSIFY: &str = "const fn classify(x: u32) -> u32 {\n  let mut t: u32 = 0\n  match x {\n    0 => {\n      t += 10\n    },\n    1 | 2 => {\n      t += 20\n    },\n    _ => {\n      t += 30\n    },\n  }\n  t\n}\n";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_runs_const_tables_comprehensions_match_and_array_params_like_recant_run() {
    let tables = format!(
        "{E}const N = 8\nconst SQ: [u32; N] = [i * i + 1 for i in 0..N]\nconst W: [u8; 4] = [i * 60 for i in 0..4]\nconst S: [i32; 4] = [i * 3 for i in -2..2]\nconst M: [[u32; 3]; 2] = [[r * 10 + c for c in 0..3] for r in 0..2]\nconst fn pick(i: u32) -> u32 {{\n  SQ[i] + SQ[7 - i]\n}}\nconst P: [u32; 4] = [pick(i) for i in 0..4]\nconst assert SQ[3] == 10\nconst assert len(P) == 4\nconst assert W[3] == 180\nconst assert S[0] == -6\nout: u32\no2: u32\nfn main() {{\n  out += SQ[5] + P[2] + M[1][2]\n  o2 ^= M[0][1] + P[3]\n}}\n"
    );
    let control = format!(
        "{E}{SEARCH}{CLASSIFY}const fn skips() -> u32 {{\n  let mut total: u32 = 0\n  let mut j: u32 = 0\n  while j < 5 {{\n    j += 1\n    match j {{\n      2 => {{\n        continue\n      }},\n      4 => {{\n        break\n      }},\n      _ => {{\n        total += j\n      }},\n    }}\n  }}\n  total\n}}\nconst C: u32 = classify(0) + classify(2) * 2 + classify(9) * 3\nconst F: u32 = search([9, 3, 7, 3], 7)\nconst K: u32 = skips()\nout: u32\nfn main() {{\n  out += C + F + K + search([1, 2, 3, 4], 4)\n}}\n"
    );
    let scalars = format!(
        "{E}const fn sign(x: i32) -> u32 {{\n  let mut t: u32 = 0\n  match x {{\n    -1 => {{\n      t += 1\n    }},\n    -2147483648 => {{\n      t += 5\n    }},\n    _ => {{\n      t += 2\n    }},\n  }}\n  t\n}}\nconst fn flag(x: bool) -> u32 {{\n  let mut t: u32 = 0\n  match x {{\n    true => {{\n      t += 1\n    }},\n    false => {{\n      t += 2\n    }},\n  }}\n  t\n}}\nconst fn dot(a: [u32; 3], b: [i8; 3]) -> u32 {{\n  let mut s: u32 = 0\n  for i in 0..3 {{\n    s += a[i] * (b[i] as u32)\n  }}\n  s\n}}\nconst A: u32 = sign(-1) + sign(-2147483648) * 10 + flag(false) * 100\nconst D: u32 = dot([1, 2, 3], [-1, 5, 7])\nout: u32\nq: u32\nfn main() {{\n  out += A\n  q ^= D\n}}\n"
    );
    for src in [&tables, &control, &scalars] {
        let (forward, backward) = runs_match(src);
        assert!(
            forward == 12 && backward == 12,
            "{src}: {forward} {backward}"
        );
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_const_aggregate_errors_where_check_does() {
    let main = "out: u32\nfn main() {\n  out += 1\n}\n";
    let c = |decls: &str| format!("{E}{decls}{main}");
    let f = |body: &str, call: &str| {
        format!(
            "{E}const T: [u32; 4] = [5, 6, 7, 8]\nconst fn f(i: u32) -> u32 {{\n  {body}\n}}\nconst X: u32 = {call}\n{main}"
        )
    };
    let arm = |ty: &str, arms: &str| {
        format!(
            "{E}const fn f(x: {ty}) -> u32 {{\n  let mut t: u32 = 0\n  match x {{\n{arms}  }}\n  t\n}}\n{main}"
        )
    };
    let one = |p: &str| {
        format!("    {p} => {{\n      t += 1\n    }},\n    _ => {{\n      t += 2\n    }},\n")
    };
    let arr = |call: &str| {
        format!(
            "{E}const fn s(a: [u8; 3], i: u32) -> u32 {{\n  a[i] as u32\n}}\nconst X: u32 = {call}\n{main}"
        )
    };
    refuse_all(&[
        c("const T: [u32; 4] = @[i for i in 0..3]\n"),
        c("const T: [u32; 4] = @[i * i for i in 0..0]\n"),
        c("const T: [u32; 4] = @[i for i in 0..2000]\n"),
        c("const T: [u32; 4] = @[true for i in 0..4]\n"),
        c("const N: u8 = 4\nconst T: [u32; 4] = @[i for i in 0..N]\n"),
        c("const T: [u32; 4] = @[i for i in -2..2]\n"),
        c("const T: [u32; 4] = [@T[0] for i in 0..4]\n"),
        c("const T: [u32; 4] = @[i for i in 1..=5]\n"),
        c("const T: [u64; 3] = [(i + 1) @<< 32 for i in 0..3]\n"),
        c(
            "const fn sq(x: u32) -> u32 {\n  @assert x < 3\n  x * x\n}\nconst T: [u32; 4] = [sq(i) for i in 0..4]\n",
        ),
        format!(
            "@{E}const fn spin(x: u32) -> u32 {{\n  let mut k: u32 = 0\n  while k < 30000 {{\n    k += 1\n  }}\n  k + x\n}}\nconst T: [u32; 4] = [spin(i) for i in 0..4]\n{main}"
        ),
        f("@T[i]", "f(5)"),
        c("const T: [u32; 4] = [5, 6, 7, 8]\nconst assert @T[4] == 8\n"),
        c("const C: u32 = 3\nconst fn f(i: u32) -> u32 {\n  @C[i]\n}\nconst X: u32 = f(1)\n"),
        format!(
            "{E}const T: [u32; 4] = [5, 6, 7, 8]\nconst fn f(i: bool) -> u32 {{\n  @T[i]\n}}\nconst X: u32 = f(true)\n{main}"
        ),
        format!(
            "{E}const T: [u8; 4] = [5, 6, 7, 8]\nconst fn f(i: u32) -> u32 {{\n  @T[i]\n}}\nconst X: u32 = f(1)\n{main}"
        ),
        format!(
            "{E}const M: [[u32; 4]; 2] = [[1, 2, 3, 4], [5, 6, 7, 8]]\nout: u32\nfn main() {{\n  out += M[@2][0]\n}}\n"
        ),
        format!(
            "{E}const M: [[u32; 4]; 2] = [[1, 2, 3, 4], [5, 6, 7, 8]]\nout: u32\nfn main() {{\n  out += M[0][@4]\n}}\n"
        ),
        format!(
            "{E}const M: [[u32; 4]; 2] = [[1, 2, 3, 4], [5, 6, 7, 8]]\nout: u32\nfn main() {{\n  out += @M[1]\n}}\n"
        ),
        format!(
            "{E}const T: [u32; 4] = [1, 2, 3, 4]\nout: u32\nfn main() {{\n  out += @T[1][0]\n}}\n"
        ),
        format!("{E}w: [u32; 4]\nout: u32\nfn main() {{\n  out += @w[1][0]\n}}\n"),
        format!(
            "{E}const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nout: u32\nfn main() {{\n  out += @M[1][1][0]\n}}\n"
        ),
        arm(
            "u32",
            "    0 => {\n      t += 1\n    },\n    1 => {\n      t += 2\n    },\n",
        )
        .replacen("  match", "  @match", 1),
        arm(
            "u32",
            "    0 => {\n      t += 1\n    },\n    @1 | 0 => {\n      t += 2\n    },\n    _ => {\n      t += 3\n    },\n",
        ),
        arm(
            "u32",
            "    _ => {\n      t += 1\n    },\n    @1 => {\n      t += 2\n    },\n",
        ),
        arm("u8", &one("@300")),
        arm("u32", &one("@-1")),
        arm("i8", &one("@-129")),
        arm("u32", &one("@true")),
        arm("u32", "    @1 | _ => {\n      t += 1\n    },\n"),
        arm(
            "u32",
            "    0 => {\n      t += 1\n    }\n    @_ => {\n      t += 2\n    }\n",
        ),
        format!(
            "{E}const fn f() -> u32 {{\n  let mut t: u32 = 0\n  let mut j: u32 = 0\n  while j < 24990 {{\n    j += 1\n    @match j {{\n      1 => {{\n        t += 1\n      }},\n      _ => {{\n        t += 2\n      }},\n    }}\n  }}\n  t\n}}\nconst A: u32 = f()\n{main}"
        ),
        arr("@s([1, 2], 0)"),
        arr("@s(5, 0)"),
        arr("@s([1, 300, 2], 0)"),
        arr("s([1, 2, 3], 3)").replacen("  a[i]", "  @a[i]", 1),
        format!("{E}const fn s(a: u32) -> u32 {{\n  a\n}}\nconst X: u32 = @s([1, 2])\n{main}"),
        format!("{E}const fn s(a: [u32; 2]) -> u32 {{\n  @a\n}}\nconst X: u32 = s([1, 2])\n{main}"),
        format!(
            "{E}const fn s(a: [u32; 2]) -> u32 {{\n  a[0]\n}}\nconst fn g() -> u32 {{\n  @s([1, 2, 3])\n}}\n{main}"
        ),
        format!("@{}", spin_arr(33329)),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_constant_out_of_bounds_indexes_and_shadowed_bindings_where_check_does() {
    let main = "out: u32\nfn main() {\n  out += 1\n}\n";
    let t = |body: &str| {
        format!(
            "{E}const T: [u32; 2] = [1, 2]\nconst K: u32 = 2\nconst fn s(i: u32) -> u32 {{\n{body}\n}}\n{main}"
        )
    };
    let a =
        |body: &str| format!("{E}const fn s(i: u32, a: [u32; 2]) -> u32 {{\n{body}\n}}\n{main}");
    let dead = |read: &str| format!("  if i == 99 {{\n    return {read}\n  }}\n  7");
    refuse_all(&[
        t("  @T[2]"),
        t("  @T[K]"),
        t("  @T[1 + 1]"),
        t("  @T[-1]"),
        t("  @T[5 - 6]"),
        t("  @T[(3 as u8)]"),
        t("  let j: u32 = 5\n  @T[j]"),
        t(&dead("@T[2]")),
        t(
            "  let mut x: u32 = 0\n  match i {\n    0 => {\n      x += @T[3]\n    },\n    _ => {\n      x += 1\n    },\n  }\n  x",
        ),
        a("  @a[2]"),
        a("  @a[4294967296]"),
        a(&dead("@a[2]")),
        format!("{E}const M: [[u32; 2]; 2] = [[i for @i in 0..2] for i in 0..2]\n{main}"),
        format!("{E}const M: [[u32; 2]; 2] = [[i * 10 for @i in 0..2] for i in 0..2]\n{main}"),
        format!("{E}const M: [[u32; 2]; 2] = [[r * 2 for @r in 0..2] for r in 0..2]\n{main}"),
    ]);
    accept_all(&[
        format!(
            "{E}const T: [u32; 2] = [1, 2]\nconst K: u32 = 1\nconst fn s(i: u32) -> u32 {{\n  if i == 99 {{\n    return T[1] + T[K] + T[1 + 0] + T[(1 as u8)]\n  }}\n  T[0] + T[K - 1]\n}}\nconst X: u32 = s(0)\nout: u32\nfn main() {{\n  out += X\n}}\n"
        ),
        format!(
            "{E}const fn s(i: u32, a: [u32; 3]) -> u32 {{\n  if i == 99 {{\n    return a[2]\n  }}\n  a[0] + a[1]\n}}\nconst X: u32 = s(0, [1, 2, 3])\nout: u32\nfn main() {{\n  out += X\n}}\n"
        ),
        format!(
            "{E}const T: [u32; 3] = [1, 2, 3]\nconst fn s() -> u32 {{\n  let mut j: u32 = 0\n  let mut t: u32 = 0\n  while j < 3 {{\n    t += T[j]\n    j += 1\n  }}\n  t\n}}\nconst X: u32 = s()\nout: u32\nfn main() {{\n  out += X\n}}\n"
        ),
        format!(
            "{E}const c: u32 = 7\nconst M: [[u32; 2]; 2] = [[c for c in 0..2] for r in 0..2]\nconst A: [u32; 2] = [r for r in 0..2]\nout: u32\nfn main() {{\n  out += M[1][1] + A[1]\n}}\n"
        ),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_failing_closed_index_reads_where_check_does() {
    let main = "out: u32\nfn main() {\n  out += 1\n}\n";
    let t = |decls: &str, body: &str| {
        format!(
            "{E}const T: [u32; 2] = [1, 2]\nconst U: [u32; 2] = [0, 1]\n{decls}const fn s(i: u32) -> u32 {{\n{body}\n}}\n{main}"
        )
    };
    refuse_all(&[
        t("", "  T[1 @/ 0]"),
        t("", "  T[3 @% 0]"),
        t("", "  T[1 @<< 32]"),
        t("", "  if i == 9 {\n    return T[1 @/ 0]\n  }\n  1"),
        t(
            "",
            "  match i {\n    0 => {\n      return T[1 @% 0]\n    },\n    _ => {\n      return 1\n    },\n  }",
        ),
        t("", "  T[U[1 @/ 0]]"),
        t("const fn g() -> u32 {\n  1 @/ 0\n}\n", "  T[g()]"),
        t("const fn g(x: u32) -> u32 {\n  @U[x]\n}\n", "  T[g(5)]"),
        t(
            "const fn g() -> u32 {\n  let mut k: u32 = 0\n  @while k < 100000000 {\n    k += 1\n  }\n  0\n}\n",
            "  T[g()]",
        ),
        t(
            "const fn g() -> u32 {\n  @assert false\n  1\n}\n",
            "  T[g()]",
        ),
        t(
            "",
            "  let mut x: u32 = 0\n  match T[1 @/ 0] {\n    0 => {\n      x += 1\n    },\n    _ => {\n      x += 2\n    },\n  }\n  x",
        ),
        t("", "  assert T[1 @/ 0] == 1\n  i"),
        format!(
            "{E}const T: [u32; 2] = [1, 2]\nconst fn s(i: u32, a: [u32; 2]) -> u32 {{\n  a[0] + T[2 @/ 0]\n}}\n{main}"
        ),
    ]);
    accept_all(&[format!(
        "{E}const T: [u32; 3] = [1, 2, 3]\nconst U: [u32; 2] = [0, 1]\nconst K: u32 = 2\nconst fn g(x: u32) -> u32 {{\n  x + 1\n}}\nconst fn s(i: u32) -> u32 {{\n  T[1] + T[K] + T[g(1)] + T[U[1]] + T[2 / 1] + T[(1 << 1) - 1] + T[i / 3] + len(T)\n}}\nconst X: u32 = s(0)\nout: u32\nfn main() {{\n  out += X\n}}\n"
    )]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_keeps_accepting_the_const_aggregate_forms_it_builds() {
    let main = "out: u32\nfn main() {\n  out += X\n}\n";
    let c = |decls: &str| format!("{E}{decls}{main}");
    accept_all(&[
        c("const T: [u32; 4] = [i * i for i in 0..4]\nconst X: u32 = T[3]\n"),
        c("const T: [u32; 4] = [i for i in 0..=3]\nconst X: u32 = T[3]\n"),
        c("const T: [u32; 8] = [i * 1000000000 for i in 0..8]\nconst X: u32 = T[5]\n"),
        c("const N: u8 = 5\nconst T: [u8; 5] = [i * 64 for i in 0..N]\nconst X: u32 = 1\n"),
        c("const S: u32 = 9\nconst T: [u32; 4] = [S + 1 for S in 0..4]\nconst X: u32 = T[1]\n"),
        c(
            "const P: [u32; 4] = [3, 1, 2, 0]\nconst T: [u32; 4] = [P[i] * 2 for i in 0..4]\nconst X: u32 = T[1]\n",
        ),
        c(
            "const T: [u32; 4] = [5, 6, 7, 8]\nconst fn f(i: u64) -> u32 {\n  T[i]\n}\nconst X: u32 = f(1)\n",
        ),
        c(
            "const T: [u32; 4] = [5, 6, 7, 8]\nconst fn f(i: u32) -> u32 {\n  T[i]\n}\nconst X: u32 = 1\n",
        ),
        c("const T: [u32; 4] = [5, 6, 7, 8]\nconst assert T[3] == 8\nconst X: u32 = T[1]\n"),
        c("const M: [[u32; 4]; 3] = [[r * 4 + c for c in 0..4] for r in 0..3]\nconst X: u32 = 1\n"),
        c(&format!("{CLASSIFY}const X: u32 = classify(1)\n")),
        c(&format!("{SEARCH}const X: u32 = search([1, 2, 3, 4], 3)\n")),
        c(
            "const fn f(a: [bool; 2]) -> bool {\n  a[1]\n}\nconst B: bool = f([1, 0])\nconst X: u32 = 1\n",
        ),
        format!(
            "{E}const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nout: u32\nfn main() {{\n  out += (M[1][0] + M[0][1]) * 2\n}}\n"
        ),
        format!(
            "{E}const fn first(a: [u32; 2]) -> u32 {{\n  a[0] + a[1]\n}}\nout: u32\nfn main() {{\n  out += first([4, 5])\n}}\n"
        ),
        spin_arr(33328),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_valid_const_aggregate_forms_it_does_not_build() {
    let main = "out: u32\nfn main() {\n  out += 1\n}\n";
    let arm = |arms: &str| {
        format!(
            "{E}const fn f(x: u32) -> u32 {{\n  let mut t: u32 = 0\n  match x {{\n{arms}  }}\n  t\n}}\n{main}"
        )
    };
    for case in [
        format!("{E}const M: [[u32; 2]; 2] = [[r, r] for r in 0..2]\n{main}").replacen(
            "= [[r, r]",
            "= @[[r, r]",
            1,
        ),
        arm("    1 @if t == 0 => {\n      t += 1\n    },\n    _ => {\n      t += 2\n    },\n"),
        arm("    0@..=3 => {\n      t += 1\n    },\n    _ => {\n      t += 2\n    },\n"),
        format!(
            "{E}const fn f(x: u32) -> u32 {{\n  match x {{\n    0 => {{\n      @5\n    }},\n    _ => {{\n      7\n    }},\n  }}\n}}\n{main}"
        ),
        format!(
            "{E}const fn f() -> u32 {{\n  let mut t: u32 = 0\n  @match 3 {{\n    3 => {{\n      t += 1\n    }},\n    _ => {{\n      t += 2\n    }},\n  }}\n  t\n}}\n{main}"
        ),
        format!(
            "{E}const T: [u32; 2] = [1, 2]\nconst fn first(a: [u32; 2]) -> u32 {{\n  a[0]\n}}\nconst X: u32 = first(@T)\n{main}"
        ),
        format!(
            "{E}const fn n(a: [u32; 3]) -> u32 {{\n  @len(a)\n}}\nconst X: u32 = n([1, 2, 3])\n{main}"
        ),
        format!(
            "{E}const fn s(mut a: @[u32; 2]) -> u32 {{\n  a[0] += 5\n  a[0]\n}}\nconst X: u32 = s([1, 2])\n{main}"
        ),
        format!(
            "{E}const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nout: u32\ni: u32\nfn main() {{\n  out += M[@i][1]\n}}\n"
        ),
        format!(
            "{E}const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nout: u32\nfn main() {{\n  if @M[1][0] == 3 {{\n    out += 1\n  }}\n}}\n"
        ),
        format!(
            "{E}const M: [[u32; 2]; 2] = [[1, 2], [3, 4]]\nconst fn f(i: u32) -> u32 {{\n  M[i]@[1]\n}}\nout: u32\nfn main() {{\n  out += f(1)\n}}\n"
        ),
        format!(
            "{E}const T: [u32; 2] = [1, 2]\nconst fn s(x: u32) -> u32 {{\n  let v: u32 = if x == 99 {{\n    @T[2]\n  }} else {{\n    1\n  }}\n  v\n}}\nconst X: u32 = s(0)\n{main}"
        ),
        format!(
            "{E}const T: [u32; 2] = [1, 2]\nconst fn s(x: u32) -> u32 {{\n  let v: u32 = if x == 99 {{\n    T[1 @/ 0]\n  }} else {{\n    1\n  }}\n  v\n}}\nconst X: u32 = s(0)\n{main}"
        ),
        format!(
            "{E}const N: u32 = 2\nconst fn s(i: u32, a: [u32; @N]) -> u32 {{\n  a[1]\n}}\nconst X: u32 = s(0, [4, 5])\n{main}"
        ),
        format!(
            "{E}const T: [u32; 2] = [1, 2]\nconst fn s(i: u32) -> u32 {{\n  @T[true]\n}}\n{main}"
        ),
    ] {
        let (src, at) = marked(&case);
        let f = Temp::with("cagg-limit.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
}
