use crate::check_harness::TempDir;
use recant_ast::diag::Code;
use recant_syntax::{parse, parse_checked, parse_file_checked};

#[test]
fn pub_visibility_enforces_cross_module_privacy_and_allows_public_and_internal_access() {
    let dir = TempDir::new("pub-visibility-basic");
    dir.write(
        "lib.rc",
        r#"edition "2027"
pub const PUB_STEP: u32 = 3
const PRIV_STEP: u32 = 5
pub type PubWord = u32
type PrivWord = u32
pub struct PubPair { a: u32, b: u32 }
struct PrivPair { a: u32 }
pub enum PubState { Idle, Active }
enum PrivState { Off, On }
pub const fn pub_double(v: u32) -> u32 { return v + v }
const fn priv_triple(v: u32) -> u32 { return v + v + v }
impl PubPair {
  pub const SCALE: u32 = 2
  const HIDDEN: u32 = 9
  pub fn step(&mut self) {
    self.a += Self::HIDDEN
    cant self.internal_bump()
  }
  fn internal_bump(&mut self) {
    self.b += 1
  }
}
fn internal_helper(x: &mut u32) {
  x += PRIV_STEP + priv_triple(1)
}
pub fn apply(p: &mut PubPair, st: &mut PubState, x: &mut PubWord) {
  local tmp: PrivWord = 0 {
    local inner: PrivPair {
      inner.a += 1
      tmp ^= inner.a
      inner.a -= 1
    } delocal inner
    local ps: PrivState {
      retag ps: PrivState::Off -> PrivState::On
      x += tmp
      retag ps: PrivState::On -> PrivState::Off
    } delocal ps
  } delocal tmp = 1
  cant internal_helper(&mut x)
  cant p.step()
  p.a += PUB_STEP + pub_double(1) + PubPair::SCALE
  retag st: PubState::Idle -> PubState::Active
}
"#,
    );

    let ok_flat = r#"edition "2027"
import "lib.rc"
p: PubPair
st: PubState
x: PubWord
fn main() {
  cant apply(&mut p, &mut st, &mut x)
  x += PUB_STEP + pub_double(2) + PubPair::SCALE
}
"#;
    let p_flat = dir.write("ok_flat.rc", ok_flat);
    parse_file_checked(&p_flat, ok_flat).unwrap();

    let ok_alias = r#"edition "2027"
import "lib.rc" as lib
p: lib::PubPair
st: lib::PubState
x: lib::PubWord
fn main() {
  cant lib::apply(&mut p, &mut st, &mut x)
  x += lib::PUB_STEP + lib::pub_double(2) + lib::PubPair::SCALE
}
"#;
    let p_alias = dir.write("ok_alias.rc", ok_alias);
    parse_file_checked(&p_alias, ok_alias).unwrap();

    let bad_cases = [
        (
            "priv_fn_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nx: u32\nfn main() { cant internal_helper(&mut x) }\n",
            "internal_helper",
        ),
        (
            "priv_fn_alias.rc",
            "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() { cant lib::internal_helper(&mut x) }\n",
            "lib::internal_helper",
        ),
        (
            "priv_const_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nx: u32\nfn main() { x += PRIV_STEP }\n",
            "PRIV_STEP",
        ),
        (
            "priv_const_alias.rc",
            "edition \"2027\"\nimport \"lib.rc\" as lib\nx: u32\nfn main() { x += lib::PRIV_STEP }\n",
            "lib::PRIV_STEP",
        ),
        (
            "priv_type_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nx: PrivWord\nfn main() { x += 1 }\n",
            "PrivWord",
        ),
        (
            "priv_struct_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\ns: PrivPair\nfn main() { s.a += 1 }\n",
            "PrivPair",
        ),
        (
            "priv_enum_flat.rc",
            "edition \"2027\"\nimport \"lib.rc\"\ne: PrivState\nfn main() { retag e: PrivState::Off -> PrivState::On }\n",
            "PrivState",
        ),
        (
            "priv_const_fn.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nconst BAD: u32 = priv_triple(2)\nx: u32\nfn main() { x += BAD }\n",
            "priv_triple",
        ),
        (
            "priv_method_dot.rc",
            "edition \"2027\"\nimport \"lib.rc\"\np: PubPair\nfn main() { cant p.internal_bump() }\n",
            "internal_bump",
        ),
        (
            "priv_method_dot_alias.rc",
            "edition \"2027\"\nimport \"lib.rc\" as lib\np: lib::PubPair\nfn main() { cant p.internal_bump() }\n",
            "internal_bump",
        ),
        (
            "priv_method_ufcs.rc",
            "edition \"2027\"\nimport \"lib.rc\"\np: PubPair\nfn main() { cant PubPair::internal_bump(&mut p) }\n",
            "internal_bump",
        ),
        (
            "priv_assoc_const.rc",
            "edition \"2027\"\nimport \"lib.rc\"\nx: u32\nfn main() { x += PubPair::HIDDEN }\n",
            "HIDDEN",
        ),
    ];

    for (file, src, needle) in bad_cases {
        let path = dir.write(file, src);
        let errs =
            parse_file_checked(&path, src).expect_err(&format!("{file} must fail with R-VIS-001"));
        assert!(
            errs.iter()
                .any(|d| d.code == Code::PrivateItem && d.message.contains(needle)),
            "{file}: expected R-VIS-001 naming {needle}, got {errs:?}"
        );
    }
}

#[test]
fn pub_visibility_preserves_legacy_open_exports_and_isolates_private_helpers() {
    let dir = TempDir::new("pub-compat-and-isolation");
    dir.write(
        "legacy.rc",
        r#"edition "2027"
const OPEN_C: u32 = 4
struct OpenS { v: u32 }
fn open_fn(s: &mut OpenS) { s.v += OPEN_C }
"#,
    );
    let use_legacy = r#"edition "2027"
import "legacy.rc"
s: OpenS
fn main() { cant open_fn(&mut s) }
"#;
    let p_legacy = dir.write("use_legacy.rc", use_legacy);
    parse_file_checked(&p_legacy, use_legacy).unwrap();

    dir.write(
        "mod_a.rc",
        r#"edition "2027"
fn helper(x: &mut u32) { x += 1 }
pub fn api_a(x: &mut u32) { cant helper(&mut x) }
"#,
    );
    dir.write(
        "mod_b.rc",
        r#"edition "2027"
fn helper(x: &mut u32) { x += 2 }
pub fn api_b(x: &mut u32) { cant helper(&mut x) }
"#,
    );
    let both = r#"edition "2027"
import "mod_a.rc"
import "mod_b.rc"
x: u32
fn helper(v: &mut u32) { v += 4 }
fn main() {
  cant api_a(&mut x)
  cant api_b(&mut x)
  cant helper(&mut x)
}
"#;
    let p_both = dir.write("both.rc", both);
    parse_file_checked(&p_both, both).unwrap();

    dir.write(
        "leaf.rc",
        r#"edition "2027"
fn secret_leaf(x: &mut u32) { x += 1 }
pub fn public_leaf(x: &mut u32) { cant secret_leaf(&mut x) }
"#,
    );
    dir.write(
        "mid_bad.rc",
        r#"edition "2027"
import "leaf.rc"
pub fn mid_call(x: &mut u32) { cant secret_leaf(&mut x) }
"#,
    );
    let root_bad = r#"edition "2027"
import "mid_bad.rc"
x: u32
fn main() { cant mid_call(&mut x) }
"#;
    let p_root_bad = dir.write("root_bad.rc", root_bad);
    let errs = parse_file_checked(&p_root_bad, root_bad).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::PrivateItem && d.message.contains("secret_leaf")),
        "expected transitive R-VIS-001, got {errs:?}"
    );
}

#[test]
fn edition_2026_rejects_pub_and_effects_while_preserving_legacy_identifiers() {
    for legacy_ok in [
        "edition \"2026\"\npub\nprocedure main\n  pub += 1\n",
        "edition \"2026\"\nneeds fails\nprocedure main\n  needs += fails\n",
        "edition \"2026\"\npub fn\nprocedure main\n  pub += fn\n",
        "edition \"2026\"\npub type\nprocedure main\n  pub += type\n",
        "edition \"2026\"\nu32 pub const K = 1\nprocedure main\n  pub += K\n",
    ] {
        parse_checked(legacy_ok).unwrap();
    }

    for rejected in [
        "edition \"2026\"\npub procedure main\n  skip\n",
        "edition \"2026\"\npub fn main() { skip }\n",
        "edition \"2026\"\npub struct S { u32 x }\nprocedure main\n  skip\n",
        "edition \"2026\"\npub enum E { A }\nprocedure main\n  skip\n",
        "edition \"2026\"\npub const K = 1\nprocedure main\n  skip\n",
        "edition \"2026\"\npub type T = u32\nprocedure main\n  skip\n",
        "edition \"2026\"\nprocedure main needs [Burn]\n  skip\n",
        "edition \"2026\"\nprocedure main fails []\n  skip\n",
    ] {
        let errs = parse(rejected).expect_err(&format!("must fail in 2026: {rejected}"));
        assert_eq!(errs[0].code, Code::Syntax, "{rejected}: {errs:?}");
    }
}

#[test]
fn needs_capabilities_check_direct_and_transitive_across_calls_and_recant() {
    let ok = r#"edition "2027"
a: [u32; 4]
x: u32
y: u32
fn pure_add(v: &mut u32) needs [] fails [] {
  for i in 0..4 {
    v += i as u32
  }
  with {
    let t: u32 = 3
  } do {
    v ^= t
  }
}
fn do_burn(v: &mut u32) needs [Burn] fails [] {
  burn v
}
fn do_mem(v: &mut u32) needs [Memory] fails [] {
  v ^= a[0]
}
fn do_park(v: &mut u32) needs [Park] fails [] {
  park v
  wake v
}
fn do_io(v: &u32) needs [Horizon] fails [] {
  out_commit v
}
fn combined() needs [Burn, Memory, Park, Horizon] {
  cant pure_add(&mut x)
  cant do_mem(&mut x)
  cant do_park(&mut y)
  cant do_io(&x)
  cant do_burn(&mut x)
}
fn main() {
  cant combined()
}
"#;
    parse_checked(ok).unwrap();

    let missing_cases = [
        (
            "direct burn",
            "edition \"2027\"\nx: u32\nfn f() needs [] { burn x }\nfn main() { cant f() }\n",
            "Burn",
        ),
        (
            "transitive burn",
            "edition \"2027\"\nx: u32\nfn leaf() { burn x }\nfn top() needs [] { cant leaf() }\nfn main() { cant top() }\n",
            "Burn",
        ),
        (
            "transitive recant memory",
            "edition \"2027\"\na: [u32; 4]\nx: u32\nfn leaf() { x ^= a[0] }\nfn top() needs [] { recant leaf() }\nfn main() { cant top() }\n",
            "Memory",
        ),
        (
            "direct park",
            "edition \"2027\"\nx: u32\nfn f() needs [] { park x; wake x }\nfn main() { cant f() }\n",
            "Park",
        ),
        (
            "direct horizon",
            "edition \"2027\"\nx: u32\nfn f() needs [] { out_commit x }\nfn main() { cant f() }\n",
            "Horizon",
        ),
    ];

    for (label, src, cap) in missing_cases {
        let errs = parse_checked(src).expect_err(label);
        assert!(
            errs.iter()
                .any(|d| d.code == Code::UndeclaredCapability && d.message.contains(cap)),
            "{label}: expected R-EFF-001 for {cap}, got {errs:?}"
        );
    }
}

#[test]
fn fails_trap_domains_verify_total_code_and_reject_unchecked_traps() {
    let ok_total = r#"edition "2027"
a: [u32; 4]
x: u32
y: u32
fn safe_div(dst: &mut u32, src: &u32) needs [] fails [] {
  dst += src / 2
}
fn safe_array(dst: &mut u32) needs [Memory] fails [] {
  dst ^= a[2]
}
fn safe_branch(cond: &u32, dst: &mut u32) needs [] fails [] {
  if cond != 0 {
    dst += 1
  }
}
fn main() needs [Memory] fails [] {
  cant safe_div(&mut x, &y)
  cant safe_array(&mut x)
  cant safe_branch(&y, &mut x)
}
"#;
    parse_checked(ok_total).unwrap();

    let trap_cases = [
        (
            "unchecked div",
            "edition \"2027\"\nx: u32\ny: u32\nfn f() fails [] { x += y / x }\nfn main() { skip }\n",
            "DivZero",
        ),
        (
            "literal div zero",
            "edition \"2027\"\nx: u32\ny: u32\nfn f() fails [] { x += y / 0 }\nfn main() { skip }\n",
            "DivZero",
        ),
        (
            "signed min div -1",
            "edition \"2027\"\nx: i32\ny: i32\nfn f() fails [] { x += y /$ -1 }\nfn main() { skip }\n",
            "DivZero",
        ),
        (
            "direct assert",
            "edition \"2027\"\nx: u32\nfn f() fails [] { assert x == 0 }\nfn main() { skip }\n",
            "Assert",
        ),
        (
            "dynamic array bounds",
            "edition \"2027\"\na: [u32; 4]\nx: u32\ni: u32\nfn f() needs [Memory] fails [] { x ^= a[i] }\nfn main() { skip }\n",
            "Bounds",
        ),
        (
            "slice bounds",
            "edition \"2027\"\na: [u32; 4]\nx: u32\nfn f(s: &[u32], out: &mut u32) needs [Memory] fails [] { out ^= s[0] }\nfn main() { cant f(&a[0..2], &mut x) }\n",
            "Bounds",
        ),
        (
            "recant burn triggers horizon trap",
            "edition \"2027\"\nx: u32\nfn erase() needs [Burn] fails [] { burn x }\nfn rev_bad() needs [Burn] fails [] { recant erase() }\nfn main() { skip }\n",
            "Horizon",
        ),
        (
            "transitive recant across burn",
            "edition \"2027\"\nx: u32\nfn erase() { burn x }\nfn mid() { cant erase() }\nfn rev_bad() needs [Burn] fails [] { recant mid() }\nfn main() { skip }\n",
            "Horizon",
        ),
        (
            "in_exch triggers horizon trap",
            "edition \"2027\"\nx: u32\nfn f() needs [Horizon] fails [] { in_exch x }\nfn main() { skip }\n",
            "Horizon",
        ),
    ];

    for (label, src, trap) in trap_cases {
        let errs = parse_checked(src).expect_err(label);
        assert!(
            errs.iter()
                .any(|d| d.code == Code::UndeclaredTrap && d.message.contains(trap)),
            "{label}: expected R-EFF-002 for {trap}, got {errs:?}"
        );
    }

    let ok_declared_traps = r#"edition "2027"
a: [u32; 4]
x: u32
y: u32
fn erase() needs [Burn] fails [] { burn x }
fn everything() needs [Burn, Memory] fails [Bounds, DivZero, Assert, Horizon] {
  assert y != 0
  x ^= a[y]
  x += 10 / y
  recant erase()
}
fn main() { skip }
"#;
    parse_checked(ok_declared_traps).unwrap();
}

#[test]
fn mutual_recursion_fixed_point_terminates_and_propagates_effects() {
    let ok_mutual = r#"edition "2027"
x: u32
fn even() needs [Burn] fails [Frame, Assert] {
  if x != 0 {
    x -= 1
    cant odd()
  } fi x == 0
}
fn odd() needs [Burn] fails [Frame, Assert] {
  if x != 0 {
    burn x
  } fi x == 0
  if x != 0 {
    cant even()
  } fi x == 0
}
fn main() needs [Burn] fails [Frame, Assert] {
  cant even()
}
"#;
    parse_checked(ok_mutual).unwrap();

    let missing_frame = ok_mutual.replace(
        "fn even() needs [Burn] fails [Frame, Assert]",
        "fn even() needs [Burn] fails [Assert]",
    );
    let errs = parse_checked(&missing_frame).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UndeclaredTrap && d.message.contains("Frame")),
        "expected R-EFF-002 for Frame on mutual recursion, got {errs:?}"
    );

    let missing_burn = ok_mutual.replace(
        "fn main() needs [Burn] fails [Frame, Assert]",
        "fn main() needs [] fails [Frame, Assert]",
    );
    let errs = parse_checked(&missing_burn).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UndeclaredCapability && d.message.contains("Burn")),
        "expected R-EFF-001 for transitive Burn across mutual recursion, got {errs:?}"
    );
}

#[test]
fn unknown_and_duplicate_effect_tokens_report_r_eff_003() {
    for (label, src) in [
        (
            "unknown cap",
            "edition \"2027\"\nfn main() needs [Quantum] { skip }\n",
        ),
        (
            "trap in needs",
            "edition \"2027\"\nfn main() needs [Bounds] { skip }\n",
        ),
        (
            "cap in fails",
            "edition \"2027\"\nfn main() fails [Burn] { skip }\n",
        ),
        (
            "unknown trap",
            "edition \"2027\"\nfn main() fails [Overflow] { skip }\n",
        ),
        (
            "duplicate cap",
            "edition \"2027\"\nfn main() needs [Burn, Burn] { skip }\n",
        ),
        (
            "duplicate trap",
            "edition \"2027\"\nfn main() fails [Assert, Assert] { skip }\n",
        ),
        (
            "duplicate needs clause",
            "edition \"2027\"\nfn main() needs [Burn] needs [Memory] { skip }\n",
        ),
        (
            "duplicate fails clause",
            "edition \"2027\"\nfn main() fails [Assert] fails [Bounds] { skip }\n",
        ),
    ] {
        let errs = parse_checked(src).expect_err(label);
        assert!(
            errs.iter().any(|d| d.code == Code::UnknownEffect),
            "{label}: expected R-EFF-003, got {errs:?}"
        );
    }
}

#[test]
fn imported_module_effect_errors_anchor_to_import_directive() {
    let dir = TempDir::new("imported-effects");
    dir.write(
        "eff_lib.rc",
        "edition \"2027\"\npub fn bad_eff(x: &mut u32) needs [] { burn x }\n",
    );
    let main_src =
        "edition \"2027\"\nimport \"eff_lib.rc\"\nx: u32\nfn main() { cant bad_eff(&mut x) }\n";
    let path = dir.write("main.rc", main_src);
    let errs = parse_file_checked(&path, main_src).unwrap_err();
    assert!(
        errs.iter().any(|d| {
            d.code == Code::UndeclaredCapability
                && d.message.contains("eff_lib.rc")
                && d.message.contains("Burn")
        }),
        "expected anchored R-EFF-001, got {errs:?}"
    );
}

#[test]
fn raw_memory_with_div_and_const_generic_effects_and_visibility() {
    let raw_mem_ok = "edition \"2027\"\nx: word\nfn f() needs [Memory] fails [Bounds] { x ^= m[0] }\nfn main() { cant f() }\n";
    parse_checked(raw_mem_ok).unwrap();

    let raw_mem_no_cap = "edition \"2027\"\nx: word\nfn f() needs [] fails [Bounds] { x ^= m[0] }\nfn main() { cant f() }\n";
    let errs = parse_checked(raw_mem_no_cap).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UndeclaredCapability && d.message.contains("Memory")),
        "{errs:?}"
    );

    let raw_mem_no_trap = "edition \"2027\"\nx: word\nfn f() needs [Memory] fails [] { x ^= m[0] }\nfn main() { cant f() }\n";
    let errs = parse_checked(raw_mem_no_trap).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UndeclaredTrap && d.message.contains("Bounds")),
        "{errs:?}"
    );

    let with_div_bad = "edition \"2027\"\nx: u32\ny: u32\nz: u32\nfn f() needs [] fails [] { with { let t: u32 = y / z } do { x ^= t } }\nfn main() { cant f() }\n";
    let errs = parse_checked(with_div_bad).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UndeclaredTrap && d.message.contains("DivZero")),
        "{errs:?}"
    );

    let dir = TempDir::new("generic-pub-effects");
    dir.write(
        "gen_lib.rc",
        "edition \"2027\"\nfn priv_gen<const N: u32>(a: &mut [u32; N]) { a[0] += 1 }\npub fn pub_gen<const N: u32>(a: &mut [u32; N]) needs [Memory] fails [] { a[0] += 1 }\n",
    );
    let ok_src = "edition \"2027\"\nimport \"gen_lib.rc\"\na: [u32; 4]\nfn main() needs [Memory] fails [] { cant pub_gen::<4>(&mut a) }\n";
    let ok_path = dir.write("ok.rc", ok_src);
    parse_file_checked(&ok_path, ok_src).unwrap();

    let bad_src = "edition \"2027\"\nimport \"gen_lib.rc\"\na: [u32; 4]\nfn main() { cant priv_gen::<4>(&mut a) }\n";
    let bad_path = dir.write("bad.rc", bad_src);
    let errs = parse_file_checked(&bad_path, bad_src).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::PrivateItem && d.message.contains("priv_gen")),
        "{errs:?}"
    );
}

#[test]
fn private_impl_bypasses_and_type_position_shadowing_report_r_vis_001() {
    let dir = TempDir::new("priv-impl-bypasses");
    dir.write(
        "impl_lib.rc",
        r#"edition "2027"
pub struct Boxed<const N: u32> { buf: [u32; N] }
pub struct Token { v: u32 }
struct PrivOnly { v: u32 }
impl<const N: u32> Boxed<N> {
  pub fn open(&mut self) { cant self.secret_method() }
  fn secret_method(&mut self) { self.buf[0] += 1 }
}
impl Token {
  pub const PUBLIC_TAG: u32 = 3
  const HIDDEN_TAG: u32 = 7
  pub const fn make() -> Token { return Token { v: 2 } }
  pub const fn public_cf(self) -> u32 { return self.secret_cf() }
  const fn secret_cf(self) -> u32 { return self.v + 5 }
}
"#,
    );

    let ok_src = r#"edition "2027"
import "impl_lib.rc"
type AliasToken = Token
const OK_CF: u32 = Token::make().public_cf()
const OK_TAG: u32 = AliasToken::PUBLIC_TAG
b: Boxed<4>
x: u32
fn main() {
  cant b.open()
  x += OK_CF + OK_TAG
}
"#;
    let ok_path = dir.write("ok.rc", ok_src);
    parse_file_checked(&ok_path, ok_src).unwrap();

    for (file, src, needle) in [
        (
            "generic_priv_method.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\nb: Boxed<4>\nfn main() { cant b.secret_method() }\n",
            "secret_method",
        ),
        (
            "alias_priv_const_stmt.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\ntype A = Token\nx: u32\nfn main() { x += A::HIDDEN_TAG }\n",
            "HIDDEN_TAG",
        ),
        (
            "alias_priv_const_decl.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\ntype A = Token\nconst BAD: u32 = A::HIDDEN_TAG\nx: u32\nfn main() { x += BAD }\n",
            "HIDDEN_TAG",
        ),
        (
            "priv_dot_const_fn.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\nconst BAD: u32 = Token::make().secret_cf()\nx: u32\nfn main() { x += BAD }\n",
            "secret_cf",
        ),
        (
            "var_same_name_as_priv_type.rc",
            "edition \"2027\"\nimport \"impl_lib.rc\"\nPrivOnly: PrivOnly\nfn main() { PrivOnly.v += 1 }\n",
            "PrivOnly",
        ),
    ] {
        let path = dir.write(file, src);
        let errs = parse_file_checked(&path, src).expect_err(file);
        assert!(
            errs.iter()
                .any(|d| d.code == Code::PrivateItem && d.message.contains(needle)),
            "{file}: expected R-VIS-001 naming {needle}, got {errs:?}"
        );
    }
}

#[test]
fn match_and_if_let_payload_bindings_shadow_private_items_cleanly() {
    let dir = TempDir::new("match-if-let-shadow");
    dir.write(
        "enum_lib.rc",
        r#"edition "2027"
const v: u32 = 99
pub enum Opt { None, Some(u32) }
pub fn read_match(o: &Opt, out: &mut u32) {
  match o {
    Opt::Some(v) => { out += v },
    Opt::None => { skip }
  }
}
pub fn read_if_let(o: &Opt, out: &mut u32) {
  if let Opt::Some(v) = o {
    out += v
  }
}
"#,
    );

    let ok_src = r#"edition "2027"
import "enum_lib.rc"
o: Opt
out: u32
fn main() {
  cant read_match(&o, &mut out)
  cant read_if_let(&o, &mut out)
  match o {
    Opt::Some(v) => { out += v },
    Opt::None => { skip }
  }
  if let Opt::Some(v) = o {
    out += v
  }
}
"#;
    let ok_path = dir.write("ok.rc", ok_src);
    let program = parse_file_checked(&ok_path, ok_src).unwrap();
    let printed = recant_syntax::print::print(&program);
    assert!(
        !printed.contains("99"),
        "payload binding v must not be mangled into private const 99:\n{printed}"
    );

    let else_leak = r#"edition "2027"
import "enum_lib.rc"
o: Opt
out: u32
fn main() {
  if let Opt::Some(v) = o {
    out += v
  } else {
    out += v
  }
}
"#;
    let leak_path = dir.write("else_leak.rc", else_leak);
    let errs = parse_file_checked(&leak_path, else_leak).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::PrivateItem && d.message.contains("`v`")),
        "else branch must not inherit if-let payload binding: {errs:?}"
    );
}

#[test]
fn lowered_traps_recursive_slice_frames_imported_local_arrays_and_clean_diag_names() {
    let lut_bad = r#"edition "2027"
const TABLE: [u32; 4] = [10, 20, 30, 40]
i: u32
out: u32
fn f() needs [] fails [] { out ^= TABLE[i] }
fn main() { cant f() }
"#;
    let errs = parse_checked(lut_bad).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UndeclaredTrap && d.message.contains("Bounds")),
        "dynamic const array lookup must require Bounds: {errs:?}"
    );
    parse_checked(&lut_bad.replace("fails []", "fails [Bounds]")).unwrap();

    let dyn_len_bad = r#"edition "2027"
grid: [[u32; 2]; 2]
i: u32
out: u32
fn f() needs [] fails [] { out += len(grid[i]) }
fn main() { cant f() }
"#;
    let errs = parse_checked(dyn_len_bad).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UndeclaredTrap && d.message.contains("Bounds")),
        "dynamic len(grid[i]) must require Bounds: {errs:?}"
    );
    parse_checked(&dyn_len_bad.replace("fails []", "fails [Bounds]")).unwrap();

    let self_swap_bad = r#"edition "2027"
grid: [[u32; 2]; 2]
fn f() needs [Memory] fails [Bounds] { grid[0][0] <=> grid[0][0] }
fn main() { cant f() }
"#;
    let errs = parse_checked(self_swap_bad).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UndeclaredTrap && d.message.contains("Assert")),
        "multi-dim self-swap must require Assert: {errs:?}"
    );
    parse_checked(&self_swap_bad.replace("fails [Bounds]", "fails [Bounds, Assert]")).unwrap();

    let rec_slice_bad = r#"edition "2027"
arr: [u32; 4]
n: u32
fn rec_slice(s: &[u32], k: &mut u32) needs [] fails [Frame, Bounds, Assert] {
  if k != 0 {
    k -= 1
    cant rec_slice(&s[0..0], k)
  } fi k == 0
}
fn main() { cant rec_slice(&arr[0..4], &mut n) }
"#;
    let errs = parse_checked(rec_slice_bad).unwrap_err();
    assert!(
        errs.iter()
            .any(|d| d.code == Code::UndeclaredCapability && d.message.contains("Memory")),
        "recursive slice call needs frame stack Memory: {errs:?}"
    );
    parse_checked(&rec_slice_bad.replace("needs []", "needs [Memory]")).unwrap();

    let dir = TempDir::new("imported-local-arr-and-priv-strip");
    dir.write(
        "local_arr_lib.rc",
        r#"edition "2027"
pub fn use_local(x: &mut u32) needs [Memory] fails [Assert] {
  local a: [u32; 4] {
    x ^= a[0]
  } delocal a
}
"#,
    );
    let ok_local = "edition \"2027\"\nimport \"local_arr_lib.rc\"\nx: u32\nfn main() needs [Memory] fails [Assert] { cant use_local(&mut x) }\n";
    let ok_local_path = dir.write("ok_local.rc", ok_local);
    parse_file_checked(&ok_local_path, ok_local).unwrap();

    dir.write(
        "priv_blame_lib.rc",
        r#"edition "2027"
fn hidden_burn(x: &mut u32) { burn x }
pub fn api(x: &mut u32) needs [] { cant hidden_burn(x) }
"#,
    );
    let blame_src =
        "edition \"2027\"\nimport \"priv_blame_lib.rc\"\nx: u32\nfn main() { cant api(&mut x) }\n";
    let blame_path = dir.write("blame.rc", blame_src);
    let errs = parse_file_checked(&blame_path, blame_src).unwrap_err();
    assert!(
        errs.iter().any(|d| {
            d.code == Code::UndeclaredCapability
                && d.message.contains("hidden_burn")
                && !d.message.contains("$priv")
        }),
        "diagnostic must strip internal $priv prefix: {errs:?}"
    );
}
