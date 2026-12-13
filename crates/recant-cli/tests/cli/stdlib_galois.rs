use crate::bindgen_native::compile_with_c_flags;
use crate::support::{Temp, examples_dir, recant};
use recant_cli::exit::Exit;

fn suite(declarations: &str, body: &str, paths: &[&str], cases: &[(Vec<u32>, Option<Vec<u32>>)]) {
    let source = format!(
        "edition \"2027\"\nimport \"std/galois.rc\" as g\n{declarations}\n#[budget(erased_bits <= 0)]\nfn main() {{ {body} }}\n"
    );
    let scalars = declarations
        .lines()
        .filter(|line| line.contains(':') && !line.contains('['))
        .count();
    run_source(source, scalars, paths, cases, true);
}

fn run_source(
    mut source: String,
    scalars: usize,
    paths: &[&str],
    cases: &[(Vec<u32>, Option<Vec<u32>>)],
    native: bool,
) {
    let file = Temp::with("galois.rc", &source);
    let parsed = recant_syntax::contracts::parse_file(file.path(), &source)
        .unwrap_or_else(|d| panic!("{d:?}"));
    let count = parsed.program.vars.len()
        + parsed
            .arrays
            .iter()
            .map(|a| a.base + a.len)
            .max()
            .unwrap_or(0) as usize;
    let state = |values: &[u32]| {
        let mut all = values[..scalars].to_vec();
        all.resize(parsed.program.vars.len(), 0);
        all.extend_from_slice(&values[scalars..]);
        all.resize(count, 0);
        format!("{all:?}")
    };
    for (before, after) in cases {
        source += &format!(
            "// run: {} -> {} with fuel 4000000 with budget 4000000\n",
            state(before),
            after
                .as_ref()
                .map_or_else(|| "stop SAssert".into(), |v| state(v))
        );
    }
    std::fs::write(file.path(), &source).unwrap();
    let path = file.path().to_str().unwrap();
    let result = recant(&["check", path]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let result = recant(&["test", path, "--engine", "mir"]);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let module = recant_mir::lower::lower_contracted(&parsed).unwrap().0;
    let checked = recant_mir::wf::check(&module).unwrap();
    let pisa =
        recant_backend::compile_mem(&checked, (count - parsed.program.vars.len()) as u32).unwrap();
    for run in recant_ast::runs::runs(&source).unwrap() {
        use recant_backend::exec::Outcome;
        use recant_emu::machine::Dir;
        if let recant_ast::runs::Outcome::Ok(after) = run.want {
            for (before, after, dir) in [
                (&run.start, &after, Dir::Forward),
                (&after, &run.start, Dir::Backward),
            ] {
                assert_eq!(
                    pisa.run(pisa.load(before, dir), 20_000_000),
                    Outcome::Done(after.clone())
                );
            }
        } else {
            for dir in [Dir::Forward, Dir::Backward] {
                let Outcome::Assert(machine) = pisa.run(pisa.load(&run.start, dir), 20_000_000)
                else {
                    panic!("expected SAssert");
                };
                assert_eq!(pisa.store(&machine), run.start);
            }
        }
    }
    if !native {
        return;
    }
    for lang in ["c", "rust"] {
        let binding = recant(&["bindgen", path, "--lang", lang, "--name", "kernel"]);
        assert_eq!(binding.code, Exit::Ok, "{binding:?}");
        assert!(
            binding.out.len() < 1_500_000,
            "runtime table expansion: {}",
            binding.out.len()
        );
        let rust = lang == "rust";
        let rows = cases
            .iter()
            .map(|(before, after)| {
                let mut row = before.clone();
                row.extend(after.as_ref().unwrap_or(before));
                row.push(u32::from(after.is_none()));
                format!(
                    "{}{}{}",
                    if rust { "[" } else { "{" },
                    row.iter().map(u32::to_string).collect::<Vec<_>>().join(","),
                    if rust { "]" } else { "}" }
                )
            })
            .collect::<Vec<_>>()
            .join(",\n");
        let mut host = if rust {
            format!("for row in [{rows}] {{ let mut s=KernelState::default();")
        } else {
            format!(
                "const uint32_t rows[{}][{}]={{{rows}}}; for (unsigned i=0;i<{};i++) {{ const uint32_t *row=rows[i]; KernelState s={{0}};",
                cases.len(),
                paths.len() * 2 + 1,
                cases.len()
            )
        };
        for (i, path) in paths.iter().enumerate() {
            host += &format!("s.{path}=row[{i}];");
        }
        host += if rust {
            "let before=s.clone();"
        } else {
            "KernelState before=s;"
        };
        host += &format!("if row[{}]==0 {{", paths.len() * 2)
            .replace("if row", if rust { "if row" } else { "if (row" })
            .replace("==0 {", if rust { "==0 {" } else { "==0) {" });
        host += if rust {
            "assert_eq!(kernel_forward(&mut s),Ok(()));"
        } else {
            "assert(kernel_forward(&s)==0);"
        };
        for (i, path) in paths.iter().enumerate() {
            host += &if rust {
                format!("assert_eq!(s.{path},row[{}]);", i + paths.len())
            } else {
                format!("assert(s.{path}==row[{}]);", i + paths.len())
            };
        }
        host += if rust {
            "assert_eq!(kernel_backward(&mut s),Ok(()));assert_eq!(s,before); } else { assert_eq!(kernel_forward(&mut s),Err(RecantStop::SAssert)); assert_eq!(s,before); assert_eq!(kernel_backward(&mut s),Err(RecantStop::SAssert));assert_eq!(s,before); }}"
        } else {
            "assert(kernel_backward(&s)==0);assert(memcmp(&s,&before,sizeof(s))==0); } else { assert(kernel_forward(&s)==1);assert(memcmp(&s,&before,sizeof(s))==0);assert(kernel_backward(&s)==1);assert(memcmp(&s,&before,sizeof(s))==0); }}"
        };
        let bindings = if rust {
            binding.out
        } else {
            format!("#include <string.h>\n{}", binding.out)
        };
        compile_with_c_flags(
            lang,
            &bindings,
            &host,
            &["-fsanitize=undefined", "-fno-sanitize-recover=all"],
        );
    }
}

fn product(a: u32, b: u32) -> u32 {
    let mut polynomial = 0;
    for bit in 0..8 {
        if b & (1 << bit) != 0 {
            polynomial ^= a << bit;
        }
    }
    for bit in (8..15).rev() {
        if polynomial & (1 << bit) != 0 {
            polynomial ^= 0x11b << (bit - 8);
        }
    }
    polynomial
}

#[test]
fn stdlib_galois_field_all_engines() {
    let cases = (0..256)
        .step_by(7)
        .chain([1, 0x53, 0x80, 0xff])
        .map(|a| {
            let b = (a * 73 + 19) & 255;
            let inv = if a == 0 {
                0
            } else {
                (1..256).find(|&x| product(a, x) == 1).unwrap()
            };
            (
                vec![a, b, 0xa5, 0x5a, 0x3c, 0x96, 0x69, 0],
                Some(vec![
                    a,
                    b,
                    0xa5 ^ product(a, 2),
                    0x5a ^ product(a, b),
                    0x3c ^ product(b, a),
                    0x96 ^ inv,
                    0x69 ^ u32::from(a != 0),
                    0,
                ]),
            )
        })
        .collect::<Vec<_>>();
    suite(
        "a: u8\nb: u8\nt: u8\np: u8\nq: u8\nv: u8\none: u8\nzero: u8",
        "cant g::gf256_xtime_acc(&mut t,&a)\ncant g::gf256_mul_acc(&mut p,&a,&b)\ncant g::gf256_mul_acc(&mut q,&b,&a)\nwith { let inv: u8 = 0; cant g::gf256_inv_acc(&mut inv,&a) } do { v ^= inv; cant g::gf256_mul_acc(&mut one,&a,&inv) }\nwith { let z: u8 = 0 } do { cant g::gf256_mul_acc(&mut zero,&a,&z) }",
        &["a", "b", "t", "p", "q", "v", "one", "zero"],
        &cases,
    );
}

#[test]
fn stdlib_galois_in_place_and_rs_all_engines() {
    let source = "edition \"2027\"\nimport \"std/galois.rc\" as g\nop: u32\na: u8\nb: u8\nx: u8\n#[budget(erased_bits <= 0)]\nfn step() { if (op & 1) == 0 { cant g::gf256_mul_in_place(&mut x,&a) } else { cant g::rs_syndrome_step(&mut x,&a,&b) } fi (op & 1) == 0 }\n#[budget(erased_bits <= 0)]\nfn main() { if op < 2 { cant step() } else { recant step() } fi op < 2 }\n";
    let mut cases = Vec::new();
    for op in 0..4 {
        for a in (1..256).step_by(13) {
            let x = (a * 31) & 255;
            let output = product(x, a) ^ if op & 1 != 0 { 0x53 } else { 0 };
            let (before, after) = if op < 2 { (x, output) } else { (output, x) };
            cases.push((vec![op, a, 0x53, before], Some(vec![op, a, 0x53, after])));
        }
        for x in [0, 1, 0x80, 255] {
            cases.push((vec![op, 0, 0x53, x], None));
        }
    }
    run_source(source.into(), 4, &["op", "a", "b", "x"], &cases, true);
}

const SBOX_HEX: &str = concat!(
    "637c777bf26b6fc53001672bfed7ab76",
    "ca82c97dfa5947f0add4a2af9ca472c0",
    "b7fd9326363ff7cc34a5e5f171d83115",
    "04c723c31896059a071280e2eb27b275",
    "09832c1a1b6e5aa0523bd6b329e32f84",
    "53d100ed20fcb15b6acbbe394a4c58cf",
    "d0efaafb434d338545f9027f503c9fa8",
    "51a3408f929d38f5bcb6da2110fff3d2",
    "cd0c13ec5f974417c4a77e3d645d1973",
    "60814fdc222a908846eeb814de5e0bdb",
    "e0323a0a4906245cc2d3ac629195e479",
    "e7c8376d8dd54ea96c56f4ea657aae08",
    "ba78252e1ca6b4c6e8dd741f4bbd8b8a",
    "703eb5664803f60e613557b986c11d9e",
    "e1f8981169d98e949b1e87e9ce5528df",
    "8ca1890dbfe6426841992d0fb054bb16",
);

fn sbox_vectors() -> (Vec<u32>, Vec<u32>) {
    let sbox = (0..256)
        .map(|i| u32::from_str_radix(&SBOX_HEX[i * 2..i * 2 + 2], 16).unwrap())
        .collect::<Vec<_>>();
    let mut inverse = vec![0; 256];
    for (i, &s) in sbox.iter().enumerate() {
        inverse[s as usize] = i as u32;
    }
    (sbox, inverse)
}

fn sboxes(qualifier: &str, ct: &str) {
    let (sbox, inverse) = sbox_vectors();
    let cases = (0..256)
        .map(|i| {
            (
                vec![i as u32, i as u32, 0xa5, 0x5a],
                Some(vec![i as u32, sbox[i], 0xa5 ^ sbox[i], 0x5a ^ inverse[i]]),
            )
        })
        .collect::<Vec<_>>();
    let q = qualifier;
    suite(
        &format!("{q}x: u8\n{q}b: u8\n{q}s: u8\n{q}v: u8"),
        &format!(
            "cant g::aes_sub_byte{ct}(&mut b)\ncant g::aes_sbox_acc{ct}(&mut s,&x)\ncant g::aes_inv_sbox_acc{ct}(&mut v,&x)"
        ),
        &["x", "b", "s", "v"],
        &cases,
    );
}

#[test]
fn stdlib_galois_sboxes_all_engines() {
    sboxes("", "");
}

#[test]
fn stdlib_galois_constant_time_sboxes_on_secret_bytes_all_engines() {
    sboxes("secret ", "_ct");
}

#[test]
fn stdlib_galois_const_sboxes_all_engines() {
    let (sbox, inverse) = sbox_vectors();
    let assertions = (0..256)
        .map(|i| {
            format!(
                "assert g::SBOX[{i}]=={}; assert g::INV_SBOX[{i}]=={};",
                sbox[i], inverse[i]
            )
        })
        .collect::<String>();
    suite(
        "out: u32",
        &assertions,
        &["out"],
        &[(vec![0], Some(vec![0]))],
    );
}

const INPUT: [u32; 16] = [
    0x19, 0x3d, 0xe3, 0xbe, 0xa0, 0xf4, 0xe2, 0x2b, 0x9a, 0xc6, 0x8d, 0x2a, 0xe9, 0xf8, 0x48, 0x08,
];
const SUB: [u32; 16] = [
    0xd4, 0x27, 0x11, 0xae, 0xe0, 0xbf, 0x98, 0xf1, 0xb8, 0xb4, 0x5d, 0xe5, 0x1e, 0x41, 0x52, 0x30,
];
const SHIFT: [u32; 16] = [
    0xd4, 0xbf, 0x5d, 0x30, 0xe0, 0xb4, 0x52, 0xae, 0xb8, 0x41, 0x11, 0xf1, 0x1e, 0x27, 0x98, 0xe5,
];
const MIXED: [u32; 16] = [
    0x04, 0x66, 0x81, 0xe5, 0xe0, 0xcb, 0x19, 0x9a, 0x48, 0xf8, 0xd3, 0x7a, 0x28, 0x06, 0x26, 0x4c,
];

fn aes_stage(qualifier: &str, call: &str, before: &[u32; 16], after: &[u32; 16]) {
    let fields = (0..16).map(|i| format!("state[{i}]")).collect::<Vec<_>>();
    let paths = fields.iter().map(String::as_str).collect::<Vec<_>>();
    suite(
        &format!("{qualifier}state: [u8; 16]"),
        &format!("cant g::{call}(&mut state)"),
        &paths,
        &[(before.to_vec(), Some(after.to_vec()))],
    );
}

#[test]
fn stdlib_galois_sub_bytes_all_engines() {
    aes_stage("", "aes_sub_bytes", &INPUT, &SUB);
}

#[test]
fn stdlib_galois_shift_rows_all_engines() {
    aes_stage("", "aes_shift_rows", &SUB, &SHIFT);
}

#[test]
fn stdlib_galois_mix_columns_all_engines() {
    aes_stage("", "aes_mix_columns", &SHIFT, &MIXED);
}

#[test]
fn stdlib_galois_constant_time_round_stages_on_a_secret_state_all_engines() {
    aes_stage("secret ", "aes_sub_bytes_ct", &INPUT, &SUB);
    aes_stage("secret ", "aes_shift_rows_ct", &SUB, &SHIFT);
    aes_stage("secret ", "aes_mix_columns_ct", &SHIFT, &MIXED);
    suite(
        "secret col: [u8; 4]",
        "cant g::aes_mix_column_ct(&mut col)",
        &["col[0]", "col[1]", "col[2]", "col[3]"],
        &[
            (SHIFT[..4].to_vec(), Some(MIXED[..4].to_vec())),
            (vec![255; 4], Some(vec![255; 4])),
        ],
    );
}

#[test]
fn stdlib_galois_mix_column_all_engines() {
    suite(
        "col: [u8; 4]",
        "cant g::aes_mix_column(&mut col)",
        &["col[0]", "col[1]", "col[2]", "col[3]"],
        &[
            (SHIFT[..4].to_vec(), Some(MIXED[..4].to_vec())),
            (vec![255; 4], Some(vec![255; 4])),
            (vec![0; 4], Some(vec![0; 4])),
        ],
    );
}

#[test]
fn stdlib_galois_crc_all_engines() {
    let mut crc = 0xffffffff;
    let mut cases = Vec::new();
    for byte in b"123456789" {
        let before = crc;
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xedb88320 } else { 0 };
        }
        cases.push((
            vec![before, u32::from(*byte)],
            Some(vec![crc, u32::from(*byte)]),
        ));
    }
    assert_eq!(crc ^ 0xffffffff, 0xcbf43926);
    for top in 0..16 {
        let before = (top << 28) | 0x01234560 | top;
        let mut after = before ^ 0xa5;
        for _ in 0..8 {
            after = (after >> 1) ^ if after & 1 != 0 { 0xedb88320 } else { 0 };
        }
        cases.push((vec![before, 0xa5], Some(vec![after, 0xa5])));
    }
    suite(
        "crc: u32",
        "for i in 0..9 { with { let byte: u8 = (49 + i) as u8 } do { cant g::crc32_nibble_update(&mut crc,&byte) } }; crc ^= 0xffffffff",
        &["crc"],
        &[(vec![0xffffffff], Some(vec![0xcbf43926]))],
    );
    suite(
        "crc: u32\nbyte: u8",
        "cant g::crc32_nibble_update(&mut crc,&byte)",
        &["crc", "byte"],
        &cases,
    );
}

#[test]
fn stdlib_galois_doc_lint_fmt_and_showcase() {
    for relative in ["scoped/galois.rc", "../ed2027/galois_showcase.rc"] {
        let path = examples_dir().join(relative);
        for args in [
            vec!["doc", path.to_str().unwrap(), "--json"],
            vec!["lint", path.to_str().unwrap(), "--json"],
            vec!["fmt", "--check", path.to_str().unwrap()],
        ] {
            let result = recant(&args);
            assert_eq!(result.code, Exit::Ok, "{result:?}");
        }
    }
    let showcase = examples_dir().join("../ed2027/galois_showcase.rc");
    let both = recant(&["test", showcase.to_str().unwrap(), "--engine", "both"]);
    assert_eq!(both.code, Exit::Ok, "{both:?}");
    let source = include_str!("../../../../spec/lang/ed2027/galois_showcase.rc");
    let text = source
        .lines()
        .filter(|line| !line.starts_with("// run:"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut start = vec![0xFFFFFFFF, 0x80];
    start.extend_from_slice(&INPUT);
    let mut want = vec![0xCBF43926, 0x48];
    want.extend_from_slice(&MIXED);
    let fields = (0..16).map(|i| format!("state[{i}]")).collect::<Vec<_>>();
    let mut paths = vec!["crc", "syn"];
    paths.extend(fields.iter().map(String::as_str));
    run_source(text, 2, &paths, &[(start, Some(want))], false);
    run_source("edition \"2027\"\nimport \"std/galois.rc\"\nx: u8\ny: u8\n#[budget(erased_bits <= 0)]\nfn main() { assert SBOX[0x53] == 0xed; cant gf256_xtime_acc(&mut y,&x) }".into(),2,&["x","y"],&[(vec![0x80,0x5a],Some(vec![0x80,0x41]))],true);
}

#[test]
fn stdlib_galois_indexed_scalar_borrows_and_mix_column_cases() {
    let mix_ref = |c: [u32; 4]| -> Vec<u32> {
        (0..4)
            .map(|i| {
                product(c[i], 2) ^ product(c[(i + 1) & 3], 3) ^ c[(i + 2) & 3] ^ c[(i + 3) & 3]
            })
            .collect()
    };
    let cols: [[u32; 4]; 6] = [
        [SHIFT[0], SHIFT[1], SHIFT[2], SHIFT[3]],
        [SHIFT[4], SHIFT[5], SHIFT[6], SHIFT[7]],
        [SHIFT[8], SHIFT[9], SHIFT[10], SHIFT[11]],
        [SHIFT[12], SHIFT[13], SHIFT[14], SHIFT[15]],
        [0x01, 0x02, 0x04, 0x08],
        [0x80, 0x7f, 0xfe, 0x01],
    ];
    let mix_cases: Vec<_> = cols
        .iter()
        .map(|&c| (c.to_vec(), Some(mix_ref(c))))
        .collect();
    suite(
        "col: [u8; 4]",
        "cant g::aes_mix_column(&mut col)",
        &["col[0]", "col[1]", "col[2]", "col[3]"],
        &mix_cases,
    );
    let (sbox, _) = sbox_vectors();
    let before = vec![0x00, 0x53, 0x80, 0xff, 0xa5, 0x5a, 0x3c, 0x96];
    let after = vec![
        sbox[0x00],
        sbox[0x53],
        sbox[0x80],
        sbox[0xff],
        0xa5 ^ product(sbox[0x00], 2),
        0x5a ^ product(sbox[0x53], 2),
        0x3c ^ product(sbox[0x80], 2),
        0x96 ^ product(sbox[0xff], 2),
    ];
    suite(
        "blk: [u8; 4]\nout: [u8; 4]",
        "for i in 0..4 { cant g::aes_sub_byte(&mut blk[i]); cant g::gf256_xtime_acc(&mut out[i], &blk[i]) }",
        &[
            "blk[0]", "blk[1]", "blk[2]", "blk[3]", "out[0]", "out[1]", "out[2]", "out[3]",
        ],
        &[(before, Some(after))],
    );
}
