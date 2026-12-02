//! Law L6, safe automatic uncomputation (#1067), on the machines: a `with`
//! whose setup holds every statement kind runs forward on the R-MIR
//! interpreter and the PISA-T emulator to its model, with every `let`
//! temporary, array word and setup word restored, and backward on both to
//! the exact start; the Feistel cipher of `scoped/with_feistel.rc`
//! encrypts to its model, and `uncall` of the procedure that holds its
//! `with`s decrypts; `recant check` names `R-WF-028` and L6 is enforced;
//! and, live with Z3, `recant check --prove` proves the cipher's contracts
//! (checking L6 among its laws) and refutes a broken round.

use crate::check_gate::{fresh_tools, proved};
use crate::stdlib::Kernel;
use crate::support::{Temp, example, examples_dir, recant, recant_tools};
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

/// A `with` whose setup holds every statement kind a setup may: `let`s,
/// every update operator, a swap, every array statement, an `if` with
/// omitted `fi`, a `from` loop, a `for`, a call and an uncall with
/// arguments, an `assert`, a `local`, a nested `with` and a `skip`. The body
/// copies `t ^ u` out.
const EVERY_KIND: &str = "\
a b c out
array v[4]
procedure bump(x, acc)
  acc += x
procedure main
  with
    let t = a + b;
    t += c;
    t -= 1;
    t rotl= 3;
    t rotr= 1;
    let u = 0;
    u <=> t;
    t ^= u >> 2;
    u <=> v[1];
    t ^= v[2];
    v[3] += t;
    if t == 0 then u += 5 else u ^= 7 fi;
    let k = 0;
    from k == 0 do k += 1; t += k loop skip until k == 3;
    for i = 0 to 2 do t += i rof;
    call bump(u, t);
    uncall bump(c, t);
    assert k == 3;
    local w = t do u ^= w delocal w = t;
    with let z = u do t ^= z end;
    skip
  do
    out ^= t ^ u
  end
";

/// `EVERY_KIND`'s `t ^ u` at the body.
fn every_kind_model(a: u32, b: u32, c: u32, v: [u32; 4]) -> u32 {
    let mut t = a.wrapping_add(b).wrapping_add(c).wrapping_sub(1);
    t = t.rotate_left(3).rotate_right(1);
    let mut u = t;
    t = u >> 2;
    u = v[1];
    t ^= v[2];
    if t == 0 {
        u = u.wrapping_add(5);
    } else {
        u ^= 7;
    }
    t = t.wrapping_add(6).wrapping_add(3);
    t = t.wrapping_add(u).wrapping_sub(c);
    u ^= t;
    t ^= u;
    t ^ u
}

#[test]
fn a_setup_of_every_kind_is_uncomputed_both_ways_on_both_engines() {
    let k = Kernel::of("every kind", EVERY_KIND, 4, 4, 16);
    let n = k.vars();
    let mut w = Words(0x1067);
    let corners = [
        [0, 0, 0],
        [1, 0, 0],
        [0xFFFF_FFFF, 1, 0],
        [7, 9, 0x8000_0000],
    ];
    let random: Vec<[u32; 3]> = (0..24).map(|_| [w.next(), w.next(), w.next()]).collect();
    for (i, [a, b, c]) in corners.into_iter().chain(random).enumerate() {
        let v = match i % 3 {
            0 => [0; 4],
            1 => [1, 2, 0, 4],
            _ => [w.next(), w.next(), w.next(), w.next()],
        };
        let mut start = vec![a, b, c, 0];
        start.resize(n, 0);
        start.extend(v);
        let end = k.both_ways(&start);
        let mut want = start.clone();
        want[3] = every_kind_model(a, b, c, v);
        assert_eq!(end, want, "{a:#x} {b:#x} {c:#x} {v:x?}");
    }
    // a `let` slot that is not zero on entry stops at its zero assertion
    let mut dirty = vec![1, 2, 3, 0];
    dirty.resize(n, 0);
    dirty[n - 1] = 1;
    dirty.extend([0; 4]);
    assert_eq!(k.mir(Dir::Forward, &dirty), Err("SAssert".into()));
    assert_eq!(k.emu(EmuDir::Forward, &dirty), Err("SAssert".into()));
}

/// The cipher's round function and four rounds (`with_feistel.rc`).
fn feistel_f(r: u32, k: u32) -> u32 {
    let t = r.wrapping_add(k).rotate_left(5);
    let mut f = t.wrapping_mul(0x9E37_79B9);
    if t & 1 == 1 {
        f = f.wrapping_add(k);
    }
    f.wrapping_add(t).wrapping_add(t)
}

fn encrypt(mut l: u32, mut r: u32, keys: [u32; 4]) -> (u32, u32) {
    for k in keys {
        (l, r) = (r, l ^ feistel_f(r, k));
    }
    (l, r)
}

fn decrypt(mut l: u32, mut r: u32, keys: [u32; 4]) -> (u32, u32) {
    for k in keys.into_iter().rev() {
        (l, r) = (r ^ feistel_f(l, k), l);
    }
    (l, r)
}

/// The cipher's store: the halves, its seven slots, then the keys.
fn store(l: u32, r: u32, keys: [u32; 4]) -> Vec<u32> {
    let mut s = vec![l, r];
    s.resize(9, 0);
    s.extend(keys);
    s
}

#[test]
fn the_feistel_cipher_encrypts_and_uncall_of_its_withs_decrypts() {
    let src = example("scoped/with_feistel.rc");
    let enc = Kernel::of("with_feistel.rc", &src, 4, 5, 0);
    assert_eq!(enc.vars(), 9);
    let main = src.find("procedure main").expect("main");
    let dec_src = format!("{}procedure main\n  uncall encrypt\n", &src[..main]);
    let dec = Kernel::of("with_feistel.rc decrypt", &dec_src, 4, 5, 0);
    let mut w = Words(0x0FE1_57E1);
    for _ in 0..24 {
        let keys = [w.next(), w.next(), w.next(), w.next()];
        let (l, r) = (w.next(), w.next());
        let (cl, cr) = encrypt(l, r, keys);
        assert_eq!(enc.both_ways(&store(l, r, keys)), store(cl, cr, keys));
        assert_eq!(decrypt(cl, cr, keys), (l, r));
        assert_eq!(dec.both_ways(&store(cl, cr, keys)), store(l, r, keys));
    }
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
fn check_names_with_uncompute_and_l6_is_enforced() {
    check_says(
        "with_bad_1067.rc",
        "a b out\nprocedure main\n  with let t = a * b do a += 1; out ^= t end;\n  with let u = a; burn b do out ^= u end\n",
        "{f}:3:25: R-WF-028 with-uncompute: the body of this `with` writes `a`, which its setup reads: the synthesized uncomputation would not restore it (L6 Bennett disjointness; the body may read the setup's words, and write only others)\n\
         {f}:4:19: R-WF-028 with-uncompute: `burn` in the setup of a `with` cannot be uncomputed: the setup must be reversible computation, as the reader runs its exact inverse after the body (L6)\n",
    );
    let r = recant(&["laws"]);
    assert_eq!(r.code, Exit::Ok, "{r:?}");
    assert!(
        r.out
            .contains("L6   enforced  Safe automatic uncomputation\n"),
        "{}",
        r.out
    );
    assert!(r.out.contains("codes: R-WF-028\n"), "{}", r.out);
}

#[test]
#[ignore = "needs Z3 (scripts/smt/setup.sh): recant check --prove on the L6 Feistel cipher and a broken round, live"]
fn with_the_solver_check_prove_proves_the_feistel_cipher_and_refutes_a_broken_round() {
    let t = Temp::new("tools");
    let tools = fresh_tools(&t);
    let file = examples_dir().join("scoped/with_feistel.rc");
    let file = file.to_str().expect("UTF-8 path");
    let out = proved(&tools, file, &["round", "main"]);
    let laws = "\"laws_checked\":[\"L1\",\"L2\",\"L3\",\"L4\",\"L5\",\"L6\",\"L7\",\"L8\",\"L10\",\"L12\"]";
    assert!(out.contains(laws), "{out}");
    // one more `f += t` in the setup: the round no longer meets its
    // `ensures`, and Z3 gives a counterexample
    let src = example("scoped/with_feistel.rc");
    let from = "    for j = 1 to 2 do f += t rof";
    assert!(src.contains(from), "the edit applies");
    let to = "    for j = 1 to 3 do f += t rof";
    let broken = Temp::with("with_feistel_broken.rc", &src.replacen(from, to, 1));
    let f = broken.path().display().to_string();
    let r = recant_tools(&["check", &f, "--prove", "--json"], &tools);
    assert_eq!(r.code, Exit::Diagnostics, "{r:?}");
    assert!(r.out.starts_with("{\"ok\":false,"), "{}", r.out);
    let refuted = "{\"procedure\":\"round\",\"outcome\":\"refuted\",\"detail\":\"counterexample: ";
    assert!(r.out.contains(refuted), "{}", r.out);
    assert!(
        r.out
            .contains("{\"procedure\":\"main\",\"outcome\":\"proved\","),
        "{}",
        r.out
    );
    let _ = std::fs::remove_dir_all(t.path());
}
