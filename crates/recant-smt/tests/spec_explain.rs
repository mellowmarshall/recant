#![doc = "Byte-for-byte checks for specification scripts from real kernels."]

use recant_smt::{sha256, spec_cert};
use recant_syntax::contracts;

#[test]
fn scripts_match_the_pre_explanation_bytes() {
    let feistel = include_str!("../../../spec/lang/examples/scoped/with_feistel.rc");
    let inductive = include_str!("../../../spec/lang/examples/scoped/loop_inductive.rc");
    for (src, proc, fuel, memory, bytes, digest) in [
        (
            feistel,
            "round",
            Some((4, 4)),
            None,
            49_783,
            "fef0840b9fd6b3ae7f5b5ad9d5d91ab4c8cb82fb6781bfd0b99d6c84c536f04f",
        ),
        (
            feistel,
            "main",
            Some((5, 5)),
            Some(4),
            280_305,
            "eb9072e5d692879e6c0c33f2e0c7eab1837ef044fd7be349529ae6b7f82cdf19",
        ),
        (
            inductive,
            "xor_prefix",
            None,
            Some(16),
            38_060,
            "793a49e7df32e89694513fd9b1d4d9e0c1ad6eb5792b2a2ac9fa4423a70f2d97",
        ),
        (
            inductive,
            "sum_to",
            None,
            None,
            12_744,
            "e44b3453618f4d0f6f1658d613c8d619ec43fcffe55ad178f849e2855d172e7e",
        ),
    ] {
        let p = contracts::parse(src).expect("parse the example");
        let k = p
            .contracts
            .iter()
            .find(|k| k.proc.text == proc)
            .expect("find the contract");
        let cert = spec_cert::spec(&p.subject(k).expect("make the subject"), proc, fuel, memory)
            .expect("build the certificate");
        assert_eq!(cert.query.len(), bytes, "{proc}");
        assert_eq!(sha256::hex(cert.query.as_bytes()), digest, "{proc}");
    }
}
