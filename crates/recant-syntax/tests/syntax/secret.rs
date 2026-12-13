//! Law L8, constant power (#1071), in the reader: every way a secret can
//! leak is refused with its `R-SEC` code at the secret word (or the
//! statement) at fault, and what L8 allows is accepted. `R-SEC-001` a secret
//! decides control, `R-SEC-002` a secret is an address, `R-SEC-003` a secret
//! is burned or sets a rotation or shift amount, `R-SEC-004` a secret flows into a
//! public word. The qualifier and `declassify` are erased: a program reads to
//! the tree of the same program written without them.

use recant_ast::diag::Code;
use recant_ast::lower::lower;
use recant_syntax::contracts;
use recant_syntax::parse;
use recant_syntax::parse_checked;
use recant_syntax::print::print;

/// Every diagnostic of `src`: its code and the source text of its span.
pub(crate) fn diags(src: &str) -> Vec<(Code, String)> {
    match parse_checked(src) {
        Ok(_) => Vec::new(),
        Err(ds) => (ds.iter())
            .map(|d| (d.code, src[d.span.start..d.span.end].to_string()))
            .collect(),
    }
}

/// `src` is refused with exactly `want`, in source order.
pub(crate) fn refuses(src: &str, want: &[(Code, &str)]) {
    let want: Vec<(Code, String)> = want.iter().map(|(c, t)| (*c, t.to_string())).collect();
    assert_eq!(diags(src), want, "\n{src}");
}

pub(crate) fn accepted(src: &str) {
    parse_checked(src).unwrap_or_else(|e| panic!("{e:#?}\n{src}"));
}

/// A program over the secret `k`, the public `p` and `q`, and a body.
fn main(body: &str) -> String {
    format!("secret k\nsecret k2\np\nq\nprocedure main\n{body}\n")
}

const CTRL: Code = Code::SecretControl;
const ADDR: Code = Code::SecretAddress;
const OPER: Code = Code::SecretOperation;
const FLOW: Code = Code::SecretFlow;

#[test]
fn a_secret_never_decides_control_flow() {
    refuses(&main("  if k == 0 then p += 1 fi p == 1"), &[(CTRL, "k")]);
    refuses(&main("  if p == 0 then p += 1 fi k == 1"), &[(CTRL, "k")]);
    // an omitted `fi` reuses the condition, refused once
    refuses(&main("  if k2 == 0 then p += 1 fi"), &[(CTRL, "k2")]);
    refuses(
        &main("  from k == 0 do p += 1 until p == 3"),
        &[(CTRL, "k")],
    );
    refuses(
        &main("  from p == 0 do p += 1 until p == k"),
        &[(CTRL, "k")],
    );
    refuses(&main("  assert k != 7"), &[(CTRL, "k")]);
    // the derived operators and every operand position carry the taint
    for cond in [
        "!k",
        "~k == 0",
        "-q == k",
        "k != p",
        "p > k",
        "k <= p",
        "p >= k",
        "(p < 1) && k",
        "p || k",
        "(p ^ (k << 3)) == 0",
        "(p + k * 3) >> 2",
        "k >= 1 && (p == 2 || q == 3)",
    ] {
        let src = main(&format!("  if {cond} then q += 1 fi p == 9"));
        let ds = diags(&src);
        assert_eq!(ds.len(), 1, "{cond}: {ds:?}");
        assert_eq!(ds[0], (CTRL, "k".to_string()), "{cond}");
    }
    // the message names the condition and the secret
    let ds = parse_checked(&main("  if p then q += 1 else skip fi k")).expect_err("refused");
    assert_eq!(
        ds[0].message,
        "the `fi` assertion of this `if` reads secret `k`: control flow that depends on a secret leaks it through power and timing (L8)"
    );
    // public conditions, a `for` index, and an explicit release are allowed
    accepted(&main(
        "  if p == 0 then k += 1 fi p == 0;\n  for i = 0 to 3 do k += i rof;\n  if declassify(k) == 0 then p += 1 fi p == 1;\n  from p == 1 do q += 1 until q == declassify(k2 & 3) + 1",
    ));
}

#[test]
fn a_secret_never_addresses_memory() {
    let raw = "secret k\np\nq\nsecret s\nprocedure main\n";
    refuses(&format!("{raw}  p <=> m[k]"), &[(ADDR, "k")]);
    refuses(&format!("{raw}  s ^= m[k + 1]"), &[(ADDR, "k")]);
    accepted(&format!("{raw}  p <=> m[q];\n  s ^= m[q + 1]"));
    let arr = "struct Box { secret array u32 w[4], u32 n }\nsecret u32 k\nu32 p\nsecret u32 s\nsecret array u32 ks[4]\narray u32 pa[4]\nstruct Box b\nprocedure main\n";
    refuses(&format!("{arr}  s <=> ks[k]"), &[(ADDR, "k")]);
    refuses(&format!("{arr}  s ^= pa[k & 3]"), &[(ADDR, "k")]);
    refuses(&format!("{arr}  pa[k] += 1"), &[(ADDR, "k")]);
    refuses(&format!("{arr}  b.w[k] ^= s"), &[(ADDR, "k")]);
    refuses(
        &format!("{arr}  b.w[s] += 1;\n  ks[k] -= p"),
        &[(ADDR, "s"), (ADDR, "k")],
    );
    // a public index into a secret array, and a released index, are allowed
    accepted(&format!(
        "{arr}  s <=> ks[p];\n  ks[2] += s;\n  b.w[declassify(k) & 3] ^= s;\n  for i = 0 to 3 do b.w[i] += k rof"
    ));
}

#[test]
fn a_secret_is_never_burned_or_a_rotation_amount() {
    let src = "struct Key { secret u32 k, u32 tag }\nstruct Key key\nsecret u32 k\nu32 p\nsecret array u32 ks[2]\nprocedure main\n";
    refuses(&format!("{src}  burn k"), &[(OPER, "k")]);
    refuses(&format!("{src}  burn key.k"), &[(OPER, "key.k")]);
    refuses(&format!("{src}  k rotl= key.k"), &[(OPER, "key.k")]);
    refuses(&format!("{src}  ks[1] rotr= k"), &[(OPER, "k")]);
    // into a public word: the amount and the flow
    refuses(&format!("{src}  p rotl= k"), &[(OPER, "k"), (FLOW, "k")]);
    let ds = parse_checked(&format!("{src}  burn k")).expect_err("refused");
    assert!(
        ds[0].message.contains("Hamming weight"),
        "{}",
        ds[0].message
    );
    refuses(&format!("{src}  key.k += p << k"), &[(OPER, "k")]);
    refuses(&format!("{src}  key.k ^= p / k"), &[(CTRL, "k")]);
    accepted(&format!(
        "{src}  k rotl= 7;\n  key.k rotr= 3;\n  ks[0] rotl= 13;\n  k ^= key.k << 3 | key.k >> 29;\n  burn p;\n  burn key.tag;\n  k rotl= declassify(key.k)"
    ));
}

#[test]
fn a_secret_is_never_a_shift_amount() {
    let src = "struct Key { secret u32 k, u32 tag }\nstruct Key key\nsecret u32 k\nu32 p\nsecret array u32 ks[2]\nprocedure main\n";
    refuses(&format!("{src}  key.k ^= p << k"), &[(OPER, "k")]);
    refuses(&format!("{src}  key.k += p >> key.k"), &[(OPER, "key.k")]);
    refuses(
        &format!("{src}  ks[0] ^= (p + (1 << (k & 3))) ^ 1"),
        &[(OPER, "k")],
    );
    refuses(
        &format!("{src}  with let secret t = k & 7 do key.k += p << t end"),
        &[(OPER, "t")],
    );
    refuses(&format!("{src}  p += 1 << k"), &[(OPER, "k"), (FLOW, "k")]);
    let ds = parse_checked(&format!("{src}  key.k ^= p << k")).expect_err("refused");
    assert!(
        ds[0].message.contains("amount of this shift"),
        "{}",
        ds[0].message
    );
    accepted(&format!(
        "{src}  k ^= key.k << 3;\n  key.k += k >> p;\n  ks[1] ^= k << declassify(key.k);\n  with let u = p & 7 do ks[0] += k << u end"
    ));
    let modern = "edition \"2027\"\nx: secret u32\nk: secret u32\ns: secret i32\nn: i32\np: u32\nfn main() {\n";
    refuses(&format!("{modern}  x ^= 1 << k\n}}\n"), &[(OPER, "k")]);
    refuses(
        &format!("{modern}  x ^= (p >> k) + 1\n}}\n"),
        &[(OPER, "k")],
    );
    refuses(&format!("{modern}  s ^= n >>$ k\n}}\n"), &[(OPER, "k")]);
    accepted(&format!(
        "{modern}  x ^= k << 3\n  x ^= k >> p\n  s ^= n >>$ 2\n  s += n >>$ p\n}}\n"
    ));
}

#[test]
fn a_secret_never_flows_into_a_public_word() {
    for op in ["+=", "-=", "^="] {
        refuses(&main(&format!("  p {op} k + 1")), &[(FLOW, "k")]);
        accepted(&main(&format!(
            "  k {op} p + 1;\n  p {op} declassify(k * 3)"
        )));
    }
    refuses(&main("  p <=> k"), &[(FLOW, "p <=> k")]);
    refuses(&main("  k <=> p"), &[(FLOW, "k <=> p")]);
    accepted(&main("  k <=> k2;\n  p <=> q"));
    let ds = parse_checked(&main("  q ^= k2")).expect_err("refused");
    assert_eq!(
        ds[0].message,
        "this update writes public `q` from secret `k2`: a secret may reach a public word only through `declassify(...)` (L8)"
    );
    // struct fields: a secret field, a whole secret struct
    let st = "struct In { secret u32 k, u32 n }\nstruct Out { struct In i, u32 b }\nstruct Out o\nsecret struct Out so\nprocedure main\n";
    refuses(&format!("{st}  o.i.n ^= o.i.k"), &[(FLOW, "o.i.k")]);
    refuses(&format!("{st}  o.b += so.b"), &[(FLOW, "so.b")]);
    refuses(
        &format!("{st}  o.i.n <=> so.i.n"),
        &[(FLOW, "o.i.n <=> so.i.n")],
    );
    accepted(&format!(
        "{st}  so.b += o.b;\n  o.i.k ^= so.i.n;\n  so.i.k <=> o.i.k"
    ));
    // a `secret struct` field makes every leaf under it secret
    let nest = "struct In { u32 k, array u32 w[2] }\nstruct Wrap { secret struct In inner, u32 pub }\nstruct Wrap v\nprocedure main\n";
    refuses(
        &format!("{nest}  v.pub += v.inner.k"),
        &[(FLOW, "v.inner.k")],
    );
    refuses(
        &format!("{nest}  v.pub <=> v.inner.w[0]"),
        &[(FLOW, "v.pub <=> v.inner.w[0]")],
    );
    accepted(&format!(
        "{nest}  v.inner.k += v.pub;\n  v.inner.w[1] ^= v.pub"
    ));
}

#[test]
fn arrays_and_memory_keep_their_secrecy() {
    let src = "secret u32 k\nu32 p\nsecret array u32 ks[4]\narray u32 pa[4]\nprocedure main\n";
    refuses(&format!("{src}  p <=> ks[1]"), &[(FLOW, "p <=> ks[1]")]);
    refuses(&format!("{src}  k <=> pa[1]"), &[(FLOW, "k <=> pa[1]")]);
    refuses(&format!("{src}  p ^= ks[1]"), &[(FLOW, "p ^= ks[1]")]);
    refuses(&format!("{src}  pa[2] += k"), &[(FLOW, "k")]);
    refuses(
        &format!("{src}  pa[2] rotl= k"),
        &[(OPER, "k"), (FLOW, "k")],
    );
    // reading a public element into a secret is allowed
    accepted(&format!(
        "{src}  k ^= pa[1];\n  k <=> ks[0];\n  p <=> pa[3];\n  ks[2] += k + p;\n  pa[0] ^= declassify(k) + p"
    ));
    // the raw data memory is public
    let raw = "secret k\np\nprocedure main\n";
    refuses(&format!("{raw}  k <=> m[3]"), &[(FLOW, "k <=> m[3]")]);
    accepted(&format!("{raw}  k ^= m[3];\n  p <=> m[4];\n  p ^= m[5]"));
}

#[test]
fn locals_and_lets_carry_their_qualifier() {
    refuses(
        &main("  local t = k do q ^= t delocal t = k"),
        &[(FLOW, "k"), (FLOW, "k")],
    );
    refuses(
        &main("  local t = 0 do t ^= p delocal t = p + 0 * k"),
        &[(FLOW, "k")],
    );
    refuses(
        &main("  local secret t = k do q ^= t delocal t = k"),
        &[(FLOW, "t")],
    );
    accepted(&main(
        "  local secret t = k + p do k2 ^= t delocal t = k + p",
    ));
    refuses(&main("  with let t = k do skip end"), &[(FLOW, "k")]);
    refuses(
        &main("  with let secret t = k do p ^= t end"),
        &[(FLOW, "t")],
    );
    refuses(
        &main("  with let secret t = k; if t == 0 then skip fi do skip end"),
        &[(CTRL, "t")],
    );
    accepted(&main(
        "  with let secret t = k ^ p; t rotl= 5; let u = p + 1 do k2 += t + u; q ^= declassify(t) end",
    ));
}

#[test]
fn the_qualifier_and_declassify_are_erased() {
    let dir = format!(
        "{}/../../spec/lang/examples/scoped",
        env!("CARGO_MANIFEST_DIR")
    );
    let src = std::fs::read_to_string(format!("{dir}/secret_arx_mac.rc")).expect("example");
    assert!(src.contains("secret ") && src.contains("declassify("));
    let plain = src.replace("secret ", "").replace("declassify(", "(");
    let a = parse_checked(&src).expect("the example checks");
    let b = parse_checked(&plain).expect("the plain form checks");
    assert_eq!(a.unspanned(), b.unspanned());
    assert_eq!(print(&a), print(&b));
    assert_eq!(lower(&a), lower(&b));
    // a contract reads secrets freely, `declassify` in it is `e`
    let c = "secret u32 k\nu32 p\nprocedure main\n  requires p == 0\n  ensures p == declassify(old(k)) + 1 && k == old(k)\n  p ^= declassify(k + 1)\n";
    let d = "secret u32 k\nu32 p\nprocedure main\n  requires p == 0\n  ensures p == old(k) + 1 && k == old(k)\n  p ^= declassify(k + 1)\n";
    let terms = |src: &str| {
        let c = contracts::parse(src).unwrap_or_else(|e| panic!("{e:#?}"));
        let clauses = c.contracts.into_iter().flat_map(|k| k.clauses);
        clauses.map(|cl| cl.term).collect::<Vec<_>>()
    };
    assert_eq!(terms(c), terms(d));
}

#[test]
fn declassify_keeps_the_type_and_is_no_constant() {
    let src = "u8 small\nsecret u32 k\nsecret u8 k8\nprocedure main\n";
    refuses(
        &format!("{src}  small ^= declassify(k)"),
        &[(Code::TypeMismatch, "small ^= declassify(k)")],
    );
    accepted(&format!(
        "{src}  small ^= declassify(k8);\n  small += declassify(k8 & 3)"
    ));
    refuses(
        "const C = declassify(3)\nx\nprocedure main\n  x += C\n",
        &[(Code::InvalidConst, "declassify(3)")],
    );
    // both words are keywords now
    for bad in [
        "u32 secret\nprocedure main\n  skip\n",
        "declassify\nprocedure main\n  skip\n",
    ] {
        let ds = parse(bad).expect_err("a keyword is no name");
        assert_eq!(ds[0].code, Code::Syntax, "{bad}");
    }
    // the qualifier stands before the type, once
    let ds = parse("u32 secret k\nprocedure main\n  skip\n").expect_err("order");
    assert_eq!(ds[0].code, Code::Syntax);
}

#[test]
fn programs_without_secrets_are_unchanged() {
    // the flows L8 refuses are all allowed between public words
    accepted(
        "a b c\narray v[4]\nprocedure main\n  if a == 0 then b += 1 fi b == 1;\n  from c == 0 do c += 1 until c == 2;\n  assert c == 2;\n  b rotl= a;\n  a <=> v[b & 3];\n  v[c] += a;\n  burn a\n",
    );
}
