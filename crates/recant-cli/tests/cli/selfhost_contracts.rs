use crate::selfhost::{Main, run, stage1};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{first_diagnostic, marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const LEDGER: &str = "const HALF = 16
struct Acc { sum, u8 hits }
struct Acc acc
x y n
array tab[4]

procedure bump(v, struct Acc a)
  requires a.hits < 200
  ensures a.sum == old(a.sum) + v
  ensures a.hits == old(a.hits) + 1
  a.sum += v;
  a.hits += 1

procedure triple(k, r)
  requires r == 0
  ensures r == k * 3 && k == old(k)
  for j = 1 to 3 do
    r += k
  rof

procedure main
  requires n < HALF
  ensures x == old(x)
  ensures y - old(y) == old(tab[0]) + x * 3
  ensures tab[1] == old(tab[1])
  local u = 0 do
    u ^= tab[0];
    y += u;
    u ^= tab[0]
  delocal u = 0;
  local t = 0 do
    call triple(x, t);
    y += t;
    uncall triple(x, t)
  delocal t = 0;
  local i = 0 do
    from i == 0
      invariant i <= n && old(n) == n
      decreases n - i
    do
      skip
    loop
      call bump(x, acc);
      i += 1
    until i == n
  delocal i = n
";

fn vars(file: &std::path::Path) -> usize {
    let mir = recant(&["mir".as_ref(), file.as_os_str()]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    let first = mir.out.lines().next().expect("a vars line");
    first.split_whitespace().skip(1).count()
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_c_matches_recant_run_on_contract_programs_forward_and_backward() {
    let file = Temp::with("contracts.rc", LEDGER);
    let part = emitted(file.path()).expect("stage 1 accepts the program");
    let n = native(&part);
    let count = vars(file.path());
    for seed in [1u32, 4, 9] {
        let mut words: Vec<String> = (0..count).map(|_| "0".to_owned()).collect();
        words[0] = (seed * 5).to_string();
        words[1] = (seed % 3).to_string();
        words[2] = (seed * 7).to_string();
        words[3] = (seed + 1).to_string();
        words[4] = (seed % 4).to_string();
        words.extend((0..4).map(|i| (seed * 11 + i).to_string()));
        let store = words.join(",");
        let path = file.path().to_str().expect("path");
        let want = recant(&[
            "run", path, "--store", &store, "--fuel", "100000", "--budget", "100000",
        ]);
        assert_eq!(want.code, Exit::Ok, "{store}: {want:?}");
        let got = exec(n.bin.path(), &["--store", &store]);
        assert_eq!(got, (Some(0), want.out.trim_end().to_owned()), "{store}");
        let end = got.1.trim_matches(['[', ']']).replace(" m [", ",");
        let end = end.replace(']', "").replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        let rust = recant(&[
            "run",
            path,
            "--backward",
            "--store",
            &end,
            "--fuel",
            "100000",
            "--budget",
            "100000",
        ]);
        assert_eq!(back, (Some(0), rust.out.trim_end().to_owned()), "{end}");
    }
}

const G: &str =
    "x y\nu8 b\narray a[4]\nstruct S { u32 f, u8 g, array h[2] }\nstruct S s\nconst K = 3\n";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_contract_errors_where_the_rust_compiler_does() {
    let m = format!("{G}procedure main\n");
    let p = format!("{G}procedure p(u)\n");
    let call = "procedure main\n  call p(y)\n";
    let q = "bool q\nx\narray a[2]\nprocedure main\n";
    let ones = vec!["1"; 1000].join(" + ");
    let cases = [
        format!("{m}  requires @z == 0\n  x += 1\n"),
        format!("{p}  requires @x == 0\n  u += 1\n{call}"),
        format!("{p}  ensures u == @a[0]\n  u += 1\n{call}"),
        format!("{p}  ensures u == old(@s.f)\n  u += 1\n{call}"),
        format!("{m}  requires @old(x) == 0\n  x += 1\n"),
        format!("{m}  requires a[@old(x)] == 0\n  x += 1\n"),
        format!("{m}  ensures @old(K) == 3\n  x += 1\n"),
        format!("{m}  ensures @x += 1\n  x += 1\n"),
        format!("{m}  ensures @x <=> y\n  x += 1\n"),
        format!("{m}  ensures @x = 1\n  x += 1\n"),
        format!("{m}  ensures @s.f <=> x\n  x += 1\n"),
        format!("{m}  ensures a[1] @^= x\n  x += 1\n"),
        format!("{m}  ensures a[0] @= x\n  x += 1\n"),
        format!("{m}  ensures x <=> a@[1]\n  x += 1\n"),
        format!("{m}  ensures x <=> y @+ 1\n  x += 1\n"),
        format!("{m}  ensures x @<=> (y)\n  x += 1\n"),
        format!("{m}  ensures @b == 300\n  x += 1\n"),
        format!("{m}  ensures @b\n  x += 1\n"),
        format!("{m}  ensures @-b == 0\n  x += 1\n"),
        format!("{m}  ensures @b == x\n  x += 1\n"),
        format!("{m}  ensures @s == old(s)\n  x += 1\n"),
        format!("{m}  ensures s.@z == 0\n  x += 1\n"),
        format!("{m}  ensures @a == 0\n  x += 1\n"),
        format!("{m}  ensures @S == 0\n  x += 1\n"),
        format!("{q}  ensures a[@q] == 0\n  x += 1\n"),
        format!("{m}  ensures y == 0\n  ensures @z == 1\n  x += 1\n"),
        format!("{m}  ensures @z == 0\n  b += 300\n"),
        format!(
            "{G}procedure t(struct S r, u)\n  ensures r.f == @old(r.f) + u\n  r.f += 1\nprocedure main\n  call t(s, x)\n"
        ),
        format!("{G}procedure r\n  @b += 300\nprocedure main\n  ensures z == 0\n  call r\n"),
        format!("{m}  ensures x @== {ones}\n  x += 1\n"),
        format!("{m}  @ensures old(x + 1) == 1\n  x += 1\n"),
        format!("{m}  @ensures old x == 1\n  x += 1\n"),
        format!("{m}  ensures x @== old(1)\n  x += 1\n"),
        format!("{m}  ensures x == y @+ old(a[x + 1) + 1\n  x += 1\n"),
        format!("{m}  @ensures (x\n  x += 1\n"),
        format!("{m}  ensures x == 1 @== 2\n  x += 1\n"),
        format!("{m}  requires x == 1@;\n  x += 1\n"),
        "x\nprocedure q\n  requires x == 1\n@procedure main\n  skip\n".into(),
        format!("{m}  ensures f@(x) == 1\n  x += 1\n"),
        format!("{m}  from x == 0 invariant @do x += 1 until x == 4\n"),
        format!("{m}  from x == 0 invariant @x += 1 do x += 1 until x == 4\n"),
        format!("{m}  from x == 0 invariant @z == 0 do x += 1 until x == 4\n"),
        format!("{m}  from x == 0 decreases 4 - x @decreases x do x += 1 until x == 4\n"),
        "bool q\nx\nprocedure main\n  from x == 0 decreases @q do x += 1 until x == 4\n".into(),
        format!("{m}  from x == 0 invariant old(x @+ 1) == 0 do x += 1 until x == 4\n"),
        format!("{m}  from x == 0 invariant old(@1) == 0 do x += 1 until x == 4\n"),
        format!("{m}  from x == 0 invariant (x @do x += 1 until x == 4\n"),
        format!(
            "{m}  for i = 0 to 2 do skip rof;\n  from x == 0 invariant @i == 0 do x += 1 until x == 4\n"
        ),
        format!(
            "{p}  from u == 0 invariant @y == 0 do u += 1 until u == 4\nprocedure main\n  call p(x)\n"
        ),
        "@invariant\nprocedure main\n  skip\n".into(),
        "x\nprocedure main\n  x += @decreases\n".into(),
    ];
    for case in &cases {
        let (src, at) = marked(case);
        assert_eq!(first_diagnostic(&src), Some(at), "{src}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_the_contract_neighbours_the_rust_compiler_accepts() {
    let m = format!("{G}procedure main\n");
    let p = format!("{G}procedure p(u)\n");
    let ones = vec!["1"; 999].join(" + ");
    for src in [
        format!("{m}  requires x == 0\n  ensures x == old(x) + 1\n  x += 1\n"),
        format!(
            "{p}  requires u < K\n  ensures u == old(u) + 1\n  u += 1\nprocedure main\n  call p(y)\n"
        ),
        format!(
            "{G}procedure t(struct S r, u)\n  ensures r.f == old(r.f) + 0\n  ensures r.h[1] == old(r.h[1])\n  r.f += 1\nprocedure main\n  call t(s, x)\n"
        ),
        format!(
            "{m}  ensures s.f == old(s.f) && s.h[0] == old(s.h[0])\n  ensures a[old(x) & 3] == old(a[old(x) & 3])\n  x += 1\n"
        ),
        format!(
            "{m}  ensures !(x == 1) | (y <$ 2)\n  ensures (x == 1) * 3\n  ensures x / 0 == x /$ 0\n  ensures x\n  x += 1\n"
        ),
        format!("{m}  ensures x >>$ 1 == 0 || x <=$ 2\n  x += 1\n"),
        format!(
            "{m}  local t = 0 do\n    from x == 0 invariant t == 0 && old(y) == y decreases 4 - x do x += 1 until x == 4\n  delocal t = 0\n"
        ),
        format!(
            "{m}  for i = 0 to 2 do from x == 0 invariant i < 3 decreases x == 1 do x += 1 until x == 4 rof\n"
        ),
        format!("{m}  ensures x == {ones}\n  x += 1\n"),
        format!("{m}  requires x == 1 ensures y == 2 x += 1\n"),
    ] {
        let f = Temp::with("accepted.rc", &src);
        assert_eq!(
            recant(&["check".as_ref(), f.path().as_os_str()]).code,
            Exit::Ok,
            "{src}"
        );
        assert!(emitted(f.path()).is_some(), "{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_prints_contract_programs_without_the_clauses_and_the_same_rmir() {
    let file = Temp::with("contracts.rc", LEDGER);
    let o = run(stage1(Main::Print), file.path());
    assert_eq!(o.status.code(), Some(0), "{o:?}");
    let text = String::from_utf8(o.stdout).expect("utf-8");
    assert!(
        !text.contains("ensures") && !text.contains("invariant"),
        "{text}"
    );
    let out = Temp::with("printed.rc", &text);
    let (a, b) = (
        recant(&["mir".as_ref(), file.path().as_os_str()]),
        recant(&["mir".as_ref(), out.path().as_os_str()]),
    );
    assert_eq!((a.code, &a.out), (Exit::Ok, &b.out), "{a:?} {b:?}");
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_ed27_contracts_with_len_const_fn_and_record_len() {
    let head = "edition \"2027\"\nstruct Inner { d: [u32; 4], x: u32 }\nstruct Outer { inner: Inner, a: [u64; 3] }\nv: Outer\ng: [u32; 6]\nx: u32\nout: u32\nconst fn f() -> u32 { 6 }\nconst fn rlen() -> u32 { len(v.a) }\n";
    let accepted = [
        (
            format!("{head}fn main()\n  requires x < len(g)\n{{\n  out += 1\n}}\n"),
            ["0,0,0", "0,2,1"],
        ),
        (
            format!("{head}fn main()\n  requires x < f()\n{{\n  out += 1\n}}\n"),
            ["0,0,0", "0,2,1"],
        ),
        (
            format!("{head}fn main()\n  ensures out < len(g)\n{{\n  out += 1\n}}\n"),
            ["0,0,0", "0,0,1"],
        ),
        (
            format!("{head}fn main()\n  ensures out == old(out) + len(g)\n{{\n  out += 6\n}}\n"),
            ["0,0,0", "0,0,3"],
        ),
        (
            format!(
                "{head}fn main() {{\n  from x == 0 invariant x <= len(g) decreases len(g) - x {{\n    x += 1\n  }} until x == 6\n}}\n"
            ),
            ["0,0,0", "0,0,1"],
        ),
        (
            format!(
                "{head}fn main() {{\n  from x == 0 invariant x <= f() decreases f() - x {{\n    x += 1\n  }} until x == 6\n}}\n"
            ),
            ["0,0,0", "0,0,1"],
        ),
        (
            format!("{head}fn main()\n  requires out < rlen()\n{{\n  out += 1\n}}\n"),
            ["0,0,0", "0,0,1"],
        ),
    ];
    for (src, stores) in &accepted {
        let f = Temp::with("ed27-contract-len.rc", src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused: {src}"));
        let n = native(&part);
        let path = f.path().to_str().expect("path");
        let mir = recant(&["mir", path]);
        assert_eq!(mir.code, Exit::Ok, "{mir:?}");
        let nvars = mir.out.lines().next().expect("vars").split(' ').count() - 1;
        for store in stores {
            assert_eq!(store.split(',').count(), nvars, "{src}: {store}");
            let want = recant(&[
                "run", path, "--store", store, "--fuel", "100000", "--budget", "100000",
            ]);
            assert_eq!(want.code, Exit::Ok, "{src} {store}: {want:?}");
            let want_out = want.out.trim_end().to_owned();
            let got = exec(n.bin.path(), &["--store", store]);
            assert_eq!(got, (Some(0), want_out.clone()), "{src} {store}");
            let end = want_out.replace("] m [", ",").replace(['[', ']', ' '], "");
            let back_want = recant(&[
                "run",
                path,
                "--backward",
                "--store",
                &end,
                "--fuel",
                "100000",
                "--budget",
                "100000",
            ]);
            assert_eq!(back_want.code, Exit::Ok, "{src} {end}: {back_want:?}");
            let back_got = exec(n.bin.path(), &["--backward", "--store", &end]);
            assert_eq!(
                back_got,
                (Some(0), back_want.out.trim_end().to_owned()),
                "{src} {end}"
            );
        }
    }
    let glen = format!("{head}fn main()\n  requires x < @g.len()\n{{\n  skip\n}}\n");
    let (src, at) = marked(&glen);
    assert_eq!(first_diagnostic(&src), Some(at), "check: {src}");
    assert_eq!(refused_at(&src), Some(at), "stage 1: {src}");
    for fail_closed in [
        format!("{head}fn main()\n  requires out < len(v.a)\n{{\n  skip\n}}\n"),
        format!("{head}fn main()\n  requires out < len(v.inner.d)\n{{\n  skip\n}}\n"),
    ] {
        let f = Temp::with("ed27-contract-closed.rc", &fail_closed);
        assert!(
            emitted(f.path()).is_none(),
            "stage 1 must not accept: {fail_closed}"
        );
    }
}
