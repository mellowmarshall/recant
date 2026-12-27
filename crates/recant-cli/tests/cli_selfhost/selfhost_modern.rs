use crate::selfhost_emit::{emitted, exec, native};
#[cfg(feature = "opt-in")]
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const BANK: &str = "edition \"2027\"

const N = 4
struct Acc { sum: u32, hits: u8 }
x: u32
y: u32
z
p: u32
array tab[N]
acc: Acc
w: u64
array u16 old_style[2]

fn bump(v: &u32, a: &mut Acc) requires a.hits < 200 {
  a.sum += v
  a.hits += 1
}

fn twice(k: &u32, r: &mut u32) {
  for j in 0..2 { r += k }
}

fn pair(a: &u32, b: &u32, r: &mut u32) {
  r += a + b
}

fn main() {
  local t: u32 = 0 {
    cant twice(&x, &mut t)
    y += t
    recant twice(&x, &mut t)
  } delocal t = 0
  for i in 0..N {
    tab[i] += i * 3
  }
  for i in 1..=2 { z ^= i; }
  if x == 0 {
    y += 1
  } else if x == 1 {
    y += 2
  } else {
    y += 3
  } fi x == 0
  local c: u8 = 0 {
    from c == 0 {
      skip
    } loop {
      cant bump(&x, &mut acc)
      c += 1
    } until c == 3
  } delocal c = 3
  with {
    let s: u32 = x + 1
  } do {
    p += s
  }
  cant pair(&x, &x, &mut p)
  w rotl= 7
  w += 0x1_0000_0000
  old_style[1] += 9
}
";

fn vars(file: &std::path::Path) -> usize {
    let mir = recant(&["mir".as_ref(), file.as_os_str()]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    let first = mir.out.lines().next().expect("a vars line");
    first.split_whitespace().skip(1).count()
}

fn rust_run(path: &str, store: &str, backward: bool) -> String {
    let mut args = vec!["run", path];
    if backward {
        args.push("--backward");
    }
    args.extend(["--store", store, "--fuel", "100000", "--budget", "100000"]);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{store}: {r:?}");
    r.out.trim_end().to_owned()
}

#[test]
fn stage1_c_matches_recant_run_on_edition_2027_programs_forward_and_backward() {
    let file = Temp::with("modern.rc", BANK);
    let part = emitted(file.path()).expect("stage 1 accepts the program");
    let n = native(&part);
    let count = vars(file.path());
    let path = file.path().to_str().expect("path");
    for seed in [1u32, 4, 9] {
        let mut words: Vec<String> = (0..count).map(|_| "0".to_owned()).collect();
        for (i, k) in [5, 0, 7, 1, 11, 0, 13, 1].into_iter().enumerate() {
            words[i] = (seed * k + u32::from(k == 0) * (seed % 3)).to_string();
        }
        words[5] = (seed % 4).to_string();
        words.extend((0..6).map(|i| (seed * 3 + i).to_string()));
        let store = words.join(",");
        let got = exec(n.bin.path(), &["--store", &store]);
        assert_eq!(got, (Some(0), rust_run(path, &store, false)), "{store}");
        let end = got.1.trim_matches(['[', ']']).replace(" m [", ",");
        let end = end.replace(']', "").replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
        assert_eq!(back.1, format!("[{}]", words.join(", ")), "{end}");
    }
}

#[cfg(feature = "opt-in")]
const E: &str = "edition \"2027\"\nx: u32\n";

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_edition_2027_errors_where_the_rust_compiler_does() {
    let main = format!("{E}fn main() {{\n");
    let f = format!("{E}fn f(a: &u32) {{\n");
    let wide = "edition \"2027\"\nx: u8\ny: u32\nw: u64\nfn main() {\n";
    let two = format!("{E}y: u32\nfn main() {{\n");
    let cases = [
        format!("{main}  if x == 0 {{\n    x += 1\n  @}}\n}}\n"),
        format!("{main}  if x == 0 {{\n    x += 1\n  }} else if x == 2 {{\n    skip\n  @}}\n}}\n"),
        format!("{main}  x += 1 @x += 2\n}}\n"),
        format!(
            "{two}  if y == 1 {{\n    if x == 2 {{\n      x += 1\n    @}}\n    y += 1\n  }}\n}}\n"
        ),
        format!(
            "{two}  if y == 1 {{\n    if y == 2 {{\n      if x == 2 {{\n        x += 1\n      @}}\n      y += 3\n    }}\n    y += 1\n  }}\n}}\n"
        ),
        format!(
            "{two}  if y == 1 {{\n    skip\n  }} else if x == 2 {{\n    if x == 3 {{\n      x += 1\n    @}}\n    y += 1\n  }} else {{\n    skip\n  }}\n}}\n"
        ),
        format!("{main}  @local y: u32 = 0 {{ skip }} delocal y\n}}\n"),
        format!("{main}  @local y: u32 {{ y += 1 }} delocal y = 1\n}}\n"),
        format!("{main}  for i in @3..3 {{ x += i }}\n}}\n"),
        format!("{main}  for i in (0..4) @{{\n    x += i\n  }}\n}}\n"),
        format!("{main}  from x == 0 invariant @x = 1 {{\n    x += 1\n  }} until x == 3\n}}\n"),
        format!("{main}  @{{\n  }}\n}}\n"),
        format!("{main}  @;\n}}\n"),
        format!("{main}  x += 1\n@"),
        format!("{E}y: u32 @z: u32\nfn main() {{\n  x += 1\n}}\n"),
        format!("{E}fn main() requires x == @requires x == 1 {{\n  skip\n}}\n"),
        format!("{E}fn main(@,) {{\n}}\n"),
        format!("{E}fn main() {{\n}}\n@y: u32\n"),
        format!("{E}fn main() {{\n}}\nfn @main() {{\n}}\n"),
        format!("{f}  @a += 1\n}}\nfn main() {{\n  cant f(&x)\n}}\n"),
        format!("{f}  skip\n}}\nfn main() {{\n  cant f(&mut @x)\n}}\n"),
        format!("{E}fn f(a: u32, b: &u32) {{\n  skip\n}}\nfn main() {{\n  cant f(x, &@x)\n}}\n"),
        format!("{wide}  y += 1 + x;\n  @x <=> y\n}}\n"),
        format!("{wide}  @y <=> y\n}}\n"),
        format!("{wide}  y += @-1\n}}\n"),
        format!("{wide}  y rotl= @(-1)\n}}\n"),
        format!("{wide}  w ^= @-0x100000000\n}}\n"),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
        assert_eq!(refused_at(&src), Some(at), "stage 1: {src}");
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_the_edition_2026_offsets_that_check_reports() {
    let cases = [
        "x z\nu8 c\nprocedure main\n  z += c as @word\n",
        "x z\nprocedure main\n  z += x as@\n",
        "x\nprocedure main\n  for i = @3 to 2 do\n    x += i\n  rof\n",
        "x\nprocedure main\n  if x == 0 then\n    x += 1\n  @fi\n",
        "x y\nprocedure main\n  if y == 1 then\n    if x == 2 then\n      x += 1\n    @fi;\n    y += 1\n  fi\n",
        "x y\nprocedure f(&u32 a, &mut u32 b)\n  @a += b\nprocedure main\n  call f(&x, &mut y)\n",
    ];
    for case in cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
        assert_eq!(refused_at(&src), Some(at), "stage 1: {src}");
    }
}

#[cfg(feature = "opt-in")]
#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_borrow_modes_and_the_forms_check_accepts() {
    for src in [
        "u32 x\nu32 y\nprocedure f(&u32 a, &u32 b)\n  skip\nprocedure main\n  call f(&x, &x)\n",
        "u32 x\nu32 y\nprocedure f(&u32 a, &mut u32 b)\n  b += a\nprocedure main\n  call f(x, &mut y)\n",
        "edition \"2027\"\nx: u32\ny: u32\nfn pair(a: &u32, b: &u32, r: &mut u32) {\n  r += a + b\n}\nfn main() {\n  cant pair(&x, &x, &mut y)\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  if x == 0 {\n    skip\n  } else {\n  }\n}\n",
        "edition \"2027\"\nx: u32\nfn main() {\n  with {\n    let t = x\n  } {\n    skip;\n  }\n  x += 1;;\n}\n",
        "edition \"2027\"\nx: u32\nfn f(a: u32,) {\n  skip\n}\nfn main() {\n  cant f(x,)\n}\n",
    ] {
        let f = Temp::with("accepted.rc", src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}
