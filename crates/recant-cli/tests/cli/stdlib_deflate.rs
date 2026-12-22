use crate::stdlib_fips::{Program, erased, module, named};
use crate::support::{csv, recant};
use recant_cli::exit::Exit;
use recant_workloads::{
    deflate::{compress, plan},
    huffman::{canonical_codes, limited_lengths},
    inflate::{BlockKind, CODE_LENGTH_ORDER, DIST_BASE, LENGTH_BASE, decompress},
    lz77::{Params, Token},
    qgemm::Lcg,
};

const LIMITS: [&str; 6] = [
    "--fuel",
    "100000000",
    "--budget",
    "100000000",
    "--steps",
    "2000000000",
];

fn words<T: Copy + Into<u32>>(xs: &[T]) -> Vec<u32> {
    xs.iter().copied().map(Into::into).collect()
}

fn run(p: &Program, start: &[Vec<u32>], flags: &[&str]) -> String {
    let store = csv(&p.store(start));
    let mut args = vec![
        "run",
        p.path(),
        "--store",
        &store,
        "--engine",
        "both",
        "--named",
        "--round-trip",
    ];
    args.extend(flags);
    let r = recant(&args);
    assert_eq!(r.code, Exit::Ok, "{} {:.300}", r.err, r.out);
    assert!(r.out.contains("engines: match"));
    assert_eq!(r.out.matches("roundtrip: ok").count(), 2);
    r.out
}

fn encoder(len: usize) -> Program {
    let n = len.max(1);
    let cap = n + 5;
    Program::new(
        "deflate.rc",
        &[
            ("data", "u8", n),
            ("buf", "u8", cap),
            ("sizes", "u32", 3),
            ("result", "u32", 2),
        ],
        &format!(
            "  with {{ let size: u32 = {len} }} do {{ cant lib::deflate_block::<{n}, 128, 1, {cap}>(&data, &size, &mut buf, &mut result[0], &mut sizes, &mut result[1]) }}"
        ),
    )
}

fn check(data: &[u8]) -> BlockKind {
    let p = encoder(data.len());
    let mut input = words(data);
    input.resize(data.len().max(1), 0);
    let start = [
        input,
        vec![0; data.len().max(1) + 5],
        vec![0; 3],
        vec![0; 2],
    ];
    let out = run(&p, &start, &LIMITS);
    let blocks = plan(data, Params::DEFAULT);
    assert_eq!(blocks.len(), 1);
    let block = &blocks[0];
    let k = match block.kind {
        BlockKind::Stored => 0,
        BlockKind::Fixed => 1,
        BlockKind::Dynamic => 2,
    };
    assert_eq!(named(&out, "sizes"), block.bits.map(|b| b as u32));
    assert_eq!(named(&out, "result"), [block.bits[k] as u32, k as u32]);
    let mut bytes: Vec<u8> = named(&out, "buf")
        .into_iter()
        .map(|b| u8::try_from(b).unwrap())
        .collect();
    let len = block.bits[k].div_ceil(8);
    assert!(bytes[len..].iter().all(|&b| b == 0));
    bytes.truncate(len);
    assert_eq!(bytes, compress(data, Params::DEFAULT));
    assert_eq!(decompress(&bytes).unwrap(), data);
    block.kind
}

#[test]
fn empty_single_literal_and_no_matches() {
    for data in [&b""[..], b"x", b"abcde"] {
        assert_eq!(check(data), BlockKind::Fixed);
    }
}

#[test]
fn stored_and_exact_tie() {
    let data: Vec<u8> = (144..174).collect();
    let tie = &data[..];
    let bits = plan(tie, Params::DEFAULT)[0].bits;
    assert_eq!(bits[0], bits[1]);
    assert!(bits[0] <= bits[2]);
    assert_eq!(check(tie), BlockKind::Stored);
    let spread: Vec<u8> = (144..=255).step_by(3).collect();
    let costs = plan(&spread, Params::DEFAULT)[0].bits;
    assert!(costs[0] < costs[1] && costs[0] < costs[2]);
    assert_eq!(check(&spread), BlockKind::Stored);
}

fn alphabet(n: usize, mask: u32) -> Vec<u8> {
    let mut rng = Lcg(42);
    (0..n)
        .map(|_| ((rng.next_u32() >> 16) & mask) as u8)
        .collect()
}

#[test]
fn dynamic_wins() {
    assert_eq!(check(&alphabet(64, 3)), BlockKind::Dynamic);
}

#[test]
#[ignore = "tier2"]
fn tier2_longest_match() {
    let _budget = recant_meter_budgets::budget!();
    let data = [b'x'; 300];
    assert!(
        plan(&data, Params::DEFAULT)[0]
            .tokens
            .iter()
            .any(|t| matches!(t, Token::Match { len: 258, .. }))
    );
    check(&data);
}

#[test]
#[ignore = "tier2"]
fn tier2_text_and_random() {
    let _budget = recant_meter_budgets::budget!();
    let text = b"the quick brown fox jumps over the lazy dog and the quick brown fox";
    check(&text[..64]);
    check(&alphabet(64, 255));
}

#[test]
#[ignore = "tier2"]
fn tier2_larger_dynamic() {
    let _budget = recant_meter_budgets::budget!();
    let data = alphabet(256, 31);
    assert_eq!(check(&data), BlockKind::Dynamic);
}

#[test]
fn contracts() {
    let p = Program::new(
        "deflate_codes.rc",
        &[
            ("tokens", "u32", 1),
            ("lit", "u32", 286),
            ("dist", "u32", 30),
        ],
        "  with { let size: u32 = 1 } do { cant lib::deflate_freqs::<1>(&tokens, &size, &mut lit, &mut dist) }",
    );
    for token in [256, 2 << 16 | 1, 3 << 16, 259 << 16 | 1, 3 << 16 | 32769] {
        for flags in [&[][..], &["--backward"]] {
            p.stops(&[vec![token], vec![0; 286], vec![0; 30]], flags, "SAssert");
        }
    }
}

#[test]
fn quality() {
    let costs = erased(encoder(8).path());
    assert!(costs.iter().all(|(_, bits)| *bits == 0), "{costs:?}");
    for name in ["deflate.rc", "deflate_codes.rc"] {
        let path = module(name);
        for args in [
            vec!["doc", &path, "--check", "--deny-missing-docs"],
            vec!["lint", &path, "--json"],
            vec!["fmt", "--check", &path],
        ] {
            let r = recant(&args);
            assert_eq!(r.code, Exit::Ok, "{r:?}");
        }
        let source = std::fs::read_to_string(path).unwrap();
        for name in source
            .lines()
            .filter_map(|l| l.strip_prefix("fn "))
            .map(|s| s.split(['<', '(']).next().unwrap())
        {
            assert!(costs.iter().any(|(proc, _)| proc.contains(name)), "{name}");
        }
    }
}

fn stage_program(n: usize) -> Program {
    Program::importing(
        "deflate-stages",
        "import \"std/lz77.rc\" as lz\nimport \"std/deflate_codes.rc\" as codes\nimport \"std/deflate.rc\" as enc\n",
        &[
            ("data", "u8", n),
            ("tokens", "u32", n),
            ("freq", "u32", 286),
            ("dfreq", "u32", 30),
            ("lens", "u8", 286),
            ("dlens", "u8", 30),
            ("litcodes", "u16", 286),
            ("dcodes", "u16", 30),
            ("syms", "u8", 316),
            ("extras", "u32", 316),
            ("clens", "u8", 19),
            ("ccodes", "u16", 19),
            ("header", "u32", 5),
            ("sizes", "u32", 3),
            ("result", "u32", 2),
            ("buf", "u8", n + 5),
        ],
        &format!(
            r#"  with {{
    let size: u32 = {n}
    let toks: [u32; {n}]
    let count: u32 = 0
    let t: codes::DeflateTables
    cant lz::lz77_parse::<{n}, 128, 1>(&data, &mut toks, &mut count)
    cant codes::deflate_freqs::<{n}>(&toks, &count, &mut t.lit_freq, &mut t.dist_freq)
    cant codes::deflate_lengths(&t.lit_freq, &t.dist_freq, &mut t.lit_len, &mut t.dist_len)
    cant codes::deflate_canonical(&t.lit_len, &t.dist_len, &mut t.lit_code, &mut t.dist_code)
    cant codes::deflate_rle(&mut t)
  }} do {{
    for i in 0..size {{
      tokens[i] += toks[i]
    }}
    for i in 0..286 {{
      freq[i] += t.lit_freq[i]
      lens[i] += t.lit_len[i]
      litcodes[i] += t.lit_code[i]
    }}
    for i in 0..30 {{
      dfreq[i] += t.dist_freq[i]
      dlens[i] += t.dist_len[i]
      dcodes[i] += t.dist_code[i]
    }}
    for i in 0..t.rle_count {{
      syms[i] += t.rle_sym[i]
      extras[i] += t.rle_extra[i]
    }}
    for i in 0..19 {{
      clens[i] += t.cl_len[i]
      ccodes[i] += t.cl_code[i]
    }}
    header[0] += count
    header[1] += t.hlit
    header[2] += t.hdist
    header[3] += t.hclen
    header[4] += t.rle_count
    cant enc::deflate_measure::<{n}>(&size, &toks, &count, &t, &mut sizes, &mut result[1])
    cant enc::deflate_write_block::<{n}, {cap}>(&result[1], &data, &size, &toks, &count, &t, &mut buf, &mut result[0])
  }}"#,
            cap = n + 5
        ),
    )
}

fn stage_case(data: &[u8]) {
    let n = data.len();
    let p = stage_program(n);
    let mut start = vec![words(data)];
    for len in [
        n,
        286,
        30,
        286,
        30,
        286,
        30,
        316,
        316,
        19,
        19,
        5,
        3,
        2,
        n + 5,
    ] {
        start.push(vec![0; len]);
    }
    let out = run(&p, &start, &LIMITS);
    let get = |key| named(&out, key);
    let block = &plan(data, Params::DEFAULT)[0];
    let mut freq = vec![0u32; 286];
    let mut dfreq = vec![0u32; 30];
    freq[256] = 1;
    let mut tokens = Vec::new();
    for &item in &block.tokens {
        match item {
            Token::Literal(b) => {
                freq[b as usize] += 1;
                tokens.push(u32::from(b));
            }
            Token::Match { len, dist } => {
                freq[257 + LENGTH_BASE.iter().rposition(|&v| v <= len).unwrap()] += 1;
                dfreq[DIST_BASE.iter().rposition(|&v| v <= dist).unwrap()] += 1;
                tokens.push((u32::from(len) << 16) | u32::from(dist));
            }
        }
    }
    let header = get("header");
    assert_eq!(header[0] as usize, tokens.len());
    tokens.resize(n, 0);
    assert_eq!(get("tokens"), tokens);
    assert_eq!(get("freq"), freq);
    assert_eq!(get("dfreq"), dfreq);
    let lit = limited_lengths(&freq, 15);
    let dist = limited_lengths(&dfreq, 15);
    assert_eq!(get("lens"), words(&lit));
    assert_eq!(get("dlens"), words(&dist));
    assert_eq!(get("litcodes"), words(&canonical_codes(&lit)));
    assert_eq!(get("dcodes"), words(&canonical_codes(&dist)));
    let used = |xs: &[u8]| xs.iter().rposition(|&x| x != 0).map_or(1, |i| i + 1);
    let hlit = used(&lit).max(257);
    let hdist = used(&dist);
    assert_eq!(header[1..3], [hlit as u32, hdist as u32]);
    let mut cf = [0; 19];
    let mut decoded = Vec::new();
    for (sym, extra) in get("syms")
        .into_iter()
        .zip(get("extras"))
        .take(header[4] as usize)
    {
        cf[sym as usize] += 1;
        let (value, count) = match sym {
            16 => (*decoded.last().unwrap(), extra + 3),
            17 => (0, extra + 3),
            18 => (0, extra + 11),
            _ => (sym as u8, 1),
        };
        decoded.extend(std::iter::repeat_n(value, count as usize));
    }
    assert_eq!(decoded, [&lit[..hlit], &dist[..hdist]].concat());
    let cl = limited_lengths(&cf, 7);
    assert_eq!(get("clens"), words(&cl));
    assert_eq!(get("ccodes"), words(&canonical_codes(&cl)));
    assert_eq!(
        header[3] as usize,
        used(&CODE_LENGTH_ORDER.map(|i| cl[i])).max(4)
    );
    assert_eq!(get("sizes"), block.bits.map(|x| x as u32));
    let stream = compress(data, Params::DEFAULT);
    assert_eq!(get("buf")[..stream.len()], words(&stream));
}

#[test]
fn stages_join() {
    stage_case(b"abcde");
    stage_case(b"abcabcabcabc");
}
