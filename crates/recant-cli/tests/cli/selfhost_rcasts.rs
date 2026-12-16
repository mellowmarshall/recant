use crate::selfhost_cgen::{accept_all, refuse_all};
use crate::selfhost_emit::{emitted, exec, native};
use crate::selfhost_params::{marked, refused_at};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\"\n";

const LIMITS: [u32; 16] = [
    0, 1, 2, 127, 128, 255, 256, 300, 32767, 32768, 65535, 65536, 2147483647, 2147483648,
    4294967168, 4294967295,
];

fn rust(path: &str, args: &[&str]) -> Option<(bool, String)> {
    let mut all = vec!["run", path];
    all.extend(args);
    all.extend(["--fuel", "1000000", "--budget", "1000000"]);
    let r = recant(&all);
    let out = r.out.trim_end().to_owned();
    (!out.contains("SFuel")).then_some((r.code == Exit::Ok, out))
}

fn width(part: &str) -> usize {
    let at = part.find("RC_NVARS ((size_t)").expect("a store width") + 18;
    let digits: String = part[at..]
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().expect("a number")
}

fn runs_match(src: &str, hidden: &[usize]) -> (usize, usize) {
    let f = Temp::with("rcasts.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refuses {src}"));
    let n = native(&part);
    let path = f.path().to_str().expect("path");
    let (mut forward, mut backward) = (0, 0);
    for seed in 0..24 {
        let word = |i: usize| {
            if hidden.contains(&i) {
                0
            } else {
                LIMITS[(i * 7 + seed * 5 + i * seed) % LIMITS.len()]
            }
        };
        let store: Vec<String> = (0..width(&part)).map(|i| word(i).to_string()).collect();
        let store = store.join(",");
        let args = ["--store", store.as_str()];
        let want = rust(path, &args).expect("a forward run within fuel");
        assert!(
            want.1.starts_with('[') || want.1.starts_with("stop"),
            "{src}\n{want:?}"
        );
        let (code, out) = exec(n.bin.path(), &args);
        assert_eq!((code == Some(0), out.clone()), want, "{src}\n{args:?}");
        forward += 1;
        if code == Some(0) {
            let end = out.replace(['[', ']', ' '], "");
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
fn stage1_runs_bool_narrow_and_literal_casts_like_recant_run_forward_and_backward() {
    let narrow = format!(
        "{E}a: u8\nb: u8\nc: u16\nd: u16\ne: i8\nf: i8\ng: i16\nh: i16\no1: u32\no2: u32\no3: u32\no4: u32\no5: u32\no6: u32\no7: u32\no8: u32\nfn main() {{\n  o1 ^= ((a + b) / 2) as u32\n  o2 ^= ((a - b) as i8) as u32\n  o3 ^= ((c * d) as u8) as u32\n  o4 ^= (e as u16) as u32\n  o5 ^= ((e + f) as i16) as u32\n  o6 ^= ((g << 3) as u8) as u32\n  o7 ^= (a as bool) as u32 + (g as bool) as u32\n  o8 ^= (-e <$ f) as u32 + (h as u8 as i16) as u32\n}}\n"
    );
    let wide = format!(
        "{E}fl: bool\nx: u32\ny: u32\nj: i32\ne: i8\nq: u64\ns: i64\no: u32\nfn main() {{\n  q ^= j as i64 as u64\n  s ^= e as i64\n  q += fl as u64\n  s += (x < y) as i64\n  o ^= (fl as u8) as u32\n  o += ((j <$ (0 as i32)) as u16) as u32\n  q ^= (x as u16) as u64\n}}\n"
    );
    let literal = format!(
        "{E}type Byte = u8\nconst SMALL = 255 as i8\no: u32\np: u32\nq: u64\nfn main() {{\n  o ^= (65535 as i16) as i32 as u32\n  o += (300 as Byte) as u32\n  p ^= SMALL as i32 as u32\n  q ^= (SMALL as i64) as u64\n  q += 4294967295 as i64 as u64\n  p += (0 as bool) as u32 + (7 as bool) as u32\n}}\n"
    );
    let places = format!(
        "{E}a: u8\ne: i8\nx: u32\no: u32\nw: [u32; 4]\nfn probe(v: &u8, s: &i8, out: &mut u32) {{\n  out += (v as u32) ^ ((s <$ (0 as i8)) as u32)\n}}\nfn main() {{\n  if (e as i16) <$ (0 as i16) {{\n    o += 1\n  }}\n  w[(a as u32) & 3] += (e as u8) as u32\n  for i in 0..((x as u8) as u32 & 7) {{\n    o += i\n  }}\n  cant probe(&a, &e, &mut o)\n  recant probe(&a, &e, &mut o)\n}}\n"
    );
    for (src, hidden) in [
        (&narrow, &[][..]),
        (&wide, &[]),
        (&literal, &[]),
        (&places, &[4, 5]),
    ] {
        let (forward, backward) = runs_match(src, hidden);
        assert!(forward == 24 && backward > 0, "{src}: {forward} {backward}");
    }
}

#[test]
fn stage1_refuses_cast_errors_where_check_does() {
    let m = |decls: &str, body: &str| format!("{E}{decls}fn main() {{\n  {body}\n}}\n");
    refuse_all(&[
        m("a8: u8\no: u32\n", "@o ^= a8 as u8"),
        m("x: u32\n", "x ^= (@x as u8) as u32"),
        m("x: u32\n", "x += (@x < 3) as u32"),
        m("x: u32\no: u32\n", "o ^= x as @u128"),
        m("fl: bool\no: u32\n", "@o ^= (fl as u32) as bool"),
        m(
            "e8: i8\no: u32\n",
            "if @(e8 as i8) < (0 as i8) {\n    o += 1\n  }",
        ),
        m("x: u32\no: u32\nw: [u32; 4]\n", "o ^= w[@x as u64]"),
        m(
            "q: u64\no: u32\n",
            "for i in 0..@(q as u64) {\n    o += i\n  }",
        ),
        m("a8: u8\n", "@a8 ^= 3 as u16"),
        m("a8: u8\ne8: i8\no: u32\n", "o ^= (@a8 < e8) as u32"),
        m("c16: u16\na8: u8\n", "@c16 += a8 as u8"),
        m("j: i32\nq: u64\n", "@q ^= j as i64"),
        format!(
            "{E}x: u32\no: u32\nfn f(v: &u8, out: &mut u32) {{\n  out += v as u32\n}}\nfn main() {{\n  cant f(&@x, &mut o)\n}}\n"
        ),
        "x\no\nprocedure main\n  o ^= x as @u32\n".to_string(),
    ]);
}

#[test]
fn stage1_keeps_accepting_the_casts_it_builds() {
    let m = |decls: &str, body: &str| format!("{E}{decls}fn main() {{\n  {body}\n}}\n");
    accept_all(&[
        m("a: u64\nx: u32\n", "x ^= a as u32"),
        m("k: u32\nq: u64\n", "q += k as u64"),
        m("a: u8\nb: u8\no: u32\n", "o ^= (a < b) as u32"),
        m("a: u8\nb: u8\no: u32\n", "o ^= ((a + b) / 2) as u32"),
        m("fl: bool\no: u32\n", "o ^= fl as u32"),
        m("e: i8\nq: u64\n", "q ^= e as i64 as u64"),
        m("j: i32\nq: u64\n", "q ^= j as i64 as u64"),
        m("o: u32\n", "o ^= (65535 as u16) as u32"),
        m("k: u32\no: u32\n", "o ^= (1 << k) as u8 as u32"),
        m(
            "x: u32\no: u32\nw: [u32; 4]\n",
            "o ^= w[(x as u8 as u32) & 3]",
        ),
    ]);
}

#[test]
fn stage1_refuses_valid_cast_and_secret_forms_it_does_not_build() {
    for case in [
        format!("{E}q: u64\no: u32\nfn main() {{\n  o ^= (q as @u8) as u32\n}}\n"),
        format!("{E}o: u32\nfn main() {{\n  o ^= ((1 %$ 3) as @u8) as u32\n}}\n"),
        format!("{E}x: u32\no: u32\nfn main() {{\n  o ^= (-(x == 1) as @i16) as u32\n}}\n"),
        format!("{E}@secret k: u32\no: u32\nfn main() {{\n  o ^= declassify(k)\n}}\n"),
        format!("{E}x: u32\no: u32\nfn main() {{\n  o ^= @declassify(x)\n}}\n"),
        format!(
            "{E}type Key = @secret u32\nk: Key\no: u32\nfn main() {{\n  o += declassify(k)\n}}\n"
        ),
        "@secret k\no\nprocedure main\n  o ^= declassify(k)\n".to_string(),
    ] {
        let (src, at) = marked(&case);
        let f = Temp::with("rcast-limit.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "{src}: {checked:?}");
        assert_eq!(refused_at(&src), Some(at), "{src}");
    }
}
