use crate::engine_program::EngineProgram;
use crate::stdlib_fips::module;
use crate::support::recant;
use recant_cli::exit::Exit;
use recant_workloads::{
    deflate::plan,
    inflate::BlockKind,
    lz77::Params,
    qgemm::Lcg,
    zlib::{compress, decompress},
};

fn words(bytes: &[u8]) -> Vec<u32> {
    bytes.iter().copied().map(u32::from).collect()
}

fn check_stream(p: &EngineProgram, data: &[u8], kind: BlockKind) {
    let end = p.round_trip(&[&words(data), &[data.len() as u32], &[], &[], &[]]);
    let (stream, rest) = end[2].split_at(end[4][0] as usize);
    assert!(rest.iter().all(|&b| b == 0));
    let stream: Vec<u8> = stream.iter().map(|&b| u8::try_from(b).unwrap()).collect();
    assert_eq!(stream, compress(data));
    assert_eq!(decompress(&stream).unwrap(), data);
    let block = &plan(data, Params::DEFAULT)[0];
    let btype = match kind {
        BlockKind::Stored => 0,
        BlockKind::Fixed => 1,
        BlockKind::Dynamic => 2,
    };
    assert_eq!(block.kind, kind);
    assert_eq!(stream[2] & 7, 1 | btype << 1);
    assert_eq!(end[3], block.bits.map(|b| b as u32));
    assert_eq!(end[4][1], u32::from(btype));
}

#[test]
#[ignore = "tier2"]
fn tier2_zlib_streams() {
    let _budget = recant_meter_budgets::budget!();
    let p = EngineProgram::new(
        "import \"std/zlib.rc\" as lib\n",
        &[
            ("data", "u8", 30),
            ("size", "u32", 1),
            ("buf", "u8", 41),
            ("sizes", "u32", 3),
            ("result", "u32", 2),
        ],
        "  cant lib::zlib_compress::<30, 128, 1, 41>(&data, &size[0], &mut buf, &mut result[0], &mut sizes, &mut result[1])",
    );
    let text = b"the quick fox the quick fox ..";
    let mut rng = Lcg(42);
    let few = [0; 30].map(|_| (rng.next_u32() >> 16) as u8 & 3);
    let runs: Vec<u8> = (0..=13).chain((0..=13).rev()).chain([0, 1]).collect();
    let tie: Vec<u8> = (144..=173).collect();
    check_stream(&p, b"", BlockKind::Fixed);
    check_stream(&p, text, BlockKind::Fixed);
    check_stream(&p, &few, BlockKind::Dynamic);
    check_stream(&p, &runs, BlockKind::Dynamic);
    check_stream(&p, &tie, BlockKind::Stored);
    p.stops_assert(&[&[], &[0], &[], &[], &[1, 0]]);
    p.stops_assert(&[&[], &[15], &[], &[], &[]]);
    p.stops_assert(&[&[], &[31], &[], &[], &[]]);
}

#[test]
fn stdlib_zlib_quality() {
    for name in ["zlib.rc", "deflate.rc", "deflate_codes.rc"] {
        let path = module(name);
        for args in [
            vec!["doc", &path, "--check", "--deny-missing-docs"],
            vec!["lint", &path, "--json"],
            vec!["fmt", "--check", &path],
        ] {
            let r = recant(&args);
            assert_eq!(r.code, Exit::Ok, "{r:?}");
        }
    }
}

#[test]
fn stdlib_zlib_contracts() {
    let freqs = EngineProgram::new(
        "import \"std/deflate_codes.rc\" as lib\n",
        &[
            ("tokens", "u32", 1),
            ("lit", "u32", 286),
            ("dist", "u32", 30),
        ],
        "  with { let size: u32 = 1 } do { cant lib::deflate_freqs::<1>(&tokens, &size, &mut lit, &mut dist) }",
    );
    for token in [256, 2 << 16 | 1, 3 << 16, 259 << 16 | 1, 3 << 16 | 32769] {
        freqs.stops_assert(&[&[token], &[], &[]]);
    }
    let adler = EngineProgram::new(
        "import \"std/zlib.rc\" as lib\n",
        &[("data", "u8", 4), ("args", "u32", 2), ("out", "u8", 4)],
        "  cant lib::zlib_write_adler32::<4, 4>(&data, &args[0], &args[1], &mut out)",
    );
    adler.stops_assert(&[&[], &[0, 1], &[]]);
    adler.stops_assert(&[&[], &[5, 0], &[]]);
    let write_blk = EngineProgram::new(
        "import \"std/deflate.rc\" as lib\nimport \"std/deflate_codes.rc\" as codes\n",
        &[
            ("args", "u32", 4),
            ("data", "u8", 4),
            ("toks", "u32", 4),
            ("out", "u8", 16),
        ],
        "  with { let t: codes::DeflateTables } do { cant lib::deflate_write_block::<4, 16>(&args[0], &data, &args[1], &toks, &args[2], &t, &mut out, &mut args[3]) }",
    );
    write_blk.stops_assert(&[&[0, 0, 0, 1], &[], &[], &[]]);
    write_blk.stops_assert(&[&[0, 0, 0, 7], &[], &[], &[]]);
    write_blk.stops_assert(&[&[3, 0, 0, 0], &[], &[], &[]]);
    write_blk.stops_assert(&[&[0, 5, 0, 0], &[], &[], &[]]);
}
