use crate::selfhost::root;
use crate::selfhost_cgen::{accept_all, refuse_all};
use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::recant;

const E: &str =
    "edition \"2027\"\nx: u32\ny: u32\na: [u32; 4]\nb: [u32; 4]\nc: [u32; 3]\nd8: [u8; 4]\n";
const L: &str = "x y\narray a[4]\narray b[4]\narray c[3]\narray u8 d8[4]\n";
const F: &str =
    "fn f(d: &mut [u32; 4], s: &[u32; 4]) {\n  x ^= s[2]\n  d[1] += x\n  x ^= s[2]\n}\n";
const P: &str = "procedure f(array d[4], array s[4])\n  y ^= s[2];\n  d[1] += y;\n  y ^= s[2]\n";
const REC: &str = "  if x < 3 then\n    x += 1;\n    call @h(s)\n  fi x < 4\n";

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_array_parameter_errors_where_check_does() {
    let m = |body: &str| format!("{E}{F}fn main() {{\n{body}\n}}\n");
    let l = |body: &str| format!("{L}{P}procedure main\n{body}\n");
    refuse_all(&[
        m("  cant f(&mut a, &@a)"),
        m("  cant f(&mut @c, &b)"),
        m("  cant f(&mut @x, &b)"),
        m("  cant f(&mut a, &mut @b)"),
        m("  cant f(&mut a, &@d8)"),
        format!("{E}fn f(d: &[u32; 4]) {{\n  @d[0] += 1\n}}\nfn main() {{\n  cant f(&a)\n}}\n"),
        format!(
            "{E}fn f(d: &mut [u32; 4]) {{\n  d[0] += 1\n}}\nfn main() {{\n  cant f(&mut @x)\n}}\n"
        ),
        format!("{E}fn f(d: &mut u32) {{\n  d += 1\n}}\nfn main() {{\n  cant f(&mut @a)\n}}\n"),
        format!(
            "{E}fn f(d: &mut [u32; 4], o: &mut u32) {{\n  d[1] += o\n  o <=> a[2]\n}}\nfn main() {{\n  cant f(&mut @a, &mut x)\n}}\n"
        ),
        format!(
            "{E}fn g(d: &mut [u32; 4]) {{\n  d[0] += 1\n}}\nfn f(d: &mut [u32; 4]) {{\n  cant g(&mut b)\n}}\nfn main() {{\n  cant f(&mut @b)\n}}\n"
        ),
        format!(
            "{E}fn g(d: &mut [u32; 4]) {{\n  d[0] += 1\n}}\nfn f(d: &[u32; 4]) {{\n  cant g(@d)\n}}\nfn main() {{\n  cant f(&a)\n}}\n"
        ),
        l("  call f(a, @a)"),
        l("  call f(@c, b)"),
        l("  call f(@x, b)"),
        l("  call f(a, @d8)"),
        format!("{L}procedure f(array d[@0])\n  x += 1\nprocedure main\n  call f(a)\n"),
        format!("{L}procedure f(array @a[4])\n  a[0] += 1\nprocedure main\n  call f(a)\n"),
        format!(
            "{L}procedure f(array d[4], array @d[4])\n  x += 1\nprocedure main\n  call f(a, b)\n"
        ),
        format!("{L}procedure f(array d[4])\n  x <=> a[1]\nprocedure main\n  call f(@a)\n"),
        format!(
            "{L}procedure g(array s[4])\n{REC}procedure h(array s[4])\n  call g(s)\nprocedure main\n  call g(a)\n"
        ),
        format!(
            "{L}struct R {{ y, array f[4] }}\nstruct R r\nprocedure h(struct R s)\n  if x < 3 then\n    x += 1;\n    call @h(s)\n  fi x < 4\nprocedure main\n  call h(r)\n"
        ),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_array_parameters_and_matches_their_runs() {
    let file = root().join("spec/lang/ed2027/array_params.rc");
    let part = emitted(&file).expect("stage 1 accepts the program");
    let n = native(&part);
    let path = file.to_str().expect("path");
    let vars = recant(&["mir", path]).out;
    let width = vars.lines().next().expect("vars").split(' ').count() - 1;
    for seed in [0u32, 7, 4294967295] {
        let head = |i: usize| {
            if i < 3 {
                seed.wrapping_mul(i as u32 + 3)
            } else {
                0
            }
        };
        let words = (0..width).map(|i| head(i).to_string());
        let mem = (0..12u32).map(|i| (seed ^ (i * 5)).to_string());
        let store = words.chain(mem).collect::<Vec<_>>().join(",");
        let got = exec(n.bin.path(), &["--store", &store]);
        assert_eq!(got, (Some(0), rust_run(path, &store, false)), "{store}");
        let end = got.1.replace(['[', ']', ' '], "").replace('m', ",");
        let back = exec(n.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(back, (Some(0), rust_run(path, &end, true)), "{end}");
    }
    accept_all(&[
        format!(
            "{E}fn g(d: &mut [u32; 4], o: &u32) {{\n  d[0] += o\n}}\nfn f(d: &mut [u32; 4], s: &[u32; 4], o: &mut u32) {{\n  cant g(d, o)\n  o ^= s[1]\n}}\nfn main() {{\n  cant f(&mut a, &b, &mut x)\n  recant f(&mut b, &a, &mut y)\n  cant g(&mut a, &x)\n}}\n"
        ),
        format!("{E}{F}fn main() {{\n  cant f(&mut a, &b)\n  cant f(&mut b, &a)\n}}\n"),
        format!("{L}{P}procedure main\n  call f(a, b);\n  uncall f(b, a)\n"),
        format!(
            "{L}struct R {{ y, array g[4] }}\nstruct R r\nprocedure h(array s[4], t)\n  t ^= s[2]\nprocedure k(struct R q)\n  call h(q.g, q.y)\nprocedure main\n  call k(r);\n  call h(r.g, x)\n"
        ),
    ]);
}
