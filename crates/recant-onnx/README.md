# recant-onnx: the ONNX QDQ importer, slices 1 to 3

`recant-onnx` (issue #934, slice 1 of #47; issue #947, slice 2: 1-D and
2-D convolution and max pooling; issue #968, slice 3: average pooling,
residual skip connections and the layout ops) imports a quantized model in the QDQ
format that ONNX Runtime's `quantize_static` writes. It gives native
`.rc` source, a read-only ROM image and the layer table. The crate uses no
third-party code. It depends only on `recant-syntax` and `recant-mir`.

**The contract.** The program computes one sample with exact ONNX QDQ
integer semantics. The int32 accumulation is exact: the importer refuses
a layer whose worst-case accumulator, over every int8 input, can pass i32.
The requantization is ONNX Runtime 1.32.0's. The results equal ORT 1.32.0's
integer kernels wherever those accumulate exactly:

- its S8S8 `QGemm`, and its `QLinearConv` and int8 `MaxPool`
  (`NhwcMaxPool`), checked on every committed row;
- its `QLinearAdd`, `QLinearGlobalAveragePool` and `QLinearAveragePool`
  (slice 3), as ORT runs them with int8 kept (the session config
  `session.qdqisint8allowed = 1`, the default on ARM64), checked on every
  committed row. With its default x86-64 config, ORT's `QDQS8ToU8`
  rewrite moves every int8 activation to uint8 but a value read twice, so
  a residual block mixes the two types and ORT runs it in float
  (`data/digits_resnet1d_qdq_ort.tsv` header);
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
| `conv` | The convolution and MaxPool window: ONNX's explicit pads and output size, the taps (compile-time im2col), the MaxPool golden, and the `Conv`, `QLinearConv` and `MaxPool` attributes |
| `wellformed`, `qparams` | (private) The node, value and shape rules; the reading of each node's params and constants |
| `requant` | The ORT golden and the 255-threshold step tables |
| `emit` | The `.rc` program and its ROM, checked through parse, check, R-MIR lowering, well-formedness and park flags |
| `emit_conv` | (private) A layer output's MACs over its taps, and a MaxPool output's reversible selection |
| `pool` | `AveragePool` and `GlobalAveragePool`: the ORT goldens and the exact ROM tables (slice 3) |
| `residual` | The skip `Add`: the `QLinearAdd` golden, its 65,536-word table and the skip matcher (slice 3) |
| `view` | (private) `Flatten`, `Reshape`, `Squeeze` and `Unsqueeze`: the shape rules of one sample (slice 3) |
| `emit_pool` | (private) A pool output's window sum or table read, and an `Add` output's table read (slice 3) |

## What is read

The `ai.onnx` domain only, at opset 13 or later. The chain is:

- one graph input: a float tensor of rank 2 or more (`[N, C, L]` and
  `[N, C, H, W]` for a convolution). Its first dim, the batch, is 1 or
  symbolic, and its other dims are fixed. Each sample of a
  model of any batch size is computed alone, so a symbolic batch is read as
  one sample. Then a `QuantizeLinear`;
- layers of `DequantizeLinear` -> `Gemm` or `MatMul` (+ `Add`) -> optional
  `Relu` -> `QuantizeLinear`. The weight is a `DequantizeLinear` of an int8
  initializer. The bias is a `DequantizeLinear` of an int32 initializer,
  with scale exactly `f32(s_a * s_w)` and zero point 0. A `Relu` is read
  only before a zero point of -128, where ORT fuses it away;
- or one `QLinearMatMul` per layer;
- convolution layers: `DequantizeLinear` -> `Conv` -> optional `Relu`
  (zero point -128 only) -> `QuantizeLinear`, with the weight and bias
  read as for `Gemm`; or one `QLinearConv`, with or without its bias. The
  input has rank 3 (1-D) or 4 (2-D); the weight is
  `[c_out, c_in, kernel..]`;
- `MaxPool` stages: on the int8 value itself, or as
  `DequantizeLinear -> MaxPool -> QuantizeLinear` with one scale and zero
  point (ORT runs both as int8 `MaxPool`);
- `AveragePool` (1-D and 2-D) and `GlobalAveragePool` stages, as
  `DequantizeLinear -> op -> QuantizeLinear`;
- residual `Add` stages: an earlier int8 value read again through a
  `DequantizeLinear` of its params (shared with the next stage's, or its
  own) and added to the chain's value of the same shape, then a
  `QuantizeLinear`; each input has its own scale and zero point;
- `Flatten` (`axis` in `[-rank, rank]`), `Reshape` (a constant int64
  shape with at most one `-1` and `0` copies, `allowzero` 0 or 1),
  `Squeeze` and `Unsqueeze` (opset 13 constant int64 `axes`) pass
  through, on the int8 value or between a `DequantizeLinear` and a
  `QuantizeLinear` of one scale and zero point. Each one keeps the
  values' order and must keep the batch dim at 1, so it has no stage and
  no store word. Each layer reads a 2-D value of its input count;
- a `DequantizeLinear` that gives the one graph output, a float
  `[batch, n]`.

A window reads `strides` (1 or more), explicit `pads` (0 or more, the
begin pads then the end pads, asymmetric allowed) and `kernel_shape`
(absent or equal to the weight's spatial dims; a MaxPool must give it).
Its output size is ONNX's `(in + p_begin + p_end - k) / stride + 1`.

All activations are int8 and per-tensor, and all weights are int8. Every
requantization scale is finite and positive. Every node must be on the
chain, and every node has its op's input count and exactly one output.
Every value has one reader, but a residual skip, which has the next
stage and the `Add`.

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
- dense weights and reshape targets that are not 2-D (`Shape`), and
  convolution weights whose rank or channels do not fit the input
  (`Graph`);
- `group` other than 1, a dilation other than 1, `auto_pad` other than
  `NOTSET`, a `kernel_shape` that is not the weight's, and on a `MaxPool`
  `ceil_mode` or `storage_order` other than 0 (`Attribute`);
- a window larger than its padded input, a MaxPool pad as large as its
  kernel, more than 2^20 outputs or taps in one stage, and an input of
  rank other than 3 or 4 for a window (`Graph`);
- a requantizing MaxPool, whose output scale or zero point is not its
  input's (`Graph`);
- on an `AveragePool`, `ceil_mode` other than 0, `count_include_pad`
  other than 0 or 1, `storage_order`, and a window of more than 64
  inputs (`Attribute`); a `GlobalAveragePool` with an attribute
  (`Attribute`), or of `2^24` or more pixels or a scale outside MLAS's
  `[2^-32, 256)` (`Graph`); an `AveragePool` window of more than 2 taps
  whose `f32` sum is inexact (`Graph`, below);
- a residual `Add` of two shapes, of a value that is not an earlier
  int8 value, of a value read by a third node, with an attribute, not
  followed by a `QuantizeLinear` (a `Relu` there), or with a
  requantization ratio that is not finite and positive (`Graph`,
  `Attribute`);
- a layout op whose output batch dim is not 1, a `Reshape` with two
  `-1`s, a dim below -1, a zero dim, a `0` past the input's rank or
  another element count, and a `Squeeze` or `Unsqueeze` axis out of
  range, given twice, of a dim other than 1, or past rank 8 (`View`); a
  `Flatten` axis out of range and an `axes` attribute (`Attribute`); a
  shape or axes that is not a 1-D int64 constant (`Shape`);
- Gemm `alpha`/`beta` other than 1 and `transA` (`Attribute`);
- a `Relu` before a zero point other than -128 (`Graph`): ORT 1.32.0 then
  runs the layer in float (`FusedGemm`, `FusedConv`), as the chain probe's
  and the convolution tie probe's headers record;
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

**Slice 3** (each measured against live ORT on every int8 input of
hundreds of scale sets before the records were made):

- `QLinearAdd` (MLAS): `r_a = s_a / s_y`, `r_b = s_b / s_y`, the fixed
  part `f = f32(z_y) - fma(r_a, z_a, f32(r_b * z_b))`, then `fma(a, r_a,
  fma(b, r_b, f))` rounded half to even (`cvtps2dq`: a NaN or a value
  outside i32 gives `i32::MIN`) and saturated: no difference on 557 full
  256 x 256 grids of `(a, b)`. The zero point is inside the rounding.
- `QLinearGlobalAveragePool` (MLAS): the exact sum `K = sum (x - zx)`,
  then `requant::requant(K, sx / (sy * N))`: rounding, then `zy`.
- `QLinearAveragePool` (float): `d_i = sx * f32(x_i - zx)` summed in
  `f32` from 0, divided by the count, divided by `sy`, plus `f32(zy)`,
  rounded half to even: the zero point is inside the rounding, unlike
  ONNX's `QuantizeLinear`. `quantize_static` gives an AveragePool one
  scale and zero point on both sides, so its exact average `K / count`
  is often a half-way case, where the `f32` roundings of the sum can move
  the output by one step, by the order of the window's values. So the
  importer reads an `AveragePool` key `(m taps, count)` exactly or not at
  all: when `M * 255 * m < 2^24` (`M` the odd part of `sx`'s
  significand) every `d_i` and partial sum is exact, and a 255-step table
  over the window sum is exact; else a window of 1 or 2 taps reads a
  table of ORT's chain over its ordered int8 taps (256 or 65,536 words;
  `0 + d_1` is exact and `f32` addition commutes, so the order cannot
  matter); else it is refused. A trained 2-D variant with 2x2 windows
  showed the order effect on a real image (the record's header).

A convolution is a layer whose output `j` reads only its taps: the
window's in-input pixels. ONNX pads a convolution with the input zero
point `za`, so a padded pixel's `(x - za)` is 0 and adds nothing; it has
no MAC, and the folded bias sums only the in-input taps. The worst-case
accumulator is found per output, in i64, over that output's own taps.

## The program

- **Tier 1 (store words):** the input `x*`, one buffer `h<L>_*` for each
  hidden layer, the output `y*`, and the scratch words `acc` and `t`. Each
  int8 value is a two's-complement word.
- **Tier 2 (data memory, the ROM):** for each layer, the weights `w - zw`,
  the biases with the input zero point folded in, and the step table. The
  program reads the ROM only with `t ^= m[a]` (MXOR load, and the same
  statement again to unload). The program never writes the ROM.
- **One output:** `mac<L>_<j>` accumulates into `acc`. Folded taps in
  convolutions, linear/RevNet/attention/transformer projections, and TCNs
  skip zero weights and specialize unit (`±1`) and power-of-two (`±2^k`)
  coefficients to reversible add/subtract (`acc += x`, `acc -= x`) and
  left-shift (`acc += x << k`, `acc -= x << k`) updates with zero ROM reads
  and zero multiplies; other nonzero weights load from ROM with `t ^= m[a]`.
  Legacy `Stage::Layer` layers without a convolution window (`conv: None`)
  and explicit parked weight banks retain their ROM and banked MAC forms. The
  layer requantizes `acc` into the output word
  with an 8-step binary search of the table, with the signed compare
  `!((acc ^ 0x80000000) < (T ^ 0x80000000))`. Then it uncalls `mac<L>_<j>`,
  which sets `acc` to 0 again.
- **Convolution:** the same, with fixed-index taps over each output's window
  (compile-time im2col), specializing `±1` and `±2^k` folded weights without
  ROM reads while keeping the full kernel in the ROM once for non-power-of-two
  taps.
- **MaxPool:** the output word is 0 on entry. For each input `v_i` of the
  window, `if c_i then o += v_i else skip fi c_i`, where `c_i` says `v_i`
  is the first greatest (`v_i >$ v_j` before it, `v_i >=$ v_j` after it).
  `c_i` reads only the inputs, so the exit assertion is the entry
  condition and the stage runs backward as `o -= v_i`. It reads no ROM
  and needs no scratch word.
- **Average pool:** a step-table key sums its window into `acc`
  (`acc += x_i`) and searches the table as a layer does; a table key of 1
  or 2 taps reads its output from the ROM by its taps (`o ^= m[base +
  32896 + a * 256 + b]`), its own inverse.
- **Residual `Add`:** each output reads its 65,536-word table by both
  inputs, `o ^= m[base + 32896 + a * 256 + b]`. The skip's buffer is read
  by two stages; it stays until the stage that wrote it is uncalled,
  after the `Add`. The layout ops have no stage and no word: the next
  stage reads the same words under the new shape.
- **Bennett:** `infer` calls each stage, then uncalls each stage but the
  last in reverse order. It then parks each hidden buffer and scratch word
  NullZero (`parkz`). `main` calls `infer` and wakes these words, because
  `main` must end with every word live.

## The records

`data/` holds eight models and nine ORT 1.32.0 records. Each record is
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
- `digits_cnn2d_qdq.onnx` (4,368 bytes): `Conv2d(1 -> 4, kernel 3,
  pads 1) -> ReLU -> MaxPool2d(2, 2) -> Flatten -> Linear(64 -> 10)` on
  the same `load_digits` split, NCHW `[1, 1, 8, 8]`, quantized as the MLP
  (`reduce_range=True`). Test accuracy is 96.67% for float32 and 96.39%
  for ORT int8. ORT runs `QLinearConv`, `NhwcMaxPool` and `QGemm`. The
  record has the first 100 test images with the input, convolution,
  MaxPool and output int8 tensors and the logits.
- `digits_cnn1d_qdq.onnx` (4,358 bytes): each image's 64 pixels as one
  NCL scanline `[1, 1, 64]`, `Conv1d(1 -> 4, kernel 5, stride 2,
  pads [1, 2]) -> ReLU -> MaxPool1d(2, 2) -> Flatten -> Linear(64 -> 10)`.
  The asymmetric pads were an exported float zero `Pad`, moved into the
  `Conv` before quantization. Test accuracy is 95.00% for float32 and
  95.28% for ORT int8, with the same kernels and record columns.
- Each CNN int8 tensor is read from a copy of the model cut after it. ORT
  fuses each cut into the same integer kernels; extra graph outputs on the
  whole model stop the fusion, and ORT then runs float `Conv`.
- `conv_tie_probe.onnx` (1,335 bytes): a graph built with `onnx.helper`
  of a QDQ `Conv` + `Relu`, a QDQ `MaxPool` (asymmetric pads), a
  `QLinearConv` with a bias (stride `[2, 1]`, pads `[1, 0, 2, 1]`), an
  int8 `MaxPool` and a `QLinearConv` with no bias and weight zero point 2,
  each requantization scale 0.5, on 40 random inputs. ORT's
  `QLinearConv` rounds all 986 exact half-way cases half to even; TFLite
  rounds 215 of them differently.
- `digits_resnet1d_qdq.onnx` (6,179 bytes, slice 3): `h = relu(Conv1d(1
  -> 2, kernel 3, pads 1)(x)); h = relu(Conv1d(2 -> 2, kernel 3, pads
  1)(h) + h)` (the skip) `-> AvgPool1d(2, 2) -> Flatten -> Linear(64 ->
  10)` on the `load_digits` scanlines, quantized as the CNNs. Test
  accuracy is 95.83% for float32 and for ORT int8. ORT runs `QLinearConv`,
  `QLinearAdd`, `QLinearAveragePool` and `QGemm`; the pool keeps one scale
  and zero point, so its average of two is a half-way case at each odd
  sum. The record has the first 100 test images with the input, both
  convolutions, the `Add`, the pool and the output int8 tensors and the
  logits.
- `pool_view_probe.onnx` (2,689 bytes, slice 3): a graph built with
  `onnx.helper` of a QDQ `Conv` 1-D, `AveragePool` 1-D (`count_include_pad
  = 0`, pads `[2, 1]`) and 2-D (`count_include_pad = 1`, odd output zero
  point), int8 `Reshape`s with `0` and `-1`, a residual `Add` of distinct
  scales around a 2-D `Conv`, `GlobalAveragePool` 2-D and 1-D, an int8
  `Unsqueeze`, QDQ `Squeeze` and `Flatten(axis -1)`, and a `Gemm`, on 48
  inputs. Its scales make half-way cases frequent: ORT's pools and `Add`
  round all 535 in the record as the goldens do.
- `tie_edges_ort.tsv`: three edits of the tie model. An output scale of
  1e-30 (requantization scale 5e29) and of 1e30 (5e-31) match the golden
  in both ORT kernels. With full-range int8 weights of 127, ORT's S8S8
  kernel gives the exact 66, but its AVX2 U8S8 kernel saturates on 2 of 3
  rows.

## Baby Jev stream classification

`tcn_parked::lower_tcn_parked` loads shifted coefficients from ROM into
32-bit registers. Each multiply wakes its register, reads it and parks it
again. The inverse loader clears the bank before `main` returns, as the
R-MIR boundary requires live variables. The default `SharedValues` mode
shares identical coefficients across layers and classifiers. `PerWeight`
allocates one register per referenced weight address. Both modes count
the bank toward the 2,048-word store limit.

A `tcn_watcher::WatcherSpec` attaches one action to each class of each
uniquely named classifier. The first proposed action in `priority` wins.
Every enabled action needs a handler, and every classifier must be able
to propose the lowest priority action. This allows each action to win
for some combination of class IDs. The classifiers share a frame shape
and window length, with separate padding for their input zero points.

`WatcherState::step` and `step_batch` return only `WatcherAction` values.
The combined program retains the class IDs through the dispatch exit
assertions and reverses all intermediate computations. The runner checks
the winning action against integer inference, verifies the remaining
store and runs backward before committing the candidate windows. An
error anywhere in a batch leaves the whole batch uncommitted.

`tcn_roofline::TcnRoofline::for_tcn` and `for_watcher` report the
original int8 coefficients and int32 biases separately from the ROM
and parked registers. Park duty counts parked word-steps over the full
initial padded run. The static target costs use the R-MIR models' full
slot hold bounds in `[I] UNCALIBRATED` analytical units. The Landauer
horizon assumes the host discards one evicted frame and one dense enum
per step. Copies of the same event and reversible intermediate votes
add no independent bits. The comparison baseline additionally assumes
an overwrite of every original parameter.

## Parked Transformer projections

Pass a matched `RevTransformer`, a `TransformerParkPolicy` and a signed
token-major sample to `transformer_parked::lower_transformer_parked`.
Use `lower_multi_head_parked` with a `MultiHeadAttention` for standalone
attention. The stack updates both streams in place. Standalone attention
preserves its input and writes a separate output.

`SharedBank` sizes the bank to the largest nonzero projection and loads
and clears it around each projection, including recomputation. `PerLayer`
loads disjoint slots for all layers at entry. Both omit coefficients equal
to the weight zero point. Each multiply wakes just its coefficient and
immediately parks it again. Slots follow `layout.scratch` and count toward
the 4,096-word store limit. Hidden and scalar words pass `parkz` checks,
and the inverse loader leaves every slot live and zero.

The returned `report` includes the whole-module charge audit result and
verification for the supplied sample. Forward execution must match the
integer evaluator and preserve every other cell and the ROM. Backward
execution must restore all words and flags. Duty counts parked weight
words at entry to each forward interpreter step, including block ends,
setup and teardown. An empty bank has zero duty. Peak awake weights
exclude the all-live boundary loader. Logical parameters include the
matched model's int8 matrices, int32 biases and floating-point
normalization gains and offsets, including implicit zeros.

Use `report.to_json()` or `report.to_markdown()` for one model and
`transformer_roofline::comparison_json` or `comparison_markdown` for a
slice of reports. The three targets use the compiler's full static slot
bounds in `[I] UNCALIBRATED analytical model` units. The duty measurement
does not discount those bounds.

## Edition 2028 spatial inference

Use `spatial_map::SpatialAiPlan::for_tcn`, `for_watcher` or
`for_transformer` with a `Mapping`. The default assigns convolution and
QKV accumulators to optical meshes. Requantization, residual updates,
softmax, the feed-forward block, priority arbitration and bank control
stay electrical. The electrical variants share the adiabatic MIR model,
including the proxy for `rtwo`.

`program()` exposes the Law L13 communication trace. Each FIFO holds one
burst of packed byte values or 32-bit words. Separate ports carry residual
copies. A bank schedule takes one control word per destination. Only the
output region commits, once per word of the class ID or token tensor.
The `.rc` skeleton from `source()` describes the transfers. The arithmetic
runs separately in the existing parked R-MIR classifier or transformer.

`roofline()` compares four uniform fabrics and recommends the minimum
energy per inference. **[I] UNCALIBRATED** projections assume one fJ per
MIR cost unit. They count each executed step on the padded classifier
window or supplied transformer sample. Each linear tap runs four times
including uncomputation. A parked weight word-step costs one eighth of
an awake one. Retention covers the compute trace, excluding link stalls.

Mixed-domain channels pay 100 fJ per bit for one conversion per word on
every fabric. Two electrical endpoints on WDM or two optical endpoints
on electrical links pay two adapters per word, separately from the
mixed-domain count. SerDes transceivers are in the transfer price.
Throughput serializes computation and channel bursts with one flight
per burst and an issue interval bounded by both clocks and serialization.

Run the following command with an output directory to write JSON and
Markdown comparisons for six cases and both default topology skeletons.

```sh
cargo run -p recant-onnx --example spatial_ai_roofline -- output
```

### Executable spatial source

`spatial_emit::emit_tcn` and `spatial_emit::emit_transformer` use the
same partition to generate standalone Edition 2028 programs. Each embeds
its model parameters and executes the arithmetic in the regions.
`Config` selects the mapping, FIFO depth in words and terminal commit.
Tensors travel in bursts of at most that depth, one value per word.
Depth must be positive, with at most 1,048,576 FIFO slots in total.

`Program::source()` returns the checked source. Initialize the store to
zero and place sign-extended bytes in `Program::input()` in NCL order for
the TCN or token-major order for the transformer. The TCN retains its
input and returns the winning class. The transformer moves both streams
through the coupling blocks and clears each branch's temporary values.
Its inverse reconstructs the original input from the final streams.

`Program::verify` runs the lowered R-MIR in both directions with a limit
of 50 million steps each. It compares the full store and output against
the quantized reference and checks exact restoration. With `commit`
enabled, it checks the output stream and receipts and requires reversal
to stop at `SHorizon`.

Generate the source files and JSON and Markdown evidence for both models,
all four fabrics, depths 1, 2 and 4, and both output policies with

```sh
cargo run -p recant-onnx --example spatial_emit_report -- output
```

**[I] UNCALIBRATED** link energy and serial throughput use observed word
counts and the R-MIR link profiles. The rate excludes compute and overlap.
FIFO SRAM counts payload slots only.

## Tests

`cargo test -p recant-onnx`:

- **Tier 1:** the golden against each ORT row, bit for bit (the 2-D
  CNN's rows in Tier 2: its program's toolchain check alone takes 3 s). The step
  tables against the golden on all 765,425 reachable accumulators of the
  three models. The tie probe against TFLite. The R-MIR forward and
  backward runs of one digit, every tie row and every chain row. The park
  summary of `infer` and a run of `infer` alone that ends parked NullZero. Truncation at each length, bad
  lengths and tags, and 3,000 byte flips. Near misses of the real model.
  The extreme scales and full-range weights against `tie_edges_ort.tsv`,
  and `requant` against an independent i64 reading at the extremes. Each
  refusal above, made by one edit of a committed model, including a graph
  of 600,000 empty nodes.
- **Convolution (`tests/onnx/conv.rs`):** the golden on every CNN and
  probe row; an independent padded-input convolution that equals ORT with
  the pad value `za`, while the pad value 0 or a misread stride changes
  the logits of 90 to 100 of 100 CNN rows; the probe's ties against ORT
  and TFLite; the step tables on all 842,877 reachable accumulators of
  the three models; one-edit refusals; the first 1-D CNN row and every
  probe row on R-MIR, forward and backward (Tier 1); and in Tier 2 every
  1-D CNN row and every fourth 2-D CNN row (25) on R-MIR. A 2-D row is
  about 50,000 interpreter steps each way, a 1-D row about 23,250, a
  probe row about 9,300. All 100 2-D rows would pass the Tier 2
  interpreter limit; the golden checks every row.
- **Slice 3 (`tests/onnx/residual.rs`):** the golden and the program's
  ROM tables on every row of the residual CNN and the probe; the
  half-way cases (the pools' and the `Add`'s zero point inside the
  rounding, the global pool's outside it); every probe row on R-MIR and
  every twentieth residual CNN row (5 images, about 41,000 steps each
  way), forward and backward, with the skip buffer parked NullZero at the
  end; one-edit refusals of each layout, pool and `Add` rule, including a
  3-tap pool of the real model and a non-UTF-8 `Add` name.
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
  quantization; convolutions of `group` 1 and dilation 1, and 1-D and
  2-D windows only.
- An `AveragePool` of more than 2 taps a window is read only when its
  `f32` sum is exact (a power-of-2-like input scale); a typical
  `quantize_static` 2x2 average pool is refused.
- The residual CNN's 100 rows all pass on R-MIR (about 25 s); Tier 1
  runs 5 of them, as a Tier 2 test needs a budget in
  `recant-meter-budgets`.
