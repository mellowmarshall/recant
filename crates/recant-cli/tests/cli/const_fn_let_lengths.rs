//! `const fn` calls in `let` array lengths of a program that also declares
//! a const-generic struct (#2084). The generic type pass sees the program's
//! const fns, so the minimal program of the issue checks and runs, and so
//! does a program that imports `std/aead.rc` (`let md: [u32;
//! aead_mac_words(A, N)]`) with `std/fft.rc` (`FftWork<N>`): its seal and
//! its transform match `recant_workloads` on R-MIR and PISA-T, and its round
//! trip restores the start store.

use crate::stdlib_fips::Program;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use recant_workloads::aead;
use recant_workloads::fft::{Cq15, fft_q15};

const MINIMAL: &str = r#"edition "2027"
struct W<const N: u32> { a: u32 }
const fn hist(n: u32) -> u32 {
  n + 1
}
v: u32
fn main() {
  with {
    let acc: [u32; hist(3)]
  } do {
    v ^= acc[0]
  }
}
// run: [5, 0, 0] -> [5, 0, 0] with fuel 10000 with budget 10000
"#;

#[test]
fn a_const_generic_struct_keeps_const_fn_let_lengths() {
    let file = Temp::with("const-fn-let-length.rc", MINIMAL);
    let path = file.path().to_str().unwrap();
    let check = recant(&["check", path]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    let run = recant(&[
        "run", path, "--store", "5,0,0", "--engine", "both", "--fuel", "10000", "--budget", "10000",
    ]);
    assert_eq!(run.code, Exit::Ok, "{run:?}");
    assert!(run.out.contains("engines: match"), "{run:?}");
    let test = recant(&["test", path, "--engine", "both"]);
    assert_eq!(test.code, Exit::Ok, "{test:?}");
    assert!(test.out.contains("1/1 vectors"), "{test:?}");
}

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn words(bytes: &[u8], n: usize) -> Vec<u32> {
    let mut padded = bytes.to_vec();
    padded.resize(4 * n, 0);
    padded
        .chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

#[test]
fn std_aead_and_std_fft_in_one_program_match_the_workloads() {
    let program = Program::importing(
        "aead-fft.rc",
        "import \"std/aead.rc\" as aead\nimport \"std/fft.rc\" as fft\n",
        &[
            ("secret key", "u32", 8),
            ("nonce", "u32", 3),
            ("aad", "u32", 4),
            ("aad_len", "u32", 1),
            ("secret pt", "u32", 20),
            ("len", "u32", 1),
            ("ct", "u32", 20),
            ("tag", "u32", 4),
            ("xr", "i32", 8),
            ("xi", "i32", 8),
            ("yr", "i32", 8),
            ("yi", "i32", 8),
        ],
        "  cant aead::aead_seal::<4, 20>(&key, &nonce, &aad, &aad_len[0], &pt, &len[0], &mut ct, &mut tag)
  cant fft::fft_q15::<8>(&xr, &xi, &mut yr, &mut yi)",
    );
    let check = recant(&["check", program.path()]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    let key: Vec<u32> = (0..8u32).map(|i| 0x0302_0100 + 0x0404_0404 * i).collect();
    let nonce = vec![0x0000_0007, 0x4342_4140, 0x4746_4544];
    let aad = vec![0x5352_5150, 0xc3c2_c1c0, 0xc7c6_c5c4, 0];
    let pt: Vec<u32> = (0..20u32)
        .map(|i| 0x6c61_4c20 ^ i.wrapping_mul(0x9e37_79b9))
        .collect();
    let (aad_len, len) = (12, 70);
    let x: Vec<Cq15> = [
        (16384, 0),
        (-8192, 1),
        (4096, -1),
        (0, 7),
        (-100, 9),
        (200, -9),
        (32767, 300),
        (-32768, -300),
    ]
    .iter()
    .map(|&(re, im)| Cq15 { re, im })
    .collect();
    let part = |f: fn(&Cq15) -> i16, xs: &[Cq15]| -> Vec<u32> {
        xs.iter().map(|c| i32::from(f(c)) as u32).collect()
    };
    let (xr, xi) = (part(|c| c.re, &x), part(|c| c.im, &x));
    let start = vec![
        key.clone(),
        nonce.clone(),
        aad.clone(),
        vec![aad_len as u32],
        pt.clone(),
        vec![len as u32],
        vec![0; 20],
        vec![0; 4],
        xr.clone(),
        xi.clone(),
        vec![0; 8],
        vec![0; 8],
    ];
    let k: [u8; 32] = bytes(&key).try_into().unwrap();
    let n: [u8; 12] = bytes(&nonce).try_into().unwrap();
    let (ct, tag) = aead::seal(&k, &n, &bytes(&aad)[..aad_len], &bytes(&pt)[..len]);
    let y = fft_q15(&x);
    let mut end = start.clone();
    end[6] = words(&ct, 20);
    end[7] = words(&tag, 4);
    end[10] = part(|c| c.re, &y);
    end[11] = part(|c| c.im, &y);
    let out = program.named_run(&start, &[]);
    assert_eq!(program.arrays(&out), end, "{out}");
    program.round_trip(&start, &[]);
}
