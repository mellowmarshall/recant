use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::path::Path;

const NESTED: &str = "x y z w

procedure mix(u, v)
  local t = (v << 3) ^ (v >> 5) do
    u += ~t
  delocal t = (v << 3) ^ (v >> 5);
  u <=> v

procedure rounds(u, v)
  for r = 0 to 2 do
    call mix(u, v);
    u += r
  rof

procedure main
  call rounds(x, y);
  local s = z ^ w do
    call mix(z, s);
    x += z;
    uncall mix(z, s)
  delocal s = z ^ w;
  uncall rounds(z, w);
  call mix(y, x)
";

const ARRAYS: &str = "x y z
array a[4]

procedure put(i, v)
  a[i & 3] += v

procedure peek(i, v)
  v ^= a[i & 3]

procedure step(p, q, r)
  call put(p, q);
  call peek(r, p);
  q rotl= 5;
  r += q * 2

procedure main
  for k = 0 to 3 do
    local v = k + 1 do
      call put(k, v)
    delocal v = k + 1
  rof;
  call step(x, y, z);
  uncall step(y, z, x);
  call step(z, x, y)
";

const LOOPS: &str = "x y n

procedure count(c, acc)
  from c == 0 do
    skip
  loop
    acc += c * 3;
    c += 1
  until c == 4;
  if acc >$ 7 then
    acc ^= 1
  fi acc >$ 7;
  assert c == 4

procedure main
  call count(n, x);
  uncall count(n, y)
";

const UNCALLED: &str = "x
array q[2]

procedure p(a)
  q[0] += a

procedure main
  x += 1
";

const STORES: [(&str, &[&str]); 4] = [
    (
        NESTED,
        &[
            "",
            "1,2,3,4,0,0,0",
            "10,20,30,40,0,0,0",
            "4294967295,7,0,9,0,0,0",
            "1,2,3,4,0,5,0",
        ],
    ),
    (
        ARRAYS,
        &[
            "",
            "1,2,3,0,0,0",
            "5,6,7,0,0,0,1,2,3,4",
            "4294967295,3,9,0,0,0,9,8,7,6",
            "1,2,3,0,0,0,1,2,3,4,5",
        ],
    ),
    (LOOPS, &["", "0,0,0", "5,6,0", "5,6,1"]),
    (UNCALLED, &["", "1,0", "1,0,5,6"]),
];

#[test]
fn stage1_c_matches_recant_run_on_procedures_with_parameters() {
    for (src, stores) in STORES {
        let file = Temp::with("params.rc", src);
        let part = emitted(file.path()).expect("stage 1 accepts the program");
        let n = native(&part);
        for store in stores {
            let mut args = vec!["--fuel", "100000", "--budget", "100000"];
            if !store.is_empty() {
                args.extend(["--store", store]);
            }
            let mut all = vec!["run", file.path().to_str().expect("path")];
            all.extend(&args);
            let want = recant(&all);
            let got = exec(n.bin.path(), &args[4..]);
            assert_eq!(got.1, want.out.trim_end(), "{src}\n{store}");
            assert_eq!(got.0 == Some(0), want.code == Exit::Ok, "{store}: {want:?}");
            if want.code != Exit::Ok || store.is_empty() {
                continue;
            }
            let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
            let back = exec(n.bin.path(), &["--backward", "--store", &end]);
            let mut start: Vec<&str> = store.split(',').collect();
            start.resize(end.split(',').count(), "0");
            assert_eq!(back, (Some(0), format!("[{}]", start.join(", "))));
        }
    }
}

pub(crate) fn marked(src: &str) -> (String, usize) {
    let at = src.find('@').expect("a marker");
    (src.replacen('@', "", 1), at)
}

pub(crate) fn refused_at(src: &str) -> Option<usize> {
    let f = Temp::with("refused.rc", src);
    file_refused_at(f.path())
}

pub(crate) fn file_refused_at(f: &Path) -> Option<usize> {
    let o = run(stage1(Main::Emit), f);
    let out = String::from_utf8_lossy(&o.stdout);
    let at = out.strip_prefix("refused ")?.trim_end();
    Some(at.parse().expect("an offset"))
}

pub(crate) fn first_diagnostic(src: &str) -> Option<usize> {
    let f = Temp::with("checked.rc", src);
    file_diagnostic(f.path(), src)
}

pub(crate) fn file_diagnostic(f: &Path, src: &str) -> Option<usize> {
    let r = recant(&["check".as_ref(), f.as_os_str()]);
    if r.code == Exit::Ok {
        return None;
    }
    assert_eq!(r.code, Exit::Diagnostics, "{src}: {r:?}");
    let line = r.err.lines().next().expect("a diagnostic");
    let mut parts = line.split(':').skip(1);
    let mut num = || -> usize { parts.next().expect("a position").parse().expect("a number") };
    let (row, col) = (num(), num());
    let before: usize = src.split('\n').take(row - 1).map(|l| l.len() + 1).sum();
    Some(before + col - 1)
}

#[test]
fn stage1_refuses_parameter_errors_where_the_rust_compiler_does() {
    let two = "x y\nprocedure p(a, b)\n  a += b\nprocedure main\n";
    let one = "x y\nprocedure p(a)\n  a += 1\nprocedure main\n";
    let reads = "x y\nprocedure q\n  x += 1\nprocedure p(a)\n  a += 1;\n  call q\nprocedure main\n";
    let cases = [
        format!("{two}  @call p(x)\n"),
        format!("{two}  @call p(x, y, x)\n"),
        format!("{one}  @call p\n"),
        format!("{one}  call p(@)\n"),
        format!("{one}  call p(x, @)\n"),
        format!("{one}  call p(@1)\n"),
        format!("{one}  call p(@m)\n"),
        format!("{one}  call p(@z)\n"),
        format!("{one}  call p(@p)\n"),
        format!("{one}  call p(x @y)\n"),
        format!("{one}  call p(x@"),
        format!("{two}  call p(x, @x)\n"),
        format!("{one}  for i = 0 to 2 do call p(@i) rof\n"),
        format!("{one}  for i = 0 to 1 do skip rof;\n  call p(@i)\n"),
        format!("{reads}  call p(@x)\n"),
        "x y\nprocedure p\n  skip\nprocedure main\n  @call p(x)\n".into(),
        "x y\nprocedure p\n  @call p(x)\nprocedure main\n  skip\n".into(),
        "x y\nconst K = 1\nprocedure p(a)\n  a += 1\nprocedure main\n  call p(@K)\n".into(),
        "x y\narray q[2]\nprocedure p(a)\n  a += 1\nprocedure main\n  call p(@q)\n".into(),
        "x y\nprocedure p(a, @a)\n  skip\nprocedure main\n  call p(x, y)\n".into(),
        "x y\nprocedure p(@x)\n  skip\nprocedure main\n  call p(y)\n".into(),
        "x y\nconst K = 1\nprocedure p(@K)\n  skip\nprocedure main\n  call p(y)\n".into(),
        "x y\narray q[2]\nprocedure p(@q)\n  skip\nprocedure main\n  call p(y)\n".into(),
        "x y\nprocedure main@(a)\n  skip\n".into(),
        "x y\nprocedure p@()\n  skip\nprocedure main\n  skip\n".into(),
        "x y\nprocedure p@(a, )\n  skip\nprocedure main\n  skip\n".into(),
        "x y\nprocedure p@(a b)\n  skip\nprocedure main\n  skip\n".into(),
        "x y\nprocedure p@(a: u32)\n  skip\nprocedure main\n  skip\n".into(),
        "x y\nprocedure p@(m)\n  skip\nprocedure main\n  skip\n".into(),
        "x y\nprocedure p(a)\n  local @a = 0 do skip delocal a = 0\nprocedure main\n  call p(x)\n".into(),
        "x y\nprocedure p(a)\n  for @a = 0 to 1 do skip rof\nprocedure main\n  call p(x)\n".into(),
        "x y\nprocedure p(a)\n  a += @a\nprocedure main\n  skip\n".into(),
        "x y\nprocedure p(a)\n  @b += 1\nprocedure main\n  skip\n".into(),
        "x y\nprocedure p(a)\n  a += x\nprocedure main\n  call p(@x)\n".into(),
        "x y\nprocedure p(a)\n  assert x == 0\nprocedure main\n  call p(@x)\n".into(),
        "x y\nprocedure p(a)\n  out_commit x\nprocedure main\n  call p(@x)\n".into(),
        "x y\nprocedure p(a)\n  local t = x do skip delocal t = x\nprocedure main\n  call p(@x)\n".into(),
        "x y\narray q[2]\nprocedure p(a)\n  a ^= q[x]\nprocedure main\n  call p(@x)\n".into(),
        "x y\nprocedure q(c)\n  c += 1\nprocedure p(a)\n  call q(a)\nprocedure main\n  for i = 0 to 1 do call p(@i) rof\n".into(),
        "x y\nprocedure p(a)\n  for i = 0 to 1 do call q(@i) rof\nprocedure q(c)\n  c += 1\nprocedure main\n  skip\n".into(),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(refused_at(&src), Some(at), "{src}");
        assert_eq!(first_diagnostic(&src), Some(at), "{src}");
    }
    for src in [
        "x y\nprocedure p(a, b)\n  a <=> a\nprocedure main\n  skip\n",
        "x y\nprocedure p(a, b)\n  if a == 0 then a += 1 fi\nprocedure main\n  skip\n",
        "x y\nprocedure q(c)\n  c += 1\nprocedure p(a, b)\n  if a == 0 then call q(a) fi\nprocedure main\n  skip\n",
        "x y\nprocedure q(c)\n  c += 1\nprocedure main\n  if x == 0 then call q(x) fi\n",
        "x y\nprocedure q(c)\n  c += 1\nprocedure p(a)\n  call q(a)\nprocedure main\n  if x == 0 then call p(x) fi\n",
    ] {
        assert!(refused_at(src).is_some(), "{src}");
        assert!(first_diagnostic(src).is_some(), "{src}");
    }
}

#[test]
fn stage1_accepts_the_parameter_neighbours_the_rust_compiler_accepts() {
    for src in [
        "x y\nprocedure p(a, b)\n  a += b\nprocedure main\n  call p(x, y);\n  uncall p(y, x)\n",
        "x y\nprocedure p(p)\n  p += 1\nprocedure main\n  call p(y)\n",
        "x y\nprocedure p(main)\n  main += 1\nprocedure main\n  call p(y)\n",
        "x y\nprocedure p(a)\n  y += a\nprocedure main\n  for i = 0 to 2 do call p(i) rof\n",
        "x y\nprocedure p(a)\n  a += 1\nprocedure main\n  local t = 0 do call p(t) delocal t = 1\n",
        "x y\nprocedure p(a)\n  a += 1\nprocedure main\n  call p(y);\n  call p(x)\n",
        "x y\nprocedure q(c)\n  y += c\nprocedure main\n  if x == 0 then call q(x) fi\n",
        "x y\nprocedure p(a)\n  a += 1\nprocedure q(b)\n  for i = 0 to 1 do call p(b) rof\nprocedure main\n  call q(x)\n",
        "x y\nprocedure q(c, d)\n  c <=> d\nprocedure main\n  call q(x, y);\n  uncall q(y, x)\n",
        "x y\nprocedure p(a, b)\n  if a == 0 then b += 1 fi\nprocedure main\n  call p(x, y)\n",
        "x y\nprocedure p(a)\n  local a1 = a do skip delocal a1 = a\nprocedure main\n  call p(x)\n",
        "x y\nprocedure p(a)\n  a += 1\nprocedure main\n  skip\n",
    ] {
        let f = Temp::with("accepted.rc", src);
        assert!(emitted(f.path()).is_some(), "{src:?}");
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src:?}"
        );
    }
}

#[test]
fn stage1_refuses_recursion_through_parameters_that_rust_gives_homes() {
    let fi = "  fi k == 0\n";
    let down = format!(
        "n a\nprocedure down(k)\n  if k == 0 then\n    skip\n  else\n    k -= 1;\n    @call down(k);\n    k += 1;\n    a += 1\n{fi}procedure main\n  call down(n)\n"
    );
    let mutual = format!(
        "n a\nprocedure q(k)\n  if k == 0 then\n    skip\n  else\n    k -= 1;\n    a += 1;\n    @call s(k);\n    k += 1\n{fi}procedure s(d)\n  call q(d)\nprocedure main\n  call q(n)\n"
    );
    for case in [&down, &mutual] {
        let (src, at) = marked(case);
        assert_eq!(refused_at(&src), Some(at), "{src}");
        assert_eq!(first_diagnostic(&src), None, "{src}");
    }
}
