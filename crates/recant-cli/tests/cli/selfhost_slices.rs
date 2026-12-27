use crate::selfhost_cgen::refuse_all;
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const SMALL: [u32; 6] = [0, 1, 2, 3, 5, 7];
const MEM: [u32; 7] = [0, 1, 7, 200, 255, 256, 4294967295];
const HEAD: &str = "n a b lo hi\narray g[6]\narray h[4]\n";
const PAIR: &str =
    "n a b\narray g[4]\narray h[4]\nprocedure f(array x[], array y[])\n  x[0] += 1;\n  y[0] += 1\n";

fn rust(path: &str, args: &[&str]) -> Option<(bool, String)> {
    let mut all = vec!["run", path];
    all.extend(args);
    all.extend(["--fuel", "1000000", "--budget", "1000000"]);
    let r = recant(&all);
    let out = r.out.trim_end().to_owned();
    (!out.contains("SFuel")).then_some((r.code == Exit::Ok, out))
}

fn memory(part: &str) -> usize {
    let at = part.find("RC_MSIZE ((size_t)").expect("a memory size") + 18;
    let digits: String = part[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().expect("a number")
}

fn runs_match(src: &str, globals: usize) -> (usize, usize) {
    let f = Temp::with("slices.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refuses {src}"));
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    let vars = recant(&["mir", path]).out;
    let width = vars.lines().next().expect("vars").split(' ').count() - 1;
    let cells = memory(&part);
    let (mut forward, mut backward) = (0, 0);
    for seed in 0..18 {
        let word = |i: usize| match i {
            i if i < globals => SMALL[(i + seed) % SMALL.len()],
            _ => 0,
        };
        let mut store: Vec<String> = (0..width).map(|i| word(i).to_string()).collect();
        store.extend((0..cells).map(|i| MEM[(i * 3 + seed) % MEM.len()].to_string()));
        let store = store.join(",");
        let args = ["--store", store.as_str()];
        let Some(want) = rust(path, &args) else {
            continue;
        };
        let (code, out) = exec(n.bin.path(), &args);
        assert_eq!((code == Some(0), out.clone()), want, "{src}\n{args:?}");
        forward += 1;
        if code == Some(0) {
            let end = out.replace("] m [", ", ").replace(['[', ']', ' '], "");
            let back = ["--backward", "--store", end.as_str()];
            let want = rust(path, &back).expect("a backward run within fuel");
            let (code, got) = exec(n.bin.path(), &back);
            assert_eq!((code == Some(0), got), want, "{src}\n{end}");
            backward += 1;
        }
    }
    (forward, backward)
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_runs_slice_arguments_like_recant_run() {
    let ranged = format!(
        "{HEAD}procedure f(array x[], array y[])\n  local i = 0 do\n    from i == 0 do\n      skip\n    loop\n      x[i] += b;\n      a <=> y[i & 1];\n      i += 1\n    until i >= len(x)\n  delocal i = len(x)\nprocedure main\n  call f(g[lo..hi], h);\n  uncall f(h[1..3], g[2..4])\n"
    );
    let twice = format!(
        "{HEAD}procedure f(array x[], array y[])\n  x[0] += 1;\n  y[0] += a\nprocedure main\n  call f(g[0..lo], g[hi..6])\n"
    );
    let nested = format!(
        "{HEAD}procedure q(array z[])\n  z[len(z) - 1] += a\nprocedure f(array x[])\n  call q(x);\n  call q(x[1..len(x)]);\n  uncall q(x[0..1])\nprocedure main\n  call f(g[lo..6])\n"
    );
    let fixed = format!(
        "{HEAD}procedure q(array z[])\n  z[0] += a\nprocedure f(array t[4])\n  call q(t[1..3]);\n  call q(t)\nprocedure main\n  b += len(h);\n  call f(h);\n  call q(g[0..len(g)])\n"
    );
    let down = "n c\narray g[4]\nprocedure down(array s[], k, d)\n  if k == 0 then\n    skip\n  else\n    k -= 1;\n    local j = k do\n      s[0] += d;\n      call down(s[1..len(s)], k, d)\n    delocal j = k;\n    k += 1\n  fi k == 0\nprocedure main\n  call down(g, n, c);\n  uncall down(g[1..3], n, c)\n";
    let modern = "edition \"2027\"\n\nn: u32\nhi: u32\no: u32\ng: [u32; 4]\nb: [u8; 4]\n\nfn f(s: &[u32], t: &mut [u8], out: &mut u32) {\n  out += len(s)\n  t[0] += 200\n}\n\nfn main() {\n  cant f(&g[0..hi], &mut b, &mut o)\n  recant f(&g, &mut b[1..3], &mut o)\n}\n";
    for (src, globals) in [
        (ranged.as_str(), 5),
        (twice.as_str(), 5),
        (nested.as_str(), 5),
        (fixed.as_str(), 5),
        (down, 2),
        (modern, 3),
    ] {
        let (forward, backward) = runs_match(src, globals);
        assert!(forward >= 6 && backward >= 3, "{src}: {forward} {backward}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_slice_errors_where_check_does() {
    let modern =
        |body: &str| format!("edition \"2027\"\n\na: u32\ng: [u32; 4]\nb: [u8; 4]\n\n{body}");
    refuse_all(&[
        format!("{PAIR}procedure main\n  call f(g[0..2], @g[1..3])\n"),
        format!("{PAIR}procedure main\n  call f(g, @g)\n"),
        format!("{PAIR}procedure main\n  call f(g, @g[1..2])\n"),
        "n a\narray g[4]\nprocedure f(array x[], y)\n  y += 1;\n  x[0] += 1\nprocedure main\n  call f(@g[0..a], a)\n".to_string(),
        "n a b\narray g[4]\nprocedure f(array x[])\n  b += len(x);\n  x[1] += a\nprocedure main\n  call f(@g[a..b])\n".to_string(),
        "n\narray g[4]\nprocedure q(array t[2])\n  t[0] += 1\nprocedure f(array s[])\n  call q(@s)\nprocedure main\n  call f(g)\n".to_string(),
        "n\narray g[4]\nprocedure q(y)\n  y += 1\nprocedure main\n  call q(@g[0..1])\n".to_string(),
        "n\narray g[4]\nprocedure f(array x[])\n  g[0] += 1;\n  x[0] += 1\nprocedure main\n  call f(@g)\n".to_string(),
        "n\narray g[4]\nprocedure q(array t[2])\n  t[0] += 1\nprocedure main\n  call q(@g[0..2])\n".to_string(),
        modern("fn f(@s: &[u64], o: &mut u32) {\n  o += len(s)\n}\n\nfn main() {\n  cant f(&g, &mut a)\n}\n"),
        modern("fn f(s: &[u32], o: &mut u32) {\n  o += len(s)\n}\n\nfn main() {\n  cant f(&@b, &mut a)\n}\n"),
        modern("fn f(s: &[u32]) {\n  @s[0] += 1\n}\n\nfn main() {\n  cant f(&g)\n}\n"),
        modern("fn q(t: &mut [u32]) {\n  t[0] += 1\n}\n\nfn f(s: &[u32]) {\n  cant q(&mut @s)\n}\n\nfn main() {\n  cant f(&g)\n}\n"),
        modern("fn q(s: &mut [u32], t: &mut [u32]) {\n  t[0] += 1\n  s[0] += 1\n}\n\nfn main() {\n  cant q(&mut g[0..2], &mut @g[1..3])\n}\n"),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_edition_2027_slice_swaps_and_self_updates_where_check_does() {
    let head = "edition \"2027\"\n\na: u32\nlo: u32\ng: [u32; 4]\nh: [u32; 4]\n\n";
    let slice = |body: &str| {
        format!(
            "{head}fn f(s: &mut [u32]) {{\n  {body}\n}}\n\nfn main() {{\n  cant f(&mut g)\n}}\n"
        )
    };
    let main = |body: &str| format!("{head}fn main() {{\n  {body}\n}}\n");
    refuse_all(&[
        slice("a <=> @s[1]"),
        slice("a <=> @s[lo]"),
        slice("@s[1] <=> a"),
        slice("@s[0] <=> s[1]"),
        main("@g[1] ^= g[0]"),
        main("@g[lo] -= g[lo]"),
        slice("@s[1] ^= s[0]"),
        slice("@s[1] += s[0]"),
        slice("@s[0] ^= s[lo] + 1"),
    ]);
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_valid_slice_forms_it_does_not_build() {
    for case in [
        "edition \"2027\"\n\nlo: u32\ng: [u32; 4]\nh: [u32; 4]\n\nfn f(s: &mut [u32]) {\n  @s[0] ^= h[1]\n}\n\nfn main() {\n  cant f(&mut g[0..lo])\n}\n".to_string(),
        format!("{PAIR}procedure main\n  with let t = a do\n    call f(@g[0..1], h)\n  end\n"),
        "n a\narray g[4]\nprocedure f(array x[])\n  with let t = a do\n    @x[0] += t\n  end\nprocedure main\n  call f(g)\n".to_string(),
    ] {
        let (src, at) = marked(&case);
        let f = Temp::with("slice-limit.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
}
