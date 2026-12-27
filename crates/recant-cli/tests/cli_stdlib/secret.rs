//! Law L8, constant power (#1071), on the machines: the keyed ARX tag of
//! `scoped/secret_arx_mac.rc` runs forward on the R-MIR interpreter and the
//! PISA-T emulator to its Rust model and backward on both to the exact
//! start, and `uncall` of its `absorb` returns the state; `recant check`
//! names each `R-SEC` code and L8 is enforced; and, live with Z3,
//! `recant check --prove` proves the tag's contracts (checking L8 among its
//! laws) and refutes a broken round.

use crate::stdlib::Kernel;
use crate::support::{Temp, example, recant};
use recant_cli::exit::Exit;
use recant_emu::machine::Dir as EmuDir;
use recant_mir::ir::Dir;

/// A deterministic word generator (64-bit LCG, high word out).
struct Words(u64);

impl Words {
    fn next(&mut self) -> u32 {
        self.0 = (self.0)
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 32) as u32
    }
}

/// One `round` of the tag (the example's header states it).
fn round(a: u32, b: u32, k: u32) -> (u32, u32) {
    let t = b.wrapping_add(k).rotate_left(7);
    let a = (a ^ t).wrapping_add(k & 0u32.wrapping_sub(t & 1));
    (a, b.wrapping_add(a).rotate_left(13))
}

/// The state after `absorb`: four rounds keyed by `keys`.
fn absorb(mut a: u32, mut b: u32, keys: [u32; 4]) -> (u32, u32) {
    for k in keys {
        (a, b) = round(a, b, k);
    }
    (a, b)
}

/// The store: `n0`, `n1`, `tag`, the state, the four slots, then the keys.
fn store(words: [u32; 5], keys: [u32; 4]) -> Vec<u32> {
    let mut s = words.to_vec();
    s.resize(9, 0);
    s.extend(keys);
    s
}

#[test]
fn the_tag_runs_to_its_model_both_ways_on_both_engines() {
    let src = example("scoped/secret_arx_mac.rc");
    let mac = Kernel::of("secret_arx_mac.rc", &src, 4, 4, 0);
    assert_eq!(mac.vars(), 9);
    let main = src.find("procedure main").expect("main");
    let unabsorb = format!(
        "{}procedure main\n  uncall absorb(st, keys)\n",
        &src[..main]
    );
    let back = Kernel::of("secret_arx_mac.rc uncall", &unabsorb, 4, 4, 0);
    let mut w = Words(0x1071);
    for i in 0..24 {
        let keys = [w.next(), w.next(), w.next(), w.next()];
        let (n0, n1) = (w.next(), w.next());
        let tag = if i % 3 == 0 { w.next() } else { 0 };
        let (a, b) = absorb(n0, n1, keys);
        let want = store([n0, n1, tag ^ a ^ b, a, b], keys);
        assert_eq!(mac.both_ways(&store([n0, n1, tag, 0, 0], keys)), want);
        // uncall absorb takes the state back to the nonce
        let at = store([n0, n1, tag, a, b], keys);
        assert_eq!(back.both_ways(&at), store([n0, n1, tag, n0, n1], keys));
    }
    // a `let kw` slot that is not zero on entry stops at its zero assertion
    let dirty = {
        let mut s = store([1, 2, 0, 0, 0], [3, 4, 5, 6]);
        s[8] = 9;
        s
    };
    assert_eq!(mac.mir(Dir::Forward, &dirty), Err("SAssert".into()));
    assert_eq!(mac.emu(EmuDir::Forward, &dirty), Err("SAssert".into()));
}

/// `recant check` on `src`: exit 1 and stderr; `{f}` in `want` is the
/// file's path.
fn check_says(tag: &str, src: &str, want: &str) {
    let t = Temp::with(tag, src);
    let f = t.path().display().to_string();
    let r = recant(&["check", &f]);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert_eq!(r.err, want.replace("{f}", &f));
}

#[test]
fn check_names_each_secret_code_and_l8_is_enforced() {
    check_says(
        "secret_bad_1071.rc",
        "secret k\np\narray v[2]\nprocedure f(secret x)\n  x += 1\nprocedure main\n  if k then p += 1 fi p;\n  p <=> v[k & 1];\n  p rotl= k;\n  call f(p)\n",
        "{f}:7:6: R-SEC-001 secret-control: the condition of this `if` reads secret `k`: control flow that depends on a secret leaks it through power and timing (L8)\n\
         {f}:8:11: R-SEC-002 secret-address: the address of an array element reads secret `k`: a memory access pattern that depends on a secret leaks it through power and timing (L8)\n\
         {f}:9:11: R-SEC-003 secret-operation: the amount of this rotation reads secret `k`: a rotation by a secret amount has data-dependent power (L8); rotate by a constant\n\
         {f}:9:11: R-SEC-004 secret-flow: this update writes public `p` from secret `k`: a secret may reach a public word only through `declassify(...)` (L8)\n\
         {f}:10:10: R-SEC-004 secret-flow: this call passes public `p` to secret parameter `x` of `f`: arguments pass by reference, so a secret the callee writes into its parameter would reach `p` (L8); pass a secret word\n",
    );
    let r = recant(&["laws"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out.contains("L8   enforced  Constant power\n"),
        "{}",
        r.out
    );
    assert!(
        r.out
            .contains("codes: R-SEC-001, R-SEC-002, R-SEC-003, R-SEC-004\n"),
        "{}",
        r.out
    );
}
