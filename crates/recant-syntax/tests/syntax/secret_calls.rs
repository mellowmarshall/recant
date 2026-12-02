//! Law L8 across calls (#1071): arguments pass by reference and both `call`
//! and `uncall` write them, so an argument's secrecy must be its
//! parameter's exactly, word by word for scalars and arrays and leaf by leaf
//! for structs (`R-SEC-004`). Inside a procedure, a secret parameter is a
//! secret word for every other `R-SEC` rule; an imported procedure is
//! checked in its own file.

use crate::secret::{accepted, refuses};
use recant_syntax::diag::Code;
use recant_syntax::parse_file_checked;

const FLOW: Code = Code::SecretFlow;

const DECLS: &str = "\
struct In { secret u32 k, u32 n }
struct Out { struct In i, secret array u32 w[2], u32 b }
secret u32 k
u32 p
secret array u32 ks[2]
array u32 pa[2]
struct Out o
secret struct Out so
procedure f(secret u32 x, u32 y)
  x += y
procedure g(secret array u32 a[2], array u32 b[2])
  a[0] += 1;
  b[1] += 1
procedure h(struct Out x)
  x.b += 1
procedure hs(secret struct Out x)
  x.b += 1
procedure hi(struct In x)
  x.n += 1
procedure main
";

fn with(body: &str) -> String {
    format!("{DECLS}{body}\n")
}

#[test]
fn scalar_and_array_arguments_match_their_parameters() {
    accepted(&with(
        "  call f(k, p);\n  uncall f(k, p);\n  call g(ks, pa)",
    ));
    refuses(&with("  call f(p, k)"), &[(FLOW, "p"), (FLOW, "k")]);
    refuses(&with("  uncall f(k, o.i.k)"), &[(FLOW, "o.i.k")]);
    refuses(&with("  call g(pa, ks)"), &[(FLOW, "pa"), (FLOW, "ks")]);
    // struct fields and array fields as arguments
    accepted(&with(
        "  call f(o.i.k, o.b);\n  call g(o.w, pa);\n  call f(so.b, p)",
    ));
    refuses(&with("  call f(o.i.n, p)"), &[(FLOW, "o.i.n")]);
    refuses(&with("  call g(ks, so.w)"), &[(FLOW, "so.w")]);
    let ds = parse_file_checked(std::path::Path::new("t.rc"), &with("  call f(p, k)"))
        .expect_err("refused");
    assert_eq!(
        ds[0].message,
        "this call passes public `p` to secret parameter `x` of `f`: arguments pass by reference, so a secret the callee writes into its parameter would reach `p` (L8); pass a secret word"
    );
    assert_eq!(
        ds[1].message,
        "this call passes secret `k` to public parameter `y` of `f`: arguments pass by reference, so the callee could move the secret into a public word (L8); declare the parameter `secret`"
    );
}

#[test]
fn struct_arguments_match_leaf_by_leaf() {
    accepted(&with(
        "  call h(o);\n  call hs(so);\n  call hi(o.i);\n  uncall h(o)",
    ));
    refuses(&with("  call h(so)"), &[(FLOW, "so")]);
    refuses(&with("  call hs(o)"), &[(FLOW, "o")]);
    refuses(&with("  call hi(so.i)"), &[(FLOW, "so.i")]);
    // the first leaf that differs is named
    let ds = parse_file_checked(std::path::Path::new("t.rc"), &with("  call h(so)"))
        .expect_err("refused");
    assert!(
        ds[0]
            .message
            .starts_with("this call passes secret `so.i.n` to public parameter `x.i.n` of `h`"),
        "{}",
        ds[0].message
    );
}

#[test]
fn parameters_are_secret_inside_their_procedure() {
    let base = "struct In { secret u32 k, u32 n }\nsecret u32 k\nu32 p\n";
    // a secret scalar, array or struct field parameter leaks as a global does
    refuses(
        &format!(
            "{base}procedure f(secret u32 x, u32 y)\n  y ^= x\nprocedure main\n  call f(k, p)\n"
        ),
        &[(FLOW, "x")],
    );
    refuses(
        &format!(
            "{base}procedure f(secret array u32 a[2], u32 y)\n  y <=> a[1]\nprocedure main\n  skip\n"
        ),
        &[(FLOW, "y <=> a[1]")],
    );
    refuses(
        &format!(
            "{base}procedure f(struct In s)\n  if s.k == 0 then s.n += 1 fi s.n == 1\nprocedure main\n  skip\n"
        ),
        &[(Code::SecretControl, "s.k")],
    );
    refuses(
        &format!(
            "{base}procedure f(secret struct In s, u32 y)\n  y += s.n\nprocedure main\n  skip\n"
        ),
        &[(FLOW, "s.n")],
    );
    refuses(
        &format!(
            "{base}procedure f(u32 y, secret array u32 a[2])\n  a[y] += 1;\n  y ^= declassify(a[0] + 0)\nprocedure main\n  skip\n"
        ),
        &[(Code::MemoryRead, "a[0]")],
    );
    // a parameter passes its secrecy on to the next call
    refuses(
        &format!(
            "{base}procedure g(u32 z)\n  z += 1\nprocedure f(secret u32 x)\n  call g(x)\nprocedure main\n  call f(k)\n"
        ),
        &[(FLOW, "x")],
    );
    accepted(&format!(
        "{base}procedure g(secret u32 z)\n  z += 1\nprocedure f(secret u32 x, struct In s)\n  call g(x);\n  call g(s.k);\n  s.n ^= declassify(s.k)\nprocedure main\n  call f(k, p)\n"
    ).replace("call f(k, p)", "skip"));
    // a `for` index is public
    refuses(
        &format!(
            "{base}procedure g(secret z)\n  skip\nprocedure main\n  for i = 0 to 1 do call g(i) rof\n"
        ),
        &[(FLOW, "i")],
    );
}

/// A directory of `.rc` files, removed on drop.
struct Dir(std::path::PathBuf);

impl Dir {
    fn new(tag: &str) -> Self {
        let d = std::env::temp_dir().join(format!("recant-secret-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).expect("temp dir");
        Dir(d)
    }

    fn write(&self, rel: &str, src: &str) -> std::path::PathBuf {
        let p = self.0.join(rel);
        std::fs::write(&p, src).expect("write");
        p
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn check_file(path: &std::path::Path) -> Vec<(Code, String)> {
    let src = std::fs::read_to_string(path).expect("read");
    match parse_file_checked(path, &src) {
        Ok(_) => Vec::new(),
        Err(ds) => ds.iter().map(|d| (d.code, d.message.clone())).collect(),
    }
}

#[test]
fn imported_procedures_are_checked_in_their_file_and_at_their_calls() {
    let d = Dir::new("imports");
    d.write(
        "lib.rc",
        "procedure ok(secret u32 k, u32 out)\n  out ^= declassify(k)\nprocedure wrap(secret u32 a, u32 b)\n  call ok(a, b)\n",
    );
    d.write(
        "leak.rc",
        "procedure leak(secret u32 k, u32 out)\n  out ^= k\n",
    );
    d.write(
        "pass.rc",
        "procedure ok2(secret u32 k, u32 out)\n  out ^= declassify(k)\nprocedure bad(u32 a, u32 b)\n  call ok2(a, b)\n",
    );
    let good = d.write(
        "good.rc",
        "import \"lib.rc\"\nsecret u32 k\nu32 out\nprocedure main\n  call wrap(k, out)\n",
    );
    assert_eq!(check_file(&good), []);
    let at_call = d.write(
        "at_call.rc",
        "import \"lib.rc\"\nsecret u32 k\nu32 out\nprocedure main\n  call ok(out, k)\n",
    );
    let ds = check_file(&at_call);
    assert_eq!(ds.len(), 2, "{ds:#?}");
    assert!(ds.iter().all(|(c, _)| *c == FLOW), "{ds:#?}");
    let leak = d.write(
        "uses_leak.rc",
        "import \"leak.rc\"\nsecret u32 k\nu32 out\nprocedure main\n  call leak(k, out)\n",
    );
    let ds = check_file(&leak);
    assert_eq!(ds.len(), 1, "{ds:#?}");
    assert_eq!(ds[0].0, FLOW);
    assert!(
        ds[0].1.starts_with(
            "in imported file `leak.rc` (2:10): this update writes public `out` from secret `k`"
        ),
        "{}",
        ds[0].1
    );
    let pass = d.write(
        "uses_pass.rc",
        "import \"pass.rc\"\nu32 x\nu32 y\nprocedure main\n  call bad(x, y)\n",
    );
    let ds = check_file(&pass);
    assert_eq!(ds.len(), 1, "{ds:#?}");
    assert!(ds[0].1.contains("in imported file `pass.rc` (4:12): this call passes public `a` to secret parameter `k` of `ok2`"), "{}", ds[0].1);
}
