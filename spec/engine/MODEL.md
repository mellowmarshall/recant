<!-- GENERATED from crates/recant-engine by recant-engine-report; do not edit -->
# Engine array model: generated numbers

The numbers of `spec/engine/README.md` that `crates/recant-engine` computes or holds. `scripts/generate/all.sh` writes this file; `--check` fails if it is stale.

## Array

4 × 4 PEs (16), 16 edge ports, 32 registers per PE (`Topology::DEFAULT`, `op::NREGS`).

## Timing and stages

A cycle is 8 ticks (the 8-phase 2LAL clock of the #20 decks); one level is one tick, and a class's latency is the level count of its unit (`assume unit-levels`). One mesh hop adds 1 tick and an edge port 2 ticks after a move's own tick [I]. SE: 2LAL logic stages per operation and per clocked unit [I] (`stages.rs`, `assume pe-units`), priced at the measured #20 stage [SIM on I]; an adder pass is the measured pass, 504 SE.

| Class | Operations | Latency (ticks) | Source | Cycles before a dependent issue | SE per issued operation | SE of the PE's clocked unit |
|---|---|---|---|---|---|---|
| Nop | NOP | 0 | – | 1 | 0 | – |
| Xor | XOR, SLLX, SRLX | 1 | [SIM on I] | 1 | 32 | 32 |
| Logic | ANDX, ORX | 2 | [SIM on I] | 1 | 64 | 64 |
| Wire | ROTL, ROTR, SWAP | 1 | [SIM on I] | 1 | 32 | 32 |
| Cswap | CSWAP | 1 | [SIM on I] | 1 | 32 | 32 |
| Adder | ADD, SUB, NEG, SLTUX | 7 | [SIM on I] | 1 | 504 | 504 |
| Mul | MAC, MSUB | 24 | [I] | 3 | 3672 | in MULHX's |
| MulHigh | MULHX | 25 | [I] | 4 | 6680 | 6680 |
| Move | SEND, RECV, UNSEND, UNRECV | 1 | [I] | 1 | 64 into a link, 64 across a port, 0 from a link | 64 |

## Kernels

Every result below equals the golden function of `recant-workloads` on the same input (the report refuses to render otherwise; the tests check more inputs). Utilisation = non-NOP PE-cycles over all PE-cycles, of the whole array and of the PEs the mapping uses.

| Kernel | Instance | PEs used | Cycles | Ticks | Utilisation (array) | Utilisation (used PEs) | Port words in / out | Link words | Link latch word-cycles | Configuration words |
|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Baseline A's 9 and 43 bytes, 2 streams | 2 | 2884 | 23072 | 7.6% | 60.5% | 52 / 54 | 0 | 0 | 4364 |
| ChaCha20 quarter round | RFC 8439 §2.1.1 vector, 1 PE | 1 | 20 | 160 | 6.2% | 100.0% | 4 / 4 | 0 | 0 | 328 |
| ChaCha20 | Baseline A's 114-byte encryption, 2 blocks (RFC 8439 §2.4.2) | 8 | 460 | 3680 | 46.8% | 93.7% | 61 / 61 | 656 | 672 | 1612 |
| Q15 FIR | Baseline A's 16-tap low-pass, 2 taps per PE, 64 samples | 9 | 2112 | 16896 | 21.9% | 38.9% | 88 / 264 | 1408 | 5192 | 452 |
| Q15 FFT | 64 points, Baseline A's input | 16 | 2953 | 23624 | 47.8% | 47.8% | 512 / 1280 | 960 | 17604 | 47352 |
| INT8 GEMM tile | Baseline A's `qgemm`: 4 × 16 · (4 × 16)ᵀ, per-channel requantization, ReLU, uncomputed | 16 | 482 | 3856 | 81.4% | 81.4% | 352 / 368 | 1128 | 2220 | 3538 |

### Op mix (share of executed operations by class)

| Kernel | XOR, SLLX, SRLX | ANDX, ORX | ROTL, ROTR, SWAP | CSWAP | ADD, SUB, NEG, SLTUX | MAC, MSUB | MULHX | SEND, RECV, UNSEND, UNRECV |
|---|---|---|---|---|---|---|---|---|
| CRC-32 | 47.8% (1668) | – | 25.3% (884) | 23.8% (832) | – | – | – | 3.0% (106) |
| ChaCha20 quarter round | 20.0% (4) | – | 20.0% (4) | – | 20.0% (4) | – | – | 40.0% (8) |
| ChaCha20 | 20.3% (701) | – | 18.6% (640) | – | 19.5% (672) | – | – | 41.6% (1434) |
| Q15 FIR | 6.0% (440) | – | 19.0% (1408) | 4.8% (352) | 8.3% (616) | 19.0% (1408) | – | 42.9% (3168) |
| Q15 FFT | 23.8% (5376) | – | 2.0% (448) | 13.6% (3072) | 37.4% (8448) | 6.8% (1536) | – | 16.4% (3712) |
| INT8 GEMM tile | 14.0% (880) | 3.1% (192) | – | 3.1% (192) | 18.9% (1184) | 12.2% (768) | 1.0% (64) | 47.8% (3000) |

## Energy (characterized 2LAL ledger)

A run's counters times per-event energies made in memory from the committed measured tables by `recant_energy::calibrate` (`pick`, `stage2`) at each stage-2 pick, TT 25 °C, low end median wire, high end p90 wire (`crates/recant-engine/src/prices.rs`). **Clocked** (the headline, 2LAL as simulated): every PE clocks one unit per class every cycle [I] and holds its 31 writable registers, and every link latch is held (`rf` hold [SIM]). **Gated** (not a bound): only the issued operations [I]; Live and Peak registers and the link latches held; NullZero registers stopped for the run with one #301 stop and restart per bit when the run is longer than the break-even (`switches_j` [I]). The clock supply loss of each line is (1 − η)·r·delivered at the set's η points (`bank_eta.tsv`). Figures [SIM on I].

| Set | Label | SE own (aJ) | SE delivered (fJ) | Held bit own (aJ) | Held bit delivered (fJ) | r | η points | #301 stopped / restart / switches [I] (aJ) |
|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 27.75..53.39 | 2.917..3.679 | 77.34 | 5.088 | 3.450..3.731 | 0.9455, 0.977, 0.9836 | 0.867 / 0.155 / 15156 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 60.00..66.51 | 2.127..2.679 | 137.90 | 3.666 | 3.456..3.737 | 0.9624, 0.9768, 0.9826 | 3.464 / 0.333 / 11135 |

Assumptions [I] (the sets' and the engine's):

- `assume levels-7/4`: the 4-level #20 slice scaled by 7/4 to a 32-bit prefix tree's 7 levels, at both ends: a level count, not a bound
- `assume held-bits`: 992 held bits (r1-r31 x 32) to Baseline A's 1953 flops, a proxy for Recant-Core's pipeline and control state
- `assume adder-per-step`: every data step priced as one 32-bit adder pass (XOR is cheaper; shifts and MAC are not measured)
- `assume step-per-cycle`: one PISA-T step per Recant-Core cycle, every held bit clocked each cycle
- `assume bank-20pF`: r and eta from the #18 bank sized for a 20 pF rail load (crates/recant-spice/src/bank.rs C_REF), transferred to the decks' load per step
- `assume bank-driver`: the bank's driver efficiency 0.5-0.8
- `assume bank-controller`: the bank's controller, 302 pJ per update every 4096 cycles
- `assume bank-class-loads`: the bank's class to rail-load mapping (the factors of params/assumed.params)
- `assume ideal-drivers`: the #20 decks' ideal drivers and stage loads, not counted
- `assume exch-bank-slice`: one memory step priced as one 32-bit word EXCH of the #740 S4xN8 M8 bank slice (32 words, PR #745): a larger memory is several such slices, its bank select and the routing between slices not measured
- `assume exch-ideal-periphery`: the EXCH-RAM decks' ideal sources: the decoded selects' and write enables' drive across a word's 32 slices, the write switches' controls, the periphery's data and the address generation, not counted
- `assume exch-wire-pitch`: the global bit lines S·N row pitches long, without each sub-column's local periphery (about 20% more length)
- `assume bank-engine-transfer`: r and eta are the #18 bank's on the PISA-T traces of the suite kernels (bank_eta.tsv), transferred to the engine array's loads and schedule
- `assume unit-levels`: a class's latency is the level count of its unit in stages.rs (one level one tick of the 8-phase 2LAL clock, timing.rs); the multipliers, the hop and the port are not simulated
- `assume pe-units`: each PE has one unit per class with the SE counts of stages.rs (adder one measured pass, 504 SE; one multiplier of MULHX's size for MAC, MSUB and MULHX; a move unit of 64 SE), not designed

### Against Baseline A at stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

M = E_A / E_engine (low..high); η* = `eta_breakeven_point(fixed / E_A, dynamic / E_A)`, low..high end; run time = cycles / 10 MHz beside Baseline A's cycles / 500 MHz.

| Kernel | Baseline A row (nJ) | η | Clocked (nJ) | Gated (nJ) | M Clocked | M Gated | η* Clocked | η* Gated | Run time (µs) | Baseline A (µs) | Time ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | `crc32` 61.262 | 0.9455 | 248.888..329.788 | 6.066..6.523 | 0.186..0.246 | 9.392..10.100 | 0.9889..0.9931 | 0.3844..0.4324 | 288.4 | 46.918 | 6.15 |
| CRC-32 | `crc32_table` 9.841 | 0.9455 | 248.888..329.788 | 6.066..6.523 | 0.030..0.040 | 1.509..1.622 | never | 0.9071..0.9144 | 288.4 | 6.774 | 42.57 |
| CRC-32 | `crc32` 61.262 | 0.977 | 112.762..151.970 | 2.967..3.162 | 0.403..0.543 | 19.376..20.646 | 0.9889..0.9931 | 0.3844..0.4324 | 288.4 | 46.918 | 6.15 |
| CRC-32 | `crc32_table` 9.841 | 0.977 | 112.762..151.970 | 2.967..3.162 | 0.065..0.087 | 3.112..3.316 | never | 0.9071..0.9144 | 288.4 | 6.774 | 42.57 |
| CRC-32 | `crc32` 61.262 | 0.9836 | 84.240..114.713 | 2.318..2.458 | 0.534..0.727 | 24.927..26.428 | 0.9889..0.9931 | 0.3844..0.4324 | 288.4 | 46.918 | 6.15 |
| CRC-32 | `crc32_table` 9.841 | 0.9836 | 84.240..114.713 | 2.318..2.458 | 0.086..0.117 | 4.004..4.245 | never | 0.9071..0.9144 | 288.4 | 6.774 | 42.57 |
| ChaCha20 quarter round | no Baseline A row | 0.9455 | 1.726..2.287 | 0.275..0.278 | – | – | – | – | 2.0 | – | – |
| ChaCha20 quarter round | no Baseline A row | 0.977 | 0.782..1.054 | 0.168..0.180 | – | – | – | – | 2.0 | – | – |
| ChaCha20 quarter round | no Baseline A row | 0.9836 | 0.584..0.796 | 0.128..0.136 | – | – | – | – | 2.0 | – | – |
| ChaCha20 | `chacha20` 105.185 | 0.9455 | 39.698..52.601 | 2.286..2.521 | 2.000..2.650 | 41.726..46.008 | 0.8505..0.8871 | <=0 | 46.0 | 74.594 | 0.62 |
| ChaCha20 | `chacha20` 105.185 | 0.977 | 17.986..24.239 | 1.173..1.278 | 4.339..5.848 | 82.298..89.695 | 0.8505..0.8871 | <=0 | 46.0 | 74.594 | 0.62 |
| ChaCha20 | `chacha20` 105.185 | 0.9836 | 13.436..18.297 | 0.939..1.018 | 5.749..7.828 | 103.354..111.973 | 0.8505..0.8871 | <=0 | 46.0 | 74.594 | 0.62 |
| Q15 FIR | `fir` 404.147 | 0.9455 | 182.264..241.509 | 11.118..12.967 | 1.673..2.217 | 31.168..36.351 | 0.8754..0.9062 | <=0 | 211.2 | 338.104 | 0.62 |
| Q15 FIR | `fir` 404.147 | 0.977 | 82.577..111.290 | 5.249..6.113 | 3.631..4.894 | 66.113..76.999 | 0.8754..0.9062 | <=0 | 211.2 | 338.104 | 0.62 |
| Q15 FIR | `fir` 404.147 | 0.9836 | 61.690..84.006 | 4.019..4.677 | 4.811..6.551 | 86.413..100.559 | 0.8754..0.9062 | <=0 | 211.2 | 338.104 | 0.62 |
| Q15 FFT | `fft` 728.928 | 0.9455 | 254.842..337.678 | 47.663..53.129 | 2.159..2.860 | 13.720..15.293 | 0.8384..0.8778 | 0.1054..0.1999 | 295.3 | 580.860 | 0.51 |
| Q15 FFT | `fft` 728.928 | 0.977 | 115.459..155.606 | 22.119..24.579 | 4.684..6.313 | 29.656..32.955 | 0.8384..0.8778 | 0.1054..0.1999 | 295.3 | 580.860 | 0.51 |
| Q15 FFT | `fft` 728.928 | 0.9836 | 86.255..117.457 | 16.767..18.597 | 6.206..8.451 | 39.195..43.474 | 0.8384..0.8778 | 0.1054..0.1999 | 295.3 | 580.860 | 0.51 |
| INT8 GEMM tile | `qgemm` 182.821 | 0.9455 | 41.596..55.117 | 10.616..12.143 | 3.317..4.395 | 15.055..17.221 | 0.7500..0.8101 | <=0..0.1221 | 48.2 | 150.290 | 0.32 |
| INT8 GEMM tile | `qgemm` 182.821 | 0.977 | 18.846..25.399 | 4.910..5.614 | 7.198..9.701 | 32.566..37.235 | 0.7500..0.8101 | <=0..0.1221 | 48.2 | 150.290 | 0.32 |
| INT8 GEMM tile | `qgemm` 182.821 | 0.9836 | 14.079..19.172 | 3.714..4.246 | 9.536..12.985 | 43.060..49.221 | 0.7500..0.8101 | <=0..0.1221 | 48.2 | 150.290 | 0.32 |

### Against Baseline A at stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

M = E_A / E_engine (low..high); η* = `eta_breakeven_point(fixed / E_A, dynamic / E_A)`, low..high end; run time = cycles / 1 MHz beside Baseline A's cycles / 500 MHz.

| Kernel | Baseline A row (nJ) | η | Clocked (nJ) | Gated (nJ) | M Clocked | M Gated | η* Clocked | η* Gated | Run time (µs) | Baseline A (µs) | Time ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | `crc32` 61.262 | 0.9624 | 145.832..184.207 | 3.767..3.994 | 0.333..0.420 | 15.339..16.262 | 0.9893..0.9923 | 0.1526..0.2187 | 2884.0 | 46.918 | 61.47 |
| CRC-32 | `crc32_table` 9.841 | 0.9624 | 145.832..184.207 | 3.767..3.994 | 0.053..0.067 | 2.464..2.612 | never | 0.8768..0.8865 | 2884.0 | 6.774 | 425.75 |
| CRC-32 | `crc32` 61.262 | 0.9768 | 100.489..125.019 | 2.745..2.885 | 0.490..0.610 | 21.234..22.319 | 0.9893..0.9923 | 0.1526..0.2187 | 2884.0 | 46.918 | 61.47 |
| CRC-32 | `crc32_table` 9.841 | 0.9768 | 100.489..125.019 | 2.745..2.885 | 0.079..0.098 | 3.411..3.585 | never | 0.8768..0.8865 | 2884.0 | 6.774 | 425.75 |
| CRC-32 | `crc32` 61.262 | 0.9826 | 82.225..101.179 | 2.333..2.438 | 0.605..0.745 | 25.124..26.259 | 0.9893..0.9923 | 0.1526..0.2187 | 2884.0 | 46.918 | 61.47 |
| CRC-32 | `crc32_table` 9.841 | 0.9826 | 82.225..101.179 | 2.333..2.438 | 0.097..0.120 | 4.036..4.218 | never | 0.8768..0.8865 | 2884.0 | 6.774 | 425.75 |
| ChaCha20 quarter round | no Baseline A row | 0.9624 | 1.011..1.277 | 0.198..0.199 | – | – | – | – | 20.0 | – | – |
| ChaCha20 quarter round | no Baseline A row | 0.9768 | 0.697..0.867 | 0.151..0.159 | – | – | – | – | 20.0 | – | – |
| ChaCha20 quarter round | no Baseline A row | 0.9826 | 0.570..0.702 | 0.125..0.132 | – | – | – | – | 20.0 | – | – |
| ChaCha20 | `chacha20` 105.185 | 0.9624 | 23.260..29.381 | 1.403..1.517 | 3.580..4.522 | 69.326..74.981 | 0.7993..0.8468 | <=0 | 460.0 | 74.594 | 6.17 |
| ChaCha20 | `chacha20` 105.185 | 0.9768 | 16.028..19.941 | 1.035..1.107 | 5.275..6.563 | 95.053..101.636 | 0.7993..0.8468 | <=0 | 460.0 | 74.594 | 6.17 |
| ChaCha20 | `chacha20` 105.185 | 0.9826 | 13.115..16.138 | 0.887..0.941 | 6.518..8.020 | 111.757..118.621 | 0.7993..0.8468 | <=0 | 460.0 | 74.594 | 6.17 |
| Q15 FIR | `fir` 404.147 | 0.9624 | 106.795..134.898 | 6.687..7.576 | 2.996..3.784 | 53.345..60.437 | 0.8335..0.8729 | <=0 | 2112.0 | 338.104 | 6.25 |
| Q15 FIR | `fir` 404.147 | 0.9768 | 73.590..91.553 | 4.744..5.306 | 4.414..5.492 | 76.164..85.198 | 0.8335..0.8729 | <=0 | 2112.0 | 338.104 | 6.25 |
| Q15 FIR | `fir` 404.147 | 0.9826 | 60.215..74.095 | 3.961..4.392 | 5.454..6.712 | 92.017..102.035 | 0.8335..0.8729 | <=0 | 2112.0 | 338.104 | 6.25 |
| Q15 FFT | `fft` 728.928 | 0.9624 | 149.321..188.614 | 28.292..30.956 | 3.865..4.882 | 23.547..25.764 | 0.7826..0.8340 | <=0 | 2953.0 | 580.860 | 5.08 |
| Q15 FFT | `fft` 728.928 | 0.9768 | 102.893..128.010 | 19.852..21.521 | 5.694..7.084 | 33.870..36.718 | 0.7826..0.8340 | <=0 | 2953.0 | 580.860 | 5.08 |
| Q15 FFT | `fft` 728.928 | 0.9826 | 84.193..103.600 | 16.452..17.721 | 7.036..8.658 | 41.133..44.306 | 0.7826..0.8340 | <=0 | 2953.0 | 580.860 | 5.08 |
| INT8 GEMM tile | `qgemm` 182.821 | 0.9624 | 24.373..30.786 | 6.285..7.023 | 5.938..7.501 | 26.031..29.088 | 0.6613..0.7411 | <=0 | 482.0 | 150.290 | 3.21 |
| INT8 GEMM tile | `qgemm` 182.821 | 0.9768 | 16.795..20.894 | 4.398..4.863 | 8.750..10.886 | 37.595..41.574 | 0.6613..0.7411 | <=0 | 482.0 | 150.290 | 3.21 |
| INT8 GEMM tile | `qgemm` 182.821 | 0.9826 | 13.742..16.910 | 3.637..3.993 | 10.811..13.304 | 45.787..50.263 | 0.6613..0.7411 | <=0 | 482.0 | 150.290 | 3.21 |

### Ledger lines at stage2-10MHz, η = 0.977 (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

The lines sum to the totals above.

| Kernel | Mode | Line | Tag | Own (nJ) | Clock loss (nJ) |
|---|---|---|---|---|---|
| CRC-32 | Clocked | PE units | [SIM on I] | 9.486..18.251 | 79.122..107.916 |
| CRC-32 | Clocked | registers | [SIM] | 3.540..3.540 | 18.482..19.986 |
| CRC-32 | Clocked | link latches | [SIM] | 0.343..0.343 | 1.789..1.934 |
| CRC-32 | Gated | issued operations | [SIM on I] | 0.003..0.006 | 0.027..0.036 |
| CRC-32 | Gated | Live and Peak registers | [SIM] | 0.086..0.086 | 0.447..0.484 |
| CRC-32 | Gated | NullZero registers held | [SIM] | 0.000..0.000 | 0.000..0.000 |
| CRC-32 | Gated | NullZero registers stopped (stopped + restart) | [SIM] | 0.039..0.039 | 0.000..0.000 |
| CRC-32 | Gated | NullZero stop switches | [I] | 0.235..0.235 | 0.000..0.000 |
| CRC-32 | Gated | link latches | [SIM] | 0.343..0.343 | 1.789..1.934 |
| CRC-32 | Gated | NullZero break-even: 31.6..29.5 cycles against 2884 | | | |
| ChaCha20 quarter round | Clocked | PE units | [SIM on I] | 0.066..0.127 | 0.549..0.748 |
| ChaCha20 quarter round | Clocked | registers | [SIM] | 0.025..0.025 | 0.128..0.139 |
| ChaCha20 quarter round | Clocked | link latches | [SIM] | 0.002..0.002 | 0.012..0.013 |
| ChaCha20 quarter round | Gated | issued operations | [SIM on I] | 0.000..0.000 | 0.001..0.001 |
| ChaCha20 quarter round | Gated | Live and Peak registers | [SIM] | 0.000..0.000 | 0.001..0.001 |
| ChaCha20 quarter round | Gated | NullZero registers held | [SIM] | 0.024..0.024 | 0.127..0.137 |
| ChaCha20 quarter round | Gated | NullZero registers stopped (stopped + restart) | [SIM] | 0.000..0.000 | 0.000..0.000 |
| ChaCha20 quarter round | Gated | NullZero stop switches | [I] | 0.000..0.000 | 0.000..0.000 |
| ChaCha20 quarter round | Gated | link latches | [SIM] | 0.002..0.002 | 0.012..0.013 |
| ChaCha20 quarter round | Gated | NullZero break-even: 31.6..29.5 cycles against 20 | | | |
| ChaCha20 | Clocked | PE units | [SIM on I] | 1.513..2.911 | 12.620..17.213 |
| ChaCha20 | Clocked | registers | [SIM] | 0.565..0.565 | 2.948..3.188 |
| ChaCha20 | Clocked | link latches | [SIM] | 0.055..0.055 | 0.285..0.308 |
| ChaCha20 | Gated | issued operations | [SIM on I] | 0.012..0.023 | 0.100..0.136 |
| ChaCha20 | Gated | Live and Peak registers | [SIM] | 0.082..0.082 | 0.428..0.463 |
| ChaCha20 | Gated | NullZero registers held | [SIM] | 0.000..0.000 | 0.000..0.000 |
| ChaCha20 | Gated | NullZero registers stopped (stopped + restart) | [SIM] | 0.005..0.005 | 0.000..0.000 |
| ChaCha20 | Gated | NullZero stop switches | [I] | 0.206..0.206 | 0.000..0.000 |
| ChaCha20 | Gated | link latches | [SIM] | 0.055..0.055 | 0.285..0.308 |
| ChaCha20 | Gated | NullZero break-even: 31.6..29.5 cycles against 460 | | | |
| Q15 FIR | Clocked | PE units | [SIM on I] | 6.946..13.366 | 57.943..79.028 |
| Q15 FIR | Clocked | registers | [SIM] | 2.592..2.592 | 13.535..14.636 |
| Q15 FIR | Clocked | link latches | [SIM] | 0.251..0.251 | 1.310..1.416 |
| Q15 FIR | Gated | issued operations | [SIM on I] | 0.157..0.302 | 1.311..1.788 |
| Q15 FIR | Gated | Live and Peak registers | [SIM] | 0.319..0.319 | 1.665..1.800 |
| Q15 FIR | Gated | NullZero registers held | [SIM] | 0.000..0.000 | 0.000..0.000 |
| Q15 FIR | Gated | NullZero registers stopped (stopped + restart) | [SIM] | 0.026..0.026 | 0.000..0.000 |
| Q15 FIR | Gated | NullZero stop switches | [I] | 0.211..0.211 | 0.000..0.000 |
| Q15 FIR | Gated | link latches | [SIM] | 0.251..0.251 | 1.310..1.416 |
| Q15 FIR | Gated | NullZero break-even: 31.6..29.5 cycles against 2112 | | | |
| Q15 FFT | Clocked | PE units | [SIM on I] | 9.712..18.688 | 81.015..110.498 |
| Q15 FFT | Clocked | registers | [SIM] | 3.625..3.625 | 18.925..20.464 |
| Q15 FFT | Clocked | link latches | [SIM] | 0.351..0.351 | 1.831..1.980 |
| Q15 FFT | Gated | issued operations | [SIM on I] | 0.287..0.553 | 2.398..3.270 |
| Q15 FFT | Gated | Live and Peak registers | [SIM] | 2.762..2.762 | 14.422..15.595 |
| Q15 FFT | Gated | NullZero registers held | [SIM] | 0.000..0.000 | 0.000..0.000 |
| Q15 FFT | Gated | NullZero registers stopped (stopped + restart) | [SIM] | 0.010..0.010 | 0.000..0.000 |
| Q15 FFT | Gated | NullZero stop switches | [I] | 0.057..0.057 | 0.000..0.000 |
| Q15 FFT | Gated | link latches | [SIM] | 0.351..0.351 | 1.831..1.980 |
| Q15 FFT | Gated | NullZero break-even: 31.6..29.5 cycles against 2953 | | | |
| INT8 GEMM tile | Clocked | PE units | [SIM on I] | 1.585..3.050 | 13.224..18.036 |
| INT8 GEMM tile | Clocked | registers | [SIM] | 0.592..0.592 | 3.089..3.340 |
| INT8 GEMM tile | Clocked | link latches | [SIM] | 0.057..0.057 | 0.299..0.323 |
| INT8 GEMM tile | Gated | issued operations | [SIM on I] | 0.111..0.214 | 0.928..1.266 |
| INT8 GEMM tile | Gated | Live and Peak registers | [SIM] | 0.563..0.563 | 2.939..3.179 |
| INT8 GEMM tile | Gated | NullZero registers held | [SIM] | 0.000..0.000 | 0.000..0.000 |
| INT8 GEMM tile | Gated | NullZero registers stopped (stopped + restart) | [SIM] | 0.000..0.000 | 0.000..0.000 |
| INT8 GEMM tile | Gated | NullZero stop switches | [I] | 0.012..0.012 | 0.000..0.000 |
| INT8 GEMM tile | Gated | link latches | [SIM] | 0.057..0.057 | 0.299..0.323 |
| INT8 GEMM tile | Gated | NullZero break-even: 31.6..29.5 cycles against 482 | | | |

### Stated apart, never compared with Baseline A (stage2-10MHz, η = 0.977; CALIBRATED (stage2-10MHz, sim inputs; gate closed))

- CMOS side of a boundary word [I], a LOWER BOUND: 32 Baseline A flop-cycles (1.047 fJ per bit, its lowest measured sequential energy per flop-cycle); no FIFO depth, control or converter. The adiabatic side is in the ledger (a port word's 64 SE).
- Configuration load: every image word across a port, the CMOS side [I] and a port word's SE [SIM on I]; once per configuration.
- Ballast enable [SIM on I]: the Gated trace's `Ballast::plan` enables at the 10 MHz pick's swing (`tank_trace.rs`).
- Front sensitivity [SIM on I]: the Clocked figure with 3 × `dec5_31` per PE-cycle and `rf_hold_p5_*` (ring + arms + sense) in place of `rf` for every register bit (`lal2_front.tsv`).
- Not priced: the slot sequencer (the controller-side slot index and its broadcast); the configuration store (the slot and constant words while parked); the result select (the PE's choice of which unit's result it writes).

| Kernel | Boundary words, CMOS side (nJ) | Configuration load (nJ) | Ballast enable (pJ) | Front sensitivity, Clocked (nJ) |
|---|---|---|---|---|
| CRC-32 | 0.0035 | 0.219..0.249 | 0.003 | 126.897..167.706 |
| ChaCha20 quarter round | 0.0003 | 0.016..0.019 | 0.028 | 0.880..1.163 |
| ChaCha20 | 0.0041 | 0.081..0.092 | 14.227 | 20.240..26.749 |
| Q15 FIR | 0.0118 | 0.023..0.026 | 29.176 | 92.929..122.814 |
| Q15 FFT | 0.0600 | 2.371..2.704 | 125.960 | 129.933..171.719 |
| INT8 GEMM tile | 0.0241 | 0.177..0.202 | 26.048 | 21.208..28.029 |

## Tank-load trace

Per cycle, each operation's SE spread over its latency ticks on phases 0–7 (a move over its words, one word per tick), the held bits one stage per phase, whole stages × the #18 bank model's carrying stage; a cycle's data load is its highest phase, the ballast `Ballast::plan(Some(BALLAST), …)` (`tank_trace.rs`; `recant-engine-report --tank-trace KERNEL OUT.tsv` writes the per-cycle TSV). C_REF = 20 pF (`recant_spice::bank::C_REF`).

| Kernel | Mode | Cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Peak / C_REF |
|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 2884 | 39.61 | 39.61 | 0 | 1.980 |
| CRC-32 | Gated | 2884 | 2.06 | 2.03 | 6 | 0.103 |
| ChaCha20 quarter round | Clocked | 20 | 39.61 | 39.61 | 0 | 1.980 |
| ChaCha20 quarter round | Gated | 20 | 1.80 | 1.77 | 6 | 0.090 |
| ChaCha20 | Clocked | 460 | 39.61 | 39.61 | 0 | 1.980 |
| ChaCha20 | Gated | 460 | 4.58 | 4.24 | 10 | 0.229 |
| Q15 FIR | Clocked | 2112 | 39.61 | 39.61 | 0 | 1.980 |
| Q15 FIR | Gated | 2112 | 4.20 | 4.02 | 10 | 0.210 |
| Q15 FFT | Clocked | 2953 | 39.61 | 39.61 | 0 | 1.980 |
| Q15 FFT | Gated | 2953 | 17.45 | 14.72 | 12 | 0.872 |
| INT8 GEMM tile | Clocked | 482 | 39.61 | 39.61 | 0 | 1.980 |
| INT8 GEMM tile | Gated | 482 | 20.31 | 18.55 | 12 | 1.016 |

The carrying stage `Stage::of_data().c` = 1.036 fF (the bank model's wire and gate load). The C_eq the #20 decks' delivered energy implies at stage2-10MHz (0.7 V), 2·delivered/V², not reconciled with it: 11.90..15.02 fF per SE (prefix slice), 2.60 fF per held-bit stage (`rf` row over its 8 stages).

## Parked configuration storage (ESTIMATES: recant-sim's park model, ASAP7 preset)

Node 1.00 fF, switch overlap 0.15 fF (pre-SPICE estimates of #2 §4.2), leakage 0.743 nA (the LVT INVx1's off current, Liberty), 0.7 V.

| Quantity | Value |
|---|---|
| Feedthrough drop without cancellation | 91.3 mV (13% of Vdd) |
| Time to a 10% droop from leakage | 94.2 ns |
| … in `stage2-10MHz` cycles (100 ns cycle) | 0.942 cycles |
| … in `stage2-1MHz` cycles (1000 ns cycle) | 0.094 cycles |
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
