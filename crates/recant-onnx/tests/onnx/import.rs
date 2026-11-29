//! The import of the committed models, and refusals: hostile wire bytes
//! (truncation at every length, a bad length, bad tags, random flips) and
//! near misses made by editing one field of the real digits model (domain,
//! op, external data, a subgraph attribute, a sparse initializer, a
//! per-channel scale, a 3-D weight, a uint8 zero point, a bias scale off
//! by one ulp, a Gemm alpha, an old opset).

use crate::{CHAIN, DIGITS, digits, layers, tie};
use recant_onnx::wire::{MAX_BYTES, Reader, Value, WireError};
use recant_onnx::{ImportError, emit, graph, import, proto};

/// A message as its raw fields, to edit and write back.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Msg(pub(crate) Vec<(u32, Raw)>);

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Raw {
    /// A varint.
    V(u64),
    /// A 64-bit word.
    F64(u64),
    /// Length-delimited bytes.
    B(Vec<u8>),
    /// A 32-bit word.
    F32(u32),
}

pub(crate) fn decode(b: &[u8]) -> Msg {
    let fields = Reader::new(b).expect("small").map(|f| {
        let f = f.expect("well-formed");
        let v = match f.value {
            Value::Varint(v) => Raw::V(v),
            Value::Fixed64(v) => Raw::F64(v),
            Value::Bytes(b) => Raw::B(b.to_vec()),
            Value::Fixed32(v) => Raw::F32(v),
        };
        (f.number, v)
    });
    Msg(fields.collect())
}

pub(crate) fn varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push(v as u8 | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

pub(crate) fn encode(m: &Msg) -> Vec<u8> {
    let mut out = Vec::new();
    for (n, v) in &m.0 {
        let n = u64::from(*n) << 3;
        match v {
            Raw::V(x) => (varint(n, &mut out), varint(*x, &mut out)).1,
            Raw::F64(x) => (varint(n | 1, &mut out), out.extend(x.to_le_bytes())).1,
            Raw::B(b) => {
                varint(n | 2, &mut out);
                varint(b.len() as u64, &mut out);
                out.extend(b);
            }
            Raw::F32(x) => (varint(n | 5, &mut out), out.extend(x.to_le_bytes())).1,
        }
    }
    out
}

pub(crate) fn text(s: &str) -> Raw {
    Raw::B(s.as_bytes().to_vec())
}

impl Msg {
    pub(crate) fn get(&self, n: u32) -> Option<&Raw> {
        self.0.iter().find(|f| f.0 == n).map(|f| &f.1)
    }

    pub(crate) fn is(&self, n: u32, s: &str) -> bool {
        self.get(n) == Some(&text(s))
    }

    pub(crate) fn set(&mut self, n: u32, v: Raw) {
        match self.0.iter_mut().find(|f| f.0 == n) {
            Some(f) => f.1 = v,
            None => self.0.push((n, v)),
        }
    }

    /// Edit the first submessage `n` that `pick` chooses.
    pub(crate) fn edit(&mut self, n: u32, pick: impl Fn(&Msg) -> bool, f: impl FnOnce(&mut Msg)) {
        for (k, v) in &mut self.0 {
            if let (true, Raw::B(b)) = (*k == n, &mut *v) {
                let mut m = decode(b);
                if pick(&m) {
                    f(&mut m);
                    *b = encode(&m);
                    return;
                }
            }
        }
        panic!("no field {n} to edit");
    }
}

/// The digits model with its graph edited by `f`.
fn graph_edit(f: impl FnOnce(&mut Msg)) -> Vec<u8> {
    let mut m = decode(DIGITS);
    m.edit(7, |_| true, f);
    encode(&m)
}

/// The digits model with its first node of op `op` edited.
fn node_edit(op: &str, f: impl FnOnce(&mut Msg)) -> Vec<u8> {
    graph_edit(|g| g.edit(1, |n| n.is(4, op), f))
}

/// The digits model with its initializer `name` edited.
fn init_edit(name: &str, f: impl FnOnce(&mut Msg)) -> Vec<u8> {
    graph_edit(|g| g.edit(5, |t| t.is(8, name), f))
}

fn err(bytes: &[u8]) -> ImportError {
    import(bytes).expect_err("refused")
}

#[test]
fn the_digits_model_imports_as_its_layer_table() {
    assert_eq!(
        encode(&decode(DIGITS)),
        DIGITS,
        "the test's writer round-trips the file"
    );
    let m = digits();
    let shape: Vec<_> = layers(&m)
        .iter()
        .map(|l| (l.n, l.k, l.za, l.zw, l.zy, l.relu))
        .collect();
    // quantize_static drops the Relu: the hidden Q's zero point -128 clamps
    assert_eq!(
        shape,
        [(32, 64, -128, 0, -128, false), (10, 32, -128, 0, 3, false)]
    );
    assert_eq!((m.net.input.zero, m.net.output.zero), (-128, 3));
    assert_eq!(m.rom.words.len(), 32 * 64 + 32 + 255 + 10 * 32 + 10 + 255);
    assert_eq!(m.layout.vars.len(), 64 + 32 + 10 + 2);
    assert!(!m.source.contains("<=> m["), "the ROM is never written");
    assert_eq!(m.source.matches("parkz ").count(), 34);
    let lines = m.source.lines().count();
    eprintln!(
        "digits .rc: {} bytes, {lines} lines; ROM {} words",
        m.source.len(),
        m.rom.words.len()
    );
    assert_eq!(m.source.matches("\nprocedure ").count(), 32 + 10 + 2 + 2);
    let t = tie();
    assert_eq!(
        (t.net.stages.len(), t.rom.words.len(), t.layout.vars.len()),
        (1, 16 + 4 + 255, 10)
    );
}

/// Every prefix is refused but those that end at a top-level field
/// boundary after the graph and the opset (the file ends with
/// `metadata_props`, which the importer does not read): those import as
/// the whole file does.
#[test]
fn every_truncation_is_refused_but_at_the_trailing_metadata() {
    let fields: Vec<_> = Reader::new(DIGITS)
        .expect("small")
        .map(|f| f.expect("ok"))
        .collect();
    let numbers: Vec<u32> = fields.iter().map(|f| f.number).collect();
    assert_eq!(
        numbers,
        [1, 2, 3, 7, 8, 14],
        "ir_version, producer, graph, opset, metadata_props"
    );
    let whole = digits();
    let mut taken = 0;
    for len in 0..DIGITS.len() {
        if let Ok(m) = import(&DIGITS[..len]) {
            assert_eq!(
                len, fields[5].at,
                "only the cut before metadata_props imports"
            );
            assert_eq!(m, whole);
            taken += 1;
        }
    }
    assert_eq!(taken, 1);
}

#[test]
fn malformed_wire_bytes_are_refused_by_name() {
    // the graph field's length, one past the bytes left
    let at = Reader::new(DIGITS)
        .expect("small")
        .map(|f| f.expect("ok"))
        .find(|f| f.number == 7)
        .expect("graph")
        .at;
    let mut long = DIGITS[..at + 1].to_vec();
    let left = DIGITS.len() - at - 1;
    varint(left as u64 + 1, &mut long);
    long.extend(&DIGITS[at + 1 + 2..]);
    let wire = |b: &[u8]| match err(b) {
        ImportError::Wire { error, .. } => error,
        e => panic!("{e}"),
    };
    assert!(
        matches!(wire(&long), WireError::Length(..)),
        "graph length past the end"
    );
    assert_eq!(
        wire(&[
            0x08, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x02
        ]),
        WireError::LongVarint(1)
    );
    assert_eq!(wire(&[0x0b]), WireError::WireType(3, 0), "a group");
    assert_eq!(wire(&[0x0e]), WireError::WireType(6, 0), "reserved");
    assert_eq!(wire(&[0x02, 0x00]), WireError::FieldNumber(0, 0));
    assert_eq!(
        wire(&[0x3d, 0, 0, 0, 0]),
        WireError::Mismatch(7, 0),
        "graph as a fixed32"
    );
    assert_eq!(
        wire(&[0x3a, 0x02, 0x0a, 0x05]),
        WireError::Length(5, 1),
        "a node past its graph"
    );
    assert_eq!(
        wire(&vec![0; MAX_BYTES + 1]),
        WireError::TooLarge(MAX_BYTES + 1)
    );
    assert_eq!(err(&[]), ImportError::NoGraph);
}

/// Single-byte flips of the real model (a fixed LCG): decoding, matching
/// and the ROM never panic; each flip is refused or gives a model.
#[test]
fn byte_flips_never_panic() {
    let mut s = 0x2545_f491_4f6c_dd1du64;
    let (mut refused, mut taken) = (0, 0);
    for _ in 0..3000 {
        s = s
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        let mut b = DIGITS.to_vec();
        let i = (s >> 33) as usize % b.len();
        b[i] ^= 1 << ((s >> 29) & 7);
        let r = proto::model(&b)
            .and_then(|m| graph::lower(&m))
            .and_then(|n| emit::rom(&n));
        match r {
            Ok(_) => taken += 1,
            Err(_) => refused += 1,
        }
    }
    assert_eq!(refused + taken, 3000);
    assert!(refused > 0 && taken > 0, "{refused} refused, {taken} taken");
}

#[test]
fn near_misses_of_the_real_model_are_refused_by_name() {
    let e = err(&node_edit("Gemm", |n| n.set(7, text("com.microsoft"))));
    assert!(
        matches!(e, ImportError::Domain { ref domain, .. } if domain == "com.microsoft"),
        "{e}"
    );
    let e = err(&node_edit("Gemm", |n| n.set(4, text("ConvTranspose"))));
    assert!(
        matches!(e, ImportError::Op { ref op, .. } if op == "ConvTranspose"),
        "{e}"
    );
    let entry = encode(&Msg(vec![(1, text("location")), (2, text("w.bin"))]));
    let e = err(&init_edit("fc1.weight_quantized", |t| {
        t.0.push((13, Raw::B(entry)))
    }));
    assert_eq!(
        e,
        ImportError::ExternalData {
            tensor: "fc1.weight_quantized".into()
        }
    );
    let e = err(&init_edit("fc1.weight_quantized", |t| t.set(14, Raw::V(1))));
    assert_eq!(
        e,
        ImportError::ExternalData {
            tensor: "fc1.weight_quantized".into()
        }
    );
    let body = encode(&Msg(vec![
        (1, text("body")),
        (6, Raw::B(Vec::new())),
        (20, Raw::V(5)),
    ]));
    let e = err(&node_edit("Gemm", |n| n.0.push((5, Raw::B(body)))));
    assert!(
        matches!(e, ImportError::Subgraph { ref attribute, .. } if attribute == "body"),
        "{e}"
    );
    let values = encode(&Msg(vec![
        (1, Raw::V(32)),
        (2, Raw::V(1)),
        (8, text("sparse_w")),
    ]));
    let sparse = encode(&Msg(vec![(1, Raw::B(values))]));
    let e = err(&graph_edit(|g| g.0.push((15, Raw::B(sparse)))));
    assert_eq!(
        e,
        ImportError::SparseInitializer {
            name: "sparse_w".into()
        }
    );
    let per_channel = |t: &mut Msg| {
        t.0.retain(|f| f.0 != 1 && f.0 != 4);
        t.0.push((1, Raw::V(32)));
        t.set(9, Raw::B(1.0f32.to_le_bytes().repeat(32)));
    };
    let e = err(&init_edit("fc1.weight_scale", per_channel));
    assert_eq!(
        e,
        ImportError::PerChannel {
            tensor: "fc1.weight_scale".into(),
            len: 32
        }
    );
    let e = err(&init_edit("fc1.weight_quantized", |t| {
        t.0.push((1, Raw::V(1)))
    }));
    assert_eq!(
        e,
        ImportError::Shape {
            tensor: "fc1.weight_quantized".into(),
            dims: vec![32, 64, 1]
        }
    );
    let e = err(&init_edit("x_zero_point", |t| t.set(2, Raw::V(2))));
    assert_eq!(
        e,
        ImportError::Dtype {
            tensor: "x_zero_point".into(),
            dtype: recant_onnx::tensor::UINT8
        }
    );
    let ulp = |t: &mut Msg| {
        let Some(Raw::B(b)) = t.get(9).cloned() else {
            panic!("raw scale")
        };
        let s = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        t.set(
            9,
            Raw::B(f32::from_bits(s.to_bits() + 1).to_le_bytes().to_vec()),
        );
    };
    let e = err(&init_edit("fc1.bias_quantized_scale", ulp));
    assert!(
        matches!(e, ImportError::Graph(ref why) if why.contains("bias")),
        "{e}"
    );
    let alpha = |a: &mut Msg| a.set(2, Raw::F32(2.0f32.to_bits()));
    let e = err(&node_edit("Gemm", |n| {
        n.edit(5, |a| a.is(1, "alpha"), alpha)
    }));
    assert!(
        matches!(e, ImportError::Attribute { ref attribute, .. } if attribute == "alpha"),
        "{e}"
    );
    let mut m = decode(DIGITS);
    m.edit(
        8,
        |o| o.get(1).is_none() || o.is(1, ""),
        |o| o.set(2, Raw::V(12)),
    );
    assert_eq!(err(&encode(&m)), ImportError::Opset(12));
    // the chain probe's Relu before zero point -20: ORT 1.32.0 runs that
    // layer as float FusedGemm (data/chain_probe_qdq_ort.tsv header)
    let mut m = decode(CHAIN);
    let z = vec![-20i8 as u8];
    m.edit(
        7,
        |_| true,
        |g| g.edit(5, |t| t.is(8, "h_z"), |t| t.set(9, Raw::B(z))),
    );
    let e = err(&encode(&m));
    let relu =
        matches!(e, ImportError::Graph(ref why) if why.contains("Relu before zero point -20"));
    assert!(relu, "{e}");
}
