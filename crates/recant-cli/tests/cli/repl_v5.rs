#![doc = "`recant repl` v5 (#1629): multiline contracted items, `:show NAME` and the `:fuzz` no-main guard, through the real binary."]

use crate::repl_v2::{json, repl};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::io::Write;
use std::process::{Command, Stdio};

const FILE: &str = "edition \"2027\"
// the session's constant
const K: u32 =
  40 + 2
type Word =
  u32
const fn add(a: u32, b: u32)
  -> u32
{
  a + b
}
struct Boxed<const N: u32>
{
  data: [u32; N]
}
struct Point
{
  x: u32,
  y: u32
}
enum Mode
{
  A,
  B
}
impl Point
{
  const ORIGIN: Self = Self { x: 0, y: 0 }
}
struct Point p
enum Mode md
k: u32
out: u32
secret s: u32
#[budget(erased_bits <= 0)]
#[deny(thermodynamic_loss)]
fn inc(x: &mut u32)
  // between header lines
  requires x < 10
  ensures x < 20
{
  x += 1
}
fn main()
  requires k < 4
  ensures out == old(out) + k
{
  out += k
}
";

const ITEMS: &str = "declarations:
  const K: u32 =
  type Word =
  const fn add(a: u32, b: u32)
  struct Boxed<const N: u32>
  struct Point
  enum Mode
  struct Point p
  enum Mode md
  k: u32
  out: u32
  secret s: u32
items:
  impl Point
  fn inc(x: &mut u32)
  fn main()
";

const INC: &str = "#[budget(erased_bits <= 0)]
#[deny(thermodynamic_loss)]
fn inc(x: &mut u32)
  // between header lines
  requires x < 10
  ensures x < 20
{
  x += 1
}
";

const TYPED: &str = "fn inc(v: &mut u32)
  requires v < 10
  ensures v < 20
{
  v += 1
}
const fn add(a: u32, b: u32)
  -> u32
{
  a + b
}
struct Pair
{
  a: u32,
  b: u32
}
enum Mode
{
  A,
  B
}
impl Pair
{
  const ZERO: Self = Self { a: 0, b: 0 }
}
const K: u32 =
  add(40, 2)
type Word =
  u32
x: Word
";

const TYPED_OUT: &str = "defined inc
defined add
defined Pair
defined Mode
defined impl Pair
defined K
defined Word
defined x
42
x = 5 (0x00000005)
x: 5 -> 6 (0x00000006)
declarations:
  const fn add(a: u32, b: u32)
  struct Pair
  enum Mode
  const K: u32 =
  type Word =
  x: Word
items:
  fn inc(v: &mut u32)
  impl Pair
";

const FUZZ_CHECKS: &str = ":show inc; :run; :set out 3; :run call inc(out); :fuzz 20; :state";

fn piped(flags: &[&str], stdin: &str) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_recant"))
        .arg("repl")
        .args(flags)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn check_loaded(out: &str) {
    assert!(out.contains(ITEMS), "{out}");
    assert!(out.contains(INC), "{out}");
    assert!(out.contains("out: 3 -> 4 (0x00000004)\n"), "{out}");
    assert!(
        out.contains("PASS seed=5928218432269189121 iterations=20 checked=20"),
        "{out}"
    );
    assert!(
        out.ends_with("p = { x: 0, y: 0 }\nmd = { tag: 0 }\nk = 0\nout = 4\ns = 0\n"),
        "{out}"
    );
}

#[test]
fn repl_v5_load_and_flag_load_read_multiline_items() {
    let file = Temp::with("repl-v5-multi.rc", FILE);
    let path = file.path().to_str().unwrap();
    let out = repl(&[], &format!(":load {path}; :items; {FUZZ_CHECKS}"));
    assert!(
        out.starts_with(&format!("loaded {path} (14 items)\n")),
        "{out}"
    );
    check_loaded(&out);
    let flag = repl(&["--load", path], &format!(":items; {FUZZ_CHECKS}"));
    check_loaded(&flag);
    let shown = repl(
        &["--load", path],
        ":show K; :show Word; :show add; :show Boxed; :show p; :show md",
    );
    assert_eq!(
        shown,
        "// the session's constant\nconst K: u32 =\n  40 + 2\ntype Word =\n  u32\n\
         const fn add(a: u32, b: u32)\n  -> u32\n{\n  a + b\n}\n\
         struct Boxed<const N: u32>\n{\n  data: [u32; N]\n}\nstruct Point p\nenum Mode md\n"
    );
}

#[test]
fn repl_v5_stdin_and_commands_hold_multiline_headers() {
    let tail = "K\n:set x 5\n:run call inc(x)\n:items\n";
    let piped_out = piped(&[], &format!("{TYPED}{tail}"));
    let commands_out = repl(&[], &format!("{TYPED}{tail}"));
    assert_eq!(piped_out, TYPED_OUT);
    assert_eq!(commands_out, TYPED_OUT);
}

#[test]
fn repl_v5_incomplete_headers_do_not_trap_or_vanish() {
    let parse =
        "error: R-SYN-001 syntax: expected \"ensures\", \"requires\" or \"{\", found `fn`\n";
    let want = format!(
        "defined x\n{parse}declarations:\n  x: u32\n{parse}error: no definition `y`\n{parse}"
    );
    let input = "x: u32\nfn broken()\n:items\nfn broken2(); :show y\nfn tail()\n";
    assert_eq!(piped(&[], input), want);
    assert_eq!(repl(&[], input), want);
    let attr = piped(&[], "#[deny(thermodynamic_loss)]\n:items\n");
    assert_eq!(
        attr,
        "error: an attribute needs an item after it\nthe session is empty\n"
    );
    let trunc = Temp::with(
        "repl-v5-trunc.rc",
        "edition \"2027\"\nx: u32\nfn broken()\n",
    );
    let dangle = Temp::with(
        "repl-v5-dangle.rc",
        "edition \"2027\"\nx: u32\n#[deny(thermodynamic_loss)]\n",
    );
    let (t, d) = (
        trunc.path().to_str().unwrap(),
        dangle.path().to_str().unwrap(),
    );
    let out = repl(&[], &format!(":load {t}; :load {d}; :items"));
    assert_eq!(
        out,
        format!(
            "error: {t}: {}error: {d}: cannot read item `#[deny(thermodynamic_loss)]`\nthe session is empty\n",
            &parse[7..]
        )
    );
    let r = recant(&["repl", "--load", t, "--commands", ":items"]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.err.contains("found `fn`"), "{r:?}");
}

#[test]
fn repl_v5_legacy_struct_and_enum_declarations_still_read() {
    let out = repl(
        &[],
        "struct Point { x: u32, y: u32 }; enum Mode { A, B }; struct Point p; enum Mode md; \
         secret struct Point sa; secret struct Point sb; secret enum Mode sm; \
         :set p.x 4; :set md Mode::B; :state; :show Point; :show p; :show sa; :show sb; :show sm",
    );
    assert!(
        out.ends_with(
            "p = { x: 4, y: 0 }\nmd = { tag: 1 }\nsa = { x: 0, y: 0 }\nsb = { x: 0, y: 0 }\n\
             sm = { tag: 0 }\nstruct Point { x: u32, y: u32 }\nstruct Point p\n\
             secret struct Point sa\nsecret struct Point sb\nsecret enum Mode sm\n"
        ),
        "{out}"
    );
    let src = "edition \"2027\"\n\
        struct Box<\n  const N: u32\n>\n{\n  a: [u32; N]\n}\n\
        enum Choice<\n  const N: u32\n>\n{\n  Empty,\n  Full(Box<N>)\n}\n\
        struct Point { x: u32 }\n\
        secret struct Point sa\n\
        secret struct Point sb\n\
        fn main() {}\n";
    let file = Temp::with("repl-v5-secret-const.rc", src);
    let path = file.path().to_str().unwrap();
    let loaded = repl(
        &[],
        &format!(":load {path}; :items; :show Box; :show Choice; :show sa; :show sb"),
    );
    assert!(
        loaded.starts_with(&format!("loaded {path} (6 items)\n")),
        "{loaded}"
    );
    assert!(loaded.contains("secret struct Point sa\n"), "{loaded}");
    assert!(loaded.contains("secret struct Point sb\n"), "{loaded}");
    assert!(
        loaded.contains("struct Box<\n  const N: u32\n>\n{\n  a: [u32; N]\n}\n"),
        "{loaded}"
    );
    assert!(
        loaded.contains("enum Choice<\n  const N: u32\n>\n{\n  Empty,\n  Full(Box<N>)\n}\n"),
        "{loaded}"
    );
    let stdin_out = piped(
        &[],
        "struct Box<\n  const N: u32\n>\n{\n  a: [u32; N]\n}\n:show Box\n",
    );
    assert!(stdin_out.starts_with("defined Box\n"), "{stdin_out}");
    assert!(!stdin_out.contains("error:"), "{stdin_out}");
}

#[test]
fn repl_v5_show_prints_each_named_kind() {
    let defs = "const C: u32 = 7; const fn twice(a: u32) -> u32 { a * 2 }; type W = u32; \
        struct S { a: u32 }; enum E { A, B }; x: u32; secret k: u32";
    let out = repl(
        &[],
        &format!(
            "{defs}; #[deny(thermodynamic_loss)]\nfn f(v: &mut u32)\n  requires v < 8\n{{\n  v += 1\n}}\n\
             :show C; :show twice; :show W; :show S; :show E; :show x; :show k; :show f"
        ),
    );
    assert!(
        out.ends_with(
            "const C: u32 = 7\nconst fn twice(a: u32) -> u32 { a * 2 }\ntype W = u32\n\
             struct S { a: u32 }\nenum E { A, B }\nx: u32\nsecret k: u32\n\
             #[deny(thermodynamic_loss)]\nfn f(v: &mut u32)\nrequires v < 8\n{\n  v += 1\n}\n"
        ),
        "{out}"
    );
}

#[test]
fn repl_v5_show_follows_redefinition_drop_and_undo() {
    let out = repl(
        &[],
        "const C: u32 = 1; :show C; const C: u32 = 2; :show C; :drop C; :show C; :undo; :show C; \
         :show C; :undo; :show C",
    );
    assert_eq!(
        out,
        "defined C\nconst C: u32 = 1\ndefined C\nconst C: u32 = 2\ndropped C\n\
         error: no definition `C`\nundone\nconst C: u32 = 2\nconst C: u32 = 2\nundone\n\
         const C: u32 = 1\n"
    );
}

#[test]
fn repl_v5_show_json_and_errors() {
    let out = repl(
        &["--json"],
        "x: u32; fn f()\n  requires x < 3\n{\n  x += 1\n}\n:show f; :show; :show a b; :show nope",
    );
    json(
        &out,
        r#"
s,a,b,c=r[-4:]
assert s['ok'] is True and s['kind']=='show' and s['name']=='f'
assert s['source']=='fn f()\nrequires x < 3\n{\n  x += 1\n}'
assert s['text']==s['source']+'\n'
assert s['store']['vars']=={'x':0}
assert a['error']==':show needs a definition name'
assert b['error']==':show takes one name'
assert c['error']=='no definition `nope`'
assert all(x['kind']=='show' and x['ok'] is False for x in (a,b,c))
"#,
    );
}

const NO_MAIN: &str = "no fn main in session: define fn main() before :fuzz";

#[test]
fn repl_v5_fuzz_needs_fn_main() {
    let helper = "k: u32; out: u32; fn helper() { out += k }";
    let main = "fn main() ensures out == old(out) { if k == 3 { out += 1 } }";
    let out = repl(
        &[],
        &format!(":fuzz; {helper}; :fuzz 10; {main}; :fuzz 200; :drop main; :fuzz"),
    );
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], format!("error: {NO_MAIN}"), "{out}");
    assert_eq!(lines[4], format!("error: {NO_MAIN}"), "{out}");
    assert!(out.contains("FAIL seed="), "{out}");
    assert!(out.contains("named_input: { k: 3, out: 0 }"), "{out}");
    assert!(
        out.ends_with(&format!("dropped main\nerror: {NO_MAIN}\n")),
        "{out}"
    );
    let pass = repl(
        &[],
        ":fuzz; k: u32; out: u32; fn main() requires k < 4 { out += k }; :fuzz 8",
    );
    assert!(pass.starts_with(&format!("error: {NO_MAIN}\n")), "{pass}");
    assert!(
        pass.contains("PASS seed=5928218432269189121 iterations=8 checked=8"),
        "{pass}"
    );
    let out = repl(
        &["--json"],
        &format!(":fuzz; {helper}; :fuzz 1 nope; :fuzz 4"),
    );
    json(
        &out,
        &format!(
            r#"
assert r[1]['kind']=='fuzz' and r[1]['ok'] is False and r[1]['error']=='{NO_MAIN}'
assert r[-2]['error']==':fuzz seed must be an unsigned 64-bit integer, not `nope`'
assert r[-1]['kind']=='fuzz' and r[-1]['ok'] is False and r[-1]['error']=='{NO_MAIN}'
"#
        ),
    );
}

#[test]
fn repl_v5_help_lists_show() {
    let help = repl(&[], ":help");
    for line in [
        "  :show NAME",
        "  :drop NAME",
        "  :fuzz [N [SEED]]",
        "  :state [PATH]",
        "  :quit | :q",
    ] {
        assert!(help.contains(line), "{line:?} not in {help}");
    }
}
