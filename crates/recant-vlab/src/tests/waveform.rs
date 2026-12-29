use super::*;
use crate::deflate::inflate;

fn binary() -> Vec<u8> {
    let mut bytes=b"Title: transient\nFlags: real\nNo. Variables: 2\nNo. Points: 2\nVariables:\n0 time time\n1 v(S) voltage\nBinary:\n".to_vec();
    for val in [
        1.5822505854707483e-5_f64,
        -0.80821025231168,
        1.5827505854707483e-5,
        -0.7953735745128265,
    ] {
        bytes.extend(val.to_le_bytes());
    }
    bytes
}

#[test]
fn validates_exact_raw_shape_before_decoding() {
    let bytes = binary();
    let t = Trace::binary(&bytes).unwrap();
    assert_eq!(t.wave("s").unwrap()[1], -0.7953735745128265);
    for n in 0..bytes.len() {
        assert!(Trace::binary(&bytes[..n]).is_err());
    }
    let mut extra = bytes;
    extra.push(0);
    assert!(Trace::binary(&extra).is_err());
}

#[test]
fn nonfinite_raw_or_nonmonotone_time_fails() {
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.] {
        let mut bytes = binary();
        let offset = bytes.len() - 16;
        bytes[offset..offset + 8].copy_from_slice(&x.to_le_bytes());
        assert!(Trace::binary(&bytes).is_err());
        if x != 0. {
            let mut bytes = binary();
            bytes[offset + 8..].copy_from_slice(&x.to_le_bytes());
            assert!(Trace::binary(&bytes).is_err());
        }
    }
}

#[test]
fn inflate_enforces_declared_lengths() {
    let stored = [1, 3, 0, 252, 255, 1, 2, 3];
    let fixed = [99, 100, 98, 6, 0];
    for data in [&stored[..], &fixed[..]] {
        assert_eq!(inflate(data, 3).unwrap(), [1, 2, 3]);
        for i in 0..data.len() {
            assert!(inflate(&data[..i], 3).is_err());
        }
        assert!(inflate(data, 2).is_err() && inflate(data, 4).is_err());
    }
}

fn add_entry(
    zip: &mut Vec<u8>,
    directory: &mut Vec<u8>,
    name: &str,
    samples: [f64; 2],
    compressed: bool,
) {
    let header = b"{'descr': '<f8', 'fortran_order': False, 'shape': (2,), }  \n";
    let mut data = b"\x93NUMPY\x01\x00".to_vec();
    data.extend((header.len() as u16).to_le_bytes());
    data.extend(header);
    for x in samples {
        data.extend(x.to_le_bytes());
    }
    let size = data.len() as u16;
    let mut local = [0_u8; 30];
    local[..4].copy_from_slice(b"PK\x03\x04");
    local[4] = 20;
    local[14..18].copy_from_slice(&archive::crc32(&data).to_le_bytes());
    if compressed {
        local[8] = 8;
        let mut block = vec![1];
        block.extend(size.to_le_bytes());
        block.extend((!size).to_le_bytes());
        block.extend(data);
        data = block;
    }
    local[18..22].copy_from_slice(&(data.len() as u32).to_le_bytes());
    local[22..24].copy_from_slice(&size.to_le_bytes());
    local[26] = name.len() as u8;
    directory.extend(b"PK\x01\x02\x14\x00");
    directory.extend(&local[4..]);
    directory.extend([0; 10]);
    directory.extend((zip.len() as u32).to_le_bytes());
    directory.extend(name.as_bytes());
    zip.extend(local);
    zip.extend(name.as_bytes());
    zip.extend(data);
}

fn archive(samples: [f64; 2]) -> Vec<u8> {
    let (mut zip, mut entries) = (vec![], vec![]);
    add_entry(&mut zip, &mut entries, "s_time.npy", [0., 5e-9], false);
    add_entry(&mut zip, &mut entries, "s_v.npy", samples, true);
    let offset = zip.len() as u32;
    zip.extend(&entries);
    zip.extend(b"PK\x05\x06\0\0\0\0\x02\0\x02\0");
    zip.extend((entries.len() as u32).to_le_bytes());
    zip.extend(offset.to_le_bytes());
    zip.extend([0; 2]);
    zip
}

#[test]
fn stored_and_compressed_npz_with_crc_and_nonfinite_rejection() {
    let mut zip = archive([-0.80821025231168, -0.7953735745128265]);
    assert_eq!(
        Trace::npz(&zip).unwrap().wave("v").unwrap()[0],
        -0.80821025231168
    );
    for n in 0..zip.len() {
        assert!(Trace::npz(&zip[..n]).is_err());
    }
    zip[100] ^= 1;
    assert!(Trace::npz(&zip).is_err());
    assert!(Trace::npz(&archive([0., f64::NAN])).is_err());
}
