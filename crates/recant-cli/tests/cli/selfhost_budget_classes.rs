use crate::selfhost_budget::refused_at_hash;
use crate::selfhost_cgen::accept_all;
use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const L: &str = "const C = 2\nx y z\narray q[4]\n";
const LF: &str = "procedure f(a, b)\n  a ^= q[b];\n  local t = b do\n    a += t\n  delocal t = b\n";
const LMAIN: &str = "procedure main\n  for i = 0 to 2 do\n    if y == 0 then\n      x += i\n    else\n      z += 1;\n      z -= 1\n    fi y == 0\n  rof;\n  call f(x, y);\n  with let t = y; t rotl= 3 do\n    q[C] ^= t\n  end;\n  uncall f(z, y)\n";
const E: &str = "edition \"2027\"\nconst C = 2\nx: u32\ny: u32\nz: u32\nq: [u32; 4]\n";
const EG: &str =
    "fn g<const N: u32>(o: &mut u32) {\n  for i in 0..N {\n    o += 1\n  }\n  o <=> q[N]\n}\n";
const EH: &str = "fn h(o: &mut u32) {\n  with {\n    let t: u32 = y\n    if t == 0 {\n      cant g::<1>(&mut z)\n    }\n  } {\n    o ^= t\n  }\n  assert y < 9\n}\n";
const EMAIN: &str = "fn main() {\n  cant h(&mut x)\n  recant g::<3>(&mut y)\n  q[z] += x\n}\n";
const DMAIN: &str = "procedure main\n  x += y\n";

fn legacy(f: &str, main: &str) -> String {
    format!("{L}{f}\n{LF}{main}\n{LMAIN}")
}

fn modern(g: &str, h: &str, main: &str) -> String {
    format!("{E}{g}\n{EG}{h}\n{EH}{main}\n{EMAIN}")
}

fn budget(d: u32, m: u32, c: u32) -> String {
    format!("#[budget(data <= {d}, memory <= {m}, control <= {c})]")
}

fn denied(run: &str) -> String {
    format!("x y\n#[deny(thermodynamic_loss)]\n{DMAIN}{run}")
}

fn runs_match(src: &str, memory: usize, heads: &[&[u32]]) {
    let f = Temp::with("classes.rc", src);
    let part = emitted(f.path()).expect("stage 1 accepts the program");
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    let vars = recant(&["mir", path]).out;
    let width = vars.lines().next().expect("vars").split(' ').count() - 1 + memory;
    for head in heads {
        let store = (0..width)
            .map(|i| head.get(i).copied().unwrap_or(0).to_string())
            .collect::<Vec<_>>()
            .join(",");
        let got = exec(n.bin.path(), &["--store", &store]);
        assert_eq!(got, (Some(0), rust_run(path, &store, false)), "{store}");
        let end = got
            .1
            .trim_matches(['[', ']'])
            .replace(", ", ",")
            .replace("] m [", ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_class_budgets_at_check_worst_case_and_its_runs_match() {
    let main = format!(
        "{}\n#[budget(parks <= 0, io <= 0, erased_bits <= 0)]",
        budget(23, 4, 45)
    );
    let l = legacy(&budget(3, 1, 9), &main);
    runs_match(&l, 4, &[&[0, 0, 0], &[1, 0, 7], &[5, 3, 4294967295]]);
    let m = modern(&budget(7, 1, 13), &budget(11, 2, 31), &budget(19, 5, 55));
    runs_match(&m, 4, &[&[0, 0, 0], &[4, 0, 2], &[1, 2, 3]]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_class_budgets_with_const_and_spare_limits() {
    let f = "fn f() {\n  x += 1\n}\nfn main() {\n  cant f()\n}\n";
    accept_all(&[
        format!("{E}#[budget(data <= 1)]\n{f}"),
        format!("{E}#[budget(erased_bits <= 0, parks <= 0)]\n{f}"),
        format!(
            "{E}const D = 1\nconst K: u32 = 9\n#[budget(data <= D, control <= K, memory <= 0x0)]\n{f}"
        ),
        legacy(
            "#[budget(data <= 4, memory <= 2, control <= 10, io <= 3)]",
            "#[budget(data <= 24)]",
        ),
        modern(
            "#[budget(data <= 8)]",
            "#[budget(control <= 31, parks <= 1)]",
            "",
        ),
        format!(
            "{E}#[budget(data <= N)]\nfn f<const N: u32>() {{\n  x += 1\n}}\nfn main() {{\n  cant f::<3>()\n}}\n"
        ),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_class_budgets_one_under_check_worst_case_at_the_attribute() {
    let mut cases = Vec::new();
    for (d, m, c) in [(2, 1, 9), (3, 0, 9), (3, 1, 8)] {
        cases.push(legacy(&budget(d, m, c), ""));
    }
    for (d, m, c) in [(22, 4, 45), (23, 3, 45), (23, 4, 44)] {
        cases.push(legacy("", &budget(d, m, c)));
    }
    for (d, m, c) in [(6, 1, 13), (7, 0, 13), (7, 1, 12)] {
        cases.push(modern(&budget(d, m, c), "", ""));
    }
    for (d, m, c) in [(18, 5, 55), (19, 4, 55), (19, 5, 54)] {
        cases.push(modern("", "", &budget(d, m, c)));
    }
    refused_at_hash(&cases, Exit::Diagnostics);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_class_budgets_it_cannot_prove_at_the_attribute() {
    let lf = "procedure f\n  x += 1\nprocedure main\n  call f\n";
    let ef = "fn f() {\n  x += 1\n}\nfn main() {\n  cant f()\n}\n";
    let lmain = "procedure main\n  x += 1\n";
    refused_at_hash(
        &[
            format!("{L}#[budget(fanouts <= 100)]\n{lf}"),
            format!("{L}#[budget(data <= 9)]\nprocedure f\n  y ^= x;\n  burn y\n{lmain}"),
            format!(
                "{L}#[budget(data <= 9)]\nprocedure f\n  from x == 0 do\n    skip\n  loop\n    x += 1\n  until x == 3\n{lmain}"
            ),
            format!(
                "{L}#[budget(data <= 9)]\nprocedure f\n  if 1 then\n    x += 1\n  fi y == 0\n{lmain}"
            ),
            format!("{L}#[budget(control <= 9)]\nprocedure f\n  assert 1\n{lmain}"),
            format!(
                "{E}#[budget(data <= 9)]\nfn f() {{\n  y ^= x\n  burn y\n}}\nfn main() {{\n  cant f()\n}}\n"
            ),
            format!("{E}#[budget(data <= 1, fanouts <= 9)]\n{ef}"),
            format!("{L}#[deny(thermodynamic_loss)]\nprocedure main\n  x <=> q[1]\n"),
            denied("// run: [1, 2] -> [3, 2] with fuel 9\n"),
            denied("// run: [1234567890, 2] -> [1234567892, 2]\n"),
        ],
        Exit::Ok,
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_deny_where_check_refuses_at_the_attribute() {
    refused_at_hash(
        &[
            "x y\nprocedure f\n  x += 1\n#[deny(thermodynamic_loss)]\nprocedure main\n  if y == 0 then\n    call f\n  fi y == 0\n".to_string(),
            "x y\n#[deny(thermodynamic_loss)]\nprocedure f\n  x += y\nprocedure main\n  call f\n".to_string(),
        ],
        Exit::Diagnostics,
    );
    refused_at_hash(
        &[
            denied("// run: [1] -> [3, 2]\n"),
            denied("// run: [1, 2, 3] -> [3, 2, 3]\n"),
            denied("// run: [1, 2] -> [3, 2] with params x\n"),
            denied("// run: garbage\n"),
            denied("// run:"),
        ],
        Exit::Usage,
    );
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_accepts_deny_on_a_straight_line_main_and_its_runs_match() {
    let legacy = "// run: [1, 2, 0x80000000] -> [3, 2, 0]\n// run: [0, 0, 0] -> stop SAssert\nx y z\n#[deny(thermodynamic_loss)]\nprocedure main\n  x += y;\n  z ^= x <$ y;\n  y <=> z;\n  x -= z >>$ 3\n";
    runs_match(
        legacy,
        0,
        &[&[1, 2, 2147483648], &[0, 0, 0], &[4294967295, 7, 9]],
    );
    let modern = "edition \"2027\"\nx: u32\ny: u32\n// run: [5, 7] -> [12, 7]\n#[deny(thermodynamic_loss)]\n#[budget(data <= 2, control <= 1)]\nfn main() {\n  x += y\n  y ^= x << 1\n}\n";
    runs_match(modern, 0, &[&[5, 7], &[0, 0], &[4294967295, 1]]);
}

const TE: &str = "edition \"2027\"\nx: u32\ny: u32\nz: u32\nb: u8\nc: u8\nfn g(o: &mut u32) {\n  o += 1\n}\nfn h() {\n  y += 1\n}\n";

fn token(setup: &str, d: u32, c: u32) -> String {
    let body = if setup.contains("u8") {
        "c ^= t"
    } else {
        "x ^= t"
    };
    format!(
        "{TE}#[budget(data <= {d}, control <= {c})]\nfn f() {{\n  with {{\n{setup}  }} {{\n    {body}\n  }}\n}}\nfn main() {{\n  cant f()\n}}\n"
    )
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_with_setup_ifs_whose_branches_write_the_condition_at_the_attribute() {
    let t = "    let t: u32 = y\n";
    let mut cases = vec![
        "x y\n#[budget(data <= 9, control <= 9)]\nprocedure f\n  with\n    let t = y;\n    if t == 0 then\n      t += 1\n    fi\n  do\n    x ^= t\n  end\nprocedure main\n  call f\n".to_string(),
        token(&format!("{t}    if t == 0 {{\n      t += 1\n    }}\n"), 9, 9),
    ];
    for (setup, d, c) in [
        ("    if t == 0 {\n      t += 1\n    }\n", 10, 12),
        (
            "    if t == 0 {\n      z += 1\n    } else {\n      t += 1\n    }\n",
            10,
            12,
        ),
        (
            "    for i in 0..2 {\n      if t == 0 {\n        t += 1\n      }\n    }\n",
            20,
            32,
        ),
        (
            "    if t == 0 {\n      if z == 0 {\n        t += 1\n      }\n    }\n",
            10,
            16,
        ),
        (
            "    if t == 0 {\n      t += 1\n    }\n    if t == 1 {\n      t += 2\n    }\n",
            14,
            16,
        ),
        ("    if t == 0 {\n      cant g(&mut t)\n    }\n", 10, 16),
        (
            "    let u: u32 = z\n    if t == u {\n      u += 1\n    }\n",
            14,
            16,
        ),
    ] {
        cases.push(token(&format!("{t}{setup}"), d, c));
    }
    cases.push(token(
        "    let t: u8 = b\n    if t == 0 {\n      t += 1\n    }\n",
        10,
        12,
    ));
    cases.push(token(
        "    let t: u32 = z\n    if y == 0 {\n      cant h()\n    }\n",
        10,
        16,
    ));
    refused_at_hash(&cases, Exit::Diagnostics);
}
