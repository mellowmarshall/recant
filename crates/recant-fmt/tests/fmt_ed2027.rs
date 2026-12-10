#![doc = "Edition 2027 layout edge cases and the formatter binary's diff mode."]

use recant_fmt::{format_str, unified_diff};
use recant_syntax::contracts;
use recant_syntax::lexer::{Kind, lex};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const SESSIONS: &str = r#"//! Session table fixture.
edition "2027"
enum Mode{A,B}
enum Opt{None,Some(u32)}
enum Sess{Idle,Open{key:u32,nonce:u32},Shut{code:u32,n:u32}}
enum Vault {
  Empty,
  Open {
    key: secret u32, // kept secret
    nonce: u32,
  },
}
enum Box<const N:u32>{A,B}
enum Tall<const N:u32>
{A,B}
enum Wide<const N:u32> {
  // lead
  A, // tail
  Rec{
    a:u32,
    b:u32
  }
}
struct Ring<const N:u32>{buf:[u32;N],head:u32}
struct Cfg{tagged:Sess,mode:Mode}
type Pair=(u32,Mode)
type Arr=[Mode;4]
const P:Pair=(1,Mode::A)
const fn pick(o:Opt,t:[Opt;2])->u32{
  let mut s=0
  match o{Opt::Some(v) if v>1=>{s+=v},Opt::Some(v)=>{s+=1},_=>{}}
  if let Opt::Some(v)=t[0]{s+=v}else if let Opt::Some(w)=t[1]{s+=w}else{s+=9}
  let mut i=0
  while let Opt::Some(v)=t[i]{s+=v
    i+=1
    if i==2{break}}
  let r=match o{Opt::None=>0,Opt::Some(v)=>v}
  s+r
}
const PICK:u32=pick(Opt::Some(3),[Opt::Some(1),Opt::None])
cfgs:[Cfg;2]
alts:[Cfg;2]
r:Ring<4>
ms:[Mode;2]
ws:[Mode;2]
modes:Arr
vault:Vault
k:u32
out:u32
impl<const N:u32>Ring<N>{
  fn bump(&mut self,v:&u32)
    requires v<8
  {self.head+=v}
}
fn peek(a:&[Mode;2],w:&mut [Mode;2]){skip}
fn one() requires k<8 ensures out==old(out)+1{out+=1}
fn step(i:&u32)
  // why
  requires i<2 // bound
  ensures i==old(i){
  match cfgs[i].tagged{Sess::Open{key,..} if key==0=>{out+=1},Sess::Shut{..}=>{skip},Sess::Idle|Sess::Open{..}=>{skip}}
  if let Sess::Open{key,..}=cfgs[i].tagged{out+=1}else if let Sess::Idle=alts[i].tagged{out+=2}else if k==1{out+=4}else{out+=3}
  retag cfgs[i].mode:Mode::A->Mode::B
  with{let t=k}do{out+=t}
  for j in (0..4).rev().step_by(2){out+=j}
  cant peek(&ms,&mut ws)
  cant r.bump(&k)
}
fn main(){
  local i:u32=0{
    from i==0
      invariant i<=3 // inv
      // dec
      decreases 3-i
    {out+=1}loop{i+=1}until i==3
  }delocal i=3
  local j:u32=0{
    from j==0 invariant j<=3{out+=1}loop{j+=1}until j==3
  }delocal j=3
  cant one()
}
"#;

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let name = format!("recant-fmt-ed2027-{}-{tag}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn put(&self, name: &str, source: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        path
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn comments(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter_map(|line| line.find("//").map(|start| line[start..].trim_end()))
        .collect()
}

fn spellings(source: &str) -> Vec<(Kind, String)> {
    let lexed = lex(source);
    assert!(lexed.errors.is_empty(), "{:?}", lexed.errors);
    lexed.tokens.into_iter().map(|t| (t.kind, t.text)).collect()
}

fn lowered(source: &str) -> (String, usize, String) {
    let parsed = contracts::parse_file(Path::new("fixture.rc"), source)
        .unwrap_or_else(|ds| panic!("{ds:?}\n{source}"));
    let clauses = parsed
        .contracts
        .iter()
        .map(|c| {
            let terms: Vec<_> = c.clauses.iter().map(|x| (x.side, &x.term)).collect();
            format!("{} {terms:?}", c.proc.text)
        })
        .collect::<Vec<_>>()
        .join("\n");
    let bend = recant_ast::lower::lower(&parsed.program).unwrap();
    let mir = recant_mir::lower::lower(&parsed.program).unwrap();
    (
        clauses,
        parsed.contracts.len(),
        format!("{bend:?}\n{}", recant_mir::print::print(&mir)),
    )
}

fn canonical(source: &str) -> String {
    let formatted = format_str(source).unwrap();
    assert_eq!(format_str(&formatted).unwrap(), formatted, "idempotence");
    assert_eq!(spellings(source), spellings(&formatted), "{formatted}");
    assert_eq!(comments(source), comments(&formatted), "{formatted}");
    assert!(formatted.ends_with('\n') && !formatted.contains("\n\n\n"));
    assert!(formatted.lines().all(|line| line == line.trim_end()));
    assert_eq!(
        recant_syntax::parse_checked(source).unwrap().unspanned(),
        recant_syntax::parse_checked(&formatted)
            .unwrap()
            .unspanned(),
        "{formatted}"
    );
    assert_eq!(lowered(source), lowered(&formatted), "{formatted}");
    formatted
}

fn module(items: &str) -> String {
    format!("edition \"2027\"\n{items}\nfn main() {{\n  skip\n}}\n")
}

#[track_caller]
fn has(formatted: &str, wants: &[&str]) {
    for want in wants {
        assert!(formatted.contains(want), "missing {want:?} in\n{formatted}");
    }
}

#[test]
fn const_generic_enums_and_structs_find_their_body_brace() {
    let inline = "enum Box<const N: u32> { A, B }\n";
    for source in [
        "enum Box<const N: u32> { A, B }",
        "enum Box<const N: u32>\n{ A, B }",
        "enum Box<const N:u32>{A,B}",
        "enum Box <const N : u32>\r\n{ A , B }",
    ] {
        has(&canonical(&module(source)), &[inline]);
    }
    let tall = canonical(&module("enum Box<const N: u32> {\n      A,\n B,\n    }"));
    has(&tall, &["enum Box<const N: u32> {\n  A,\n  B,\n}\n"]);
    let plain = canonical(&module("enum Mode\n{ A, B }\nenum Tall {\nA,\nB }"));
    has(&plain, &["enum Mode { A, B }\nenum Tall {\n  A,\n  B\n}\n"]);
    let ring = canonical(&module(
        "struct Ring<const N:u32>{buf:[u32;N],head:u32}\nstruct Tall<const N: u32> {\nbuf: [u32; N],\nhead: u32,\n}",
    ));
    has(
        &ring,
        &[
            "struct Ring<const N: u32> { buf: [u32; N], head: u32 }\n",
            "struct Tall<const N: u32> {\n  buf: [u32; N],\n  head: u32,\n}\n",
        ],
    );
}

#[test]
fn record_variants_keep_one_line_or_break_each_field() {
    let source = module(
        "enum Sess {\nIdle,\nOpen {\nkey: secret u32,\nnonce: u32,\n},\nShut { code: u32, n: u32 },\nPair(u32, u32),\n}\nenum One{Open{key:secret u32,nonce:u32},Idle}",
    );
    has(
        &canonical(&source),
        &[
            "enum Sess {\n  Idle,\n  Open {\n    key: secret u32,\n    nonce: u32,\n  },\n  Shut { code: u32, n: u32 },\n  Pair(u32, u32),\n}\n",
            "enum One { Open { key: secret u32, nonce: u32 }, Idle }\n",
        ],
    );
    let generic = module("enum Slot<const N: u32> {\n  Rec{\n a:u32, // first\n b:u32\n  }\n}");
    has(
        &canonical(&generic),
        &["enum Slot<const N: u32> {\n  Rec {\n    a: u32, // first\n    b: u32\n  }\n}\n"],
    );
    let legacy = "enum State {\n  Idle,\n  Pair {\n u32 a,\n u32 b\n }\n}\nState s\nprocedure main\n  skip\n";
    let formatted = format_str(legacy).unwrap();
    has(
        &formatted,
        &["enum State {\n  Idle,\n  Pair {\n    u32 a,\n    u32 b\n  }\n}\n"],
    );
    assert_eq!(format_str(&formatted).unwrap(), formatted);
    assert_eq!(spellings(legacy), spellings(&formatted));
}

#[test]
fn contract_and_loop_clauses_keep_the_written_shape() {
    let inline = module(
        "k: u32\nout: u32\nfn one() requires k<8 ensures out==old(out)+1\n{out+=1}\nfn two() {\n  local j:u32=0{\n    from j==0 invariant j<=3 decreases 3-j\n{out+=1}loop{j+=1}until j==3\n  }delocal j=3\n}",
    );
    has(
        &canonical(&inline),
        &[
            "fn one() requires k < 8 ensures out == old(out) + 1 {\n  out += 1\n}\n",
            "    from j == 0 invariant j <= 3 decreases 3 - j {\n      out += 1\n    } loop {\n      j += 1\n    } until j == 3\n",
        ],
    );
    let broken = module(
        "k: u32\nout: u32\nfn one()\nrequires k<8\n        ensures out==old(out)+1{out+=1}\nfn two() {\n  local j:u32=0{\n    from j==0\ninvariant j<=3\ndecreases 3-j {out+=1}loop{j+=1}until j==3\n  }delocal j=3\n}\nfn none()\n  requires k < 8\n{}",
    );
    has(
        &canonical(&broken),
        &[
            "fn one()\n  requires k < 8\n  ensures out == old(out) + 1\n{\n  out += 1\n}\n",
            "    from j == 0\n      invariant j <= 3\n      decreases 3 - j\n    {\n      out += 1\n    } loop {\n      j += 1\n    } until j == 3\n",
            "fn none()\n  requires k < 8\n{}\n",
        ],
    );
    let mixed =
        module("k: u32\nout: u32\nfn one() requires k<8\n  ensures out==old(out)+1 {out+=1}");
    has(
        &canonical(&mixed),
        &["fn one() requires k < 8\n  ensures out == old(out) + 1\n{\n  out += 1\n}\n"],
    );
}

#[test]
fn session_fixture_formats_every_modern_construct() {
    let formatted = canonical(SESSIONS);
    has(
        &formatted,
        &[
            "//! Session table fixture.\nedition \"2027\"\n\nenum Mode { A, B }\n",
            "enum Sess { Idle, Open { key: u32, nonce: u32 }, Shut { code: u32, n: u32 } }\n",
            "  Open {\n    key: secret u32, // kept secret\n    nonce: u32,\n  },\n}\n",
            "enum Box<const N: u32> { A, B }\nenum Tall<const N: u32> { A, B }\n",
            "enum Wide<const N: u32> {\n  // lead\n  A, // tail\n  Rec {\n    a: u32,\n    b: u32\n  }\n}\n",
            "type Pair = (u32, Mode)\ntype Arr = [Mode; 4]\nconst P: Pair = (1, Mode::A)\n",
            "  match o {\n    Opt::Some(v) if v > 1 => {\n      s += v\n    },\n",
            "    _ => {}\n  }\n  if let Opt::Some(v) = t[0] {\n    s += v\n  } else if let Opt::Some(w) = t[1] {\n",
            "  while let Opt::Some(v) = t[i] {\n    s += v\n    i += 1\n    if i == 2 {\n      break\n    }\n  }\n",
            "  let r = match o {\n    Opt::None => 0,\n    Opt::Some(v) => v\n  }\n  s + r\n}\n",
            "impl<const N: u32> Ring<N> {\n  fn bump(&mut self, v: &u32)\n    requires v < 8\n  {\n    self.head += v\n  }\n}\n",
            "fn peek(a: &[Mode; 2], w: &mut [Mode; 2]) {\n  skip\n}\n",
            "fn one() requires k < 8 ensures out == old(out) + 1 {\n",
            "fn step(i: &u32)\n  // why\n  requires i < 2 // bound\n  ensures i == old(i)\n{\n  match cfgs[i].tagged {\n",
            "    Sess::Open { key, .. } if key == 0 => {\n      out += 1\n    },\n    Sess::Shut { .. } => {\n",
            "    Sess::Idle | Sess::Open { .. } => {\n      skip\n    }\n  }\n",
            "  if let Sess::Open { key, .. } = cfgs[i].tagged {\n    out += 1\n  } else if let Sess::Idle = alts[i].tagged {\n    out += 2\n  } else if k == 1 {\n    out += 4\n  } else {\n    out += 3\n  }\n",
            "  retag cfgs[i].mode: Mode::A -> Mode::B\n  with {\n    let t = k\n  } do {\n    out += t\n  }\n",
            "  for j in (0..4).rev().step_by(2) {\n    out += j\n  }\n  cant peek(&ms, &mut ws)\n  cant r.bump(&k)\n}\n",
            "    from i == 0\n      invariant i <= 3 // inv\n      // dec\n      decreases 3 - i\n    {\n      out += 1\n    } loop {\n",
            "    from j == 0 invariant j <= 3 {\n      out += 1\n    } loop {\n      j += 1\n    } until j == 3\n  } delocal j = 3\n",
        ],
    );
}

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_recant-fmt"))
}

fn piped(args: &[&str], source: &str) -> Output {
    let mut child = cli()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(source.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

#[track_caller]
fn status(output: &Output, code: i32) {
    assert_eq!(output.status.code(), Some(code), "{output:?}");
}

#[test]
fn diff_mode_reports_changes_without_rewriting() {
    let temp = Temp::new("file");
    let formatted = format_str(SESSIONS).unwrap();
    let dirty = temp.put("dirty.rc", SESSIONS);
    let clean = temp.put("clean.rc", &formatted);
    let output = cli().arg("--diff").arg(&clean).output().unwrap();
    status(&output, 0);
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    let output = cli().arg("--diff").arg(&dirty).output().unwrap();
    status(&output, 1);
    assert!(output.stderr.is_empty(), "{output:?}");
    let label = dirty.to_str().unwrap();
    let diff = String::from_utf8(output.stdout).unwrap();
    assert_eq!(diff, unified_diff(label, SESSIONS, &formatted));
    assert!(
        diff.starts_with(&format!("--- a/{label}\n+++ b/{label}\n@@ -1,")),
        "{diff}"
    );
    has(
        &diff,
        &[
            "\n-enum Mode{A,B}\n",
            "\n+enum Mode { A, B }\n",
            "\n-fn main(){\n",
        ],
    );
    assert_eq!(fs::read_to_string(&dirty).unwrap(), SESSIONS);
    assert_eq!(fs::read_to_string(&clean).unwrap(), formatted);
}

#[test]
fn diff_mode_walks_directories_in_order() {
    let temp = Temp::new("walk");
    let formatted = format_str(SESSIONS).unwrap();
    let small = module("x: u32");
    let last = temp.put("z.rc", &small.replace("x: u32", "x:u32"));
    let first = temp.put("a/nested/y y.rc", SESSIONS);
    temp.put("a/clean.rc", &formatted);
    temp.put("target/rejected.rc", "?");
    temp.put("a/.git/rejected.rc", "?");
    let output = cli().arg("--diff").arg(&temp.0).output().unwrap();
    status(&output, 1);
    let diff = String::from_utf8(output.stdout).unwrap();
    assert_eq!(diff.matches("\n+++ ").count(), 2, "{diff}");
    let quoted = format!("--- \"a/{}\"\n", first.to_str().unwrap());
    let plain = format!("--- a/{}\n", last.to_str().unwrap());
    assert!(diff.starts_with(&quoted), "{diff}");
    assert!(diff.find(&plain).is_some_and(|at| at > 0), "{diff}");
    assert!(diff.ends_with(
        "@@ -1,5 +1,6 @@\n edition \"2027\"\n-x:u32\n+\n+x: u32\n fn main() {\n   skip\n }\n"
    ));
    assert_eq!(fs::read_to_string(first).unwrap(), SESSIONS);
}

#[test]
fn diff_mode_reads_standard_input_and_rejects_bad_input() {
    let formatted = format_str(SESSIONS).unwrap();
    let output = piped(&["--diff", "-"], &formatted);
    status(&output, 0);
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    let output = piped(&["--diff", "-"], SESSIONS);
    status(&output, 1);
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        unified_diff("-", SESSIONS, &formatted)
    );
    let broken = piped(&["--diff", "-"], "edition \"2027\"\nfn main( {");
    status(&broken, 2);
    assert!(broken.stdout.is_empty());
    assert!(String::from_utf8_lossy(&broken.stderr).contains("R-SYN-001"));
    let temp = Temp::new("bad");
    let source = "edition \"2027\"\nfn main() { if }\n";
    let path = temp.put("broken.rc", source);
    let output = cli().arg("--diff").arg(&path).output().unwrap();
    status(&output, 2);
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("broken.rc") && error.contains("R-SYN-001"),
        "{error}"
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), source);
    let missing = temp.0.join("missing.rc");
    let output = cli().arg("--diff").arg(&missing).output().unwrap();
    status(&output, 2);
    assert!(output.stdout.is_empty());
}

#[test]
fn mode_flags_exclude_each_other() {
    let temp = Temp::new("flags");
    let path = temp.put("dirty.rc", SESSIONS);
    for flags in [
        ["--check", "--diff"],
        ["--diff", "--check"],
        ["--diff", "--stdout"],
        ["--stdout", "--diff"],
        ["--check", "--stdout"],
        ["--stdout", "--check"],
    ] {
        let output = cli().args(flags).arg(&path).output().unwrap();
        status(&output, 2);
        assert!(output.stdout.is_empty());
        let error = String::from_utf8(output.stderr).unwrap();
        has(
            &error,
            &[
                "Usage: recant-fmt [--check | --diff | --stdout] [--json] [--stdin-filepath PATH] [PATH...]",
            ],
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), SESSIONS);
    }
    status(
        &cli()
            .args(["--diff", "--diff"])
            .arg(&path)
            .output()
            .unwrap(),
        2,
    );
    let help = cli().arg("--help").output().unwrap();
    status(&help, 0);
    has(
        &String::from_utf8(help.stdout).unwrap(),
        &["[--check | --diff | --stdout]"],
    );
}

#[test]
fn unified_diff_follows_diff_u_conventions() {
    assert_eq!(unified_diff("a.rc", "x\ny\n", "x\ny\n"), "");
    assert_eq!(
        unified_diff("a.rc", "one\ntwo\n", "one\n2\n"),
        "--- a/a.rc\n+++ b/a.rc\n@@ -1,2 +1,2 @@\n one\n-two\n+2\n"
    );
    let old: String = (1..=20).map(|n| format!("l{n}\n")).collect();
    let new = old.replace("l2\n", "L2\n").replace("l18\n", "l18\nnew\n");
    assert_eq!(
        unified_diff("a.rc", &old, &new),
        "--- a/a.rc\n+++ b/a.rc\n@@ -1,5 +1,5 @@\n l1\n-l2\n+L2\n l3\n l4\n l5\n@@ -16,5 +16,6 @@\n l16\n l17\n l18\n+new\n l19\n l20\n"
    );
    assert_eq!(
        unified_diff("a.rc", "x\ny", "x\ny\n"),
        "--- a/a.rc\n+++ b/a.rc\n@@ -1,2 +1,2 @@\n x\n-y\n\\ No newline at end of file\n+y\n"
    );
    assert_eq!(
        unified_diff("a.rc", "", "x\n"),
        "--- a/a.rc\n+++ b/a.rc\n@@ -0,0 +1 @@\n+x\n"
    );
    let quoted = unified_diff("my \"file\"\t\\ a.rc", "x\n", "y\n");
    assert!(
        quoted.starts_with(
            "--- \"a/my \\\"file\\\"\\t\\\\ a.rc\"\n+++ \"b/my \\\"file\\\"\\t\\\\ a.rc\"\n@@ -1 +1 @@\n"
        ),
        "{quoted}"
    );
    let old: String = (0..1500).map(|n| format!("a{n}\n")).collect();
    let new: String = (0..1500).map(|n| format!("b{n}\n")).collect();
    let huge = unified_diff("a.rc", &old, &new);
    assert!(
        huge.contains("@@ -1,1500 +1,1500 @@\n-a0\n"),
        "{}",
        &huge[..80]
    );
    assert_eq!(huge.matches("\n-a").count(), 1500);
    assert_eq!(huge.matches("\n+b").count(), 1500);
}
