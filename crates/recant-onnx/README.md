# recant-onnx: the ONNX QDQ importer, slice 1

`recant-onnx` (issue #934, slice 1 of #47) imports a quantized model in the
QDQ format that ONNX Runtime's `quantize_static` writes. It gives native
`.rc` source, a read-only ROM image and the layer table. The crate uses no
third-party code. It depends only on `recant-syntax` and `recant-mir`.

**The contract.** The program computes one sample with exact ONNX QDQ
integer semantics. The int32 accumulation is exact: the importer refuses
a layer whose worst-case accumulator, over every int8 input, can pass i32.
The requantization is ONNX Runtime 1.32.0's. The results equal ORT 1.32.0's
integer kernels wherever those accumulate exactly:

- its S8S8 `QGemm`;
- its VNNI and ARM paths;
- on x86-64 AVX2 or AVX-512 with no VNNI, its U8S8 `QGemm` when every
  weight lies in [-64, 64] (`quantize_static(reduce_range=True)`).

With larger weights, that kernel's `vpmaddubsw` int16 pair sums can
saturate, and ORT then differs from exact arithmetic. The importer follows
the exact arithmetic. `data/tie_edges_ort.tsv` records both kernels.

```text
recant_onnx::import(&bytes) -> Result<Imported { source, rom, layout, net }, ImportError>
```

| Module | Role |
|---|---|
| `wire` | A bounded protobuf wire reader: wire types 0, 1, 2 and 5, every length checked, at most 64 MiB, no recursion, no panic |
| `proto` | The ONNX `ModelProto`, `GraphProto`, `ValueInfoProto` (with its tensor type and shape), `NodeProto` and `AttributeProto` (field numbers of `onnx.proto`, onnx 1.23.2), with caps on every repeated field |
| `tensor` | The `TensorProto`: data read only from the field its type uses, at most 2^20 elements |
| `graph` | The QDQ chain matcher: a refusal that names the node and the reason for anything else |
| `wellformed`, `qparams` | (private) The node, value and shape rules; the reading of each node's params and constants |
| `requant` | The ORT golden and the 255-threshold step tables |
| `emit` | The `.rc` program and its ROM, checked through parse, check, R-MIR lowering, well-formedness and park flags |

## What is read

The `ai.onnx` domain only, at opset 13 or later. The chain is:

- one graph input: a float tensor of rank 2 or more. Its first dim, the
  batch, is 1 or symbolic, and its other dims are fixed. Each sample of a
  model of any batch size is computed alone, so a symbolic batch is read as
  one sample. Then a `QuantizeLinear`;
- layers of `DequantizeLinear` -> `Gemm` or `MatMul` (+ `Add`) -> optional
  `Relu` -> `QuantizeLinear`. The weight is a `DequantizeLinear` of an int8
  initializer. The bias is a `DequantizeLinear` of an int32 initializer,
  with scale exactly `f32(s_a * s_w)` and zero point 0. A `Relu` is read
  only before a zero point of -128, where ORT fuses it away;
- or one `QLinearMatMul` per layer;
- `Flatten` (axis 1) and `Reshape` to `[1, w]`, `[1, -1]` or `[-1, w]`
  pass through. Each layer reads a 2-D value of its input count;
- a `DequantizeLinear` that gives the one graph output, a float
  `[batch, n]`.

All activations are int8 and per-tensor, and all weights are int8. Every
requantization scale is finite and positive. Every node must be on the
chain, and every node has its op's input count and exactly one output.

These are refused by name (`ImportError`):

- malformed wire bytes (`Wire`) and a missing graph;
- more than 10,000 nodes or initializers, 1,024 graph inputs or outputs,
  16 node inputs or outputs, 32 attributes, 64 opsets, 8 dims, or 2^20
  tensor elements (`TooMany`, `Wire`). Each cap is checked before the value
  is stored, so memory stays a small multiple of the input;
- a second graph, and two initializers, attributes of one node, opset
  domains or values of one name (`Duplicate`);
- model functions, training info, node overloads and device
  configurations (`Unsupported`);
- a node with another input count than its op allows, or other than one
  output (`Arity`);
- a graph input or output that is not one sample, for example a fixed
  batch of 2 (`IoShape`);
- tensor data in a field its type does not use, a value outside its type's
  range, or data in two fields (`Tensor`);
- a name, op or domain that is not UTF-8 (`Utf8`): a lossy reading would
  give two different names the same text;
- `external_data` or `data_location = EXTERNAL` (`ExternalData`);
- graph-valued attributes `g` and `graphs` (`Subgraph`);
- sparse initializers and sparse attributes (`SparseInitializer`);
- other domains (`Domain`) and other ops (`Op`);
- other data types (`Dtype`), for example uint8 activations;
- per-channel scales and zero points (`PerChannel`);
- weights and reshape targets that are not 2-D (`Shape`);
- Gemm `alpha`/`beta` other than 1 and `transA` (`Attribute`);
- a `Relu` before a zero point other than -128 (`Graph`): ORT 1.32.0 then
  runs the layer in float (`FusedGemm`), as the chain probe's header
  records;
- a requantization scale that is not finite and positive (`Graph`);
- accumulators or folded biases that can pass i32 (`Range`);
- a ROM larger than 2^20 words (`RomSize`).

## The arithmetic

ORT runs the chain as `QGemm` or `QLinearMatMul`. These kernels do an exact
int32 accumulation `bias + sum (x - za) * (w - zw)`. Then MLAS requantizes:
`f32(acc) * s` with `s = (s_a * s_w) / s_y` in `f32`, rounded half to even,
plus `zy`, clamped to int8. `requant::requant` is that golden. As MLAS
does, it clamps the product in `f32` before rounding, so every accumulator
and every scale gives an int8 value with no overflow.
`requant::quantize` is the host-side `QuantizeLinear` (divide, round half to
even) and `requant::dequantize` is `DequantizeLinear`.

The golden is monotone in `acc`. Thus each of the 255 output steps has a
least accumulator that reaches it. `requant::thresholds` finds these by
binary search over the golden itself, and `-128 + #{T_k <= acc}` equals the
golden on the layer's whole reachable accumulator range. This is true for
each scale, the clamp, a `Relu`, and each exact half-way case. TFLite's
fixed-point double rounding (`recant_workloads::quant`) gives a different
result at these half-way cases.

## The program

- **Tier 1 (store words):** the input `x*`, one buffer `h<L>_*` for each
  hidden layer, the output `y*`, and the scratch words `acc` and `t`. Each
  int8 value is a two's-complement word.
- **Tier 2 (data memory, the ROM):** for each layer, the weights `w - zw`,
  the biases with the input zero point folded in, and the step table. The
  program reads the ROM only with `t ^= m[a]` (MXOR load, and the same
  statement again to unload). The program never writes the ROM.
- **One output:** `mac<L>_<j>` accumulates into `acc`. The layer requantizes
  `acc` into the output word with an 8-step binary search of the table,
  with the signed compare `!((acc ^ 0x80000000) < (T ^ 0x80000000))`. Then
  it uncalls `mac<L>_<j>`, which sets `acc` to 0 again.
- **Bennett:** `infer` calls each layer, then uncalls each layer but the
  last in reverse order. It then parks each hidden buffer and scratch word
  NullZero (`parkz`). `main` calls `infer` and wakes these words, because
  `main` must end with every word live.

## The records

`data/` holds three models and four ORT 1.32.0 records. Each record is
tool output with a provenance header: tool versions, dataset, SHA-256 of the
model, and the `optimized_model_filepath` node lists, which show that
integer `QGemm` ran. These records are not generated files (PLAYBOOK §4).
No Python runs in a test or in CI.

- `digits_mlp_qdq.onnx` (4,997 bytes): a 64 -> 32 -> ReLU -> 10 MLP,
  trained in PyTorch on scikit-learn's `load_digits` (1,797 real 8x8 UCI
  digits; 1,437 train and 360 test images), with `quantize_static` QDQ, per
  tensor, int8, MinMax calibration on the training images, and
  `reduce_range=True`. Test accuracy is 96.67% for float32 and 96.94% for
  ORT int8. The record has the first 100 test images, plus one row where
  every input is an exact `QuantizeLinear` half-way case. For each row it
  holds the float input, the int8 input, the hidden and output tensors, and
  the float logits.
- Why `reduce_range`: this AVX2 host (no VNNI) runs the deployed model as
  U8S8 `QGemm`. Its `vpmaddubsw` int16 pair sums saturated, and changed 870
  of 3,600 test logits when the weights used the full int8 range. With 7-bit
  weights each pair sum fits in int16. Then the deployed kernel and the
  exact integer GEMM agree.
- `tie_probe_qdq.onnx` (655 bytes): a QDQ `Gemm` built with `onnx.helper`,
  with requantization scale 0.5, so each odd accumulator is an exact
  half-way case. ORT rounds all 16 such cases in the record half to even.
  TFLite rounds 8 of them differently.
- `chain_probe_qdq.onnx` (888 bytes): a QDQ graph built with `onnx.helper`
  that covers the other forms: an int8 `Reshape`, a `DQ -> Flatten -> Q`
  pair, `MatMul` + `Add` + `Relu` (fused by ORT into `QGemm`) and a
  `QLinearMatMul`, on 40 random inputs.
- `tie_edges_ort.tsv`: three edits of the tie model. An output scale of
  1e-30 (requantization scale 5e29) and of 1e30 (5e-31) match the golden
  in both ORT kernels. With full-range int8 weights of 127, ORT's S8S8
  kernel gives the exact 66, but its AVX2 U8S8 kernel saturates on 2 of 3
  rows.

## Tests

`cargo test -p recant-onnx`:

- **Tier 1:** the golden against each ORT row, bit for bit. The step
  tables against the golden on all 765,425 reachable accumulators of the
  three models. The tie probe against TFLite. The R-MIR forward and
  backward runs of one digit, every tie row and every chain row. The park
  summary of `infer` and a run of `infer` alone that ends parked NullZero. Truncation at each length, bad
  lengths and tags, and 3,000 byte flips. Near misses of the real model.
  The extreme scales and full-range weights against `tie_edges_ort.tsv`,
  and `requant` against an independent i64 reading at the extremes. Each
  refusal above, made by one edit of a committed model, including a graph
  of 600,000 empty nodes.
- **Tier 2:** each digits row on R-MIR, forward and backward. One row is
  28,795 to 28,900 interpreter steps, and the backward run takes the same
  number of steps and restores the start store. `// run:` lines through
  `recant_syntax::runs` on R-MIR and on PISA-T. A digits row is about
  157,100 emulator steps each way, and a tie row is about 2,780.
- **Opt-in (`needs Bend 2`):** the tie program's run lines on `core.bend`.

**Known limits:**

- The PISA-T backend parks only register-resident variables (at most 21).
  The digits program parks 34 words, so PISA-T runs it with those `parkz`
  and `wakez` statements removed. These statements only flag words that are
  0. The tie program runs on PISA-T as emitted.
- Bend's bracket-depth limit keeps the digits program off `core.bend`.
- The importer reads only one sample, int8 values and per-tensor
  quantization.
