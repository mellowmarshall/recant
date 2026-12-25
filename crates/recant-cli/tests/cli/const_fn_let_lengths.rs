use crate::support::{Temp, recant};
use recant_cli::exit::Exit;

const MINIMAL: &str = concat!(
    "edition \"2027\"\n",
    "struct W<const N: u32> { a: u32 }\n",
    "const fn hist(n: u32) -> u32 {\n",
    "  n + 1\n",
    "}\n",
    "v: u32\n",
    "fn main() {\n",
    "  with {\n",
    "    let acc: [u32; hist(3)]\n",
    "  } do {\n",
    "    v ^= acc[0]\n",
    "  }\n",
    "}\n",
    "// run: [5, 0, 0] -> [5, 0, 0] with fuel 10000 with budget 10000\n",
);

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

#[test]
fn std_aead_and_std_fft_in_one_program_check_and_lower_to_mir() {
    let source = concat!(
        "edition \"2027\"\n",
        "import \"std/aead.rc\" as aead\n",
        "import \"std/fft.rc\" as fft\n",
        "secret key: [u32; 8]\n",
        "nonce: [u32; 3]\n",
        "aad: [u32; 4]\n",
        "aad_len: [u32; 1]\n",
        "secret pt: [u32; 20]\n",
        "len: [u32; 1]\n",
        "ct: [u32; 20]\n",
        "tag: [u32; 4]\n",
        "xr: [i32; 8]\n",
        "xi: [i32; 8]\n",
        "yr: [i32; 8]\n",
        "yi: [i32; 8]\n",
        "fn main() {\n",
        "  cant aead::aead_seal::<4, 20>(&key, &nonce, &aad, &aad_len[0], &pt, &len[0], &mut ct, &mut tag)\n",
        "  cant fft::fft_q15::<8>(&xr, &xi, &mut yr, &mut yi)\n",
        "}\n",
    );
    let file = Temp::with("aead-fft.rc", source);
    let path = file.path().to_str().unwrap();
    let check = recant(&["check", path]);
    assert_eq!(check.code, Exit::Ok, "{check:?}");
    let mir = recant(&["mir", path]);
    assert_eq!(mir.code, Exit::Ok, "{mir:?}");
    assert!(mir.out.contains("proc main"), "{mir:?}");
    assert!(!mir.out.contains("aead_mac_words"), "{mir:?}");
}
