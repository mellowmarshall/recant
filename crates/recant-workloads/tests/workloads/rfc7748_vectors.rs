//! RFC 7748 vectors for X25519. Every expected value is copied from the RFC
//! text (https://www.rfc-editor.org/rfc/rfc7748.txt), in the section named
//! on each test.

use recant_workloads::x25519;

fn arr(s: &str) -> [u8; 32] {
    let v: Vec<u8> = (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect();
    v.try_into().expect("32 bytes")
}

/// RFC 7748 §5.2, the two X25519 scalar-multiplication vectors. The second
/// input u-coordinate has bit 255 set, which X25519 must mask.
#[test]
fn x25519_rfc7748_5_2_vectors() {
    let cases = [
        (
            "a546e36bf0527c9d3b16154b82465edd62144c0ac1fc5a18506a2244ba449ac4",
            "e6db6867583030db3594c1a424b15f7c726624ec26b3353b10a903a6d0ab1c4c",
            "c3da55379de9c6908e94ea4df28d084f32eccf03491c71f754b4075577a28552",
        ),
        (
            "4b66e9d4d1b4673c5ad22691957d6af5c11b6421e0ea01d42ca4169e7918ba0d",
            "e5210f12786811d3f4b7959d0538ae2c31dbe7106fc03c3efc4cd549c715a493",
            "95cbde9476e8907d7aade45cb4b873f88b595a68799fa152e6f8f7647aac7957",
        ),
    ];
    for (k, u, out) in cases {
        assert_eq!(x25519::x25519(&arr(k), &arr(u)), arr(out));
    }
}

/// The RFC 7748 §5.2 iterated test: start with k = u = 9, and on each
/// iteration set k to X25519(k, u) and u to the old k.
fn iterate(n: u32) -> [u8; 32] {
    let mut k = arr("0900000000000000000000000000000000000000000000000000000000000000");
    let mut u = k;
    for _ in 0..n {
        (k, u) = (x25519::x25519(&k, &u), k);
    }
    k
}

/// RFC 7748 §5.2 iterated test, after 1 and after 1,000 iterations.
#[test]
fn x25519_rfc7748_5_2_iterated() {
    assert_eq!(
        x25519::BASEPOINT,
        arr("0900000000000000000000000000000000000000000000000000000000000000")
    );
    assert_eq!(
        iterate(1),
        arr("422c8e7a6227d7bca1350b3e2bb7279f7897b87bb6854b783c60e80311ae3079")
    );
    assert_eq!(
        iterate(1_000),
        arr("684cf59ba83309552800ef566f2f4d3c1c3887c49360e3875f2eb94d99532c51")
    );
}

/// RFC 7748 §5.2 iterated test after 1,000,000 iterations (slow: run with
/// `cargo test -- --ignored`).
#[cfg(feature = "opt-in")]
#[test]
#[ignore = "one million X25519 calls; run with --ignored"]
fn x25519_rfc7748_5_2_iterated_million() {
    assert_eq!(
        iterate(1_000_000),
        arr("7c3911e0ab2586fd864497297e575e6f3bc601c0883c30df5f4dd2d24f665424")
    );
}

/// RFC 7748 §6.1 Diffie-Hellman: Alice's and Bob's public keys, and the
/// shared secret both sides compute.
#[test]
fn x25519_rfc7748_6_1_diffie_hellman() {
    let a = arr("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let b = arr("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let k_a = x25519::public_key(&a);
    let k_b = x25519::public_key(&b);
    assert_eq!(
        k_a,
        arr("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
    );
    assert_eq!(
        k_b,
        arr("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f")
    );
    let shared = arr("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
    assert_eq!(x25519::x25519(&a, &k_b), shared);
    assert_eq!(x25519::x25519(&b, &k_a), shared);
}
