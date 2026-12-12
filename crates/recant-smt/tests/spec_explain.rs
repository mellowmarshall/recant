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
            8_948,
            "0dbd77f2ff83978b5d8fc9f7a23d58d9743f58d2986be16dc65d1ce0d4d4775e",
        ),
        (
            feistel,
            "main",
            Some((5, 5)),
            Some(4),
            34_150,
            "92ede2f1866c79f43efcd7ced16678243df2a9b50323d9192aa087e10aa3bd93",
        ),
        (
            inductive,
            "xor_prefix",
            None,
            Some(16),
            23_338,
            "a1ab1712d0a491910b457a6badaa4440bf8e8e36c0bd2b7e94008cd14e6caa39",
        ),
        (
            inductive,
            "sum_to",
            None,
            None,
            9_003,
            "a41bc02b11efb2945e9fdbe2b1036bbf29c89de24a5285280390a77aba0e5d44",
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
