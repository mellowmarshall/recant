use crate::selfhost::root;
use crate::selfhost_cgen::{accept_all, refuse_all};
use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::refused_at;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\nconst C = 3\nconst W: u64 = 3\nx: u32\ny: u32\n";
const F: &str = "fn f() {\n  x += 1\n}\n";
const MAIN: &str = "fn main() {\n  cant f()\n}\n";
const L: &str = "const C = 3\nx y\n";
const P: &str = "procedure f\n  x += 1\n";
const LMAIN: &str = "procedure main\n  call f\n";

fn check_code(src: &str) -> Exit {
    let f = Temp::with("budget.rc", src);
    recant(&["check".as_ref(), f.path().as_os_str()]).code
}

pub(crate) fn refused_at_hash(cases: &[String], check: Exit) {
    let mut bad = Vec::new();
    for src in cases {
        let at = src.find('#').expect("an attribute");
        let (c, s) = (check_code(src), refused_at(src));
        if c != check || s != Some(at) {
            bad.push(format!("{src:?} check {c:?} stage1 {s:?} want {at}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_budget_attribute_errors_where_the_rust_compiler_does() {
    let m = |attr: &str| format!("{E}{attr}\n{F}{MAIN}");
    let l = |attr: &str| format!("{L}{attr}\n{P}{LMAIN}");
    let mut cases = Vec::new();
    for at in [m, l] {
        cases.extend([
            at("#[budget(@bogus <= 0)]"),
            at("#[budget(erased_bits <= 0, @io_bits <= 0)]"),
            at("#[budget(@erased <= Q)]"),
            at("#[budget(erased_bits <= @Q)]"),
            at("#[budget(erased_bits <= @x)]"),
            at("#[budget(erased_bits <= @f)]"),
            at("#[budget(erased_bits <= @4294967296)]"),
            at("#[budget(erased_bits <= @0x)]"),
            at("#[budget(erased_bits @< 0)]"),
            at("#[budget(erased_bits <= 0@]"),
            at("#[budget @erased_bits <= 0]"),
            at("#@(budget(erased_bits <= 0))"),
            at("#[budget(@)]"),
            at("#[budget(erased_bits <= 0, @)]"),
            at("#[budget(erased_bits <= 0 @data <= 1)]"),
            at("#[budget(erased_bits <= (1) @data <= 1)]"),
            at("@#[budget(foo)]"),
            at("@#[deny(bogus)]"),
            at("@#[other(erased_bits <= 0)]"),
            at("@#[deny(erased_bits <= 0)]"),
        ]);
    }
    cases.extend([
        format!("{E}#[budget(erased_bits <= @W)]\n{F}{MAIN}"),
        format!("{E}#[budget(erased_bits <= 0)]\n@z: u32\n{F}{MAIN}"),
        format!("{E}{F}{MAIN}#[budget(erased_bits <= 0)]@"),
        format!("{E}{F}fn main() {{\n  @#[budget(erased_bits <= 0)]\n  cant f()\n}}\n"),
        format!("{E}fn g() {{\n  x += @q\n}}\n#[budget(erased_bits <= 0)]\n{F}{MAIN}"),
        format!("{E}fn g() {{\n  x += q\n}}\n#[budget(@bogus <= 0)]\n{F}{MAIN}"),
        format!("{L}#[budget(erased_bits <= 0)]\n@z\n{P}{LMAIN}"),
        format!("{L}{P}{LMAIN}#[budget(erased_bits <= 0)]@"),
        format!("{L}{P}procedure main\n  @#[budget(erased_bits <= 0)]\n  call f\n"),
        format!("{L}{P}procedure main\n  call f;\n  @#[budget(erased_bits <= 0)]\n  call f\n"),
        format!("{L}procedure g\n  x += 1 +\n@#[budget(erased_bits <= 0)]\n{P}{LMAIN}"),
        format!("{L}procedure g\n  x += q\n#[budget(erased_bits <= @Q)]\n{P}{LMAIN}"),
    ]);
    refuse_all(&cases);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_erased_bits_budgets_that_check_proves_and_matches_its_runs() {
    let file = root().join("spec/lang/ed2027/static_budgets.rc");
    let part = emitted(&file).expect("stage 1 accepts the program");
    let n = native(&part);
    let path = file.to_str().expect("path");
    let vars = recant(&["mir", path]).out;
    let width = vars.lines().next().expect("vars").split(' ').count() - 1;
    for seed in [0u32, 9, 4294967295] {
        let head = [seed, seed.wrapping_mul(3), seed ^ 5];
        let store = (0..width)
            .map(|i| head.get(i).copied().unwrap_or(0).to_string())
            .collect::<Vec<_>>()
            .join(",");
        let got = exec(n.bin.path(), &["--store", &store]);
        assert_eq!(got, (Some(0), rust_run(path, &store, false)), "{store}");
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
    }
    let g = "fn g<const N: u32>() {\n  for i in 0..N {\n    cant f()\n  }\n}\n";
    accept_all(&[
        format!("{E}#[budget(erased_bits <= 0)]\n{F}{MAIN}"),
        format!(
            "{E}#[budget(erased_bits <= C, erased_bits <= 0x10)]\n#[budget(erased_bits <= 0)]\n{F}{MAIN}"
        ),
        format!("{E}#[budget(erased_bits <= C * 2)]\n{F}{MAIN}"),
        format!("{E}#[budget(erased_bits <= (1))]\n{F}{MAIN}"),
        format!(
            "{E}{F}#[budget(erased_bits <= N)]\n{g}fn main() {{\n  cant g::<3>()\n  recant g::<1>()\n}}\n"
        ),
        format!(
            "{E}#[budget(erased_bits <= 0)]\n{F}#[budget(erased_bits <= 0)]\nfn h() {{\n  for i in 0..4 {{\n    for j in 0..=2 {{\n      cant f()\n    }}\n  }}\n  with {{\n    let t: u32 = x\n  }} {{\n    y += t\n  }}\n}}\nfn main() {{\n  cant h()\n  recant h()\n}}\n"
        ),
        format!(
            "{L}#[budget(erased_bits <= 0)]\n{P}#[budget(erased_bits <= C)]\nprocedure main\n  for i = 0 to 9 do\n    if y == 0 then\n      call f\n    else\n      uncall f\n    fi y == 0;\n    local t = i do\n      y += t\n    delocal t = i\n  rof\n"
        ),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_every_budget_that_check_refuses_at_its_attribute() {
    let rec = "fn f() {\n  if x == 0 {\n    cant g()\n  }\n}\nfn g() {\n  cant f()\n}\n";
    let big = "fn f() {\n  for i in 0..65536 {\n    for j in 0..65536 {\n      for k in 0..65536 {\n        for l in 0..65536 {\n          x += 1\n        }\n      }\n    }\n  }\n}\n";
    refused_at_hash(
        &[
            format!("{E}#[budget(erased_bits <= 0)]\nfn f() {{\n  burn x\n}}\n{MAIN}"),
            format!(
                "{E}{F}#[budget(erased_bits <= 0)]\nfn g() {{\n  cant f()\n  burn y\n}}\n{MAIN}"
            ),
            format!(
                "{E}fn h() {{\n  burn x\n}}\n#[budget(erased_bits <= 0)]\nfn f() {{\n  cant h()\n}}\n{MAIN}"
            ),
            format!("{E}#[budget(erased_bits <= 0)]\n{big}{MAIN}"),
            format!("{E}#[budget(erased_bits <= 0)]\n{rec}{MAIN}"),
            format!(
                "{E}#[budget(erased_bits <= 0)]\nfn f<const N: u32>() {{\n  if N == 2 {{\n    burn x\n  }}\n}}\nfn main() {{\n  cant f::<3>()\n}}\n"
            ),
            format!("{E}#[deny(thermodynamic_loss)]\n{F}{MAIN}"),
            format!("{L}#[budget(erased_bits <= 0)]\nprocedure f\n  burn x\n{LMAIN}"),
            format!(
                "{L}#[budget(erased_bits <= 0)]\nprocedure f\n  if x != 0 then\n    x -= 1;\n    call f\n  fi x != 0\n{LMAIN}"
            ),
            format!("{L}#[budget(data <= 0)]\n{P}{LMAIN}"),
        ],
        Exit::Diagnostics,
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_valid_budgets_it_cannot_prove_at_their_attribute() {
    let from = "procedure f\n  from x == 0 do\n    skip\n  loop\n    x += 1\n  until x == 10\n";
    let rec = "procedure f\n  if x == 0 then\n    skip\n  else\n    x -= 1;\n    call f;\n    x += 1\n  fi x == 0\n";
    refused_at_hash(
        &[
            format!("{E}#[budget(fanouts <= 1)]\n{F}{MAIN}"),
            format!("{E}#[budget(erased_bits <= -1)]\n{F}{MAIN}"),
            format!("{E}const B: u8 = 3\n#[budget(erased_bits <= B)]\n{F}{MAIN}"),
            format!("{E}#[budget(erased_bits <= 64)]\nfn f() {{\n  burn x\n}}\n{MAIN}"),
            format!(
                "{E}#[budget(erased_bits <= 0)]\nfn f() {{\n  for i in 0..4294967295 {{\n    x += 1\n  }}\n}}\n{MAIN}"
            ),
            format!("{E}#[deny(thermodynamic_loss)]\nfn f() {{\n  burn x\n}}\n{MAIN}"),
            format!("{L}#[budget(erased_bits <= 0)]\n{from}{LMAIN}"),
            format!("{L}#[budget(erased_bits <= 0)]\n{rec}{LMAIN}"),
        ],
        Exit::Ok,
    );
}
