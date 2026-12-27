use crate::selfhost_emit::emitted;
use crate::selfhost_mempark::file_runs_match;
use crate::selfhost_params::{file_diagnostic, file_refused_at, marked};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

struct Set {
    root: Temp,
    src: String,
    _mods: Vec<Temp>,
}

fn name(t: &Temp) -> String {
    let n = t.path().file_name().expect("a file name");
    n.to_str().expect("utf-8").to_owned()
}

fn set<S: AsRef<str>>(root: &str, mods: &[S]) -> (Set, Option<usize>) {
    let r = Temp::new("root.rc");
    let ts: Vec<Temp> = mods.iter().map(|_| Temp::new("mod.rc")).collect();
    let fill = |s: &str| {
        let mut s = s.replace("{r}", &name(&r));
        for (i, t) in ts.iter().enumerate().rev() {
            s = s.replace(&format!("{{{i}}}"), &name(t));
        }
        s
    };
    for (t, m) in ts.iter().zip(mods) {
        std::fs::write(t.path(), fill(m.as_ref())).expect("write a module");
    }
    let src = fill(root);
    let (src, at) = match src.contains('@') {
        true => {
            let (s, at) = marked(&src);
            (s, Some(at))
        }
        false => (src, None),
    };
    std::fs::write(r.path(), &src).expect("write the root");
    let s = Set {
        root: r,
        src,
        _mods: ts,
    };
    (s, at)
}

fn refuse_sets(cases: &[(&str, &[&str])]) {
    let mut bad = Vec::new();
    for (root, mods) in cases {
        let (s, at) = set(root, mods);
        let at = at.expect("a marker");
        let c = file_diagnostic(s.root.path(), &s.src);
        let r = file_refused_at(s.root.path());
        if c != Some(at) || r != Some(at) {
            bad.push(format!("{root:?} marker {at} check {c:?} stage1 {r:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

const ROOT: &str = "@import \"{0}\"\nx\nprocedure main\n  call q(x)\n";
const ROOT2: &str = "@import \"{0}\"\nimport \"{1}\"\nx\nprocedure main\n  call q(x)\n";
const Q: &str = "procedure q(a)\n  a += 1\n";
const F: &str = "procedure f(a)\n  a += 1\n";
const DUP: &str = "procedure g(a)\n  a += 1\nprocedure g(a)\n  a += 3\n";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_a_procedure_declared_twice_in_an_aliased_module_where_check_does() {
    let one = "@import \"{0}\" as a\nx\nprocedure main\n  x += 1\n";
    let flat = "@import \"{0}\" as a\nimport \"{1}\"\nx\nprocedure main\n  call f(x)\n";
    let two = "import \"{1}\"\n@import \"{0}\" as a\nimport \"{0}\" as b\nx\nprocedure main\n  call f(x)\n";
    let with_main = format!("{DUP}procedure main\n  skip\n");
    refuse_sets(&[
        (one, &[DUP]),
        (flat, &[with_main.as_str(), F]),
        (two, &[DUP, F]),
        ("@import \"{0}\"\nx\nprocedure main\n  call g(x)\n", &[DUP]),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_import_and_module_errors_where_check_does() {
    let late = "x\n@import \"{0}\"\nprocedure main\n  skip\n";
    let self_import = "@import \"{r}\"\nx\nprocedure main\n  skip\n";
    let missing = "@import \"no-such-module-2152.rc\"\nx\nprocedure main\n  skip\n";
    let bare = "@import\nprocedure main\n  skip\n";
    let no_main = "@import \"{0}\"\nx\nprocedure q2\n  call q(x)\n";
    let root_err = "@import \"{0}\"\nx\nprocedure main\n  call q(x);\n  y += 1\n";
    let root_parse = "import \"{0}\"\nx\nprocedure main\n  call q(x);\n  @)\n";
    let rootvar = "@import \"{0}\"\nx\nprocedure main\n  call q\n";
    let rootconst = "@import \"{0}\"\nconst K = 1\nx\nprocedure main\n  call q(x)\n";
    let rootproc = "@import \"{0}\"\nx\nprocedure r(a)\n  a += 1\nprocedure main\n  call q(x)\n";
    let rootdup = "import \"{0}\"\nx\nprocedure @q(a)\n  a += 1\nprocedure main\n  call q(x)\n";
    let dup = "import \"{0}\"\n@import \"{1}\"\nx\nprocedure main\n  call q(x)\n";
    let cycle = "@import \"{0}\"\nx\nprocedure main\n  call q(x)\n";
    refuse_sets(&[
        (late, &[Q]),
        (self_import, &[]),
        (missing, &[]),
        (bare, &[]),
        (no_main, &[Q]),
        (root_err, &["procedure q(a)\n  b += 1\n"]),
        (root_parse, &["procedure q(a)\n  b += 1\n"]),
        (ROOT, &["procedure q(a)\n  y += a\n"]),
        (ROOT, &["procedure q(a)\n  a += \n"]),
        (
            ROOT,
            &["procedure q(a)\n  call main\nprocedure main\n  skip\n"],
        ),
        (rootvar, &["procedure q\n  x += 1\n"]),
        (rootconst, &["procedure q(a)\n  a += K\n"]),
        (rootproc, &["procedure q(a)\n  call r(a)\n"]),
        (rootdup, &[Q]),
        (dup, &[Q, "procedure q(a)\n  a += 2\n"]),
        (
            ROOT2,
            &[
                "procedure q(a)\n  call r(a)\n",
                "procedure r(a)\n  a += 1\n",
            ],
        ),
        (
            ROOT2,
            &[
                "procedure q(a)\n  a += K\n",
                "const K = 2\nprocedure r(a)\n  a += 1\n",
            ],
        ),
        (cycle, &["import \"{r}\"\nprocedure q(a)\n  a += 1\n"]),
        (
            cycle,
            &[
                "import \"{1}\"\nprocedure q(a)\n  a += 1\n",
                "import \"{0}\"\n",
            ],
        ),
        (
            "import \"{0}\" as al\nx\nprocedure main\n  call @q(x)\n",
            &[Q],
        ),
        (
            "import \"{0}\" as al\n@al\nprocedure main\n  al += 1\n",
            &[Q],
        ),
        ("import \"{0}\" as @m\nx\nprocedure main\n  skip\n", &[Q]),
        (
            "@import \"{0}\" as al\nx\nprocedure main\n  skip\n",
            &["procedure q(a)\n  a += \n"],
        ),
        ("@procedure q(a)\n  a += 1\n", &[]),
        ("const N = 3\nstruct S { v, w }@\n", &[]),
    ]);
}

fn many(n: usize) -> (String, Vec<String>) {
    let mut root = String::new();
    let mut mods = Vec::new();
    for i in 0..n {
        root.push_str(&format!("import \"{{{i}}}\"\n"));
        mods.push(format!("procedure p{i}(a)\n  a += {i}\n"));
    }
    root.push_str("x\nprocedure main\n  call p0(x);\n  call p255(x)\n");
    (root, mods)
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_takes_256_modules_and_refuses_the_257th_where_check_does() {
    let (root, mods) = many(256);
    let (s, _) = set(&root, &mods);
    let checked = recant(&["check".as_ref(), s.root.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{checked:?}");
    assert!(emitted(s.root.path()).is_some());
    let (root, mods) = many(257);
    let (s, _) = set(&root, &mods);
    let c = file_diagnostic(s.root.path(), &s.src);
    assert!(c.is_some());
    assert_eq!(file_refused_at(s.root.path()), c);
}

fn runs(cases: &[(&str, &[&str])]) -> usize {
    let mut compared = 0;
    for (root, mods) in cases {
        let (s, _) = set(root, mods);
        compared += file_runs_match(s.root.path(), &s.src);
    }
    compared
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_links_imported_modules_and_matches_runs_forward_and_backward() {
    let root = ROOT.replacen('@', "", 1);
    let root2 = ROOT2.replacen('@', "", 1);
    let twice = "import \"{0}\"\nimport \"{0}\"\nx\nprocedure main\n  call q(x)\n";
    let header = "import \"{0}\"\nx\nprocedure main\n  x += N\n";
    let empty = "import \"{0}\"\nx\nprocedure main\n  x += 1\n";
    let local = "import \"{0}\"\nt x\nprocedure main\n  call q(x);\n  t += x\n";
    let uncall = "import \"{0}\"\nx y\nprocedure main\n  call q(x, y);\n  uncall q(y, x)\n";
    let sized = "import \"{0}\"\nx\narray a[K]\nprocedure main\n  call q(x);\n  a[1] += x\n";
    let field = "import \"{0}\"\nval\nstruct S s\nprocedure main\n  s.val += val;\n  call q(val)\n";
    let both = "import \"{0}\"\nimport \"{1}\"\nx y\nprocedure main\n  call r(y);\n  call q(x);\n  y += x\n";
    let aliased = "import \"{0}\" as al\nimport \"{1}\"\nx\nprocedure main\n  call q(x)\n";
    let shadow = "import \"{0}\"\nq x\nprocedure main\n  call q(x);\n  q += x\n";
    let alias_const = "import \"{0}\"\nimport \"{1}\" as K\nx\nprocedure main\n  x += K\n";
    let alias_proc = "import \"{0}\"\nimport \"{1}\" as g\nx\nprocedure main\n  call g(x)\n";
    let n = runs(&[
        (&root, &[Q]),
        (twice, &[Q]),
        (header, &["const N = 3\n"]),
        (empty, &[""]),
        (
            &root,
            &["procedure q(a)\n  a += 1\nprocedure r\n  zz += 1\nprocedure main\n  z += 1\n"],
        ),
        (&root, &["y y\narray z[2]\nprocedure q(a)\n  a += 1\n"]),
        (
            local,
            &["procedure q(a)\n  local t = 0 do\n    t += a\n  delocal t = a\n"],
        ),
        (
            uncall,
            &["const K = 3\nprocedure q(a, b)\n  b += a * K;\n  a <=> b\nprocedure r\n  skip\n"],
        ),
        (sized, &["const K = 2\nprocedure q(a)\n  a += K\n"]),
        (
            field,
            &["struct S { val, ovf }\nprocedure q(a)\n  a += 1\n"],
        ),
        (
            &root2,
            &[
                "procedure p(a)\n  a ^= 5\nprocedure q(a)\n  call p(a);\n  a += 1\n",
                "procedure r(a)\n  a -= 7\n",
            ],
        ),
        (
            both,
            &["procedure q(a)\n  a += 9\n", "procedure r(a)\n  a ^= 3\n"],
        ),
        (aliased, &[Q, "procedure q(a)\n  a ^= 6\n"]),
        (shadow, &[Q]),
        (alias_const, &["const K = 3\n", F]),
        (alias_proc, &["procedure g(a)\n  a += 5\n", F]),
    ]);
    assert!(n >= 16 * 16, "{n}");
}
