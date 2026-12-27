//! RFC 8439 vectors for Poly1305, its key generation from ChaCha20, and
//! AEAD_CHACHA20_POLY1305. Every expected value is copied from the RFC text
//! (https://www.rfc-editor.org/rfc/rfc8439.txt), in the section named on
//! each test.

use recant_workloads::{aead, poly1305};

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex"))
        .collect()
}

fn arr<const N: usize>(s: &str) -> [u8; N] {
    hex(s).try_into().expect("length")
}

/// RFC 8439 §2.5.2: the clamped r, then the tag of "Cryptographic Forum
/// Research Group".
#[test]
fn poly1305_rfc8439_2_5_2() {
    let key: [u8; 32] = arr(concat!(
        "85d6be7857556d337f4452fe42d506a8",
        "0103808afb0db2fd4abff6af4149f51b"
    ));
    assert_eq!(
        poly1305::clamp_r(&key[..16].try_into().expect("16 bytes")),
        0x806d5400e52447c036d555408bed685
    );
    let msg = hex(concat!(
        "43727970746f6772617068696320466f72756d2052657365617263682047726f",
        "7570",
    ));
    assert_eq!(
        poly1305::mac(&key, &msg).to_vec(),
        hex("a8061dc1305136c6c22b8baf0c0127a9")
    );
}

/// RFC 8439 §2.6.2: the one-time key from the ChaCha20 block with counter 0.
#[test]
fn poly1305_key_gen_rfc8439_2_6_2() {
    let key = arr("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    let nonce = arr("000000000001020304050607");
    assert_eq!(
        poly1305::key_gen(&key, &nonce).to_vec(),
        hex("8ad5a08b905f81cc815040274ab29471a833b637e3fd0da508dbb8e2fdd1a646")
    );
}

/// RFC 8439 Appendix A.3, test vectors #1 to #4 (#2 has r = 0, so the tag is s).
#[test]
fn poly1305_rfc8439_a3_vectors_1_to_4() {
    let cases = [
        (
            "0000000000000000000000000000000000000000000000000000000000000000",
            concat!(
                "0000000000000000000000000000000000000000000000000000000000000000",
                "0000000000000000000000000000000000000000000000000000000000000000",
            ),
            "00000000000000000000000000000000",
        ),
        (
            "0000000000000000000000000000000036e5f6b5c5e06070f0efca96227a863e",
            concat!(
                "416e79207375626d697373696f6e20746f20746865204945544620696e74656e",
                "6465642062792074686520436f6e7472696275746f7220666f72207075626c69",
                "636174696f6e20617320616c6c206f722070617274206f6620616e2049455446",
                "20496e7465726e65742d4472616674206f722052464320616e6420616e792073",
                "746174656d656e74206d6164652077697468696e2074686520636f6e74657874",
                "206f6620616e204945544620616374697669747920697320636f6e7369646572",
                "656420616e20224945544620436f6e747269627574696f6e222e205375636820",
                "73746174656d656e747320696e636c756465206f72616c2073746174656d656e",
                "747320696e20494554462073657373696f6e732c2061732077656c6c20617320",
                "7772697474656e20616e6420656c656374726f6e696320636f6d6d756e696361",
                "74696f6e73206d61646520617420616e792074696d65206f7220706c6163652c",
                "207768696368206172652061646472657373656420746f",
            ),
            "36e5f6b5c5e06070f0efca96227a863e",
        ),
        (
            "36e5f6b5c5e06070f0efca96227a863e00000000000000000000000000000000",
            concat!(
                "416e79207375626d697373696f6e20746f20746865204945544620696e74656e",
                "6465642062792074686520436f6e7472696275746f7220666f72207075626c69",
                "636174696f6e20617320616c6c206f722070617274206f6620616e2049455446",
                "20496e7465726e65742d4472616674206f722052464320616e6420616e792073",
                "746174656d656e74206d6164652077697468696e2074686520636f6e74657874",
                "206f6620616e204945544620616374697669747920697320636f6e7369646572",
                "656420616e20224945544620436f6e747269627574696f6e222e205375636820",
                "73746174656d656e747320696e636c756465206f72616c2073746174656d656e",
                "747320696e20494554462073657373696f6e732c2061732077656c6c20617320",
                "7772697474656e20616e6420656c656374726f6e696320636f6d6d756e696361",
                "74696f6e73206d61646520617420616e792074696d65206f7220706c6163652c",
                "207768696368206172652061646472657373656420746f",
            ),
            "f3477e7cd95417af89a6b8794c310cf0",
        ),
        (
            "1c9240a5eb55d38af333888604f6b5f0473917c1402b80099dca5cbc207075c0",
            concat!(
                "2754776173206272696c6c69672c20616e642074686520736c6974687920746f",
                "7665730a446964206779726520616e642067696d626c6520696e207468652077",
                "6162653a0a416c6c206d696d737920776572652074686520626f726f676f7665",
                "732c0a416e6420746865206d6f6d65207261746873206f757467726162652e",
            ),
            "4541669a7eaaee61e708dc7cbcc5eb62",
        ),
    ];
    for (n, (key, text, tag)) in cases.iter().enumerate() {
        assert_eq!(
            poly1305::mac(&arr(key), &hex(text)).to_vec(),
            hex(tag),
            "A.3 test vector #{}",
            n + 1
        );
    }
}

/// RFC 8439 Appendix A.3, test vectors #5 to #11: the edge cases of the final
/// reduction (partly reduced result, s overflowing 2^128, carries into an
/// all-ones limb, results of exactly 2^130 − 5 and 2^130 − 6, and 131-bit
/// intermediate and final results). The key is R ‖ S.
#[test]
fn poly1305_rfc8439_a3_vectors_5_to_11() {
    let cases = [
        (
            5,
            "02000000000000000000000000000000",
            "00000000000000000000000000000000",
            "ffffffffffffffffffffffffffffffff",
            "03000000000000000000000000000000",
        ),
        (
            6,
            "02000000000000000000000000000000",
            "ffffffffffffffffffffffffffffffff",
            "02000000000000000000000000000000",
            "03000000000000000000000000000000",
        ),
        (
            7,
            "01000000000000000000000000000000",
            "00000000000000000000000000000000",
            concat!(
                "fffffffffffffffffffffffffffffffff0ffffffffffffffffffffffffffffff",
                "11000000000000000000000000000000",
            ),
            "05000000000000000000000000000000",
        ),
        (
            8,
            "01000000000000000000000000000000",
            "00000000000000000000000000000000",
            concat!(
                "fffffffffffffffffffffffffffffffffbfefefefefefefefefefefefefefefe",
                "01010101010101010101010101010101",
            ),
            "00000000000000000000000000000000",
        ),
        (
            9,
            "02000000000000000000000000000000",
            "00000000000000000000000000000000",
            "fdffffffffffffffffffffffffffffff",
            "faffffffffffffffffffffffffffffff",
        ),
        (
            10,
            "01000000000000000400000000000000",
            "00000000000000000000000000000000",
            concat!(
                "e33594d7505e43b900000000000000003394d7505e4379cd0100000000000000",
                "0000000000000000000000000000000001000000000000000000000000000000",
            ),
            "14000000000000005500000000000000",
        ),
        (
            11,
            "01000000000000000400000000000000",
            "00000000000000000000000000000000",
            concat!(
                "e33594d7505e43b900000000000000003394d7505e4379cd0100000000000000",
                "00000000000000000000000000000000",
            ),
            "13000000000000000000000000000000",
        ),
    ];
    for (n, r, s, data, tag) in cases {
        let key = arr(&format!("{r}{s}"));
        assert_eq!(
            poly1305::mac(&key, &hex(data)).to_vec(),
            hex(tag),
            "A.3 test vector #{n}"
        );
    }
}

/// RFC 8439 Appendix A.4, test vectors #1 to #3: one-time key generation.
#[test]
fn poly1305_key_gen_rfc8439_a4() {
    let cases = [
        (
            "0000000000000000000000000000000000000000000000000000000000000000",
            "000000000000000000000000",
            "76b8e0ada0f13d90405d6ae55386bd28bdd219b8a08ded1aa836efcc8b770dc7",
        ),
        (
            "0000000000000000000000000000000000000000000000000000000000000001",
            "000000000000000000000002",
            "ecfa254f845f647473d3cb140da9e87606cb33066c447b87bc2666dde3fbb739",
        ),
        (
            "1c9240a5eb55d38af333888604f6b5f0473917c1402b80099dca5cbc207075c0",
            "000000000000000000000002",
            "965e3bc6f9ec7ed9560808f4d229f94b137ff275ca9b3fcbdd59deaad23310ae",
        ),
    ];
    for (n, (key, nonce, otk)) in cases.iter().enumerate() {
        assert_eq!(
            poly1305::key_gen(&arr(key), &arr(nonce)).to_vec(),
            hex(otk),
            "A.4 test vector #{}",
            n + 1
        );
    }
}

/// One AEAD_CHACHA20_POLY1305 vector from RFC 8439.
struct AeadVector {
    key: [u8; 32],
    nonce: [u8; 12],
    aad: Vec<u8>,
    plaintext: Vec<u8>,
    ciphertext: Vec<u8>,
    tag: [u8; 16],
}

/// RFC 8439 §2.8.2. The nonce is the 32-bit fixed-common part 07000000
/// followed by the IV 4041424344454647.
fn vector_2_8_2() -> AeadVector {
    AeadVector {
        key: arr("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f"),
        nonce: arr(&format!("{}{}", "07000000", "4041424344454647")),
        aad: hex("50515253c0c1c2c3c4c5c6c7"),
        plaintext: hex(concat!(
            "4c616469657320616e642047656e746c656d656e206f662074686520636c6173",
            "73206f66202739393a204966204920636f756c64206f6666657220796f75206f",
            "6e6c79206f6e652074697020666f7220746865206675747572652c2073756e73",
            "637265656e20776f756c642062652069742e",
        )),
        ciphertext: hex(concat!(
            "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6",
            "3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36",
            "92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc",
            "3ff4def08e4b7a9de576d26586cec64b6116",
        )),
        tag: arr("1ae10b594f09e26a7e902ecbd0600691"),
    }
}

/// RFC 8439 Appendix A.5 (the "Received Tag" and the decrypted "Plaintext").
fn vector_a5() -> AeadVector {
    AeadVector {
        key: arr("1c9240a5eb55d38af333888604f6b5f0473917c1402b80099dca5cbc207075c0"),
        nonce: arr("000000000102030405060708"),
        aad: hex("f33388860000000000004e91"),
        plaintext: hex(concat!(
            "496e7465726e65742d4472616674732061726520647261667420646f63756d65",
            "6e74732076616c696420666f722061206d6178696d756d206f6620736978206d",
            "6f6e74687320616e64206d617920626520757064617465642c207265706c6163",
            "65642c206f72206f62736f6c65746564206279206f7468657220646f63756d65",
            "6e747320617420616e792074696d652e20497420697320696e617070726f7072",
            "6961746520746f2075736520496e7465726e65742d4472616674732061732072",
            "65666572656e6365206d6174657269616c206f7220746f206369746520746865",
            "6d206f74686572207468616e206173202fe2809c776f726b20696e2070726f67",
            "726573732e2fe2809d",
        )),
        ciphertext: hex(concat!(
            "64a0861575861af460f062c79be643bd5e805cfd345cf389f108670ac76c8cb2",
            "4c6cfc18755d43eea09ee94e382d26b0bdb7b73c321b0100d4f03b7f355894cf",
            "332f830e710b97ce98c8a84abd0b948114ad176e008d33bd60f982b1ff37c855",
            "9797a06ef4f0ef61c186324e2b3506383606907b6a7c02b0f9f6157b53c867e4",
            "b9166c767b804d46a59b5216cde7a4e99040c5a40433225ee282a1b0a06c523e",
            "af4534d7f83fa1155b0047718cbc546a0d072b04b3564eea1b422273f548271a",
            "0bb2316053fa76991955ebd63159434ecebb4e466dae5a1073a6727627097a10",
            "49e617d91d361094fa68f0ff77987130305beaba2eda04df997b714d6c6f2c29",
            "a6ad5cb4022b02709b",
        )),
        tag: arr("eead9d67890cbb22392336fea1851f38"),
    }
}

/// RFC 8439 §2.8.2: the Poly1305 one-time key, the "AEAD Construction for
/// Poly1305" buffer, then seal gives the ciphertext and tag and open
/// recovers the plaintext.
#[test]
fn aead_seal_rfc8439_2_8_2() {
    let v = vector_2_8_2();
    assert_eq!(
        poly1305::key_gen(&v.key, &v.nonce).to_vec(),
        hex("7bac2b252db447af09b67a55a4e955840ae1d6731075d9eb2a9375783ed553ff")
    );
    assert_eq!(
        aead::mac_data(&v.aad, &v.ciphertext),
        hex(concat!(
            "50515253c0c1c2c3c4c5c6c700000000d31a8d34648e60db7b86afbc53ef7ec2",
            "a4aded51296e08fea9e2b5a736ee62d63dbea45e8ca9671282fafb69da92728b",
            "1a71de0a9e060b2905d6a5b67ecd3b3692ddbd7f2d778b8c9803aee328091b58",
            "fab324e4fad675945585808b4831d7bc3ff4def08e4b7a9de576d26586cec64b",
            "611600000000000000000000000000000c000000000000007200000000000000",
        ))
    );
    let (ct, tag) = aead::seal(&v.key, &v.nonce, &v.aad, &v.plaintext);
    assert_eq!((ct, tag), (v.ciphertext.clone(), v.tag));
    assert_eq!(
        aead::open(&v.key, &v.nonce, &v.aad, &v.ciphertext, &v.tag),
        Some(v.plaintext)
    );
}

/// RFC 8439 Appendix A.5: the one-time key, the "Poly1305 Input", the tag
/// check and the decrypted plaintext; seal reproduces ciphertext and tag.
#[test]
fn aead_open_rfc8439_a5() {
    let v = vector_a5();
    assert_eq!(
        poly1305::key_gen(&v.key, &v.nonce).to_vec(),
        hex("bdf04aa95ce4de8995b14bb6a18fecaf26478f50c054f563dbc0a21e261572aa")
    );
    assert_eq!(
        aead::mac_data(&v.aad, &v.ciphertext),
        hex(concat!(
            "f33388860000000000004e910000000064a0861575861af460f062c79be643bd",
            "5e805cfd345cf389f108670ac76c8cb24c6cfc18755d43eea09ee94e382d26b0",
            "bdb7b73c321b0100d4f03b7f355894cf332f830e710b97ce98c8a84abd0b9481",
            "14ad176e008d33bd60f982b1ff37c8559797a06ef4f0ef61c186324e2b350638",
            "3606907b6a7c02b0f9f6157b53c867e4b9166c767b804d46a59b5216cde7a4e9",
            "9040c5a40433225ee282a1b0a06c523eaf4534d7f83fa1155b0047718cbc546a",
            "0d072b04b3564eea1b422273f548271a0bb2316053fa76991955ebd63159434e",
            "cebb4e466dae5a1073a6727627097a1049e617d91d361094fa68f0ff77987130",
            "305beaba2eda04df997b714d6c6f2c29a6ad5cb4022b02709b00000000000000",
            "0c000000000000000901000000000000",
        ))
    );
    assert_eq!(
        aead::open(&v.key, &v.nonce, &v.aad, &v.ciphertext, &v.tag),
        Some(v.plaintext.clone())
    );
    assert_eq!(
        aead::seal(&v.key, &v.nonce, &v.aad, &v.plaintext),
        (v.ciphertext, v.tag)
    );
}

/// Every single-bit change to the tag, and a one-bit change to the first
/// and last byte of the ciphertext and of the AAD, makes open return None,
/// on both the RFC 8439 §2.8.2 and the Appendix A.5 vectors.
#[test]
fn aead_open_rejects_tampering_rfc8439() {
    for v in [vector_2_8_2(), vector_a5()] {
        let open =
            |aad: &[u8], ct: &[u8], tag: &[u8; 16]| aead::open(&v.key, &v.nonce, aad, ct, tag);
        assert_eq!(
            open(&v.aad, &v.ciphertext, &v.tag),
            Some(v.plaintext.clone())
        );
        for bit in 0..128 {
            let mut bad = v.tag;
            bad[bit / 8] ^= 1 << (bit % 8);
            assert_eq!(open(&v.aad, &v.ciphertext, &bad), None, "tag bit {bit}");
        }
        for i in [0, v.ciphertext.len() - 1] {
            let mut bad = v.ciphertext.clone();
            bad[i] ^= 0x01;
            assert_eq!(open(&v.aad, &bad, &v.tag), None, "ciphertext byte {i}");
        }
        for i in [0, v.aad.len() - 1] {
            let mut bad = v.aad.clone();
            bad[i] ^= 0x80;
            assert_eq!(open(&bad, &v.ciphertext, &v.tag), None, "AAD byte {i}");
        }
    }
}

#[test]
fn spatial_seal_matches_both_published_packets() {
    use recant_workloads::spatial_apps::{Policy, Schedule, aead_island};

    for v in [vector_2_8_2(), vector_a5()] {
        for capacity in [1, 2, 4, v.plaintext.len()] {
            for policy in [
                Policy::RoundRobin,
                Policy::DrainConsumer,
                Policy::ProducerFirst,
            ] {
                let schedule = Schedule { capacity, policy };
                let run = aead_island(&v.key, &v.nonce, &v.aad, &v.plaintext, schedule).unwrap();
                assert_eq!(run.output.0, v.ciphertext);
                assert_eq!(run.output.1, v.tag);
            }
        }
    }
}
