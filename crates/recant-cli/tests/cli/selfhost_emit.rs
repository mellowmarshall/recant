use crate::selfhost::{Main, bundle, root, run, sources, stage1};
use crate::support::{Temp, csv, recant};
use recant_ast::runs::{IoRun, Outcome, runs_with_io};
use recant_cli::exit::Exit;
use std::path::Path;
use std::process::Command;

const CFLAGS: [&str; 6] = [
    "-O2",
    "-std=c99",
    "-Wall",
    "-Wextra",
    "-Werror",
    "-pedantic",
];

pub(crate) fn emitted(file: &Path) -> Option<String> {
    let o = run(stage1(Main::Emit), file);
    if o.status.code() == Some(0) {
        assert!(
            o.stderr.is_empty(),
            "{}: {}",
            file.display(),
            String::from_utf8_lossy(&o.stderr)
        );
        return Some(String::from_utf8(o.stdout).expect("utf-8 C"));
    }
    assert!(
        o.stdout.starts_with(b"refused "),
        "{}: {:?} {}",
        file.display(),
        o.status,
        String::from_utf8_lossy(&o.stdout)
    );
    None
}

pub(crate) struct Native {
    _c: Temp,
    pub(crate) bin: Temp,
}

pub(crate) fn native(part: &str) -> Native {
    let dir = root().join("crates/recant-cgen/src");
    let read = |f: &str| std::fs::read_to_string(dir.join(f)).expect("read the runtime");
    let c = Temp::with(
        "stage1-out.c",
        &format!("{}{part}{}", read("runtime.c"), read("main.c")),
    );
    let bin = Temp::new("stage1-out.bin");
    let cc = Command::new("cc")
        .args(CFLAGS)
        .arg(c.path())
        .arg("-o")
        .arg(bin.path())
        .output()
        .expect("run cc");
    assert!(
        cc.status.success(),
        "{}",
        String::from_utf8_lossy(&cc.stderr)
    );
    Native { _c: c, bin }
}

pub(crate) fn exec(bin: &Path, args: &[&str]) -> (Option<i32>, String) {
    let o = Command::new(bin)
        .args(args)
        .output()
        .expect("run the native program");
    let out = String::from_utf8(o.stdout).expect("utf-8 output");
    (o.status.code(), out.trim_end().to_owned())
}

fn line(want: &Outcome, output: &[u32]) -> String {
    match output {
        [] => want.to_string(),
        out => format!("{want} out {out:?}"),
    }
}

#[derive(Default, Debug)]
struct Tally {
    files: usize,
    forward: usize,
    backward: usize,
}

fn check(file: &Path, t: &mut Tally) {
    let src = std::fs::read_to_string(file).expect("read the source");
    let io = runs_with_io(&src).expect("run lines");
    if io.is_empty() {
        return;
    }
    let Some(part) = emitted(file) else {
        return;
    };
    let n = native(&part);
    t.files += 1;
    for IoRun { run, input, output } in io {
        if run.want == Outcome::Stop("SFuel".into()) {
            continue;
        }
        let (start, words) = (csv(&run.start), csv(&input));
        let mut args = Vec::new();
        if !run.start.is_empty() {
            args.extend(["--store", start.as_str()]);
        }
        if !input.is_empty() {
            args.extend(["--input", words.as_str()]);
        }
        let code = Some(if matches!(run.want, Outcome::Ok(_)) {
            0
        } else {
            3
        });
        assert_eq!(
            exec(n.bin.path(), &args),
            (code, line(&run.want, &output)),
            "{}: {args:?}",
            file.display()
        );
        t.forward += 1;
        let Outcome::Ok(end) = &run.want else {
            continue;
        };
        if run.horizon || !input.is_empty() || !output.is_empty() {
            continue;
        }
        let end = csv(end);
        let mut back = vec!["--backward"];
        if !end.is_empty() {
            back.extend(["--store", end.as_str()]);
        }
        let want = Outcome::Ok(run.start.clone()).to_string();
        assert_eq!(
            exec(n.bin.path(), &back),
            (Some(0), want),
            "{}: {back:?}",
            file.display()
        );
        t.backward += 1;
    }
}

#[test]
fn stage1_c_matches_the_run_lines_of_each_kind_of_program() {
    for k in [
        "spec/lang/examples/scoped/nested_locals.rc",
        "spec/lang/examples/fibonacci.rc",
        "spec/lang/examples/memory/burn.rc",
        "spec/lang/examples/loop_stops.rc",
        "spec/lang/io/stream.rc",
        "spec/bench/wide64.rc",
        "spec/lang/ed2027/wide_ops.rc",
        "spec/lang/ed2027/wide_div_mul.rc",
        "spec/lang/arithmetic/wide_lanes.rc",
    ] {
        let mut t = Tally::default();
        check(&root().join(k), &mut t);
        assert!(t.forward > 0, "{k}: {t:?}");
    }
}

const ARRAYS: &str = "const N = 4
const K = (N << 1) - 3
x y t z
array a[N]
array b[K]

procedure fill
  for i = 0 to N - 1 do
    a[i] += i * 3 + x;
    a[i] rotl= y & 7;
    b[i % K] -= i
  rof

procedure main
  call fill;
  t ^= a[2];
  z <=> b[1];
  a[x & 3] ^= z;
  local u = t do
    y += u * 2
  delocal u = t;
  if y >$ 5 then
    x -= 1
  else
    x += 1
  fi y >$ 5;
  uncall fill;
  b[0] rotr= 3;
  local u = 0 do
    u ^= b[x];
    y += u;
    u ^= b[x]
  delocal u = 0
";

const OPS: &str = "const M = 0xFFFF_FFFF
const S = 1 << 31
a b c d e k
procedure ops
  c += (a + b) * 3 - (a ^ b) + (a & b | ~a);
  c ^= (a << (b & 7)) + (a >> 3) + (a >>$ (b & 31)) + (a << 33) + (2 ^ 1);
  d += (a == b) + (a != b) * 2 + (a < b) * 4 + (a <= b) * 8 + (a > b) * 16 + (a >= b) * 32;
  d ^= ((a <$ b) + (a <=$ b) * 2 + (a >$ b) * 4 + (a >=$ b) * 8 + (a >= 0) * 16) << 8;
  e += (a && b) + (a || b) * 2 + !a * 4 + -a;
  e ^= a / (b | 1) + a % (b | 1) + a /$ ((b | 1) & 0x7fffffff) + a %$ 7 + M - S

procedure main
  call ops;
  if a < b then
    c += 1
  fi;
  from k == 0 do
    skip
  loop
    k += 1;
    e -= a / b
  until k == 3;
  uncall ops
";

const STORES: [(&str, &[&str]); 4] = [
    (
        ARRAYS,
        &[
            "",
            "7,3,0,0,0,0,0,0,0,0,0,0,1,2,3,4,5,6,7,8,9",
            "1,2,1,0,0,0,0,0,0,0,0,0,9,8,7,6,5,4,3,2,1",
            "6,0,0,0,0,0,0,0,0,0,0,0,1,2,3,4,5,6,7,8,9",
            "7,3,0,0,0,0,0,0,0,0,0,1,1,2,3,4,5,6,7,8,9",
            "7,3,0,0,0,0,0,0,0,0,0,0,1,2,3,4,5,6,7,8",
        ],
    ),
    (
        OPS,
        &[
            "",
            "5,9,0,0,0,0",
            "2147483648,4294967295,0,0,0,0",
            "4294967295,0,0,0,0,0",
            "123456789,3,0,0,0,0",
            "123456789,3,0,0,0,1",
        ],
    ),
    (
        "x y\narray a[3]\nprocedure main\n  y ^= (x == 0) == 7\n",
        &["", "5,0", "0,0", "5,0,1,2,3"],
    ),
    (
        "x\narray a[4]\nprocedure main\n  a[3] += x;\n  if x == 1 then\n    a[4] += x\n  fi x == 1\n",
        &["", "0,0,0,0,0", "1,0,0,0,0", "2,9,8,7,6"],
    ),
];

#[test]
fn stage1_c_matches_recant_run_on_arrays_and_every_operator() {
    for (src, stores) in STORES {
        let file = Temp::with("parity.rc", src);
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

#[test]
fn stage1_refuses_and_accepts_the_programs_the_rust_compiler_does() {
    for src in [
        "x\nprocedure main\n  y += 1\n",
        "x x\nprocedure main\n  skip\n",
        "x\nconst x = 1\nprocedure main\n  skip\n",
        "x\nconst p = 1\nprocedure p\n  skip\nprocedure main\n  call p\n",
        "array a[2]\narray a[3]\nprocedure main\n  skip\n",
        "x\nprocedure p\n  skip\nprocedure p\n  skip\nprocedure main\n  call p\n",
        "x\nprocedure main\n  local x = 0 do skip delocal x = 0\n",
        "x\nprocedure main\n  local t = 0 do local t = 0 do skip delocal t = 0 delocal t = 0\n",
        "x\nprocedure main\n  for x = 0 to 1 do skip rof\n",
        "x\nprocedure main\n  for i = 0 to 1 do for i = 0 to 1 do skip rof rof\n",
        "x\nprocedure main\n  local t = 0 do skip delocal t = 0;\n  x += t\n",
        "x\nprocedure main\n  local t = 0 do skip delocal x = 0\n",
        "x\nprocedure main\n  x += 1u8\n",
        "x\nprocedure main\n  x += 0x\n",
        "x\nprocedure main\n  x += 1__0\n",
        "x\nprocedure main\n  x += 12_\n",
        "x\nprocedure main\n  x += 0b12\n",
        "x\nprocedure main\n  x += 4294967296\n",
        "x\nprocedure main\n  call main\n",
        "x\nprocedure main\n  call q\n",
        "x\nprocedure p\n  skip\n",
        "x\narray a[2]\nprocedure main\n  x += a\n",
        "const N = 1\nx\nprocedure main\n  N += x\n",
        "x\nprocedure main\n  for i = 0 to x do skip rof\n",
        "x\nprocedure main\n  for i = 2 to 1 do skip rof\n",
        "x\narray a[0]\nprocedure main\n  skip\n",
        "x\nconst N = x\nprocedure main\n  skip\n",
        "x\nconst N = 1 / 0\nprocedure main\n  skip\n",
        "x\nprocedure main\n  x += x + 1\n",
        "x\nprocedure main\n  x rotl= x & 3\n",
        "x\narray a[4]\nprocedure main\n  x <=> a[x & 3]\n",
        "x\narray a[4]\nprocedure main\n  x ^= a[x & 3]\n",
        "x\nprocedure main\n  local t = 0 do skip delocal t = t\n",
        "x y\nprocedure main\n  x <=> x\n",
        "x\nprocedure main\n  for i = 0 to 3 do i += 1 rof\n",
        "x\nprocedure main\n  for i = 0 to 3 do i rotl= 1 rof\n",
        "x\nprocedure main\n  for i = 0 to 3 do x <=> i rof\n",
        "x\nprocedure main\n  for i = 0 to 3 do i <=> x rof\n",
        "x\narray a[4]\nprocedure main\n  for i = 0 to 3 do i <=> a[0] rof\n",
        "x\narray a[4]\nprocedure main\n  for i = 0 to 3 do i ^= a[0] rof\n",
        "x\nprocedure main\n  for i = 0 to 3 do burn i rof\n",
        "x\nprocedure main\n  for i = 0 to 3 do in_exch i rof\n",
        "x\nprocedure main\n  for i = 0 to 3 do for j = 0 to 1 do i += j rof rof\n",
        "x y\nprocedure main\n  if x == 0 then x += 1 fi\n",
        "x y\nprocedure main\n  if x == 0 then y += 1 else x += 1 fi\n",
        "x y\nprocedure main\n  if x == 0 then y <=> x fi\n",
        "x y\nprocedure main\n  if x == 0 then burn x fi\n",
        "x y\nprocedure main\n  if x == 0 then in_exch x fi\n",
        "x y\narray a[2]\nprocedure main\n  if x == 0 then x <=> a[0] fi\n",
        "x y\nprocedure main\n  if x == 0 then from y == 0 do x += 1 loop skip until 1 fi\n",
        "x y\nprocedure q\n  x += 1\nprocedure p\n  call q\nprocedure main\n  if x == 0 then uncall p fi\n",
        "x\nprocedure p\n  local t = 0 do if t == 0 then call p fi delocal t = 0\nprocedure main\n  call p\n",
        "x\nprocedure p\n  for i = 0 to 1 do if i == 0 then call p fi rof\nprocedure main\n  call p\n",
        "x y\nprocedure main\n  x rotl= 1 >>$ y\n",
        "x y\nprocedure main\n  x rotr= -(1 << y)\n",
        "x y\nprocedure main\n  x rotl= (1 << y) /$ 3\n",
        "x y\nprocedure main\n  x rotl= 1 %$ 0\n",
        "x y\narray a[4]\nprocedure main\n  x ^= a[1 >>$ y]\n",
        "x y\narray a[4]\nprocedure main\n  a[1 >>$ y] += 1\n",
        "x y\nprocedure main\n  x += y / (1 >>$ y)\n",
        "x y\nprocedure main\n  x += y % (y == 1)\n",
        "x y\nprocedure main\n  x += ((y == 1) & 1) / 2\n",
        "x y\nprocedure main\n  x += (1 >>$ y) >> 2\n",
        "x y\nprocedure main\n  x += y << (y == 1)\n",
        "x y\nprocedure main\n  x += 3 < (1 >>$ y)\n",
        "x y\nprocedure main\n  x += (1 >> y) <$ 3\n",
        "x y\nprocedure main\n  x += (1 >> y) + (1 >>$ y)\n",
        "x y\nprocedure main\n  x += -(1 >> y)\n",
    ] {
        let f = Temp::with("refused.rc", src);
        assert_eq!(emitted(f.path()), None, "{src:?}");
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Diagnostics,
            "{src:?}"
        );
    }
    for src in [
        "x\nprocedure main\n  local t = 0 do skip delocal t = 0;\n  local t = 0 do x += t delocal t = 0\n",
        "x y\nprocedure main\n  x += y + 1;\n  x rotl= y & 3\n",
        "x y\narray a[4]\nprocedure main\n  x <=> a[y & 3];\n  a[x & 3] += x\n",
        "x y\nprocedure main\n  x <=> y\n",
        "x\nprocedure main\n  local t = 0 do t += x delocal t = x\n",
        "x\narray a[4]\nprocedure main\n  for i = 0 to 3 do x += i; a[i] += i; out_commit i rof\n",
        "x y\nprocedure main\n  if x == 0 then y += 1 fi\n",
        "x y\nprocedure main\n  if x == 0 then x += 1 fi x == 1\n",
        "x y\nprocedure main\n  if x == 0 then out_commit x fi\n",
        "x y\nprocedure q\n  y += 1\nprocedure p\n  call q\nprocedure main\n  if x == 0 then uncall p fi\n",
        "x y\nprocedure p\n  for i = 0 to 1 do y += i rof\nprocedure main\n  for i = 0 to 1 do if i then call p fi rof\n",
        "x y\nprocedure main\n  x rotl= 1 >> y;\n  x rotr= y /$ 3;\n  x rotl= (1 << y) / 3\n",
        "x y\narray a[4]\nprocedure main\n  x ^= a[(y == 1) + (1 >> y)]\n",
        "x y\nprocedure main\n  x += y / (1 << y) + ((y == 1) & 2) / 2\n",
        "x y\nprocedure main\n  x += (y < (1 >>$ y)) + ((1 >>$ y) <$ 3)\n",
        "x y\nprocedure main\n  x += ((1 >> y) && (1 >>$ y)) + ((1 >> y) << (1 >>$ y))\n",
        "x y\nprocedure main\n  x += 1 /$ 0\n",
        "x\narray a[4]\nprocedure main\n  a[4] += 1\n",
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
fn stage1_refuses_the_recursive_calls_that_need_a_frame_and_rust_accepts() {
    let rec = "procedure r\n  if n == 0 then\n    skip\n  else\n";
    let fi = "  fi n == 0\n";
    let main = "procedure main\n  call r\n";
    let local = format!(
        "n a\n{rec}    local k = n do\n      n -= 1;\n      call r;\n      n += 1;\n      a += k\n    delocal k = n\n{fi}{main}"
    );
    let index = format!(
        "n a\n{rec}    n -= 1;\n    for i = 1 to 2 do\n      a += i;\n      uncall r\n    rof;\n    n += 1\n{fi}{main}"
    );
    let cycle = format!(
        "n a\n{rec}    local k = n do\n      n -= 1;\n      call q;\n      n += 1;\n      a += k\n    delocal k = n\n{fi}procedure q\n  call r\n{main}"
    );
    for src in [&local, &index, &cycle] {
        let f = Temp::with("frame.rc", src);
        let o = run(stage1(Main::Emit), f.path());
        let at = src
            .find("call r;")
            .or(src.find("uncall r"))
            .or(src.find("call q"));
        let want = format!("refused {}", at.expect("a call"));
        assert!(
            String::from_utf8_lossy(&o.stdout).starts_with(&want),
            "{src}\n{want}: {o:?}"
        );
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    }
    let outside =
        format!("n a\n{rec}    n -= 1;\n    call r;\n    n += 1;\n    a += 1\n{fi}{main}");
    let leaf = "n a\nprocedure q\n  a += n\nprocedure p\n  local k = n do\n    call q\n  delocal k = n\nprocedure main\n  call p\n";
    for (src, store) in [(outside.as_str(), "3,0"), (leaf, "3,0,0")] {
        let f = Temp::with("noframe.rc", src);
        let part = emitted(f.path()).expect("stage 1 accepts the program");
        let n = native(&part);
        let path = f.path().to_str().expect("path");
        let want = recant(&["run", path, "--store", store, "--fuel", "10"]);
        assert_eq!(want.code, Exit::Ok, "{src}: {want:?}");
        let got = exec(n.bin.path(), &["--store", store]);
        assert_eq!(got, (Some(0), want.out.trim_end().to_owned()), "{src}");
    }
}

#[test]
#[ignore = "tier2"]
fn tier2_stage1_c_matches_every_run_line_and_compiles_its_own_source() {
    let _budget = recant_meter_budgets::budget!();
    let mut files = Vec::new();
    sources(&root().join("spec"), &mut files);
    sources(&root().join("selfhost"), &mut files);
    files.sort();
    let mut t = Tally::default();
    for f in &files {
        check(f, &mut t);
    }
    assert!(
        t.files >= 65 && t.forward >= 170 && t.backward >= 128,
        "{t:?}"
    );
    let own = Temp::with("recantc-src.rc", &bundle(None));
    let part = emitted(own.path()).expect("stage 1 compiles its own source");
    let stage2 = native(&part);
    let o = Command::new(stage2.bin.path())
        .args(["--input-file", own.path().to_str().expect("path")])
        .args(["--output-bytes", "--quiet"])
        .output()
        .expect("run stage 2");
    assert_eq!(o.status.code(), Some(0));
    assert!(o.stdout == part.as_bytes(), "stage 2 writes other C");
}
