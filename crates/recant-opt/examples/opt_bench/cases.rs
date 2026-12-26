//! The example and integration suite share the same lowered kernels.

use recant_mir::interp::Stop;
use recant_mir::law_audit::LawAuditConfig;
use recant_opt::opt_bench_report::OptBenchCase;

fn case(name: &str, src: &str, secret: usize, words: Vec<u32>) -> OptBenchCase {
    let program = recant_syntax::parse_file_checked(std::path::Path::new("benchmark.rc"), src)
        .unwrap_or_else(|e| panic!("{name} {e:?}"));
    let module = recant_mir::lower::lower(&program).unwrap();
    let mut inputs = if words.is_empty() {
        recant_ast::runs::runs(src)
            .unwrap()
            .into_iter()
            .map(|r| r.start)
            .collect()
    } else {
        vec![words]
    };
    for k in 0..inputs.len() {
        let mut variant = inputs[k].clone();
        variant[secret] ^= 0x137;
        inputs.push(variant);
    }
    let mut audit = LawAuditConfig::new(inputs, 100_000);
    audit.secret_vars.insert(secret);
    OptBenchCase {
        name: name.into(),
        module,
        audit,
        traps: Vec::new(),
    }
}

pub fn suite() -> Vec<OptBenchCase> {
    let arx = r#"edition "2027"
import "std/prng.rc" as prng
lo: u32
hi: u32
key: u32
fn main() { cant prng::weyl_feistel_step(&mut lo, &mut hi, &key) }
"#;
    let mut parked = case(
        "park_guard",
        "x y z t procedure main park z; x += y; x -= y; parkz t; x ^= y; x ^= y; wakez t; wake z",
        0,
        vec![9, 7, 5, 0],
    );
    parked.traps.push((vec![9, 7, 5, 1], Stop::Null));
    let mut div = case(
        "division_guard",
        "x y z procedure main park z; x ^= 13 / y; x ^= 13 / y; wake z",
        0,
        vec![9, 2, 7],
    );
    div.traps.push((vec![9, 0, 7], Stop::Assert));
    vec![
        case("arx_feistel", arx, 1, vec![3, 7, 11, 0]),
        case(
            "fir",
            include_str!("../../../../spec/lang/examples/scoped/fir.rc"),
            0,
            vec![],
        ),
        case(
            "fft8_q15",
            include_str!("../../../../spec/lang/examples/scoped/fft8_q15.rc"),
            48,
            vec![],
        ),
        case(
            "simd_fixed_law",
            include_str!("../../../../spec/lang/ed2027/simd_fixed_law.rc"),
            2,
            vec![],
        ),
        case(
            "photonic_swap",
            "x y procedure main x ^= y; y ^= x; x ^= y",
            0,
            vec![31, 17],
        ),
        parked,
        div,
        case(
            "leaf_inverse",
            "x y procedure step x += y; y rotl= 7; y ^= x procedure main call step; uncall step",
            0,
            vec![3, 11],
        ),
    ]
}
