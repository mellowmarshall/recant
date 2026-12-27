use crate::selfhost_consts::rust_run;
use crate::selfhost_emit::{emitted, exec, native};
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const E: &str = "edition \"2027\";\n";

fn rc_nvars(c: &str) -> usize {
    let line = c
        .lines()
        .find(|l| l.starts_with("#define RC_NVARS "))
        .expect("RC_NVARS define");
    let digits: String = line.chars().filter(char::is_ascii_digit).collect();
    digits.parse().expect("RC_NVARS integer")
}

fn check_both(src: &str, stores: &[&str], expected_nvars: Option<usize>) {
    let f = Temp::with("cloop.rc", src);
    let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
    assert_eq!(checked.code, Exit::Ok, "check failed:\n{src}\n{checked:?}");
    let part = emitted(f.path()).unwrap_or_else(|| panic!("stage 1 refused:\n{src}"));
    if let Some(n) = expected_nvars {
        assert_eq!(rc_nvars(&part), n, "RC_NVARS mismatch:\n{src}\n{part}");
    }
    let bin = native(&part);
    let path = f.path().to_str().expect("path");
    for store in stores {
        let got = exec(bin.bin.path(), &["--store", store]);
        assert_eq!(
            got,
            (Some(0), rust_run(path, store, false)),
            "fwd store={store}\n{src}"
        );
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(bin.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(
            back,
            (Some(0), rust_run(path, &end, true)),
            "bwd store={end}\n{src}"
        );
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_compiles_scalar_casts_spec_and_for_table_reads_without_extra_slots() {
    let spec = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../spec/lang/ed2027/scalar_casts.rc"),
    )
    .expect("read scalar_casts.rc");
    check_both(
        &spec,
        &[
            "0,0,0,0,0,0,0,0,0",
            "4294967295,2596069104,305419896,1,0,0,0,0,0",
            "2147483648,5,1,1,0,0,0,0,0",
            "2147483647,4294967295,4294967295,0,0,0,0,0,0",
        ],
        Some(9),
    );

    let all_types = format!(
        "{E}
const U32S: [u32; 4] = [3, 5, 7, 11]
const U8S: [u8; 4] = [0, 18, 127, 255]
const I8S: [i8; 4] = [-128, -1, 0, 127]
const U16S: [u16; 4] = [0, 1, 32768, 65535]
const I16S: [i16; 4] = [-32768, -2, 0, 32767]
const I32S: [i32; 4] = [-2147483648, -7, 0, 2147483647]
const U64S: [u64; 4] = [0, 5, 0x1_0000_0002, 0xffff_ffff_ffff_ffff]
const I64S: [i64; 4] = [-9223372036854775808, -1, 0, 9223372036854775807]
const Bools: [bool; 4] = [false, true, true, false]
const OFF: u32 = 1
const ALIAS = U32S
out: u32
sout: i32
wide: u64
swide: i64
flag: u32
fn main() {{
  for k in 0..4 {{
    out ^= U32S[k]
    out ^= ALIAS[3 - k]
    out ^= (U8S[k] as u32) << (k * 8)
    out ^= (U16S[k] as u32) + (U32S[(k + OFF) & 3])
    sout ^= I8S[k] as i32
    sout ^= I16S[k] as i32
    sout ^= I32S[k]
    wide ^= U64S[k]
    swide ^= I64S[k]
    flag ^= Bools[k] as u32
  }}
  for k in 1..=4 {{
    out += U32S[k - 1]
  }}
  for k in 0..4 {{
    out ^= U32S[(k * 2) & 3]
    out ^= U32S[(~k) & 3]
  }}
  for k in 2..=3 {{
    out += U32S[k - 2]
  }}
  for k in 0..4 {{
    if flag == 0 {{
      out ^= U32S[k]
    }}
  }}
}}
"
    );
    check_both(
        &all_types,
        &["0,0,0,0,0,0,0,0,0,0,0,0", "17,42,3,9,1,2,0,0,0,0,0,0"],
        Some(12),
    );

    let runtime_cast = format!(
        "{E}
const B: [u8; 4] = [18, 52, 86, 120]
x: u32
out: u32
fn main() {{
  out ^= (B[x & 3] as u32) << 8
}}
"
    );
    check_both(&runtime_cast, &["0,0,0", "2,17,0", "7,255,0"], Some(3));

    let budget_exact = format!(
        "{E}
const A: [u32; 4] = [1, 2, 3, 4]
out: u32
fn main() {{
  for i in 0..2048 {{
    out ^= A[i & 3]
    out ^= A[(i + 1) & 3]
  }}
  for j in 0..2048 {{
    out ^= A[j & 3]
  }}
}}
"
    );
    check_both(&budget_exact, &["0,0,0", "5,0,0"], Some(3));

    let with_secret_lhs = format!(
        "{E}
const A: [u32; 4] = [1, 2, 3, 4]
secret out: u32
fn main() {{
  for k in 0..4 {{
    out ^= A[k]
  }}
}}
"
    );
    check_both(&with_secret_lhs, &["0,0", "9,0"], Some(2));

    let with_param = format!(
        "{E}
const A: [u32; 4] = [3, 5, 7, 11]
out: u32
fn add(o: &mut u32) {{
  for k in 0..4 {{
    o += A[k]
  }}
}}
fn main() {{
  cant add(&mut out)
}}
"
    );
    check_both(&with_param, &["0,0", "7,0"], Some(2));

    let untyped_and_len = format!(
        "{E}const A: [u32; 4] = [3, 5, 7, 11]\nconst LO = 0\nconst HI = 4\nconst B: u32 = 1\nbuf: [u32; 4]\nout: u32\nfn main() {{\n  for k in LO..HI {{\n    out ^= A[k]\n  }}\n  for k in 0..len(buf) {{\n    out ^= A[k]\n  }}\n  for k in 0..len(A) {{\n    out ^= A[k]\n  }}\n  for k in 0..3 {{\n    out ^= A[k + B]\n  }}\n}}\n"
    );
    check_both(&untyped_and_len, &["0,0,0,0,0"], Some(5));

    let with_cfn = format!(
        "{E}const A: [u32; 4] = [1,2,3,4]\nconst fn id(x: u32) -> u32 {{ x }}\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k] + id(1)\n  }}\n}}\n"
    );
    check_both(&with_cfn, &["0,0"], Some(2));

    let skipped_fixed_cap = format!(
        "{E}const A: [u32; 4] = [3,5,7,11]\nout: u32\nfn main() {{\n  for i in 0..3000 {{\n    out ^= A[1]\n  }}\n  for j in 0..2000 {{\n    out ^= A[1]\n  }}\n  for q in 0..1000 {{\n    out ^= A[q & 3]\n  }}\n}}\n"
    );
    check_both(&skipped_fixed_cap, &["0,0,0,0"], Some(4));

    let cfn_body_read = format!(
        "{E}const A: [u32; 4] = [3,5,7,11]\nconst fn f() -> u32 {{ A[1] }}\nout: u32\nfn main() {{\n  for i in 0..3000 {{\n    out ^= f()\n  }}\n  for j in 0..2000 {{\n    out ^= A[j & 3]\n  }}\n}}\n"
    );
    check_both(&cfn_body_read, &["0,0,0"], Some(3));
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_refuses_invalid_and_unsupported_for_table_reads() {
    let rust_refuses = [
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k + 1]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k - 1]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u8; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nsecret s: u32\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[(k + s) & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    k += A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst B: bool = true\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k + B]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst W: u64 = 1\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k + W]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 4..4 {{\n    out ^= A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nsecret s: u32\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[s & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out <=> A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst fn id(x: u32) -> u32 {{ x }}\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[id(k)]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst LO: u8 = 0\nconst HI: u8 = 4\nconst B: u32 = 0\nout: u32\nfn main() {{\n  for k in LO..HI {{\n    out ^= A[k + B]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst LO: u8 = 0\nconst HI: u8 = 4\nout: u32\nfn main() {{\n  for k in LO..HI {{\n    out ^= A[(k + 256) & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst LO: u8 = 0\nconst HI: u8 = 4\nout: u32\nfn main() {{\n  for k in LO..HI {{\n    out ^= A[(k << 8) & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst LO: u16 = 0\nconst HI: u16 = 4\nout: u32\nfn main() {{\n  for k in LO..HI {{\n    out ^= A[(k << 16) & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst LO: u8 = 0\nconst HI: u8 = 4\nout: u32\nfn main() {{\n  for k in LO..HI {{\n    out ^= A[(~k) & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\n#[budget(data <= 8)]\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn helper() {{\n  for k in 0..4 {{\n    out ^= A[k]\n  }}\n}}\n#[budget(data <= 8)]\nfn main() {{\n  cant helper()\n}}\n"
        ),
    ];
    for src in rust_refuses {
        let f = Temp::with("bad.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_ne!(checked.code, Exit::Ok, "expected check fail:\n{src}");
        assert!(emitted(f.path()).is_none(), "wrong accept:\n{src}");
    }

    let fail_closed = [
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k == 0]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[!k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k >>$ 1]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k /$ 2]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4097 {{\n    out ^= A[k & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for i in 0..3000 {{\n    out ^= A[i & 3]\n  }}\n  for j in 0..1097 {{\n    out ^= A[j & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nx: u32\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[x & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nx: u32\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[(k + x) & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k << 32]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[A[k] & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[(k as u32)]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k / 0]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k % (k - 2)]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst M: u32 = 0\nout: u32\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k / M]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nout: u32\n#[budget(data <= 32, control <= 32, memory <= 0, io <= 0)]\nfn main() {{\n  for k in 0..4 {{\n    out ^= A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst LO: u8 = 0\nconst HI: u8 = 4\nout: u32\nfn main() {{\n  for k in LO..HI {{\n    out ^= A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst LO: u16 = 0\nconst HI: u16 = 4\nout: u32\nfn main() {{\n  for k in LO..HI {{\n    out ^= A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst LO: u32 = 0\nconst HI: u32 = 4\nout: u32\nfn main() {{\n  for k in LO..HI {{\n    out ^= A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst fn four() -> u32 {{ 4 }}\nout: u32\nfn main() {{\n  for k in 0..four() {{\n    out ^= A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [1,2,3,4]\nconst B: [u32; 2] = [0, 4]\nout: u32\nfn main() {{\n  for k in B[0]..B[1] {{\n    out ^= A[k]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [3,5,7,11]\nout: u32\nfn main() {{\n  for i in 0..3000 {{\n    out ^= A[1]\n  }}\n  for j in 0..2000 {{\n    out ^= A[j & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [3,5,7,11]\nout: u32\nfn main() {{\n  for i in 0..3000 {{\n    assert A[1] == 5\n  }}\n  for j in 0..2000 {{\n    out ^= A[j & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [3,5,7,11]\nout: u32\nfn helper() {{\n  for i in 0..3000 {{\n    out ^= A[1]\n  }}\n}}\nfn main() {{\n  cant helper()\n  for j in 0..2000 {{\n    out ^= A[j & 3]\n  }}\n}}\n"
        ),
        format!(
            "{E}const A: [u32; 4] = [3,5,7,11]\nconst fn id(x: u32) -> u32 {{ x }}\nout: u32\nfn main() {{\n  for i in 0..3000 {{\n    out ^= id(A[1])\n  }}\n  for j in 0..2000 {{\n    out ^= A[j & 3]\n  }}\n}}\n"
        ),
    ];
    for (idx, src) in fail_closed.iter().enumerate() {
        let f = Temp::with("fc.rc", src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        assert_eq!(checked.code, Exit::Ok, "idx={idx}:\n{src}\n{checked:?}");
        assert!(emitted(f.path()).is_none(), "idx={idx} accepted:\n{src}");
    }
}

#[test]
#[ignore = "audit: periodic selfhost parity matrix"]
fn stage1_matches_recant_run_on_seeded_for_table_read_corpus() {
    let mut seed: u64 = 0x51a7_c001_2264_0001;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let ops = ["^=", "+=", "-="];
    let idx_exprs = [
        "k",
        "k & 3",
        "(k + 1) & 3",
        "(k + OFF) & 3",
        "(3 - (k & 3))",
        "(k * 2) & 3",
        "(~k) & 3",
        "(k >> 1) & 3",
        "(k | 1) & 3",
        "(k ^ 2) & 3",
        "(k % 4)",
        "((k + 2) / 2) & 3",
        "k + 1",
        "k - 1",
    ];
    let mut accepted = 0usize;
    let mut refused = 0usize;
    for case in 0..220usize {
        let kind = next() % 5;
        let op = ops[(next() as usize) % ops.len()];
        let idx = idx_exprs[(next() as usize) % idx_exprs.len()];
        let lo = (next() % 3) as u32;
        let span = 1 + (next() % 4) as u32;
        let hi = lo + span;
        let src = match kind {
            0 => format!(
                "{E}const A: [u32; 4] = [{},{},{},{}]\nconst OFF: u32 = {}\nout: u32\nfn main() {{\n  for k in {lo}..{hi} {{\n    out {op} A[{idx}]\n  }}\n}}\n",
                next() % 997,
                next() % 997,
                next() % 997,
                next() % 997,
                next() % 4
            ),
            1 => format!(
                "{E}const B: [u8; 4] = [{},{},{},{}]\nconst OFF: u32 = {}\nout: u32\nfn main() {{\n  for k in {lo}..={hi} {{\n    out {op} (B[{idx}] as u32) << ((k & 3) * 8)\n  }}\n}}\n",
                next() % 256,
                next() % 256,
                next() % 256,
                next() % 256,
                next() % 4
            ),
            2 => format!(
                "{E}const S: [i8; 4] = [{},{},{},{}]\nconst OFF: u32 = {}\nout: i32\nfn main() {{\n  for k in {lo}..{hi} {{\n    out {op} S[{idx}] as i32\n  }}\n}}\n",
                (next() % 256) as i32 - 128,
                (next() % 256) as i32 - 128,
                (next() % 256) as i32 - 128,
                (next() % 256) as i32 - 128,
                next() % 4
            ),
            3 => format!(
                "{E}const W: [u64; 4] = [{},{},{},{}]\nconst OFF: u32 = {}\nout: u64\nfn main() {{\n  for k in {lo}..{hi} {{\n    out {op} W[{idx}]\n  }}\n}}\n",
                next(),
                next() % 1000,
                next(),
                next() & 0xffff,
                next() % 4
            ),
            _ => format!(
                "{E}const A: [u32; 4] = [{},{},{},{}]\nconst OFF: u32 = {}\nout: u32\nx: u32\nfn main() {{\n  for k in {lo}..{hi} {{\n    out {op} A[{idx}] ^ x\n  }}\n}}\n",
                next() % 500,
                next() % 500,
                next() % 500,
                next() % 500,
                next() % 4
            ),
        };
        let f = Temp::with("fuzz.rc", &src);
        let checked = recant(&["check".as_ref(), f.path().as_os_str()]);
        let part = emitted(f.path());
        if checked.code != Exit::Ok {
            assert!(part.is_none(), "case={case} wrong accept:\n{src}");
            refused += 1;
            continue;
        }
        let Some(c) = part else {
            refused += 1;
            continue;
        };
        let store = if kind == 3 {
            "0,0,0"
        } else if kind == 4 {
            "7,11,0"
        } else {
            "19,0"
        };
        let bin = native(&c);
        let path = f.path().to_str().expect("path");
        let got = exec(bin.bin.path(), &["--store", store]);
        assert_eq!(
            got,
            (Some(0), rust_run(path, store, false)),
            "case={case} fwd:\n{src}"
        );
        let end = got.1.trim_matches(['[', ']']).replace(", ", ",");
        let back = exec(bin.bin.path(), &["--backward", "--store", &end]);
        assert_eq!(
            back,
            (Some(0), rust_run(path, &end, true)),
            "case={case} bwd:\n{src}"
        );
        accepted += 1;
    }
    assert!(
        accepted >= 100 && refused >= 20,
        "accepted={accepted} refused={refused}"
    );
}
