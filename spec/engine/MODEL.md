<!-- GENERATED from crates/recant-engine by recant-engine-report; do not edit -->
# Engine array model: generated numbers

The numbers of `spec/engine/README.md` that `crates/recant-engine` computes or holds. `scripts/generate/all.sh` writes this file; `--check` fails if it is stale.

## Array

4 × 4 PEs (16), 16 edge ports, 32 registers per PE (`Topology::DEFAULT`, `op::NREGS`).

## Timing and cells (ESTIMATES except where marked)

A cycle is 8 ticks (measured cells, #88). One mesh hop adds 1 tick and an edge port 2 ticks after a move's own tick (estimates).

| Class | Operations | Latency (ticks) | Cycles before a dependent issue | Buffers | Gates | Fredkin cells | Clock load (fF) |
|---|---|---|---|---|---|---|---|
| Nop | NOP | 0 | 1 | 0 | 0 | 0 | 0.0 |
| Xor | XOR, SLLX, SRLX | 1 | 1 | 0 | 32 | 0 | 42.9 |
| Logic | ANDX, ORX | 2 | 1 | 0 | 64 | 0 | 85.7 |
| Wire | ROTL, ROTR, SWAP | 1 | 1 | 32 | 0 | 0 | 30.1 |
| Cswap | CSWAP | 1 | 1 | 0 | 0 | 32 | 174.6 |
| Adder | ADD, SUB, NEG, SLTUX | 7 | 1 | 0 | 416 | 0 | 557.3 |
| Mul | MAC, MSUB | 24 | 3 | 0 | 3584 | 0 | 4801.0 |
| MulHigh | MULHX | 24 | 3 | 0 | 6592 | 0 | 8830.3 |
| Move | SEND, RECV, UNSEND, UNRECV | 1 | 1 | 32 | 0 | 0 | 30.1 |

Measured cells (#88: LVT, 0.7 V, 1000 ps ramps, buffer load; report on #15, PR #121) and the clock load derived from them (C = 2·D/V², estimate):

| Cell | D, delivered by the clocks (aJ/op) | E, dissipated (aJ/op) | Clock load (fF) |
|---|---|---|---|
| buffer | 230.69 | 6.76 | 0.942 |
| and | 328.19 | 11.03 | 1.340 |
| latch | 543.79 | 18.02 | 2.220 |
| cswap | 1336.42 | 68.69 | 5.455 |

At that ramp a cycle lasts 10.0 ns (100 MHz).

## Kernels

Every result below equals the golden function of `recant-workloads` on the same input (the report refuses to render otherwise; the tests check more inputs). Utilisation = non-NOP PE-cycles over all PE-cycles, of the whole array and of the PEs the mapping uses.

| Kernel | Instance | PEs used | Cycles | Ticks | Utilisation (array) | Utilisation (used PEs) | Port words in / out | Link words |
|---|---|---|---|---|---|---|---|---|
| CRC-32 | 12 streams × 64 bytes | 12 | 4290 | 34320 | 75.0% | 100.0% | 768 / 780 | 0 |
| ChaCha20 quarter round | RFC 8439 §2.1.1 vector, 1 PE | 1 | 20 | 160 | 6.2% | 100.0% | 4 / 4 | 0 |
| ChaCha20 block | 4 blocks (RFC 8439 §2.3.2 key and nonce, counters 1–4) | 16 | 440 | 3520 | 95.5% | 95.5% | 64 / 64 | 1312 |
| Q15 FIR | 15-tap low-pass, 64 samples of noise | 16 | 2162 | 17296 | 29.9% | 29.9% | 94 / 282 | 2820 |
| Q15 FFT | 64 points, Baseline A's input | 16 | 2953 | 23624 | 47.8% | 47.8% | 512 / 1280 | 960 |
| INT8 GEMM tile | 4 × 16 · (4 × 16)ᵀ, per-channel requantization, ReLU | 16 | 250 | 2000 | 79.4% | 79.4% | 176 / 192 | 576 |

### Op mix (share of executed operations by class)

| Kernel | XOR, SLLX, SRLX | ANDX, ORX | ROTL, ROTR, SWAP | CSWAP | ADD, SUB, NEG, SLTUX | MAC, MSUB | MULHX | SEND, RECV, UNSEND, UNRECV |
|---|---|---|---|---|---|---|---|---|
| CRC-32 | 47.8% (24588) | – | 25.4% (13056) | 23.9% (12288) | – | – | – | 3.0% (1548) |
| ChaCha20 quarter round | 20.0% (4) | – | 20.0% (4) | – | 20.0% (4) | – | – | 40.0% (8) |
| ChaCha20 block | 20.0% (1344) | – | 19.0% (1280) | – | 20.0% (1344) | – | – | 41.0% (2752) |
| Q15 FIR | 4.5% (470) | – | 13.6% (1410) | 3.6% (376) | 6.4% (658) | 13.6% (1410) | – | 58.2% (6016) |
| Q15 FFT | 23.8% (5376) | – | 2.0% (448) | 13.6% (3072) | 37.4% (8448) | 6.8% (1536) | – | 16.4% (3712) |
| INT8 GEMM tile | 13.6% (432) | 3.0% (96) | – | 3.0% (96) | 18.6% (592) | 12.1% (384) | 1.0% (32) | 48.6% (1544) |

## Tank and ballast (ESTIMATES: recant-sim's tank model on the estimated loads)

Lock window: Q = 100, I_inj/I_osc = 0.2 (#2 §4.1 example). Shared: one tank for the array, sized to the peak load. Per PE: each PE its own tank sized to its own peak. A ballast switched to the nearest step stays locked with steps up to twice the lock window; the last column applies that test with steps of one XOR's load.

| Kernel | Shared tank (pF) | Mean load (pF) | Mean ballast (pF) | Load / tank | Per-PE tanks, total (pF) | Register refresh share of the load | Most multiplies in one cycle | Lock window ± (fF) | XOR-sized steps lock |
|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | 6.36 | 5.11 | 1.25 | 80.4% | 6.36 | 83.4% | 0 | 12.7 | no |
| ChaCha20 quarter round | 0.84 | 0.42 | 0.42 | 50.2% | 0.84 | 67.3% | 0 | 1.7 | no |
| ChaCha20 block | 18.29 | 11.48 | 6.81 | 62.8% | 18.29 | 81.6% | 0 | 36.6 | yes |
| Q15 FIR | 9.25 | 7.30 | 1.95 | 78.9% | 76.41 | 52.5% | 1 | 18.5 | yes |
| Q15 FFT | 74.27 | 29.55 | 44.72 | 39.8% | 83.00 | 85.1% | 10 | 148.5 | yes |
| INT8 GEMM tile | 99.54 | 32.91 | 66.63 | 33.1% | 164.01 | 69.1% | 16 | 199.1 | yes |

## Energy split per run (ESTIMATES: estimated cell counts × measured per-cell E, ideal clock supply)

| Kernel | Datapath (pJ) | Register refresh (pJ) | Boundary crossings (pJ) | Boundary share |
|---|---|---|---|---|
| CRC-32 | 38.850 | 148.427 | 7.519 | 4% |
| ChaCha20 quarter round | 0.022 | 0.046 | 0.039 | 36% |
| ChaCha20 block | 7.513 | 33.491 | 0.622 | 1% |
| Q15 FIR | 61.703 | 67.322 | 1.806 | 1% |
| Q15 FFT | 109.297 | 602.798 | 8.623 | 1% |
| INT8 GEMM tile | 20.987 | 46.131 | 1.786 | 3% |

A boundary word costs (a lower bound: no FIFO storage, clocking or control) 4.97 fJ inward and 4.75 fJ outward (estimate: 4 CMOS inverter operations per bit, #88's CMOS FO1 α = ¼ baseline, plus a driver buffer inward).

## Parked configuration storage (ESTIMATES: recant-sim's park model, ASAP7 preset)

Node 1.00 fF, switch overlap 0.15 fF (pre-SPICE estimates of #2 §4.2), leakage 0.743 nA (the LVT INVx1's off current, Liberty), 0.7 V.

| Quantity | Value |
|---|---|
| Feedthrough drop without cancellation | 91.3 mV (13% of Vdd) |
| Time to a 10% droop from leakage | 94.2 ns (9.4 cycles at the measured ramp) |
| Droop after that time (check) | 70.0 mV |

## Controller memory map

Offsets from the engine's base address on the controller's bus (`crates/recant-engine/src/controller.rs`).

| Register | Offset | Access | Meaning |
|---|---|---|---|
| `ID` | 0x000 | R | identification word |
| `CTRL` | 0x004 | W | START, BACKWARD, IRQ_ENABLE, IRQ_CLEAR, IRQ_DISABLE |
| `STATUS` | 0x008 | R | DONE, FAULT, IRQ_PENDING, CONFIGURED |
| `RUN_CYCLES` | 0x00C | RW | cycles one START runs |
| `CYCLE_LO` | 0x010 | R | cycle count, low word |
| `CYCLE_HI` | 0x014 | R | cycle count, high word |
| `FAULT` | 0x018 | R | fault code and PE |
| `CONFIG_DATA` | 0x01C | W | append one image word |
| `CONFIG_CTRL` | 0x020 | W | BEGIN, COMMIT |
| `PORT_IN[p]` | 0x100 | W | push to port p (stride 8) |
| `PORT_OUT[p]` | 0x104 | R | pop from port p (stride 8; 0 if empty) |
| `PORT_COUNT[p]` | 0x200 | R | port p output words (stride 4) |
