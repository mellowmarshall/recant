<!-- GENERATED from crates/recant-engine by recant-engine-report --apps; do not edit -->
# Engine applications (Track 5): generated numbers

The engine applications of `crates/recant-engine`, each section rendered from live runs of the report kernels (every result equal to its golden function), the ONNX CNNs (bit-exact with ONNX Runtime's record, row 0) and the committed tables. `scripts/generate/all.sh` writes this file; `--check` fails if it is stale. Every energy carries its price set's label: CALIBRATED where #23's gate is closed at the set's pick (`stage2-10MHz`), UNCALIBRATED where it is open (`stage2-1MHz`); a CALIBRATED set keeps every [I] input, each set's listed below; [I] marks an input or assumption, `not priced [I]` work outside the ledger.

Price sets:

- `stage2-10MHz`: CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: class forward, class uncompute, class burn, class park, class control, class io, assume levels-7/4, assume held-bits, assume adder-per-step, assume step-per-cycle, assume bank-20pF, assume bank-driver, assume bank-controller, assume bank-class-loads, assume ideal-drivers, assume exch-bank-slice, assume exch-ideal-periphery, assume exch-wire-pitch
- `stage2-1MHz`: UNCALIBRATED (stage2-1MHz, sim inputs; gate open); [I]: class forward, class uncompute, class burn, class park, class memory, class control, class io, assume levels-7/4, assume held-bits, assume adder-per-step, assume step-per-cycle, assume bank-20pF, assume bank-driver, assume bank-controller, assume bank-class-loads, assume ideal-drivers

## Index

| App | Issue | Module | Unit of work | Ledger rows | Tank rows | CALIBRATED labels | UNCALIBRATED labels | [I] marks |
|---|---|---|---|---|---|---|---|---|
| App A: orbital compute ledger | #42 | `apps_orbital` | one run of each report kernel | 28 | 0 | 3 | 3 | 4 |
| App B: 3D-stack thermal ledger | #43 | `apps_stack3d` | one report kernel per tier | 56 | 0 | 6 | 6 | 2 |
| App 1: grid_phasor_monitor | #45 | `apps_grid` | one grid cycle (Q15 FFT + harmonic detector + ChaCha20 + CRC-32) | 12 | 4 | 3 | 3 | 6 |
| App 3: infra_vibration_anomaly (`qcnn`) | #48 | `apps_vib` | one inference (Q15 FIR + the qcnn GEMM tiles and max-pooling runs) | 12 | 4 | 3 | 3 | 7 |
| App 3 on `digits_cnn1d_qdq.onnx` | #48, #951 | `apps_vib_onnx` | one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs) | 12 | 4 | 3 | 3 | 10 |
| App 3 on `digits_cnn2d_qdq.onnx` | #48, #951 | `apps_vib_onnx` | one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs) | 12 | 4 | 3 | 3 | 10 |
| App 3 on `digits_resnet1d_qdq.onnx` | #48, #951 | `apps_vib_onnx` | one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs) | 12 | 4 | 3 | 3 | 11 |

## App A: orbital compute ledger (#42)

Radiator flux 413.37 W/m² (ε = 0.9, T = 300 K, 1 face) [I]; radiator mass at 5 kg/m² [I]. Area ratio = the array's radiator over Baseline A's at Baseline A's run rate (E_engine / E_A); below 1 the array needs less radiator. `none` where no Baseline A workload does the work. The INT8 GEMM tile is Baseline A's `qgemm` (#26). Compression (`inflate`, `deflate`, `zlib`: LZ77 and Huffman coding) is not mapped on the array [I]: its data-dependent, irregular control flow stays on the controller, so App A prices no compression run and gives no ratio for it; only Baseline A measures it (`baseline_a.tsv`). The array-mapped work priced here is the GEMM (`qgemm`), the Q15 DSP kernels, ChaCha20 and CRC-32.

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed)), η = 0.977

| Kernel | Mode | Energy (nJ) | Runs/(s·m²) | Radiator (cm²) | Radiator (mg) | LEO upsets/day | Baseline A | Baseline A runs/(s·m²) | Matched radiator (cm²) | Baseline A radiator (cm²) | Area ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 112.762..151.970 | 2.7201e9..3.6659e9 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `crc32` | 6.7476e9 | 0.0581..0.0784 | 0.0316 | 1.841..2.481 |
| CRC-32 | Clocked | 112.762..151.970 | 2.7201e9..3.6659e9 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `crc32_table` | 4.2005e10 | 0.4027..0.5427 | 0.0351 | 11.458..15.443 |
| CRC-32 | Gated | 2.967..3.162 | 1.3074e11..1.3931e11 | 0.0002..0.0003 | 0.124..0.133 | 1.504e-3 | `crc32` | 6.7476e9 | 0.0015..0.0016 | 0.0316 | 0.048..0.052 |
| CRC-32 | Gated | 2.967..3.162 | 1.3074e11..1.3931e11 | 0.0002..0.0003 | 0.124..0.133 | 1.504e-3 | `crc32_table` | 4.2005e10 | 0.0106..0.0113 | 0.0351 | 0.302..0.321 |
| ChaCha20 quarter round | Clocked | 0.782..1.054 | 3.9224e11..5.2862e11 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | none | – | – | – | – |
| ChaCha20 quarter round | Gated | 0.168..0.180 | 2.2970e12..2.4573e12 | 0.0020..0.0022 | 1.017..1.088 | 1.504e-3 | none | – | – | – | – |
| ChaCha20 | Clocked | 17.986..24.239 | 1.7054e10..2.2983e10 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `chacha20` | 3.9299e9 | 0.0058..0.0079 | 0.0341 | 0.171..0.230 |
| ChaCha20 | Gated | 1.173..1.278 | 3.2343e11..3.5250e11 | 0.0006..0.0007 | 0.308..0.336 | 1.504e-3 | `chacha20` | 3.9299e9 | 0.0004..0.0004 | 0.0341 | 0.011..0.012 |
| Q15 FIR | Clocked | 82.577..111.290 | 3.7144e9..5.0059e9 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `fir` | 1.0228e9 | 0.0059..0.0080 | 0.0289 | 0.204..0.275 |
| Q15 FIR | Gated | 5.249..6.113 | 6.7622e10..7.8757e10 | 0.0006..0.0007 | 0.301..0.350 | 1.504e-3 | `fir` | 1.0228e9 | 0.0004..0.0004 | 0.0289 | 0.013..0.015 |
| Q15 FFT | Clocked | 115.459..155.606 | 2.6565e9..3.5802e9 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `fft` | 5.6709e8 | 0.0048..0.0065 | 0.0304 | 0.158..0.213 |
| Q15 FFT | Gated | 22.119..24.579 | 1.6818e10..1.8688e10 | 0.0018..0.0020 | 0.906..1.007 | 1.504e-3 | `fft` | 5.6709e8 | 0.0009..0.0010 | 0.0304 | 0.030..0.034 |
| INT8 GEMM tile | Clocked | 18.846..25.399 | 1.6275e10..2.1934e10 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `qgemm` | 2.2611e9 | 0.0030..0.0041 | 0.0294 | 0.103..0.139 |
| INT8 GEMM tile | Gated | 4.910..5.614 | 7.3635e10..8.4191e10 | 0.0025..0.0028 | 1.232..1.409 | 1.504e-3 | `qgemm` | 2.2611e9 | 0.0008..0.0009 | 0.0294 | 0.027..0.031 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open)), η = 0.9768

| Kernel | Mode | Energy (nJ) | Runs/(s·m²) | Radiator (cm²) | Radiator (mg) | LEO upsets/day | Baseline A | Baseline A runs/(s·m²) | Matched radiator (cm²) | Baseline A radiator (cm²) | Area ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 100.489..125.019 | 3.3065e9..4.1136e9 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `crc32` | 6.7476e9 | 0.0518..0.0645 | 0.0316 | 1.640..2.041 |
| CRC-32 | Clocked | 100.489..125.019 | 3.3065e9..4.1136e9 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `crc32_table` | 4.2005e10 | 0.3589..0.4465 | 0.0351 | 10.211..12.704 |
| CRC-32 | Gated | 2.745..2.885 | 1.4328e11..1.5060e11 | 0.0000..0.0000 | 0.012..0.012 | 1.504e-3 | `crc32` | 6.7476e9 | 0.0014..0.0015 | 0.0316 | 0.045..0.047 |
| CRC-32 | Gated | 2.745..2.885 | 1.4328e11..1.5060e11 | 0.0000..0.0000 | 0.012..0.012 | 1.504e-3 | `crc32_table` | 4.2005e10 | 0.0098..0.0103 | 0.0351 | 0.279..0.293 |
| ChaCha20 quarter round | Clocked | 0.697..0.867 | 4.7679e11..5.9318e11 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | none | – | – | – | – |
| ChaCha20 quarter round | Gated | 0.151..0.159 | 2.5917e12..2.7379e12 | 0.0002..0.0002 | 0.091..0.096 | 1.504e-3 | none | – | – | – | – |
| ChaCha20 | Clocked | 16.028..19.941 | 2.0730e10..2.5790e10 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `chacha20` | 3.9299e9 | 0.0052..0.0065 | 0.0341 | 0.152..0.190 |
| ChaCha20 | Gated | 1.035..1.107 | 3.7355e11..3.9942e11 | 0.0001..0.0001 | 0.027..0.029 | 1.504e-3 | `chacha20` | 3.9299e9 | 0.0003..0.0004 | 0.0341 | 0.010..0.011 |
| Q15 FIR | Clocked | 73.590..91.553 | 4.5151e9..5.6172e9 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `fir` | 1.0228e9 | 0.0053..0.0066 | 0.0289 | 0.182..0.227 |
| Q15 FIR | Gated | 4.744..5.306 | 7.7902e10..8.7142e10 | 0.0001..0.0001 | 0.027..0.030 | 1.504e-3 | `fir` | 1.0228e9 | 0.0003..0.0004 | 0.0289 | 0.012..0.013 |
| Q15 FFT | Clocked | 102.893..128.010 | 3.2292e9..4.0175e9 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `fft` | 5.6709e8 | 0.0043..0.0053 | 0.0304 | 0.141..0.176 |
| Q15 FFT | Gated | 19.852..21.521 | 1.9208e10..2.0823e10 | 0.0002..0.0002 | 0.081..0.088 | 1.504e-3 | `fft` | 5.6709e8 | 0.0008..0.0009 | 0.0304 | 0.027..0.030 |
| INT8 GEMM tile | Clocked | 16.795..20.894 | 1.9784e10..2.4613e10 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `qgemm` | 2.2611e9 | 0.0027..0.0034 | 0.0294 | 0.092..0.114 |
| INT8 GEMM tile | Gated | 4.398..4.863 | 8.5005e10..9.4000e10 | 0.0002..0.0002 | 0.110..0.122 | 1.504e-3 | `qgemm` | 2.2611e9 | 0.0007..0.0008 | 0.0294 | 0.024..0.027 |

### Baseline B sensitivity (CV32E40P `B-simd`, #49)

Baseline B (`baseline_b.tsv`: the gated CV32E40P with the CORE-V SIMD kernels, 500 MHz, ASAP7 RVT TT, full timed gate-level runs) on the same work, at its own run rate; its core is its cell area over its utilization. A sensitivity, not the reference: B / A is Baseline B's energy over Baseline A's; area ratio = the array's radiator over Baseline B's at Baseline B's run rate (E_engine / E_B).

| Set | Label | Kernel | Mode | Energy (nJ) | Baseline A | Baseline B | Baseline B (nJ) | B / A | Baseline B runs/(s·m²) | Matched radiator (cm²) | Baseline B radiator (cm²) | Area ratio vs B |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | INT8 GEMM tile | Clocked | 18.846..25.399 | `qgemm` 182.821 | `qgemm` | 38.073 | 0.208 | 1.0857e10 | 0.0402..0.0542 | 0.0813 | 0.495..0.667 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | INT8 GEMM tile | Gated | 4.910..5.614 | `qgemm` 182.821 | `qgemm` | 38.073 | 0.208 | 1.0857e10 | 0.0105..0.0120 | 0.0813 | 0.129..0.147 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | INT8 GEMM tile | Clocked | 16.795..20.894 | `qgemm` 182.821 | `qgemm` | 38.073 | 0.208 | 1.0857e10 | 0.0359..0.0446 | 0.0813 | 0.441..0.549 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | INT8 GEMM tile | Gated | 4.398..4.863 | `qgemm` 182.821 | `qgemm` | 38.073 | 0.208 | 1.0857e10 | 0.0094..0.0104 | 0.0813 | 0.116..0.128 |

Assumptions [I]:

- `assume pe-area`: one PE occupies RECANT_CORE_AREA_SCALE (2.5) x Baseline A's placed core area (recant_energy::scenario), not laid out
- `assume radiator-areal-density`: a deployable radiator weighs RADIATOR_AREAL_DENSITY_KG_PER_M2 (5 kg/m2) of panel

## App B: 3D-stack thermal ledger (#43)

One copy of the kernel's array per tier; thermal limit 100 W/cm² of footprint [I]; up to 256 tiers. In Gated mode, each endpoint fixes its `NullZero` hold/stop policy at its single-tier η and the table displays the high endpoint's tier load. Throughput ratio = the array's stacked runs/(s·cm²) over Baseline A's. `none` where no Baseline A workload does the work.

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed)), hybrid bonds, η = 0.977

| Kernel | Mode | Tier load (pF) | W/cm² per tier | Max tiers | Limit | η_3d | Stacked runs/(s·cm²) | Baseline A | Baseline A W/cm² per tier | Baseline A tiers | Baseline A runs/(s·cm²) | Throughput ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9637 | 1.9383e8..1.9383e8 | `crc32` | 38.929 | 2 | 1.2709e9 | 0.153..0.153 |
| CRC-32 | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9637 | 1.9383e8..1.9383e8 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.022..0.022 |
| ChaCha20 quarter round | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9637 | 2.7951e10..2.7951e10 | none | – | – | – | – |
| ChaCha20 | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9637 | 1.2152e9..1.2152e9 | `chacha20` | 42.041 | 2 | 7.9937e8 | 1.520..1.520 |
| Q15 FIR | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9637 | 2.6468e8..2.6468e8 | `fir` | 35.638 | 2 | 1.7636e8 | 1.501..1.501 |
| Q15 FFT | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9637 | 1.8930e8..1.8930e8 | `fft` | 37.414 | 2 | 1.0265e8 | 1.844..1.844 |
| INT8 GEMM tile | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9637 | 1.1598e9..1.1598e9 | `qgemm` | 36.267 | 2 | 3.9675e8 | 2.923..2.923 |
| CRC-32 | Gated | 2.056 | 0.0077..0.0082 | 256..256 | tier cap | 0.9735 | 6.6161e8..6.6161e8 | `crc32` | 38.929 | 2 | 1.2709e9 | 0.521..0.521 |
| CRC-32 | Gated | 2.056 | 0.0077..0.0082 | 256..256 | tier cap | 0.9735 | 6.6161e8..6.6161e8 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.075..0.075 |
| ChaCha20 quarter round | Gated | 18.114 | 0.0627..0.0671 | 111..111 | skew | 0.9650 | 4.1367e10..4.1367e10 | none | – | – | – | – |
| ChaCha20 | Gated | 4.576 | 0.0190..0.0207 | 220..220 | skew | 0.9673 | 3.5647e9..3.5647e9 | `chacha20` | 42.041 | 2 | 7.9937e8 | 4.459..4.459 |
| Q15 FIR | Gated | 4.198 | 0.0185..0.0216 | 230..230 | skew | 0.9675 | 8.1170e8..8.1170e8 | `fir` | 35.638 | 2 | 1.7636e8 | 4.603..4.603 |
| Q15 FFT | Gated | 17.447 | 0.0558..0.0620 | 113..113 | skew | 0.9651 | 2.8522e8..2.8522e8 | `fft` | 37.414 | 2 | 1.0265e8 | 2.778..2.778 |
| INT8 GEMM tile | Gated | 20.311 | 0.0759..0.0868 | 105..105 | skew | 0.9648 | 1.6237e9..1.6237e9 | `qgemm` | 36.267 | 2 | 3.9675e8 | 4.092..4.092 |

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed)), TSV array, η = 0.977

| Kernel | Mode | Tier load (pF) | W/cm² per tier | Max tiers | Limit | η_3d | Stacked runs/(s·cm²) | Baseline A | Baseline A W/cm² per tier | Baseline A tiers | Baseline A runs/(s·cm²) | Throughput ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9671 | 4.3935e7..4.3935e7 | `crc32` | 38.929 | 2 | 1.2709e9 | 0.035..0.035 |
| CRC-32 | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9671 | 4.3935e7..4.3935e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.005..0.005 |
| ChaCha20 quarter round | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9671 | 6.3355e9..6.3355e9 | none | – | – | – | – |
| ChaCha20 | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9671 | 2.7546e8..2.7546e8 | `chacha20` | 42.041 | 2 | 7.9937e8 | 0.345..0.345 |
| Q15 FIR | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9671 | 5.9995e7..5.9995e7 | `fir` | 35.638 | 2 | 1.7636e8 | 0.340..0.340 |
| Q15 FFT | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9671 | 4.2909e7..4.2909e7 | `fft` | 37.414 | 2 | 1.0265e8 | 0.418..0.418 |
| INT8 GEMM tile | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9671 | 2.6288e8..2.6288e8 | `qgemm` | 36.267 | 2 | 3.9675e8 | 0.663..0.663 |
| CRC-32 | Gated | 2.056 | 0.0077..0.0082 | 74..74 | skew | 0.9701 | 1.9125e8..1.9125e8 | `crc32` | 38.929 | 2 | 1.2709e9 | 0.150..0.150 |
| CRC-32 | Gated | 2.056 | 0.0077..0.0082 | 74..74 | skew | 0.9701 | 1.9125e8..1.9125e8 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.022..0.022 |
| ChaCha20 quarter round | Gated | 18.114 | 0.0627..0.0671 | 25..25 | skew | 0.9674 | 9.3169e9..9.3169e9 | none | – | – | – | – |
| ChaCha20 | Gated | 4.576 | 0.0190..0.0207 | 49..49 | skew | 0.9687 | 7.9396e8..7.9396e8 | `chacha20` | 42.041 | 2 | 7.9937e8 | 0.993..0.993 |
| Q15 FIR | Gated | 4.198 | 0.0185..0.0216 | 51..51 | skew | 0.9688 | 1.7999e8..1.7999e8 | `fir` | 35.638 | 2 | 1.7636e8 | 1.021..1.021 |
| Q15 FFT | Gated | 17.447 | 0.0558..0.0620 | 25..25 | skew | 0.9678 | 6.3101e7..6.3101e7 | `fft` | 37.414 | 2 | 1.0265e8 | 0.615..0.615 |
| INT8 GEMM tile | Gated | 20.311 | 0.0759..0.0868 | 23..23 | skew | 0.9678 | 3.5566e8..3.5566e8 | `qgemm` | 36.267 | 2 | 3.9675e8 | 0.896..0.896 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open)), hybrid bonds, η = 0.9768

| Kernel | Mode | Tier load (pF) | W/cm² per tier | Max tiers | Limit | η_3d | Stacked runs/(s·cm²) | Baseline A | Baseline A W/cm² per tier | Baseline A tiers | Baseline A runs/(s·cm²) | Throughput ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9660 | 6.1251e7..6.1251e7 | `crc32` | 38.929 | 2 | 1.2709e9 | 0.048..0.048 |
| CRC-32 | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9660 | 6.1251e7..6.1251e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.007..0.007 |
| ChaCha20 quarter round | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9660 | 8.8324e9..8.8324e9 | none | – | – | – | – |
| ChaCha20 | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9660 | 3.8402e8..3.8402e8 | `chacha20` | 42.041 | 2 | 7.9937e8 | 0.480..0.480 |
| Q15 FIR | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9660 | 8.3640e7..8.3640e7 | `fir` | 35.638 | 2 | 1.7636e8 | 0.474..0.474 |
| Q15 FFT | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9660 | 5.9820e7..5.9820e7 | `fft` | 37.414 | 2 | 1.0265e8 | 0.583..0.583 |
| INT8 GEMM tile | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9660 | 3.6649e8..3.6649e8 | `qgemm` | 36.267 | 2 | 3.9675e8 | 0.924..0.924 |
| CRC-32 | Gated | 2.056 | 0.0007..0.0007 | 256..256 | tier cap | 0.9768 | 6.6161e7..6.6161e7 | `crc32` | 38.929 | 2 | 1.2709e9 | 0.052..0.052 |
| CRC-32 | Gated | 2.056 | 0.0007..0.0007 | 256..256 | tier cap | 0.9768 | 6.6161e7..6.6161e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.008..0.008 |
| ChaCha20 quarter round | Gated | 18.114 | 0.0056..0.0059 | 256..256 | tier cap | 0.9713 | 9.5405e9..9.5405e9 | none | – | – | – | – |
| ChaCha20 | Gated | 4.576 | 0.0017..0.0018 | 256..256 | tier cap | 0.9767 | 4.1480e8..4.1480e8 | `chacha20` | 42.041 | 2 | 7.9937e8 | 0.519..0.519 |
| Q15 FIR | Gated | 4.198 | 0.0017..0.0019 | 256..256 | tier cap | 0.9768 | 9.0345e7..9.0345e7 | `fir` | 35.638 | 2 | 1.7636e8 | 0.512..0.512 |
| Q15 FFT | Gated | 17.447 | 0.0050..0.0054 | 256..256 | tier cap | 0.9716 | 6.4616e7..6.4616e7 | `fft` | 37.414 | 2 | 1.0265e8 | 0.629..0.629 |
| INT8 GEMM tile | Gated | 20.311 | 0.0068..0.0075 | 256..256 | tier cap | 0.9706 | 3.9587e8..3.9587e8 | `qgemm` | 36.267 | 2 | 3.9675e8 | 0.998..0.998 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open)), TSV array, η = 0.9768

| Kernel | Mode | Tier load (pF) | W/cm² per tier | Max tiers | Limit | η_3d | Stacked runs/(s·cm²) | Baseline A | Baseline A W/cm² per tier | Baseline A tiers | Baseline A runs/(s·cm²) | Throughput ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9672 | 1.3697e7..1.3697e7 | `crc32` | 38.929 | 2 | 1.2709e9 | 0.011..0.011 |
| CRC-32 | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9672 | 1.3697e7..1.3697e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.002..0.002 |
| ChaCha20 quarter round | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9672 | 1.9752e9..1.9752e9 | none | – | – | – | – |
| ChaCha20 | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9672 | 8.5877e7..8.5877e7 | `chacha20` | 42.041 | 2 | 7.9937e8 | 0.107..0.107 |
| Q15 FIR | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9672 | 1.8704e7..1.8704e7 | `fir` | 35.638 | 2 | 1.7636e8 | 0.106..0.106 |
| Q15 FFT | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9672 | 1.3377e7..1.3377e7 | `fft` | 37.414 | 2 | 1.0265e8 | 0.130..0.130 |
| INT8 GEMM tile | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9672 | 8.1958e7..8.1958e7 | `qgemm` | 36.267 | 2 | 3.9675e8 | 0.207..0.207 |
| CRC-32 | Gated | 2.056 | 0.0007..0.0007 | 232..232 | skew | 0.9701 | 5.9959e7..5.9959e7 | `crc32` | 38.929 | 2 | 1.2709e9 | 0.047..0.047 |
| CRC-32 | Gated | 2.056 | 0.0007..0.0007 | 232..232 | skew | 0.9701 | 5.9959e7..5.9959e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.007..0.007 |
| ChaCha20 quarter round | Gated | 18.114 | 0.0056..0.0059 | 78..78 | skew | 0.9674 | 2.9069e9..2.9069e9 | none | – | – | – | – |
| ChaCha20 | Gated | 4.576 | 0.0017..0.0018 | 156..156 | skew | 0.9684 | 2.5277e8..2.5277e8 | `chacha20` | 42.041 | 2 | 7.9937e8 | 0.316..0.316 |
| Q15 FIR | Gated | 4.198 | 0.0017..0.0019 | 163..163 | skew | 0.9685 | 5.7525e7..5.7525e7 | `fir` | 35.638 | 2 | 1.7636e8 | 0.326..0.326 |
| Q15 FFT | Gated | 17.447 | 0.0050..0.0054 | 80..80 | skew | 0.9673 | 2.0192e7..2.0192e7 | `fft` | 37.414 | 2 | 1.0265e8 | 0.197..0.197 |
| INT8 GEMM tile | Gated | 20.311 | 0.0068..0.0075 | 74..74 | skew | 0.9673 | 1.1443e8..1.1443e8 | `qgemm` | 36.267 | 2 | 3.9675e8 | 0.288..0.288 |

### Baseline B sensitivity (CV32E40P `B-simd`, #49)

Baseline B (`baseline_b.tsv`: the gated CV32E40P with the CORE-V SIMD kernels, 500 MHz, ASAP7 RVT TT) on the same work, stacked under the same limit on its own core (its cell area over its utilization). A sensitivity, not the reference: throughput ratio = the array's stacked runs/(s·cm²) over Baseline B's.

| Set | Label | Interconnect | Kernel | Mode | W/cm² per tier | Max tiers | Baseline B | Baseline B W/cm² per tier | Baseline B tiers | Baseline B runs/(s·cm²) | Throughput ratio vs B |
|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | hybrid bonds | INT8 GEMM tile | Clocked | 0.2914..0.3928 | 75..75 | `qgemm` | 20.540 | 4 | 2.1580e9 | 0.537..0.537 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | hybrid bonds | INT8 GEMM tile | Gated | 0.0759..0.0868 | 105..105 | `qgemm` | 20.540 | 4 | 2.1580e9 | 0.752..0.752 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | TSV array | INT8 GEMM tile | Clocked | 0.2914..0.3928 | 17..17 | `qgemm` | 20.540 | 4 | 2.1580e9 | 0.122..0.122 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | TSV array | INT8 GEMM tile | Gated | 0.0759..0.0868 | 23..23 | `qgemm` | 20.540 | 4 | 2.1580e9 | 0.165..0.165 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | hybrid bonds | INT8 GEMM tile | Clocked | 0.0260..0.0323 | 237..237 | `qgemm` | 20.540 | 4 | 2.1580e9 | 0.170..0.170 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | hybrid bonds | INT8 GEMM tile | Gated | 0.0068..0.0075 | 256..256 | `qgemm` | 20.540 | 4 | 2.1580e9 | 0.183..0.183 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | TSV array | INT8 GEMM tile | Clocked | 0.0260..0.0323 | 53..53 | `qgemm` | 20.540 | 4 | 2.1580e9 | 0.038..0.038 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | TSV array | INT8 GEMM tile | Gated | 0.0068..0.0075 | 74..74 | `qgemm` | 20.540 | 4 | 2.1580e9 | 0.053..0.053 |

Assumptions [I]:

- `assume pe-area`: one PE occupies RECANT_CORE_AREA_SCALE (2.5) x Baseline A's placed core area (recant_energy::scenario), not laid out
- `assume stack-thermal-limit`: the 3D stack removes at most STACK_THERMAL_LIMIT_W_PER_CM2 (100 W/cm2) of footprint through a cold plate on one face

## App 1: grid_phasor_monitor (#45)

One grid cycle = Q15 FFT + Harmonic detector + ChaCha20 + CRC-32 once each, priced by the ledger at every η of the set; Baseline A = the exact sum of the matching Baseline A rows of Q15 FFT + ChaCha20 + CRC-32 (one sum per CRC-32 row). Ratio = the array's energy over Baseline A's. Harmonic detector: IEEE 519-2014 Table 1 on the FFT stage's own array output (Baseline A's FFT input; the runs are straight-line, so their price does not depend on the data), harmonics 1..=10 of bin 1 [I] (THD to the 10th, not the 50th: at most the standard's), class V ≤ 1.0 kV [I] (den·P > num·P_1 in exact 64-bit integers: individual 1/400, THD 4/625): one run of 10 power lanes (re² + im²) and one decision lane, each bit-exact with `recant_workloads::harmonic::detect`, reversible and clean (574 cycles). Baseline A has no harmonic detector row: the grid cycle includes the detector and Baseline A's sum does not, so every ratio is conservative against the array [I].

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FFT (nJ) | Harmonic detector (nJ) | ChaCha20 (nJ) | CRC-32 (nJ) | Grid cycle (nJ) | Baseline A | Baseline A (nJ) | Ratio |
|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 254.842..337.678 | 49.536..65.637 | 39.698..52.601 | 248.888..329.788 | 592.963..785.705 | `fft + chacha20 + crc32` | 895.375 | 0.6623..0.8775 |
| Clocked | 0.9455 | 254.842..337.678 | 49.536..65.637 | 39.698..52.601 | 248.888..329.788 | 592.963..785.705 | `fft + chacha20 + crc32_table` | 843.954 | 0.7026..0.9310 |
| Clocked | 0.977 | 115.459..155.606 | 22.443..30.246 | 17.986..24.239 | 112.762..151.970 | 268.650..362.061 | `fft + chacha20 + crc32` | 895.375 | 0.3000..0.4044 |
| Clocked | 0.977 | 115.459..155.606 | 22.443..30.246 | 17.986..24.239 | 112.762..151.970 | 268.650..362.061 | `fft + chacha20 + crc32_table` | 843.954 | 0.3183..0.4290 |
| Clocked | 0.9836 | 86.255..117.457 | 16.766..22.831 | 13.436..18.297 | 84.240..114.713 | 200.698..273.297 | `fft + chacha20 + crc32` | 895.375 | 0.2241..0.3052 |
| Clocked | 0.9836 | 86.255..117.457 | 16.766..22.831 | 13.436..18.297 | 84.240..114.713 | 200.698..273.297 | `fft + chacha20 + crc32_table` | 843.954 | 0.2378..0.3238 |
| Gated | 0.9455 | 47.663..53.129 | 2.351..2.634 | 2.286..2.521 | 6.066..6.523 | 58.367..64.807 | `fft + chacha20 + crc32` | 895.375 | 0.0652..0.0724 |
| Gated | 0.9455 | 47.663..53.129 | 2.351..2.634 | 2.286..2.521 | 6.066..6.523 | 58.367..64.807 | `fft + chacha20 + crc32_table` | 843.954 | 0.0692..0.0768 |
| Gated | 0.977 | 22.119..24.579 | 1.333..1.464 | 1.173..1.278 | 2.967..3.162 | 27.592..30.483 | `fft + chacha20 + crc32` | 895.375 | 0.0308..0.0340 |
| Gated | 0.977 | 22.119..24.579 | 1.333..1.464 | 1.173..1.278 | 2.967..3.162 | 27.592..30.483 | `fft + chacha20 + crc32_table` | 843.954 | 0.0327..0.0361 |
| Gated | 0.9836 | 16.767..18.597 | 1.095..1.207 | 0.939..1.018 | 2.318..2.458 | 21.119..23.280 | `fft + chacha20 + crc32` | 895.375 | 0.0236..0.0260 |
| Gated | 0.9836 | 16.767..18.597 | 1.095..1.207 | 0.939..1.018 | 2.318..2.458 | 21.119..23.280 | `fft + chacha20 + crc32_table` | 843.954 | 0.0250..0.0276 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FFT (nJ) | Harmonic detector (nJ) | ChaCha20 (nJ) | CRC-32 (nJ) | Grid cycle (nJ) | Baseline A | Baseline A (nJ) | Ratio |
|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 149.321..188.614 | 29.025..36.662 | 23.260..29.381 | 145.832..184.207 | 347.439..438.864 | `fft + chacha20 + crc32` | 895.375 | 0.3880..0.4901 |
| Clocked | 0.9624 | 149.321..188.614 | 29.025..36.662 | 23.260..29.381 | 145.832..184.207 | 347.439..438.864 | `fft + chacha20 + crc32_table` | 843.954 | 0.4117..0.5200 |
| Clocked | 0.9768 | 102.893..128.010 | 20.000..24.882 | 16.028..19.941 | 100.489..125.019 | 239.410..297.851 | `fft + chacha20 + crc32` | 895.375 | 0.2674..0.3327 |
| Clocked | 0.9768 | 102.893..128.010 | 20.000..24.882 | 16.028..19.941 | 100.489..125.019 | 239.410..297.851 | `fft + chacha20 + crc32_table` | 843.954 | 0.2837..0.3529 |
| Clocked | 0.9826 | 84.193..103.600 | 16.365..20.138 | 13.115..16.138 | 82.225..101.179 | 195.898..241.055 | `fft + chacha20 + crc32` | 895.375 | 0.2188..0.2692 |
| Clocked | 0.9826 | 84.193..103.600 | 16.365..20.138 | 13.115..16.138 | 82.225..101.179 | 195.898..241.055 | `fft + chacha20 + crc32_table` | 843.954 | 0.2321..0.2856 |
| Gated | 0.9624 | 28.292..30.956 | 1.481..1.618 | 1.403..1.517 | 3.767..3.994 | 34.943..38.085 | `fft + chacha20 + crc32` | 895.375 | 0.0390..0.0425 |
| Gated | 0.9624 | 28.292..30.956 | 1.481..1.618 | 1.403..1.517 | 3.767..3.994 | 34.943..38.085 | `fft + chacha20 + crc32_table` | 843.954 | 0.0414..0.0451 |
| Gated | 0.9768 | 19.852..21.521 | 1.144..1.231 | 1.035..1.107 | 2.745..2.885 | 24.776..26.743 | `fft + chacha20 + crc32` | 895.375 | 0.0277..0.0299 |
| Gated | 0.9768 | 19.852..21.521 | 1.144..1.231 | 1.035..1.107 | 2.745..2.885 | 24.776..26.743 | `fft + chacha20 + crc32_table` | 843.954 | 0.0294..0.0317 |
| Gated | 0.9826 | 16.452..17.721 | 1.009..1.075 | 0.887..0.941 | 2.333..2.438 | 20.681..22.175 | `fft + chacha20 + crc32` | 895.375 | 0.0231..0.0248 |
| Gated | 0.9826 | 16.452..17.721 | 1.009..1.075 | 0.887..0.941 | 2.333..2.438 | 20.681..22.175 | `fft + chacha20 + crc32_table` | 843.954 | 0.0245..0.0263 |

### Harmonic detector on the test waveforms

Each `harmonic::TEST_WAVEFORMS` grid cycle (64 samples from the FFT's own cosine table; harmonics in % of a 0.8 full-scale fundamental) through the array's FFT (equal to `fft_q15`) and the detector's two runs at the first two classes, every flags word equal to the golden one (bit 0 the THD trip, bit h harmonic h's). THD (%) = 100·√(P_H/P_1), for reading only: the detector compares integers.

| Waveform | Class | P_1 | P_H (h = 2..=10) | THD (%) | Over the individual limit | Over the THD limit | Flags |
|---|---|---|---|---|---|---|---|
| clean | V ≤ 1.0 kV | 171767236 | 0 | 0.000 | none | no | `0x0000` |
| clean | 1 kV < V ≤ 69 kV | 171767236 | 0 | 0.000 | none | no | `0x0000` |
| 5th 6 % | V ≤ 1.0 kV | 171767236 | 618272 | 6.000 | h5 | no | `0x0020` |
| 5th 6 % | 1 kV < V ≤ 69 kV | 171767236 | 618272 | 6.000 | h5 | yes | `0x0021` |
| 3rd 2.5 %, 5th 4 %, 7th 2.5 % | V ≤ 1.0 kV | 171767236 | 489047 | 5.336 | none | no | `0x0000` |
| 3rd 2.5 %, 5th 4 %, 7th 2.5 % | 1 kV < V ≤ 69 kV | 171767236 | 489047 | 5.336 | h5 | yes | `0x0021` |
| 3rd 4 %, 5th 6 %, 7th 4 %, 9th 0.5 % | V ≤ 1.0 kV | 171767236 | 1172892 | 8.263 | h5 | yes | `0x0021` |
| 3rd 4 %, 5th 6 %, 7th 4 %, 9th 0.5 % | 1 kV < V ≤ 69 kV | 171767236 | 1172892 | 8.263 | h3, h5, h7 | yes | `0x00a9` |

### Continuous vs burst, one grid period at 50 Hz [I]

Assumed: the four stages' runs (the FFT, the detector's two lane runs, ChaCha20, CRC-32) back to back on one tank, configuration load not priced [I]. Tank: one #18 reference bank per rail, 8 rails (`recant_spice::bank::Design::new`, equal Q), trimmed for the burst's mean data load and ballast; stored energy, motional loss per cycle and the slowest harmonic's envelope τ from its steady state. Continuous = idle cycles × the banks' loss per cycle, a LOWER BOUND; burst = stored (drained, none recovered) + the 5-τ ring-up [I] cycles × the loss per cycle, an UPPER BOUND. Both bounds are of the banks' own loss; the rails' resistive loss in idle and ring-up cycles, the idle ballast and the array's idle energy are not priced in either. Both add the burst's ballast enables.

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 6871 | 200000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 274.937 | 7.756 | 5448 | 268.650..362.061 | 543.587..636.998 | 276.406..369.817 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 6872 | 200000 | 17.447 | 7.689 | 14 | 233.584 | 620.608 | 1045 | 5227 | yes | 120.030 | 3.651 | 5604 | 27.592..30.483 | 147.622..150.513 | 31.243..34.134 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 6871 | 20000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 13.732 | 6.485 | 6201 | 239.410..297.851 | 253.142..311.583 | 245.895..304.337 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 6872 | 20000 | 17.447 | 7.689 | 14 | 171.615 | 455.959 | 1203 | 6017 | yes | 6.113 | 3.042 | 6393 | 24.776..26.743 | 30.889..32.856 | 27.818..29.786 |

## App 3: infra_vibration_anomaly (#48)

One inference = the Q15 FIR + 73 qcnn GEMM tiles (conv1, conv2, fc) + 18 max-pooling runs (pool1, pool2; one pooled output per PE, a biased `SLTUX` and `CSWAP` per tap, uncomputed), each bit-exact with `qcnn::Cnn::trace` and reversible, priced by the ledger at every η of the set; Baseline A = `fir` + the whole network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: the configuration load of each run (the FIR, every tile and every pooling run) not priced [I]; controller-side im2col (every tile's A matrix, the fc tile's padding rows included) not priced [I]; the flatten (pool2's output read as the fc row, no arithmetic) not priced [I]; Tier-2 NVM boot load of the weights not priced [I] (452 weight bytes).

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FIR (nJ) | conv1 (nJ) | pool1 (nJ) | conv2 (nJ) | pool2 (nJ) | fc (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 182.264..241.509 | 1121.202..1485.647 | 93.894..124.414 | 270.635..358.605 | 11.737..15.552 | 31.413..41.624 | 1711.145..2267.351 | `fir + qcnn` | 14506.470 | 0.11796..0.15630 |
| Clocked | 0.9455 | 182.264..241.509 | 1121.202..1485.647 | 93.894..124.414 | 270.635..358.605 | 11.737..15.552 | 31.413..41.624 | 1711.145..2267.351 | `fir + qcnn_im2col` | 10540.758 | 0.16234..0.21510 |
| Clocked | 0.977 | 82.577..111.290 | 507.975..684.601 | 42.540..57.331 | 122.615..165.249 | 5.317..7.166 | 14.232..19.181 | 775.256..1044.818 | `fir + qcnn` | 14506.470 | 0.05344..0.07202 |
| Clocked | 0.977 | 82.577..111.290 | 507.975..684.601 | 42.540..57.331 | 122.615..165.249 | 5.317..7.166 | 14.232..19.181 | 775.256..1044.818 | `fir + qcnn_im2col` | 10540.758 | 0.07355..0.09912 |
| Clocked | 0.9836 | 61.690..84.006 | 379.489..516.763 | 31.780..43.276 | 91.601..124.736 | 3.972..5.409 | 10.632..14.478 | 579.165..788.669 | `fir + qcnn` | 14506.470 | 0.03992..0.05437 |
| Clocked | 0.9836 | 61.690..84.006 | 379.489..516.763 | 31.780..43.276 | 91.601..124.736 | 3.972..5.409 | 10.632..14.478 | 579.165..788.669 | `fir + qcnn_im2col` | 10540.758 | 0.05495..0.07482 |
| Gated | 0.9455 | 11.118..12.967 | 281.406..320.548 | 12.138..13.096 | 69.327..79.357 | 1.517..1.637 | 8.033..9.192 | 383.539..436.796 | `fir + qcnn` | 14506.470 | 0.02644..0.03011 |
| Gated | 0.9455 | 11.118..12.967 | 281.406..320.548 | 12.138..13.096 | 69.327..79.357 | 1.517..1.637 | 8.033..9.192 | 383.539..436.796 | `fir + qcnn_im2col` | 10540.758 | 0.03639..0.04144 |
| Gated | 0.977 | 5.249..6.113 | 130.446..148.434 | 6.836..7.258 | 32.070..36.695 | 0.855..0.907 | 3.717..4.251 | 179.173..203.658 | `fir + qcnn` | 14506.470 | 0.01235..0.01404 |
| Gated | 0.977 | 5.249..6.113 | 130.446..148.434 | 6.836..7.258 | 32.070..36.695 | 0.855..0.907 | 3.717..4.251 | 179.173..203.658 | `fir + qcnn_im2col` | 10540.758 | 0.01700..0.01932 |
| Gated | 0.9836 | 4.019..4.677 | 98.817..112.372 | 5.725..6.035 | 24.264..27.757 | 0.716..0.754 | 2.812..3.216 | 136.353..154.810 | `fir + qcnn` | 14506.470 | 0.00940..0.01067 |
| Gated | 0.9836 | 4.019..4.677 | 98.817..112.372 | 5.725..6.035 | 24.264..27.757 | 0.716..0.754 | 2.812..3.216 | 136.353..154.810 | `fir + qcnn_im2col` | 10540.758 | 0.01294..0.01469 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FIR (nJ) | conv1 (nJ) | pool1 (nJ) | conv2 (nJ) | pool2 (nJ) | fc (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 106.795..134.898 | 656.954..829.824 | 55.016..69.493 | 158.575..200.302 | 6.877..8.687 | 18.406..23.249 | 1002.623..1266.453 | `fir + qcnn` | 14506.470 | 0.06912..0.08730 |
| Clocked | 0.9624 | 106.795..134.898 | 656.954..829.824 | 55.016..69.493 | 158.575..200.302 | 6.877..8.687 | 18.406..23.249 | 1002.623..1266.453 | `fir + qcnn_im2col` | 10540.758 | 0.09512..0.12015 |
| Clocked | 0.9768 | 73.590..91.553 | 452.687..563.191 | 37.910..47.164 | 109.269..135.943 | 4.739..5.895 | 12.683..15.779 | 690.878..859.525 | `fir + qcnn` | 14506.470 | 0.04763..0.05925 |
| Clocked | 0.9768 | 73.590..91.553 | 452.687..563.191 | 37.910..47.164 | 109.269..135.943 | 4.739..5.895 | 12.683..15.779 | 690.878..859.525 | `fir + qcnn_im2col` | 10540.758 | 0.06554..0.08154 |
| Clocked | 0.9826 | 60.215..74.095 | 370.413..455.797 | 31.020..38.170 | 89.410..110.020 | 3.877..4.771 | 10.378..12.770 | 565.313..695.624 | `fir + qcnn` | 14506.470 | 0.03897..0.04795 |
| Clocked | 0.9826 | 60.215..74.095 | 370.413..455.797 | 31.020..38.170 | 89.410..110.020 | 3.877..4.771 | 10.378..12.770 | 565.313..695.624 | `fir + qcnn_im2col` | 10540.758 | 0.05363..0.06599 |
| Gated | 0.9624 | 6.687..7.576 | 166.707..185.643 | 7.547..8.017 | 41.045..45.891 | 0.943..1.002 | 4.756..5.316 | 227.685..253.446 | `fir + qcnn` | 14506.470 | 0.01570..0.01747 |
| Gated | 0.9624 | 6.687..7.576 | 166.707..185.643 | 7.547..8.017 | 41.045..45.891 | 0.943..1.002 | 4.756..5.316 | 227.685..253.446 | `fir + qcnn_im2col` | 10540.758 | 0.02160..0.02404 |
| Gated | 0.9768 | 4.744..5.306 | 116.779..128.711 | 5.796..6.090 | 28.720..31.776 | 0.725..0.761 | 3.328..3.682 | 160.092..176.325 | `fir + qcnn` | 14506.470 | 0.01104..0.01215 |
| Gated | 0.9768 | 4.744..5.306 | 116.779..128.711 | 5.796..6.090 | 28.720..31.776 | 0.725..0.761 | 3.328..3.682 | 160.092..176.325 | `fir + qcnn_im2col` | 10540.758 | 0.01519..0.01673 |
| Gated | 0.9826 | 3.961..4.392 | 96.670..105.779 | 5.091..5.313 | 23.756..26.091 | 0.636..0.664 | 2.753..3.023 | 132.867..145.263 | `fir + qcnn` | 14506.470 | 0.00916..0.01001 |
| Gated | 0.9826 | 3.961..4.392 | 96.670..105.779 | 5.091..5.313 | 23.756..26.091 | 0.636..0.664 | 2.753..3.023 | 132.867..145.263 | `fir + qcnn_im2col` | 10540.758 | 0.01261..0.01378 |

### Continuous vs burst, one inference at 1 Hz [I]

Assumed: the FIR, every tile and every pooling run back to back on one tank, configuration load not priced [I]. Tank: one #18 reference bank per rail, 8 rails (`recant_spice::bank::Design::new`, equal Q), trimmed for the burst's mean data load and ballast; stored energy, motional loss per cycle and the slowest harmonic's envelope τ from its steady state. Continuous = idle cycles × the banks' loss per cycle, a LOWER BOUND; burst = stored (drained, none recovered) + the 5-τ ring-up [I] cycles × the loss per cycle, an UPPER BOUND. Both bounds are of the banks' own loss; the rails' resistive loss in idle and ring-up cycles, the idle ballast and the array's idle energy are not priced in either. Both add the burst's ballast enables.

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 19828 | 10000000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 14207.717 | 7.756 | 5448 | 775.256..1044.818 | 14982.972..15252.535 | 783.012..1052.575 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 19828 | 10000000 | 20.311 | 16.345 | 14 | 264.804 | 706.253 | 1036 | 5181 | yes | 7049.498 | 4.900 | 5556 | 179.173..203.658 | 7228.670..7253.156 | 184.073..208.558 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 19828 | 1000000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 1025.174 | 6.485 | 6201 | 690.878..859.525 | 1716.051..1884.699 | 697.363..866.010 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 19828 | 1000000 | 20.311 | 16.345 | 14 | 194.554 | 518.882 | 1196 | 5980 | yes | 509.310 | 4.015 | 6355 | 160.092..176.325 | 669.403..685.636 | 164.107..180.340 |

## App 3 on `digits_cnn1d_qdq.onnx` (#48, #951)

One inference = the Q15 FIR + 11 GEMM tiles + 4 pool and Add runs of the ONNX model (each bit-exact with `recant_onnx` and ONNX Runtime 1.32.0, and reversible), priced by the ledger at every η of the set; Baseline A = `fir` + its own network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: the configuration load of each run (the FIR, every tile and every pool or Add run) not priced [I]; controller-side im2col (every Conv tile's A matrix) and the padding rows and channels of every tile not priced [I]; the skip value held off the array between its two readers and the Flatten (a reading order) not priced [I]; each stage the stage table marks controller-side, with its reason, not priced [I]; Tier-2 NVM boot load of the weights not priced [I]; the model-architecture comparison (this ONNX model on the array against Baseline A's `qcnn`) [I] (660 int8 weight bytes).

| Stage | Accumulators | ℓ | m | r |
|---|---|---|---|---|
| 0 | -22927..=49837 | 6 | 738153 | 1 |
| 2 | -144899..=161325 | 6 | 451191 | 1 |

| Stage | Op | Outputs | Runs | On the array |
|---|---|---|---|---|
| 1 | MaxPool | 64 | 4 | signed max: a biased `SLTUX` and `CSWAP` per tap |

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | MaxPool (nJ) | AvgPool (nJ) | Add (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 182.264..241.509 | 101.488..134.477 | 144.983..192.110 | 12.427..16.467 | 0.000..0.000 | 0.000..0.000 | 441.163..584.562 | `fir + qcnn` | 14506.470 | 0.03041..0.04030 |
| Clocked | 0.9455 | 182.264..241.509 | 101.488..134.477 | 144.983..192.110 | 12.427..16.467 | 0.000..0.000 | 0.000..0.000 | 441.163..584.562 | `fir + qcnn_im2col` | 10540.758 | 0.04185..0.05546 |
| Clocked | 0.977 | 82.577..111.290 | 45.980..61.968 | 65.686..88.526 | 5.630..7.588 | 0.000..0.000 | 0.000..0.000 | 199.874..269.372 | `fir + qcnn` | 14506.470 | 0.01378..0.01857 |
| Clocked | 0.977 | 82.577..111.290 | 45.980..61.968 | 65.686..88.526 | 5.630..7.588 | 0.000..0.000 | 0.000..0.000 | 199.874..269.372 | `fir + qcnn_im2col` | 10540.758 | 0.01896..0.02556 |
| Clocked | 0.9836 | 61.690..84.006 | 34.350..46.776 | 49.072..66.823 | 4.206..5.728 | 0.000..0.000 | 0.000..0.000 | 149.319..203.332 | `fir + qcnn` | 14506.470 | 0.01029..0.01402 |
| Clocked | 0.9836 | 61.690..84.006 | 34.350..46.776 | 49.072..66.823 | 4.206..5.728 | 0.000..0.000 | 0.000..0.000 | 149.319..203.332 | `fir + qcnn_im2col` | 10540.758 | 0.01417..0.01929 |
| Gated | 0.9455 | 11.118..12.967 | 21.851..25.172 | 31.591..36.701 | 1.578..1.662 | 0.000..0.000 | 0.000..0.000 | 66.137..76.502 | `fir + qcnn` | 14506.470 | 0.00456..0.00527 |
| Gated | 0.9455 | 11.118..12.967 | 21.851..25.172 | 31.591..36.701 | 1.578..1.662 | 0.000..0.000 | 0.000..0.000 | 66.137..76.502 | `fir + qcnn_im2col` | 10540.758 | 0.00627..0.00726 |
| Gated | 0.977 | 5.249..6.113 | 10.367..11.908 | 14.673..17.053 | 1.132..1.170 | 0.000..0.000 | 0.000..0.000 | 31.420..36.244 | `fir + qcnn` | 14506.470 | 0.00217..0.00250 |
| Gated | 0.977 | 5.249..6.113 | 10.367..11.908 | 14.673..17.053 | 1.132..1.170 | 0.000..0.000 | 0.000..0.000 | 31.420..36.244 | `fir + qcnn_im2col` | 10540.758 | 0.00298..0.00344 |
| Gated | 0.9836 | 4.019..4.677 | 7.960..9.129 | 11.128..12.936 | 0.939..1.008 | 0.000..0.000 | 0.000..0.000 | 24.046..27.750 | `fir + qcnn` | 14506.470 | 0.00166..0.00191 |
| Gated | 0.9836 | 4.019..4.677 | 7.960..9.129 | 11.128..12.936 | 0.939..1.008 | 0.000..0.000 | 0.000..0.000 | 24.046..27.750 | `fir + qcnn_im2col` | 10540.758 | 0.00228..0.00263 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | MaxPool (nJ) | AvgPool (nJ) | Add (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 106.795..134.898 | 59.466..75.113 | 84.951..107.305 | 7.282..9.198 | 0.000..0.000 | 0.000..0.000 | 258.493..326.513 | `fir + qcnn` | 14506.470 | 0.01782..0.02251 |
| Clocked | 0.9624 | 106.795..134.898 | 59.466..75.113 | 84.951..107.305 | 7.282..9.198 | 0.000..0.000 | 0.000..0.000 | 258.493..326.513 | `fir + qcnn_im2col` | 10540.758 | 0.02452..0.03098 |
| Clocked | 0.9768 | 73.590..91.553 | 40.976..50.978 | 58.537..72.826 | 5.017..6.242 | 0.000..0.000 | 0.000..0.000 | 178.120..221.600 | `fir + qcnn` | 14506.470 | 0.01228..0.01528 |
| Clocked | 0.9768 | 73.590..91.553 | 40.976..50.978 | 58.537..72.826 | 5.017..6.242 | 0.000..0.000 | 0.000..0.000 | 178.120..221.600 | `fir + qcnn_im2col` | 10540.758 | 0.01690..0.02102 |
| Clocked | 0.9826 | 60.215..74.095 | 33.529..41.257 | 47.898..58.939 | 4.106..5.052 | 0.000..0.000 | 0.000..0.000 | 145.748..179.344 | `fir + qcnn` | 14506.470 | 0.01005..0.01236 |
| Clocked | 0.9826 | 60.215..74.095 | 33.529..41.257 | 47.898..58.939 | 4.106..5.052 | 0.000..0.000 | 0.000..0.000 | 145.748..179.344 | `fir + qcnn_im2col` | 10540.758 | 0.01383..0.01701 |
| Gated | 0.9624 | 6.687..7.576 | 13.013..14.614 | 18.726..21.186 | 1.047..1.088 | 0.000..0.000 | 0.000..0.000 | 39.472..44.464 | `fir + qcnn` | 14506.470 | 0.00272..0.00307 |
| Gated | 0.9624 | 6.687..7.576 | 13.013..14.614 | 18.726..21.186 | 1.047..1.088 | 0.000..0.000 | 0.000..0.000 | 39.472..44.464 | `fir + qcnn_im2col` | 10540.758 | 0.00374..0.00422 |
| Gated | 0.9768 | 4.744..5.306 | 9.212..10.224 | 13.125..14.681 | 0.899..0.925 | 0.000..0.000 | 0.000..0.000 | 27.981..31.136 | `fir + qcnn` | 14506.470 | 0.00193..0.00215 |
| Gated | 0.9768 | 4.744..5.306 | 9.212..10.224 | 13.125..14.681 | 0.899..0.925 | 0.000..0.000 | 0.000..0.000 | 27.981..31.136 | `fir + qcnn_im2col` | 10540.758 | 0.00265..0.00295 |
| Gated | 0.9826 | 3.961..4.392 | 7.682..8.456 | 10.869..12.060 | 0.840..0.860 | 0.000..0.000 | 0.000..0.000 | 23.352..25.768 | `fir + qcnn` | 14506.470 | 0.00161..0.00178 |
| Gated | 0.9826 | 3.961..4.392 | 7.682..8.456 | 10.869..12.060 | 0.840..0.860 | 0.000..0.000 | 0.000..0.000 | 23.352..25.768 | `fir + qcnn_im2col` | 10540.758 | 0.00222..0.00244 |

### Continuous vs burst, one inference at 1 Hz [I]

Assumed: the FIR, every tile and every pool or Add run back to back on one tank, configuration load not priced [I]; the tank model of App 3 (`apps_tank`).

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 5112 | 10000000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 14228.666 | 7.756 | 5448 | 199.874..269.372 | 14428.541..14498.038 | 207.631..277.129 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 5112 | 10000000 | 16.597 | 10.110 | 14 | 224.687 | 596.235 | 1049 | 5244 | yes | 5959.742 | 3.788 | 5621 | 31.420..36.244 | 5991.162..5995.986 | 35.208..40.032 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 5112 | 1000000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 1040.566 | 6.485 | 6201 | 178.120..221.600 | 1218.686..1262.166 | 184.605..228.086 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 5112 | 1000000 | 16.597 | 10.110 | 14 | 165.076 | 438.052 | 1206 | 6029 | yes | 436.134 | 3.127 | 6406 | 27.981..31.136 | 464.114..467.270 | 31.107..34.263 |

## App 3 on `digits_cnn2d_qdq.onnx` (#48, #951)

One inference = the Q15 FIR + 19 GEMM tiles + 4 pool and Add runs of the ONNX model (each bit-exact with `recant_onnx` and ONNX Runtime 1.32.0, and reversible), priced by the ledger at every η of the set; Baseline A = `fir` + its own network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: the configuration load of each run (the FIR, every tile and every pool or Add run) not priced [I]; controller-side im2col (every Conv tile's A matrix) and the padding rows and channels of every tile not priced [I]; the skip value held off the array between its two readers and the Flatten (a reading order) not priced [I]; each stage the stage table marks controller-side, with its reason, not priced [I]; Tier-2 NVM boot load of the weights not priced [I]; the model-architecture comparison (this ONNX model on the array against Baseline A's `qcnn`) [I] (676 int8 weight bytes).

| Stage | Accumulators | ℓ | m | r |
|---|---|---|---|---|
| 0 | -45202..=67817 | 3 | 4359437 | 1 |
| 2 | -177443..=150997 | 4 | 2683351 | 1 |

| Stage | Op | Outputs | Runs | On the array |
|---|---|---|---|---|
| 1 | MaxPool | 64 | 4 | signed max: a biased `SLTUX` and `CSWAP` per tap |

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | MaxPool (nJ) | AvgPool (nJ) | Add (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 182.264..241.509 | 241.638..320.183 | 144.983..192.110 | 23.473..31.103 | 0.000..0.000 | 0.000..0.000 | 592.359..784.905 | `fir + qcnn` | 14506.470 | 0.04083..0.05411 |
| Clocked | 0.9455 | 182.264..241.509 | 241.638..320.183 | 144.983..192.110 | 23.473..31.103 | 0.000..0.000 | 0.000..0.000 | 592.359..784.905 | `fir + qcnn_im2col` | 10540.758 | 0.05620..0.07446 |
| Clocked | 0.977 | 82.577..111.290 | 109.477..147.543 | 65.686..88.526 | 10.635..14.333 | 0.000..0.000 | 0.000..0.000 | 268.376..361.692 | `fir + qcnn` | 14506.470 | 0.01850..0.02493 |
| Clocked | 0.977 | 82.577..111.290 | 109.477..147.543 | 65.686..88.526 | 10.635..14.333 | 0.000..0.000 | 0.000..0.000 | 268.376..361.692 | `fir + qcnn_im2col` | 10540.758 | 0.02546..0.03431 |
| Clocked | 0.9836 | 61.690..84.006 | 81.786..111.371 | 49.072..66.823 | 7.945..10.819 | 0.000..0.000 | 0.000..0.000 | 200.494..273.019 | `fir + qcnn` | 14506.470 | 0.01382..0.01882 |
| Clocked | 0.9836 | 61.690..84.006 | 81.786..111.371 | 49.072..66.823 | 7.945..10.819 | 0.000..0.000 | 0.000..0.000 | 200.494..273.019 | `fir + qcnn_im2col` | 10540.758 | 0.01902..0.02590 |
| Gated | 0.9455 | 11.118..12.967 | 52.161..60.202 | 31.591..36.701 | 3.034..3.274 | 0.000..0.000 | 0.000..0.000 | 97.904..113.143 | `fir + qcnn` | 14506.470 | 0.00675..0.00780 |
| Gated | 0.9455 | 11.118..12.967 | 52.161..60.202 | 31.591..36.701 | 3.034..3.274 | 0.000..0.000 | 0.000..0.000 | 97.904..113.143 | `fir + qcnn_im2col` | 10540.758 | 0.00929..0.01073 |
| Gated | 0.977 | 5.249..6.113 | 24.633..28.368 | 14.673..17.053 | 1.709..1.815 | 0.000..0.000 | 0.000..0.000 | 46.263..53.349 | `fir + qcnn` | 14506.470 | 0.00319..0.00368 |
| Gated | 0.977 | 5.249..6.113 | 24.633..28.368 | 14.673..17.053 | 1.709..1.815 | 0.000..0.000 | 0.000..0.000 | 46.263..53.349 | `fir + qcnn_im2col` | 10540.758 | 0.00439..0.00506 |
| Gated | 0.9836 | 4.019..4.677 | 18.865..21.698 | 11.128..12.936 | 1.431..1.509 | 0.000..0.000 | 0.000..0.000 | 35.443..40.820 | `fir + qcnn` | 14506.470 | 0.00244..0.00281 |
| Gated | 0.9836 | 4.019..4.677 | 18.865..21.698 | 11.128..12.936 | 1.431..1.509 | 0.000..0.000 | 0.000..0.000 | 35.443..40.820 | `fir + qcnn_im2col` | 10540.758 | 0.00336..0.00387 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | MaxPool (nJ) | AvgPool (nJ) | Add (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 106.795..134.898 | 141.585..178.841 | 84.951..107.305 | 13.754..17.373 | 0.000..0.000 | 0.000..0.000 | 347.085..438.417 | `fir + qcnn` | 14506.470 | 0.02393..0.03022 |
| Clocked | 0.9624 | 106.795..134.898 | 141.585..178.841 | 84.951..107.305 | 13.754..17.373 | 0.000..0.000 | 0.000..0.000 | 347.085..438.417 | `fir + qcnn_im2col` | 10540.758 | 0.03293..0.04159 |
| Clocked | 0.9768 | 73.590..91.553 | 97.562..121.377 | 58.537..72.826 | 9.477..11.791 | 0.000..0.000 | 0.000..0.000 | 239.166..297.548 | `fir + qcnn` | 14506.470 | 0.01649..0.02051 |
| Clocked | 0.9768 | 73.590..91.553 | 97.562..121.377 | 58.537..72.826 | 9.477..11.791 | 0.000..0.000 | 0.000..0.000 | 239.166..297.548 | `fir + qcnn_im2col` | 10540.758 | 0.02269..0.02823 |
| Clocked | 0.9826 | 60.215..74.095 | 79.830..98.232 | 47.898..58.939 | 7.755..9.543 | 0.000..0.000 | 0.000..0.000 | 195.699..240.809 | `fir + qcnn` | 14506.470 | 0.01349..0.01660 |
| Clocked | 0.9826 | 60.215..74.095 | 79.830..98.232 | 47.898..58.939 | 7.755..9.543 | 0.000..0.000 | 0.000..0.000 | 195.699..240.809 | `fir + qcnn_im2col` | 10540.758 | 0.01857..0.02285 |
| Gated | 0.9624 | 6.687..7.576 | 31.032..34.907 | 18.726..21.186 | 1.887..2.004 | 0.000..0.000 | 0.000..0.000 | 58.332..65.673 | `fir + qcnn` | 14506.470 | 0.00402..0.00453 |
| Gated | 0.9624 | 6.687..7.576 | 31.032..34.907 | 18.726..21.186 | 1.887..2.004 | 0.000..0.000 | 0.000..0.000 | 58.332..65.673 | `fir + qcnn_im2col` | 10540.758 | 0.00553..0.00623 |
| Gated | 0.9768 | 4.744..5.306 | 21.922..24.370 | 13.125..14.681 | 1.449..1.522 | 0.000..0.000 | 0.000..0.000 | 41.239..45.879 | `fir + qcnn` | 14506.470 | 0.00284..0.00316 |
| Gated | 0.9768 | 4.744..5.306 | 21.922..24.370 | 13.125..14.681 | 1.449..1.522 | 0.000..0.000 | 0.000..0.000 | 41.239..45.879 | `fir + qcnn_im2col` | 10540.758 | 0.00391..0.00435 |
| Gated | 0.9826 | 3.961..4.392 | 18.252..20.126 | 10.869..12.060 | 1.273..1.328 | 0.000..0.000 | 0.000..0.000 | 34.355..37.907 | `fir + qcnn` | 14506.470 | 0.00237..0.00261 |
| Gated | 0.9826 | 3.961..4.392 | 18.252..20.126 | 10.869..12.060 | 1.273..1.328 | 0.000..0.000 | 0.000..0.000 | 34.355..37.907 | `fir + qcnn_im2col` | 10540.758 | 0.00326..0.00360 |

### Continuous vs burst, one inference at 1 Hz [I]

Assumed: the FIR, every tile and every pool or Add run back to back on one tank, configuration load not priced [I]; the tank model of App 3 (`apps_tank`).

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 6864 | 10000000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 14226.172 | 7.756 | 5448 | 268.376..361.692 | 14494.548..14587.864 | 276.132..369.449 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 6864 | 10000000 | 16.597 | 11.271 | 14 | 224.687 | 596.235 | 1049 | 5244 | yes | 5958.795 | 3.886 | 5621 | 46.263..53.349 | 6005.059..6012.144 | 50.149..57.234 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 6864 | 1000000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 1038.733 | 6.485 | 6201 | 239.166..297.548 | 1277.899..1336.281 | 245.651..304.033 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 6864 | 1000000 | 16.597 | 11.271 | 14 | 165.076 | 438.052 | 1206 | 6029 | yes | 435.438 | 3.199 | 6406 | 41.239..45.879 | 476.678..481.317 | 44.438..49.078 |

## App 3 on `digits_resnet1d_qdq.onnx` (#48, #951)

One inference = the Q15 FIR + 35 GEMM tiles + 8 pool and Add runs of the ONNX model (each bit-exact with `recant_onnx` and ONNX Runtime 1.32.0, and reversible), priced by the ledger at every η of the set; Baseline A = `fir` + its own network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: the configuration load of each run (the FIR, every tile and every pool or Add run) not priced [I]; controller-side im2col (every Conv tile's A matrix) and the padding rows and channels of every tile not priced [I]; the skip value held off the array between its two readers and the Flatten (a reading order) not priced [I]; each stage the stage table marks controller-side, with its reason, not priced [I]; Tier-2 NVM boot load of the weights not priced [I]; the model-architecture comparison (this ONNX model on the array against Baseline A's `qcnn`) [I] (658 int8 weight bytes).

| Stage | Accumulators | ℓ | m | r |
|---|---|---|---|---|
| 0 | -17331..=32279 | 4 | 4253071 | 1 |
| 1 | -28372..=42506 | 4 | 2396945 | 1 |
| 4 | -151739..=168832 | 7 | 290695 | 1 |

| Stage | Op | Outputs | Runs | On the array |
|---|---|---|---|---|
| 2 | Add | 128 | 8 | ℓ 3 m_a 1094223744 m_b 276362816 c -300042647040 r 1 (all 65,536 pairs) |
| 3 | AvgPool | 64 | 0 | no: controller-side, not priced [I]: key (2, 2): ORT's f32 window sum at input scale 0.03854833 is not a function of the int8 window sum (82 of 511 sums give two outputs, first a + b = -121: (-128, 7) → -60, (-116, -5) → -61); it is symmetric in the taps, so no monotone map of a·α + b·β, which would be constant on each line a + b = s, is exact |

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | MaxPool (nJ) | AvgPool (nJ) | Add (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 182.264..241.509 | 396.287..525.100 | 144.983..192.110 | 0.000..0.000 | 0.000..0.000 | 71.111..94.225 | 794.645..1052.943 | `fir + qcnn` | 14506.470 | 0.05478..0.07258 |
| Clocked | 0.9455 | 182.264..241.509 | 396.287..525.100 | 144.983..192.110 | 0.000..0.000 | 0.000..0.000 | 71.111..94.225 | 794.645..1052.943 | `fir + qcnn_im2col` | 10540.758 | 0.07539..0.09989 |
| Clocked | 0.977 | 82.577..111.290 | 179.543..241.971 | 65.686..88.526 | 0.000..0.000 | 0.000..0.000 | 32.218..43.420 | 360.024..485.207 | `fir + qcnn` | 14506.470 | 0.02482..0.03345 |
| Clocked | 0.977 | 82.577..111.290 | 179.543..241.971 | 65.686..88.526 | 0.000..0.000 | 0.000..0.000 | 32.218..43.420 | 360.024..485.207 | `fir + qcnn_im2col` | 10540.758 | 0.03416..0.04603 |
| Clocked | 0.9836 | 61.690..84.006 | 134.130..182.649 | 49.072..66.823 | 0.000..0.000 | 0.000..0.000 | 24.069..32.775 | 268.961..366.253 | `fir + qcnn` | 14506.470 | 0.01854..0.02525 |
| Clocked | 0.9836 | 61.690..84.006 | 134.130..182.649 | 49.072..66.823 | 0.000..0.000 | 0.000..0.000 | 24.069..32.775 | 268.961..366.253 | `fir + qcnn_im2col` | 10540.758 | 0.02552..0.03475 |
| Gated | 0.9455 | 11.118..12.967 | 85.287..98.225 | 31.591..36.701 | 0.000..0.000 | 0.000..0.000 | 18.356..21.076 | 146.352..168.968 | `fir + qcnn` | 14506.470 | 0.01009..0.01165 |
| Gated | 0.9455 | 11.118..12.967 | 85.287..98.225 | 31.591..36.701 | 0.000..0.000 | 0.000..0.000 | 18.356..21.076 | 146.352..168.968 | `fir + qcnn_im2col` | 10540.758 | 0.01388..0.01603 |
| Gated | 0.977 | 5.249..6.113 | 40.491..46.496 | 14.673..17.053 | 0.000..0.000 | 0.000..0.000 | 8.541..9.799 | 68.954..79.461 | `fir + qcnn` | 14506.470 | 0.00475..0.00548 |
| Gated | 0.977 | 5.249..6.113 | 40.491..46.496 | 14.673..17.053 | 0.000..0.000 | 0.000..0.000 | 8.541..9.799 | 68.954..79.461 | `fir + qcnn_im2col` | 10540.758 | 0.00654..0.00754 |
| Gated | 0.9836 | 4.019..4.677 | 31.106..35.657 | 11.128..12.936 | 0.000..0.000 | 0.000..0.000 | 6.485..7.436 | 52.737..60.707 | `fir + qcnn` | 14506.470 | 0.00364..0.00418 |
| Gated | 0.9836 | 4.019..4.677 | 31.106..35.657 | 11.128..12.936 | 0.000..0.000 | 0.000..0.000 | 6.485..7.436 | 52.737..60.707 | `fir + qcnn_im2col` | 10540.758 | 0.00500..0.00576 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | MaxPool (nJ) | AvgPool (nJ) | Add (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 106.795..134.898 | 232.199..293.300 | 84.951..107.305 | 0.000..0.000 | 0.000..0.000 | 41.666..52.630 | 465.612..588.133 | `fir + qcnn` | 14506.470 | 0.03210..0.04054 |
| Clocked | 0.9624 | 106.795..134.898 | 232.199..293.300 | 84.951..107.305 | 0.000..0.000 | 0.000..0.000 | 41.666..52.630 | 465.612..588.133 | `fir + qcnn_im2col` | 10540.758 | 0.04417..0.05580 |
| Clocked | 0.9768 | 73.590..91.553 | 160.002..199.059 | 58.537..72.826 | 0.000..0.000 | 0.000..0.000 | 28.711..35.720 | 320.839..399.158 | `fir + qcnn` | 14506.470 | 0.02212..0.02752 |
| Clocked | 0.9768 | 73.590..91.553 | 160.002..199.059 | 58.537..72.826 | 0.000..0.000 | 0.000..0.000 | 28.711..35.720 | 320.839..399.158 | `fir + qcnn_im2col` | 10540.758 | 0.03044..0.03787 |
| Clocked | 0.9826 | 60.215..74.095 | 130.922..161.101 | 47.898..58.939 | 0.000..0.000 | 0.000..0.000 | 23.493..28.908 | 262.528..323.043 | `fir + qcnn` | 14506.470 | 0.01810..0.02227 |
| Clocked | 0.9826 | 60.215..74.095 | 130.922..161.101 | 47.898..58.939 | 0.000..0.000 | 0.000..0.000 | 23.493..28.908 | 262.528..323.043 | `fir + qcnn_im2col` | 10540.758 | 0.02491..0.03065 |
| Gated | 0.9624 | 6.687..7.576 | 50.801..57.038 | 18.726..21.186 | 0.000..0.000 | 0.000..0.000 | 10.880..12.193 | 87.093..97.992 | `fir + qcnn` | 14506.470 | 0.00600..0.00676 |
| Gated | 0.9624 | 6.687..7.576 | 50.801..57.038 | 18.726..21.186 | 0.000..0.000 | 0.000..0.000 | 10.880..12.193 | 87.093..97.992 | `fir + qcnn_im2col` | 10540.758 | 0.00826..0.00930 |
| Gated | 0.9768 | 4.744..5.306 | 35.976..39.916 | 13.125..14.681 | 0.000..0.000 | 0.000..0.000 | 7.633..8.461 | 61.477..68.364 | `fir + qcnn` | 14506.470 | 0.00424..0.00471 |
| Gated | 0.9768 | 4.744..5.306 | 35.976..39.916 | 13.125..14.681 | 0.000..0.000 | 0.000..0.000 | 7.633..8.461 | 61.477..68.364 | `fir + qcnn_im2col` | 10540.758 | 0.00583..0.00649 |
| Gated | 0.9826 | 3.961..4.392 | 30.005..33.019 | 10.869..12.060 | 0.000..0.000 | 0.000..0.000 | 6.325..6.958 | 51.160..56.430 | `fir + qcnn` | 14506.470 | 0.00353..0.00389 |
| Gated | 0.9826 | 3.961..4.392 | 30.005..33.019 | 10.869..12.060 | 0.000..0.000 | 0.000..0.000 | 6.325..6.958 | 51.160..56.430 | `fir + qcnn_im2col` | 10540.758 | 0.00485..0.00535 |

### Continuous vs burst, one inference at 1 Hz [I]

Assumed: the FIR, every tile and every pool or Add run back to back on one tank, configuration load not priced [I]; the tank model of App 3 (`apps_tank`).

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 9208 | 10000000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 14222.835 | 7.756 | 5448 | 360.024..485.207 | 14582.859..14708.042 | 367.780..492.963 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 9208 | 10000000 | 20.917 | 12.669 | 15 | 271.642 | 725.038 | 1035 | 5173 | yes | 7244.573 | 4.896 | 5548 | 68.954..79.461 | 7313.527..7324.033 | 73.850..84.356 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 9208 | 1000000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 1036.281 | 6.485 | 6201 | 320.839..399.158 | 1357.121..1435.440 | 327.324..405.643 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 9208 | 1000000 | 20.917 | 12.669 | 15 | 199.574 | 532.683 | 1195 | 5973 | yes | 528.420 | 4.023 | 6348 | 61.477..68.364 | 589.897..596.784 | 65.500..72.387 |
