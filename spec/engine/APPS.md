<!-- GENERATED from crates/recant-engine by recant-engine-report --apps; do not edit -->
# Engine applications (Track 5): generated numbers

The engine applications of `crates/recant-engine`, each section rendered from live runs of the report kernels (every result equal to its golden function), the ONNX CNNs (bit-exact with ONNX Runtime's record, row 0) and the committed tables. `scripts/generate/all.sh` writes this file; `--check` fails if it is stale. Every energy carries its price set's label: CALIBRATED where #23's gate is closed at the set's pick (`stage2-10MHz`), UNCALIBRATED where it is open (`stage2-1MHz`); a CALIBRATED set keeps every [I] input, each set's listed below; [I] marks an input or assumption, `not priced [I]` work outside the ledger.

Price sets:

- `stage2-10MHz`: CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: class forward, class uncompute, class burn, class park, class control, assume levels-7/4, assume held-bits, assume adder-per-step, assume step-per-cycle, assume bank-20pF, assume bank-driver, assume bank-controller, assume bank-class-loads, assume ideal-drivers, assume exch-bank-slice, assume exch-ideal-periphery, assume exch-wire-pitch
- `stage2-1MHz`: UNCALIBRATED (stage2-1MHz, sim inputs; gate open); [I]: class forward, class uncompute, class burn, class park, class memory, class control, assume levels-7/4, assume held-bits, assume adder-per-step, assume step-per-cycle, assume bank-20pF, assume bank-driver, assume bank-controller, assume bank-class-loads, assume ideal-drivers

## Index

| App | Issue | Module | Unit of work | Ledger rows | Tank rows | CALIBRATED labels | UNCALIBRATED labels | [I] marks |
|---|---|---|---|---|---|---|---|---|
| App A: orbital compute ledger | #42 | `apps_orbital` | one run of each report kernel | 28 | 0 | 1 | 1 | 3 |
| App B: 3D-stack thermal ledger | #43 | `apps_stack3d` | one report kernel per tier | 56 | 0 | 2 | 2 | 2 |
| App 1: grid_phasor_monitor | #45 | `apps_grid` | one grid cycle (Q15 FFT + ChaCha20 + CRC-32) | 12 | 4 | 3 | 3 | 3 |
| App 3: infra_vibration_anomaly (`qcnn`) | #48 | `apps_vib` | one inference (Q15 FIR + the qcnn GEMM tiles) | 12 | 4 | 3 | 3 | 7 |
| App 3 on `digits_cnn1d_qdq.onnx` | #48, #951 | `apps_vib_onnx` | one inference (Q15 FIR + the ONNX CNN's GEMM tiles) | 12 | 4 | 3 | 3 | 9 |
| App 3 on `digits_cnn2d_qdq.onnx` | #48, #951 | `apps_vib_onnx` | one inference (Q15 FIR + the ONNX CNN's GEMM tiles) | 12 | 4 | 3 | 3 | 9 |
| App 3 on `digits_resnet1d_qdq.onnx` | #48, #951 | `apps_vib_onnx` | one inference (Q15 FIR + the ONNX CNN's GEMM tiles) | 12 | 4 | 3 | 3 | 9 |

## App A: orbital compute ledger (#42)

Radiator flux 413.37 W/m² (ε = 0.9, T = 300 K, 1 face) [I]; radiator mass at 5 kg/m² [I]. Area ratio = the array's radiator over Baseline A's at Baseline A's run rate (E_engine / E_A); below 1 the array needs less radiator. `none` where no Baseline A workload does the work.

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed)), η = 0.977

| Kernel | Mode | Energy (nJ) | Runs/(s·m²) | Radiator (cm²) | Radiator (mg) | LEO upsets/day | Baseline A | Baseline A runs/(s·m²) | Matched radiator (cm²) | Baseline A radiator (cm²) | Area ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 112.762..151.970 | 2.7201e9..3.6659e9 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `crc32` | 6.7515e9 | 0.0581..0.0784 | 0.0316 | 1.842..2.482 |
| CRC-32 | Clocked | 112.762..151.970 | 2.7201e9..3.6659e9 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `crc32_table` | 4.2005e10 | 0.4027..0.5427 | 0.0351 | 11.458..15.443 |
| CRC-32 | Gated | 2.967..3.162 | 1.3074e11..1.3931e11 | 0.0002..0.0003 | 0.124..0.133 | 1.504e-3 | `crc32` | 6.7515e9 | 0.0015..0.0016 | 0.0316 | 0.048..0.052 |
| CRC-32 | Gated | 2.967..3.162 | 1.3074e11..1.3931e11 | 0.0002..0.0003 | 0.124..0.133 | 1.504e-3 | `crc32_table` | 4.2005e10 | 0.0106..0.0113 | 0.0351 | 0.302..0.321 |
| ChaCha20 quarter round | Clocked | 0.782..1.054 | 3.9224e11..5.2862e11 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | none | – | – | – | – |
| ChaCha20 quarter round | Gated | 0.168..0.180 | 2.2970e12..2.4573e12 | 0.0020..0.0022 | 1.017..1.088 | 1.504e-3 | none | – | – | – | – |
| ChaCha20 | Clocked | 17.986..24.239 | 1.7054e10..2.2983e10 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `chacha20` | 3.9286e9 | 0.0058..0.0079 | 0.0341 | 0.171..0.230 |
| ChaCha20 | Gated | 1.173..1.278 | 3.2343e11..3.5250e11 | 0.0006..0.0007 | 0.308..0.336 | 1.504e-3 | `chacha20` | 3.9286e9 | 0.0004..0.0004 | 0.0341 | 0.011..0.012 |
| Q15 FIR | Clocked | 82.577..111.290 | 3.7144e9..5.0059e9 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `fir` | 1.0241e9 | 0.0059..0.0080 | 0.0289 | 0.205..0.276 |
| Q15 FIR | Gated | 5.249..6.113 | 6.7622e10..7.8757e10 | 0.0006..0.0007 | 0.301..0.350 | 1.504e-3 | `fir` | 1.0241e9 | 0.0004..0.0004 | 0.0289 | 0.013..0.015 |
| Q15 FFT | Clocked | 115.459..155.606 | 2.6565e9..3.5802e9 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | `fft` | 5.6694e8 | 0.0048..0.0065 | 0.0304 | 0.158..0.213 |
| Q15 FFT | Gated | 22.119..24.579 | 1.6818e10..1.8688e10 | 0.0018..0.0020 | 0.906..1.007 | 1.504e-3 | `fft` | 5.6694e8 | 0.0009..0.0010 | 0.0304 | 0.030..0.034 |
| INT8 GEMM tile | Clocked | 9.853..13.279 | 3.1130e10..4.1954e10 | 0.0095..0.0127 | 4.729..6.374 | 1.504e-3 | none | – | – | – | – |
| INT8 GEMM tile | Gated | 2.549..2.907 | 1.4219e11..1.6216e11 | 0.0024..0.0028 | 1.224..1.395 | 1.504e-3 | none | – | – | – | – |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open)), η = 0.9768

| Kernel | Mode | Energy (nJ) | Runs/(s·m²) | Radiator (cm²) | Radiator (mg) | LEO upsets/day | Baseline A | Baseline A runs/(s·m²) | Matched radiator (cm²) | Baseline A radiator (cm²) | Area ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 100.489..125.019 | 3.3065e9..4.1136e9 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `crc32` | 6.7515e9 | 0.0518..0.0645 | 0.0316 | 1.641..2.042 |
| CRC-32 | Clocked | 100.489..125.019 | 3.3065e9..4.1136e9 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `crc32_table` | 4.2005e10 | 0.3589..0.4465 | 0.0351 | 10.211..12.704 |
| CRC-32 | Gated | 2.745..2.885 | 1.4328e11..1.5060e11 | 0.0000..0.0000 | 0.012..0.012 | 1.504e-3 | `crc32` | 6.7515e9 | 0.0014..0.0015 | 0.0316 | 0.045..0.047 |
| CRC-32 | Gated | 2.745..2.885 | 1.4328e11..1.5060e11 | 0.0000..0.0000 | 0.012..0.012 | 1.504e-3 | `crc32_table` | 4.2005e10 | 0.0098..0.0103 | 0.0351 | 0.279..0.293 |
| ChaCha20 quarter round | Clocked | 0.697..0.867 | 4.7679e11..5.9318e11 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | none | – | – | – | – |
| ChaCha20 quarter round | Gated | 0.151..0.159 | 2.5917e12..2.7379e12 | 0.0002..0.0002 | 0.091..0.096 | 1.504e-3 | none | – | – | – | – |
| ChaCha20 | Clocked | 16.028..19.941 | 2.0730e10..2.5790e10 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `chacha20` | 3.9286e9 | 0.0052..0.0065 | 0.0341 | 0.152..0.190 |
| ChaCha20 | Gated | 1.035..1.107 | 3.7355e11..3.9942e11 | 0.0001..0.0001 | 0.027..0.029 | 1.504e-3 | `chacha20` | 3.9286e9 | 0.0003..0.0004 | 0.0341 | 0.010..0.011 |
| Q15 FIR | Clocked | 73.590..91.553 | 4.5151e9..5.6172e9 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `fir` | 1.0241e9 | 0.0053..0.0066 | 0.0289 | 0.182..0.227 |
| Q15 FIR | Gated | 4.744..5.306 | 7.7902e10..8.7142e10 | 0.0001..0.0001 | 0.027..0.030 | 1.504e-3 | `fir` | 1.0241e9 | 0.0003..0.0004 | 0.0289 | 0.012..0.013 |
| Q15 FFT | Clocked | 102.893..128.010 | 3.2292e9..4.0175e9 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | `fft` | 5.6694e8 | 0.0043..0.0053 | 0.0304 | 0.141..0.176 |
| Q15 FFT | Gated | 19.852..21.521 | 1.9208e10..2.0823e10 | 0.0002..0.0002 | 0.081..0.088 | 1.504e-3 | `fft` | 5.6694e8 | 0.0008..0.0009 | 0.0304 | 0.027..0.030 |
| INT8 GEMM tile | Clocked | 8.781..10.924 | 3.7841e10..4.7078e10 | 0.0008..0.0010 | 0.421..0.524 | 1.504e-3 | none | – | – | – | – |
| INT8 GEMM tile | Gated | 2.282..2.519 | 1.6407e11..1.8112e11 | 0.0002..0.0002 | 0.110..0.121 | 1.504e-3 | none | – | – | – | – |

Assumptions [I]:

- `assume pe-area`: one PE occupies RECANT_CORE_AREA_SCALE (2.5) x Baseline A's placed core area (recant_energy::scenario), not laid out
- `assume radiator-areal-density`: a deployable radiator weighs RADIATOR_AREAL_DENSITY_KG_PER_M2 (5 kg/m2) of panel

## App B: 3D-stack thermal ledger (#43)

One copy of the kernel's array per tier; thermal limit 100 W/cm² of footprint [I]; up to 256 tiers. Throughput ratio = the array's stacked runs/(s·cm²) over Baseline A's. `none` where no Baseline A workload does the work.

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed)), hybrid bonds, η = 0.977

| Kernel | Mode | Tier load (pF) | W/cm² per tier | Max tiers | Limit | η_3d | Stacked runs/(s·cm²) | Baseline A | Baseline A W/cm² per tier | Baseline A tiers | Baseline A runs/(s·cm²) | Throughput ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9522 | 1.9383e8..1.9383e8 | `crc32` | 38.906 | 2 | 1.2709e9 | 0.153..0.153 |
| CRC-32 | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9522 | 1.9383e8..1.9383e8 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.022..0.022 |
| ChaCha20 quarter round | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9522 | 2.7951e10..2.7951e10 | none | – | – | – | – |
| ChaCha20 | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9522 | 1.2152e9..1.2152e9 | `chacha20` | 42.055 | 2 | 7.9937e8 | 1.520..1.520 |
| Q15 FIR | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9522 | 2.6468e8..2.6468e8 | `fir` | 35.593 | 2 | 1.7636e8 | 1.501..1.501 |
| Q15 FFT | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9522 | 1.8930e8..1.8930e8 | `fft` | 37.424 | 2 | 1.0265e8 | 1.844..1.844 |
| INT8 GEMM tile | Clocked | 39.608 | 0.2914..0.3928 | 75..75 | skew | 0.9522 | 2.2183e9..2.2183e9 | none | – | – | – | – |
| CRC-32 | Gated | 2.056 | 0.0077..0.0082 | 256..256 | tier cap | 0.9704 | 6.6161e8..6.6161e8 | `crc32` | 38.906 | 2 | 1.2709e9 | 0.521..0.521 |
| CRC-32 | Gated | 2.056 | 0.0077..0.0082 | 256..256 | tier cap | 0.9704 | 6.6161e8..6.6161e8 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.075..0.075 |
| ChaCha20 quarter round | Gated | 1.799 | 0.0627..0.0671 | 256..256 | tier cap | 0.9727 | 9.5405e10..9.5405e10 | none | – | – | – | – |
| ChaCha20 | Gated | 4.576 | 0.0190..0.0207 | 220..220 | skew | 0.9590 | 3.5647e9..3.5647e9 | `chacha20` | 42.055 | 2 | 7.9937e8 | 4.459..4.459 |
| Q15 FIR | Gated | 4.198 | 0.0185..0.0216 | 230..230 | skew | 0.9593 | 8.1170e8..8.1170e8 | `fir` | 35.593 | 2 | 1.7636e8 | 4.603..4.603 |
| Q15 FFT | Gated | 17.447 | 0.0558..0.0620 | 113..113 | skew | 0.9548 | 2.8522e8..2.8522e8 | `fft` | 37.424 | 2 | 1.0265e8 | 2.778..2.778 |
| INT8 GEMM tile | Gated | 20.311 | 0.0754..0.0860 | 105..105 | skew | 0.9542 | 3.1056e9..3.1056e9 | none | – | – | – | – |

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed)), TSV array, η = 0.977

| Kernel | Mode | Tier load (pF) | W/cm² per tier | Max tiers | Limit | η_3d | Stacked runs/(s·cm²) | Baseline A | Baseline A W/cm² per tier | Baseline A tiers | Baseline A runs/(s·cm²) | Throughput ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9585 | 4.3935e7..4.3935e7 | `crc32` | 38.906 | 2 | 1.2709e9 | 0.035..0.035 |
| CRC-32 | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9585 | 4.3935e7..4.3935e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.005..0.005 |
| ChaCha20 quarter round | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9585 | 6.3355e9..6.3355e9 | none | – | – | – | – |
| ChaCha20 | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9585 | 2.7546e8..2.7546e8 | `chacha20` | 42.055 | 2 | 7.9937e8 | 0.345..0.345 |
| Q15 FIR | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9585 | 5.9995e7..5.9995e7 | `fir` | 35.593 | 2 | 1.7636e8 | 0.340..0.340 |
| Q15 FFT | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9585 | 4.2909e7..4.2909e7 | `fft` | 37.424 | 2 | 1.0265e8 | 0.418..0.418 |
| INT8 GEMM tile | Clocked | 39.608 | 0.2914..0.3928 | 17..17 | skew | 0.9585 | 5.0282e8..5.0282e8 | none | – | – | – | – |
| CRC-32 | Gated | 2.056 | 0.0077..0.0082 | 74..74 | skew | 0.9641 | 1.9125e8..1.9125e8 | `crc32` | 38.906 | 2 | 1.2709e9 | 0.150..0.150 |
| CRC-32 | Gated | 2.056 | 0.0077..0.0082 | 74..74 | skew | 0.9641 | 1.9125e8..1.9125e8 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.022..0.022 |
| ChaCha20 quarter round | Gated | 1.799 | 0.0627..0.0671 | 79..79 | skew | 0.9650 | 2.9441e10..2.9441e10 | none | – | – | – | – |
| ChaCha20 | Gated | 4.576 | 0.0190..0.0207 | 49..49 | skew | 0.9615 | 7.9396e8..7.9396e8 | `chacha20` | 42.055 | 2 | 7.9937e8 | 0.993..0.993 |
| Q15 FIR | Gated | 4.198 | 0.0185..0.0216 | 51..51 | skew | 0.9618 | 1.7999e8..1.7999e8 | `fir` | 35.593 | 2 | 1.7636e8 | 1.021..1.021 |
| Q15 FFT | Gated | 17.447 | 0.0558..0.0620 | 25..25 | skew | 0.9597 | 6.3101e7..6.3101e7 | `fft` | 37.424 | 2 | 1.0265e8 | 0.615..0.615 |
| INT8 GEMM tile | Gated | 20.311 | 0.0754..0.0860 | 23..23 | skew | 0.9599 | 6.8028e8..6.8028e8 | none | – | – | – | – |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open)), hybrid bonds, η = 0.9768

| Kernel | Mode | Tier load (pF) | W/cm² per tier | Max tiers | Limit | η_3d | Stacked runs/(s·cm²) | Baseline A | Baseline A W/cm² per tier | Baseline A tiers | Baseline A runs/(s·cm²) | Throughput ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9566 | 6.1251e7..6.1251e7 | `crc32` | 38.906 | 2 | 1.2709e9 | 0.048..0.048 |
| CRC-32 | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9566 | 6.1251e7..6.1251e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.007..0.007 |
| ChaCha20 quarter round | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9566 | 8.8324e9..8.8324e9 | none | – | – | – | – |
| ChaCha20 | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9566 | 3.8402e8..3.8402e8 | `chacha20` | 42.055 | 2 | 7.9937e8 | 0.480..0.480 |
| Q15 FIR | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9566 | 8.3640e7..8.3640e7 | `fir` | 35.593 | 2 | 1.7636e8 | 0.474..0.474 |
| Q15 FFT | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9566 | 5.9820e7..5.9820e7 | `fft` | 37.424 | 2 | 1.0265e8 | 0.583..0.583 |
| INT8 GEMM tile | Clocked | 39.608 | 0.0260..0.0323 | 237..237 | skew | 0.9566 | 7.0098e8..7.0098e8 | none | – | – | – | – |
| CRC-32 | Gated | 2.056 | 0.0007..0.0007 | 256..256 | tier cap | 0.9768 | 6.6161e7..6.6161e7 | `crc32` | 38.906 | 2 | 1.2709e9 | 0.052..0.052 |
| CRC-32 | Gated | 2.056 | 0.0007..0.0007 | 256..256 | tier cap | 0.9768 | 6.6161e7..6.6161e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.008..0.008 |
| ChaCha20 quarter round | Gated | 1.799 | 0.0056..0.0059 | 256..256 | tier cap | 0.9768 | 9.5405e9..9.5405e9 | none | – | – | – | – |
| ChaCha20 | Gated | 4.576 | 0.0017..0.0018 | 256..256 | tier cap | 0.9766 | 4.1480e8..4.1480e8 | `chacha20` | 42.055 | 2 | 7.9937e8 | 0.519..0.519 |
| Q15 FIR | Gated | 4.198 | 0.0017..0.0019 | 256..256 | tier cap | 0.9768 | 9.0345e7..9.0345e7 | `fir` | 35.593 | 2 | 1.7636e8 | 0.512..0.512 |
| Q15 FFT | Gated | 17.447 | 0.0050..0.0054 | 256..256 | tier cap | 0.9670 | 6.4616e7..6.4616e7 | `fft` | 37.424 | 2 | 1.0265e8 | 0.629..0.629 |
| INT8 GEMM tile | Gated | 20.311 | 0.0068..0.0075 | 256..256 | tier cap | 0.9652 | 7.5718e8..7.5718e8 | none | – | – | – | – |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open)), TSV array, η = 0.9768

| Kernel | Mode | Tier load (pF) | W/cm² per tier | Max tiers | Limit | η_3d | Stacked runs/(s·cm²) | Baseline A | Baseline A W/cm² per tier | Baseline A tiers | Baseline A runs/(s·cm²) | Throughput ratio |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CRC-32 | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9588 | 1.3697e7..1.3697e7 | `crc32` | 38.906 | 2 | 1.2709e9 | 0.011..0.011 |
| CRC-32 | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9588 | 1.3697e7..1.3697e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.002..0.002 |
| ChaCha20 quarter round | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9588 | 1.9752e9..1.9752e9 | none | – | – | – | – |
| ChaCha20 | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9588 | 8.5877e7..8.5877e7 | `chacha20` | 42.055 | 2 | 7.9937e8 | 0.107..0.107 |
| Q15 FIR | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9588 | 1.8704e7..1.8704e7 | `fir` | 35.593 | 2 | 1.7636e8 | 0.106..0.106 |
| Q15 FFT | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9588 | 1.3377e7..1.3377e7 | `fft` | 37.424 | 2 | 1.0265e8 | 0.130..0.130 |
| INT8 GEMM tile | Clocked | 39.608 | 0.0260..0.0323 | 53..53 | skew | 0.9588 | 1.5676e8..1.5676e8 | none | – | – | – | – |
| CRC-32 | Gated | 2.056 | 0.0007..0.0007 | 232..232 | skew | 0.9643 | 5.9959e7..5.9959e7 | `crc32` | 38.906 | 2 | 1.2709e9 | 0.047..0.047 |
| CRC-32 | Gated | 2.056 | 0.0007..0.0007 | 232..232 | skew | 0.9643 | 5.9959e7..5.9959e7 | `crc32_table` | 43.313 | 2 | 8.8025e9 | 0.007..0.007 |
| ChaCha20 quarter round | Gated | 1.799 | 0.0056..0.0059 | 249..249 | skew | 0.9650 | 9.2796e9..9.2796e9 | none | – | – | – | – |
| ChaCha20 | Gated | 4.576 | 0.0017..0.0018 | 156..156 | skew | 0.9610 | 2.5277e8..2.5277e8 | `chacha20` | 42.055 | 2 | 7.9937e8 | 0.316..0.316 |
| Q15 FIR | Gated | 4.198 | 0.0017..0.0019 | 163..163 | skew | 0.9612 | 5.7525e7..5.7525e7 | `fir` | 35.593 | 2 | 1.7636e8 | 0.326..0.326 |
| Q15 FFT | Gated | 17.447 | 0.0050..0.0054 | 80..80 | skew | 0.9591 | 2.0192e7..2.0192e7 | `fft` | 37.424 | 2 | 1.0265e8 | 0.197..0.197 |
| INT8 GEMM tile | Gated | 20.311 | 0.0068..0.0075 | 74..74 | skew | 0.9591 | 2.1887e8..2.1887e8 | none | – | – | – | – |

Assumptions [I]:

- `assume pe-area`: one PE occupies RECANT_CORE_AREA_SCALE (2.5) x Baseline A's placed core area (recant_energy::scenario), not laid out
- `assume stack-thermal-limit`: the 3D stack removes at most STACK_THERMAL_LIMIT_W_PER_CM2 (100 W/cm2) of footprint through a cold plate on one face

## App 1: grid_phasor_monitor (#45)

One grid cycle = Q15 FFT + ChaCha20 + CRC-32 once each, priced by the ledger at every η of the set; Baseline A = the exact sum of the matching Baseline A rows (one sum per CRC-32 row). Ratio = the array's energy over Baseline A's. Harmonic detector: not measured (no golden reference).

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FFT (nJ) | ChaCha20 (nJ) | CRC-32 (nJ) | Grid cycle (nJ) | Baseline A | Baseline A (nJ) | Ratio | Harmonic detector |
|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 254.842..337.678 | 39.698..52.601 | 248.888..329.788 | 543.427..720.068 | `fft + chacha20 + crc32` | 895.566 | 0.6068..0.8040 | not measured (no golden reference) |
| Clocked | 0.9455 | 254.842..337.678 | 39.698..52.601 | 248.888..329.788 | 543.427..720.068 | `fft + chacha20 + crc32_table` | 844.181 | 0.6437..0.8530 | not measured (no golden reference) |
| Clocked | 0.977 | 115.459..155.606 | 17.986..24.239 | 112.762..151.970 | 246.207..331.815 | `fft + chacha20 + crc32` | 895.566 | 0.2749..0.3705 | not measured (no golden reference) |
| Clocked | 0.977 | 115.459..155.606 | 17.986..24.239 | 112.762..151.970 | 246.207..331.815 | `fft + chacha20 + crc32_table` | 844.181 | 0.2917..0.3931 | not measured (no golden reference) |
| Clocked | 0.9836 | 86.255..117.457 | 13.436..18.297 | 84.240..114.713 | 183.932..250.466 | `fft + chacha20 + crc32` | 895.566 | 0.2054..0.2797 | not measured (no golden reference) |
| Clocked | 0.9836 | 86.255..117.457 | 13.436..18.297 | 84.240..114.713 | 183.932..250.466 | `fft + chacha20 + crc32_table` | 844.181 | 0.2179..0.2967 | not measured (no golden reference) |
| Gated | 0.9455 | 47.663..53.129 | 2.286..2.521 | 6.066..6.523 | 56.016..62.173 | `fft + chacha20 + crc32` | 895.566 | 0.0625..0.0694 | not measured (no golden reference) |
| Gated | 0.9455 | 47.663..53.129 | 2.286..2.521 | 6.066..6.523 | 56.016..62.173 | `fft + chacha20 + crc32_table` | 844.181 | 0.0664..0.0736 | not measured (no golden reference) |
| Gated | 0.977 | 22.119..24.579 | 1.173..1.278 | 2.967..3.162 | 26.259..29.019 | `fft + chacha20 + crc32` | 895.566 | 0.0293..0.0324 | not measured (no golden reference) |
| Gated | 0.977 | 22.119..24.579 | 1.173..1.278 | 2.967..3.162 | 26.259..29.019 | `fft + chacha20 + crc32_table` | 844.181 | 0.0311..0.0344 | not measured (no golden reference) |
| Gated | 0.9836 | 16.767..18.597 | 0.939..1.018 | 2.318..2.458 | 20.024..22.073 | `fft + chacha20 + crc32` | 895.566 | 0.0224..0.0246 | not measured (no golden reference) |
| Gated | 0.9836 | 16.767..18.597 | 0.939..1.018 | 2.318..2.458 | 20.024..22.073 | `fft + chacha20 + crc32_table` | 844.181 | 0.0237..0.0261 | not measured (no golden reference) |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FFT (nJ) | ChaCha20 (nJ) | CRC-32 (nJ) | Grid cycle (nJ) | Baseline A | Baseline A (nJ) | Ratio | Harmonic detector |
|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 149.321..188.614 | 23.260..29.381 | 145.832..184.207 | 318.414..402.202 | `fft + chacha20 + crc32` | 895.566 | 0.3555..0.4491 | not measured (no golden reference) |
| Clocked | 0.9624 | 149.321..188.614 | 23.260..29.381 | 145.832..184.207 | 318.414..402.202 | `fft + chacha20 + crc32_table` | 844.181 | 0.3772..0.4764 | not measured (no golden reference) |
| Clocked | 0.9768 | 102.893..128.010 | 16.028..19.941 | 100.489..125.019 | 219.410..272.969 | `fft + chacha20 + crc32` | 895.566 | 0.2450..0.3048 | not measured (no golden reference) |
| Clocked | 0.9768 | 102.893..128.010 | 16.028..19.941 | 100.489..125.019 | 219.410..272.969 | `fft + chacha20 + crc32_table` | 844.181 | 0.2599..0.3234 | not measured (no golden reference) |
| Clocked | 0.9826 | 84.193..103.600 | 13.115..16.138 | 82.225..101.179 | 179.533..220.917 | `fft + chacha20 + crc32` | 895.566 | 0.2005..0.2467 | not measured (no golden reference) |
| Clocked | 0.9826 | 84.193..103.600 | 13.115..16.138 | 82.225..101.179 | 179.533..220.917 | `fft + chacha20 + crc32_table` | 844.181 | 0.2127..0.2617 | not measured (no golden reference) |
| Gated | 0.9624 | 28.292..30.956 | 1.403..1.517 | 3.767..3.994 | 33.462..36.467 | `fft + chacha20 + crc32` | 895.566 | 0.0374..0.0407 | not measured (no golden reference) |
| Gated | 0.9624 | 28.292..30.956 | 1.403..1.517 | 3.767..3.994 | 33.462..36.467 | `fft + chacha20 + crc32_table` | 844.181 | 0.0396..0.0432 | not measured (no golden reference) |
| Gated | 0.9768 | 19.852..21.521 | 1.035..1.107 | 2.745..2.885 | 23.632..25.513 | `fft + chacha20 + crc32` | 895.566 | 0.0264..0.0285 | not measured (no golden reference) |
| Gated | 0.9768 | 19.852..21.521 | 1.035..1.107 | 2.745..2.885 | 23.632..25.513 | `fft + chacha20 + crc32_table` | 844.181 | 0.0280..0.0302 | not measured (no golden reference) |
| Gated | 0.9826 | 16.452..17.721 | 0.887..0.941 | 2.333..2.438 | 19.672..21.101 | `fft + chacha20 + crc32` | 895.566 | 0.0220..0.0236 | not measured (no golden reference) |
| Gated | 0.9826 | 16.452..17.721 | 0.887..0.941 | 2.333..2.438 | 19.672..21.101 | `fft + chacha20 + crc32_table` | 844.181 | 0.0233..0.0250 | not measured (no golden reference) |

### Continuous vs burst, one grid period at 50 Hz [I]

Assumed: three kernels back to back on one tank, configuration load not priced [I]. Tank: one #18 reference bank per rail, 8 rails (`recant_spice::bank::Design::new`, equal Q), trimmed for the burst's mean data load and ballast; stored energy, motional loss per cycle and the slowest harmonic's envelope τ from its steady state. Continuous = idle cycles × the banks' loss per cycle, a LOWER BOUND; burst = stored (drained, none recovered) + the 5-τ ring-up [I] cycles × the loss per cycle, an UPPER BOUND. Both bounds are of the banks' own loss; the rails' resistive loss in idle and ring-up cycles, the idle ballast and the array's idle energy are not priced in either. Both add the burst's ballast enables.

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 6297 | 200000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 275.754 | 7.756 | 5448 | 246.207..331.815 | 521.961..607.569 | 253.963..339.571 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 6297 | 200000 | 17.447 | 8.142 | 14 | 233.584 | 620.608 | 1045 | 5227 | yes | 120.355 | 3.619 | 5604 | 26.259..29.019 | 146.614..149.374 | 29.878..32.638 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 6297 | 20000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 14.332 | 6.485 | 6201 | 219.410..272.969 | 233.742..287.301 | 225.895..279.454 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 6297 | 20000 | 17.447 | 8.142 | 14 | 171.615 | 455.959 | 1203 | 6017 | yes | 6.352 | 3.019 | 6393 | 23.632..25.513 | 29.983..31.865 | 26.650..28.532 |

## App 3: infra_vibration_anomaly (#48)

One inference = the Q15 FIR + 73 qcnn GEMM tiles (conv1, conv2, fc; each bit-exact with `qcnn::Cnn::trace` and reversible), priced by the ledger at every η of the set; Baseline A = `fir` + the whole network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: the configuration load of each run (the FIR and every tile) not priced [I]; controller-side im2col (every tile's A matrix, the fc tile's padding rows included) not priced [I]; controller-side 2×2 max pooling (pool1, pool2) and the flatten not priced [I]; Tier-2 NVM boot load of the weights not priced [I] (452 weight bytes).

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FIR (nJ) | conv1 (nJ) | conv2 (nJ) | fc (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio |
|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 182.264..241.509 | 1121.202..1485.647 | 270.635..358.605 | 31.413..41.624 | 1605.514..2127.385 | `fir + qcnn` | 14655.195 | 0.10955..0.14516 |
| Clocked | 0.9455 | 182.264..241.509 | 1121.202..1485.647 | 270.635..358.605 | 31.413..41.624 | 1605.514..2127.385 | `fir + qcnn_im2col` | 10540.820 | 0.15231..0.20182 |
| Clocked | 0.977 | 82.577..111.290 | 507.975..684.601 | 122.615..165.249 | 14.232..19.181 | 727.399..980.321 | `fir + qcnn` | 14655.195 | 0.04963..0.06689 |
| Clocked | 0.977 | 82.577..111.290 | 507.975..684.601 | 122.615..165.249 | 14.232..19.181 | 727.399..980.321 | `fir + qcnn_im2col` | 10540.820 | 0.06901..0.09300 |
| Clocked | 0.9836 | 61.690..84.006 | 379.489..516.763 | 91.601..124.736 | 10.632..14.478 | 543.413..739.983 | `fir + qcnn` | 14655.195 | 0.03708..0.05049 |
| Clocked | 0.9836 | 61.690..84.006 | 379.489..516.763 | 91.601..124.736 | 10.632..14.478 | 543.413..739.983 | `fir + qcnn_im2col` | 10540.820 | 0.05155..0.07020 |
| Gated | 0.9455 | 11.118..12.967 | 281.406..320.548 | 69.327..79.357 | 8.033..9.192 | 369.884..422.063 | `fir + qcnn` | 14655.195 | 0.02524..0.02880 |
| Gated | 0.9455 | 11.118..12.967 | 281.406..320.548 | 69.327..79.357 | 8.033..9.192 | 369.884..422.063 | `fir + qcnn_im2col` | 10540.820 | 0.03509..0.04004 |
| Gated | 0.977 | 5.249..6.113 | 130.446..148.434 | 32.070..36.695 | 3.717..4.251 | 171.482..195.493 | `fir + qcnn` | 14655.195 | 0.01170..0.01334 |
| Gated | 0.977 | 5.249..6.113 | 130.446..148.434 | 32.070..36.695 | 3.717..4.251 | 171.482..195.493 | `fir + qcnn_im2col` | 10540.820 | 0.01627..0.01855 |
| Gated | 0.9836 | 4.019..4.677 | 98.817..112.372 | 24.264..27.757 | 2.812..3.216 | 129.912..148.021 | `fir + qcnn` | 14655.195 | 0.00886..0.01010 |
| Gated | 0.9836 | 4.019..4.677 | 98.817..112.372 | 24.264..27.757 | 2.812..3.216 | 129.912..148.021 | `fir + qcnn_im2col` | 10540.820 | 0.01232..0.01404 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FIR (nJ) | conv1 (nJ) | conv2 (nJ) | fc (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio |
|---|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 106.795..134.898 | 656.954..829.824 | 158.575..200.302 | 18.406..23.249 | 940.730..1188.274 | `fir + qcnn` | 14655.195 | 0.06419..0.08108 |
| Clocked | 0.9624 | 106.795..134.898 | 656.954..829.824 | 158.575..200.302 | 18.406..23.249 | 940.730..1188.274 | `fir + qcnn_im2col` | 10540.820 | 0.08925..0.11273 |
| Clocked | 0.9768 | 73.590..91.553 | 452.687..563.191 | 109.269..135.943 | 12.683..15.779 | 648.229..806.466 | `fir + qcnn` | 14655.195 | 0.04423..0.05503 |
| Clocked | 0.9768 | 73.590..91.553 | 452.687..563.191 | 109.269..135.943 | 12.683..15.779 | 648.229..806.466 | `fir + qcnn_im2col` | 10540.820 | 0.06150..0.07651 |
| Clocked | 0.9826 | 60.215..74.095 | 370.413..455.797 | 89.410..110.020 | 10.378..12.770 | 530.416..652.682 | `fir + qcnn` | 14655.195 | 0.03619..0.04454 |
| Clocked | 0.9826 | 60.215..74.095 | 370.413..455.797 | 89.410..110.020 | 10.378..12.770 | 530.416..652.682 | `fir + qcnn_im2col` | 10540.820 | 0.05032..0.06192 |
| Gated | 0.9624 | 6.687..7.576 | 166.707..185.643 | 41.045..45.891 | 4.756..5.316 | 219.195..244.427 | `fir + qcnn` | 14655.195 | 0.01496..0.01668 |
| Gated | 0.9624 | 6.687..7.576 | 166.707..185.643 | 41.045..45.891 | 4.756..5.316 | 219.195..244.427 | `fir + qcnn_im2col` | 10540.820 | 0.02079..0.02319 |
| Gated | 0.9768 | 4.744..5.306 | 116.779..128.711 | 28.720..31.776 | 3.328..3.682 | 153.571..169.474 | `fir + qcnn` | 14655.195 | 0.01048..0.01156 |
| Gated | 0.9768 | 4.744..5.306 | 116.779..128.711 | 28.720..31.776 | 3.328..3.682 | 153.571..169.474 | `fir + qcnn_im2col` | 10540.820 | 0.01457..0.01608 |
| Gated | 0.9826 | 3.961..4.392 | 96.670..105.779 | 23.756..26.091 | 2.753..3.023 | 127.139..139.285 | `fir + qcnn` | 14655.195 | 0.00868..0.00950 |
| Gated | 0.9826 | 3.961..4.392 | 96.670..105.779 | 23.756..26.091 | 2.753..3.023 | 127.139..139.285 | `fir + qcnn_im2col` | 10540.820 | 0.01206..0.01321 |

### Continuous vs burst, one inference at 1 Hz [I]

Assumed: the FIR and every tile back to back on one tank, configuration load not priced [I]. Tank: one #18 reference bank per rail, 8 rails (`recant_spice::bank::Design::new`, equal Q), trimmed for the burst's mean data load and ballast; stored energy, motional loss per cycle and the slowest harmonic's envelope τ from its steady state. Continuous = idle cycles × the banks' loss per cycle, a LOWER BOUND; burst = stored (drained, none recovered) + the 5-τ ring-up [I] cycles × the loss per cycle, an UPPER BOUND. Both bounds are of the banks' own loss; the rails' resistive loss in idle and ring-up cycles, the idle ballast and the array's idle energy are not priced in either. Both add the burst's ballast enables.

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 18604 | 10000000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 14209.459 | 7.756 | 5448 | 727.399..980.321 | 14936.858..15189.780 | 735.155..988.077 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 18604 | 10000000 | 20.311 | 16.836 | 14 | 264.804 | 706.253 | 1036 | 5181 | yes | 7050.289 | 4.827 | 5556 | 171.482..195.493 | 7221.771..7245.782 | 176.309..200.320 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 18604 | 1000000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 1026.454 | 6.485 | 6201 | 648.229..806.466 | 1674.683..1832.920 | 654.714..812.951 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 18604 | 1000000 | 20.311 | 16.836 | 14 | 194.554 | 518.882 | 1196 | 5980 | yes | 509.892 | 3.961 | 6355 | 153.571..169.474 | 663.464..679.367 | 157.533..173.436 |

## App 3 on `digits_cnn1d_qdq.onnx` (#48, #951)

One inference = the Q15 FIR + 11 GEMM tiles of the ONNX model (each bit-exact with `recant_onnx` and ONNX Runtime 1.32.0, and reversible), priced by the ledger at every η of the set; Baseline A = `fir` + its own network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: the configuration load of each run (the FIR and every tile) not priced [I]; controller-side im2col (every Conv tile's A matrix) and the padding rows and channels of every tile not priced [I]; controller-side MaxPool, AvgPool, residual skip Add (the held skip value included) and Flatten not priced [I]; Tier-2 NVM boot load of the weights not priced [I]; the model-architecture comparison (this ONNX model on the array against Baseline A's `qcnn`) [I] (660 int8 weight bytes).

| Stage | Accumulators | ℓ | m | r |
|---|---|---|---|---|
| 0 | -22927..=49837 | 6 | 738153 | 1 |
| 2 | -144899..=161325 | 6 | 451191 | 1 |

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 182.264..241.509 | 101.488..134.477 | 144.983..192.110 | 428.735..568.095 | `fir + qcnn` | 14655.195 | 0.02925..0.03876 |
| Clocked | 0.9455 | 182.264..241.509 | 101.488..134.477 | 144.983..192.110 | 428.735..568.095 | `fir + qcnn_im2col` | 10540.820 | 0.04067..0.05389 |
| Clocked | 0.977 | 82.577..111.290 | 45.980..61.968 | 65.686..88.526 | 194.244..261.784 | `fir + qcnn` | 14655.195 | 0.01325..0.01786 |
| Clocked | 0.977 | 82.577..111.290 | 45.980..61.968 | 65.686..88.526 | 194.244..261.784 | `fir + qcnn_im2col` | 10540.820 | 0.01843..0.02484 |
| Clocked | 0.9836 | 61.690..84.006 | 34.350..46.776 | 49.072..66.823 | 145.113..197.605 | `fir + qcnn` | 14655.195 | 0.00990..0.01348 |
| Clocked | 0.9836 | 61.690..84.006 | 34.350..46.776 | 49.072..66.823 | 145.113..197.605 | `fir + qcnn_im2col` | 10540.820 | 0.01377..0.01875 |
| Gated | 0.9455 | 11.118..12.967 | 21.851..25.172 | 31.591..36.701 | 64.559..74.839 | `fir + qcnn` | 14655.195 | 0.00441..0.00511 |
| Gated | 0.9455 | 11.118..12.967 | 21.851..25.172 | 31.591..36.701 | 64.559..74.839 | `fir + qcnn_im2col` | 10540.820 | 0.00612..0.00710 |
| Gated | 0.977 | 5.249..6.113 | 10.367..11.908 | 14.673..17.053 | 30.288..35.074 | `fir + qcnn` | 14655.195 | 0.00207..0.00239 |
| Gated | 0.977 | 5.249..6.113 | 10.367..11.908 | 14.673..17.053 | 30.288..35.074 | `fir + qcnn_im2col` | 10540.820 | 0.00287..0.00333 |
| Gated | 0.9836 | 4.019..4.677 | 7.960..9.129 | 11.128..12.936 | 23.107..26.743 | `fir + qcnn` | 14655.195 | 0.00158..0.00182 |
| Gated | 0.9836 | 4.019..4.677 | 7.960..9.129 | 11.128..12.936 | 23.107..26.743 | `fir + qcnn_im2col` | 10540.820 | 0.00219..0.00254 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 106.795..134.898 | 59.466..75.113 | 84.951..107.305 | 251.212..317.316 | `fir + qcnn` | 14655.195 | 0.01714..0.02165 |
| Clocked | 0.9624 | 106.795..134.898 | 59.466..75.113 | 84.951..107.305 | 251.212..317.316 | `fir + qcnn_im2col` | 10540.820 | 0.02383..0.03010 |
| Clocked | 0.9768 | 73.590..91.553 | 40.976..50.978 | 58.537..72.826 | 173.103..215.358 | `fir + qcnn` | 14655.195 | 0.01181..0.01470 |
| Clocked | 0.9768 | 73.590..91.553 | 40.976..50.978 | 58.537..72.826 | 173.103..215.358 | `fir + qcnn_im2col` | 10540.820 | 0.01642..0.02043 |
| Clocked | 0.9826 | 60.215..74.095 | 33.529..41.257 | 47.898..58.939 | 141.642..174.292 | `fir + qcnn` | 14655.195 | 0.00966..0.01189 |
| Clocked | 0.9826 | 60.215..74.095 | 33.529..41.257 | 47.898..58.939 | 141.642..174.292 | `fir + qcnn_im2col` | 10540.820 | 0.01344..0.01653 |
| Gated | 0.9624 | 6.687..7.576 | 13.013..14.614 | 18.726..21.186 | 38.426..43.376 | `fir + qcnn` | 14655.195 | 0.00262..0.00296 |
| Gated | 0.9624 | 6.687..7.576 | 13.013..14.614 | 18.726..21.186 | 38.426..43.376 | `fir + qcnn_im2col` | 10540.820 | 0.00365..0.00412 |
| Gated | 0.9768 | 4.744..5.306 | 9.212..10.224 | 13.125..14.681 | 27.081..30.211 | `fir + qcnn` | 14655.195 | 0.00185..0.00206 |
| Gated | 0.9768 | 4.744..5.306 | 9.212..10.224 | 13.125..14.681 | 27.081..30.211 | `fir + qcnn_im2col` | 10540.820 | 0.00257..0.00287 |
| Gated | 0.9826 | 3.961..4.392 | 7.682..8.456 | 10.869..12.060 | 22.512..24.908 | `fir + qcnn` | 14655.195 | 0.00154..0.00170 |
| Gated | 0.9826 | 3.961..4.392 | 7.682..8.456 | 10.869..12.060 | 22.512..24.908 | `fir + qcnn_im2col` | 10540.820 | 0.00214..0.00236 |

### Continuous vs burst, one inference at 1 Hz [I]

Assumed: the FIR and every tile back to back on one tank, configuration load not priced [I]; the tank model of App 3 (`apps_tank`).

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 4968 | 10000000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 14228.871 | 7.756 | 5448 | 194.244..261.784 | 14423.115..14490.655 | 202.000..269.541 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 4968 | 10000000 | 16.597 | 10.239 | 14 | 224.687 | 596.235 | 1049 | 5244 | yes | 5959.818 | 3.778 | 5621 | 30.288..35.074 | 5990.106..5994.892 | 34.066..38.853 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 4968 | 1000000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 1040.716 | 6.485 | 6201 | 173.103..215.358 | 1213.819..1256.074 | 179.588..221.843 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 4968 | 1000000 | 16.597 | 10.239 | 14 | 165.076 | 438.052 | 1206 | 6029 | yes | 436.190 | 3.120 | 6406 | 27.081..30.211 | 463.271..466.401 | 30.201..33.331 |

## App 3 on `digits_cnn2d_qdq.onnx` (#48, #951)

One inference = the Q15 FIR + 19 GEMM tiles of the ONNX model (each bit-exact with `recant_onnx` and ONNX Runtime 1.32.0, and reversible), priced by the ledger at every η of the set; Baseline A = `fir` + its own network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: the configuration load of each run (the FIR and every tile) not priced [I]; controller-side im2col (every Conv tile's A matrix) and the padding rows and channels of every tile not priced [I]; controller-side MaxPool, AvgPool, residual skip Add (the held skip value included) and Flatten not priced [I]; Tier-2 NVM boot load of the weights not priced [I]; the model-architecture comparison (this ONNX model on the array against Baseline A's `qcnn`) [I] (676 int8 weight bytes).

| Stage | Accumulators | ℓ | m | r |
|---|---|---|---|---|
| 0 | -45202..=67817 | 3 | 4359437 | 1 |
| 2 | -177443..=150997 | 4 | 2683351 | 1 |

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 182.264..241.509 | 241.638..320.183 | 144.983..192.110 | 568.886..753.801 | `fir + qcnn` | 14655.195 | 0.03882..0.05144 |
| Clocked | 0.9455 | 182.264..241.509 | 241.638..320.183 | 144.983..192.110 | 568.886..753.801 | `fir + qcnn_im2col` | 10540.820 | 0.05397..0.07151 |
| Clocked | 0.977 | 82.577..111.290 | 109.477..147.543 | 65.686..88.526 | 257.741..347.359 | `fir + qcnn` | 14655.195 | 0.01759..0.02370 |
| Clocked | 0.977 | 82.577..111.290 | 109.477..147.543 | 65.686..88.526 | 257.741..347.359 | `fir + qcnn_im2col` | 10540.820 | 0.02445..0.03295 |
| Clocked | 0.9836 | 61.690..84.006 | 81.786..111.371 | 49.072..66.823 | 192.549..262.200 | `fir + qcnn` | 14655.195 | 0.01314..0.01789 |
| Clocked | 0.9836 | 61.690..84.006 | 81.786..111.371 | 49.072..66.823 | 192.549..262.200 | `fir + qcnn_im2col` | 10540.820 | 0.01827..0.02487 |
| Gated | 0.9455 | 11.118..12.967 | 52.161..60.202 | 31.591..36.701 | 94.870..109.869 | `fir + qcnn` | 14655.195 | 0.00647..0.00750 |
| Gated | 0.9455 | 11.118..12.967 | 52.161..60.202 | 31.591..36.701 | 94.870..109.869 | `fir + qcnn_im2col` | 10540.820 | 0.00900..0.01042 |
| Gated | 0.977 | 5.249..6.113 | 24.633..28.368 | 14.673..17.053 | 44.554..51.534 | `fir + qcnn` | 14655.195 | 0.00304..0.00352 |
| Gated | 0.977 | 5.249..6.113 | 24.633..28.368 | 14.673..17.053 | 44.554..51.534 | `fir + qcnn_im2col` | 10540.820 | 0.00423..0.00489 |
| Gated | 0.9836 | 4.019..4.677 | 18.865..21.698 | 11.128..12.936 | 34.012..39.311 | `fir + qcnn` | 14655.195 | 0.00232..0.00268 |
| Gated | 0.9836 | 4.019..4.677 | 18.865..21.698 | 11.128..12.936 | 34.012..39.311 | `fir + qcnn_im2col` | 10540.820 | 0.00323..0.00373 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 106.795..134.898 | 141.585..178.841 | 84.951..107.305 | 333.331..421.044 | `fir + qcnn` | 14655.195 | 0.02274..0.02873 |
| Clocked | 0.9624 | 106.795..134.898 | 141.585..178.841 | 84.951..107.305 | 333.331..421.044 | `fir + qcnn_im2col` | 10540.820 | 0.03162..0.03994 |
| Clocked | 0.9768 | 73.590..91.553 | 97.562..121.377 | 58.537..72.826 | 229.689..285.757 | `fir + qcnn` | 14655.195 | 0.01567..0.01950 |
| Clocked | 0.9768 | 73.590..91.553 | 97.562..121.377 | 58.537..72.826 | 229.689..285.757 | `fir + qcnn_im2col` | 10540.820 | 0.02179..0.02711 |
| Clocked | 0.9826 | 60.215..74.095 | 79.830..98.232 | 47.898..58.939 | 187.944..231.266 | `fir + qcnn` | 14655.195 | 0.01282..0.01578 |
| Clocked | 0.9826 | 60.215..74.095 | 79.830..98.232 | 47.898..58.939 | 187.944..231.266 | `fir + qcnn_im2col` | 10540.820 | 0.01783..0.02194 |
| Gated | 0.9624 | 6.687..7.576 | 31.032..34.907 | 18.726..21.186 | 56.445..63.669 | `fir + qcnn` | 14655.195 | 0.00385..0.00434 |
| Gated | 0.9624 | 6.687..7.576 | 31.032..34.907 | 18.726..21.186 | 56.445..63.669 | `fir + qcnn_im2col` | 10540.820 | 0.00535..0.00604 |
| Gated | 0.9768 | 4.744..5.306 | 21.922..24.370 | 13.125..14.681 | 39.790..44.357 | `fir + qcnn` | 14655.195 | 0.00272..0.00303 |
| Gated | 0.9768 | 4.744..5.306 | 21.922..24.370 | 13.125..14.681 | 39.790..44.357 | `fir + qcnn_im2col` | 10540.820 | 0.00377..0.00421 |
| Gated | 0.9826 | 3.961..4.392 | 18.252..20.126 | 10.869..12.060 | 33.082..36.578 | `fir + qcnn` | 14655.195 | 0.00226..0.00250 |
| Gated | 0.9826 | 3.961..4.392 | 18.252..20.126 | 10.869..12.060 | 33.082..36.578 | `fir + qcnn_im2col` | 10540.820 | 0.00314..0.00347 |

### Continuous vs burst, one inference at 1 Hz [I]

Assumed: the FIR and every tile back to back on one tank, configuration load not priced [I]; the tank model of App 3 (`apps_tank`).

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 6592 | 10000000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 14226.559 | 7.756 | 5448 | 257.741..347.359 | 14484.300..14573.919 | 265.497..355.116 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 6592 | 10000000 | 16.597 | 11.370 | 14 | 224.687 | 596.235 | 1049 | 5244 | yes | 5958.944 | 3.873 | 5621 | 44.554..51.534 | 6003.499..6010.478 | 48.427..55.407 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 6592 | 1000000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 1039.018 | 6.485 | 6201 | 229.689..285.757 | 1268.706..1324.775 | 236.174..292.242 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 6592 | 1000000 | 16.597 | 11.370 | 14 | 165.076 | 438.052 | 1206 | 6029 | yes | 435.548 | 3.189 | 6406 | 39.790..44.357 | 475.338..479.905 | 42.980..47.546 |

## App 3 on `digits_resnet1d_qdq.onnx` (#48, #951)

One inference = the Q15 FIR + 35 GEMM tiles of the ONNX model (each bit-exact with `recant_onnx` and ONNX Runtime 1.32.0, and reversible), priced by the ledger at every η of the set; Baseline A = `fir` + its own network (`qcnn` or `qcnn_im2col`). Ratio = the array's energy over Baseline A's. Not priced: the configuration load of each run (the FIR and every tile) not priced [I]; controller-side im2col (every Conv tile's A matrix) and the padding rows and channels of every tile not priced [I]; controller-side MaxPool, AvgPool, residual skip Add (the held skip value included) and Flatten not priced [I]; Tier-2 NVM boot load of the weights not priced [I]; the model-architecture comparison (this ONNX model on the array against Baseline A's `qcnn`) [I] (658 int8 weight bytes).

| Stage | Accumulators | ℓ | m | r |
|---|---|---|---|---|
| 0 | -17331..=32279 | 4 | 4253071 | 1 |
| 1 | -28372..=42506 | 4 | 2396945 | 1 |
| 4 | -151739..=168832 | 7 | 290695 | 1 |

### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9455 | 182.264..241.509 | 396.287..525.100 | 144.983..192.110 | 723.534..958.718 | `fir + qcnn` | 14655.195 | 0.04937..0.06542 |
| Clocked | 0.9455 | 182.264..241.509 | 396.287..525.100 | 144.983..192.110 | 723.534..958.718 | `fir + qcnn_im2col` | 10540.820 | 0.06864..0.09095 |
| Clocked | 0.977 | 82.577..111.290 | 179.543..241.971 | 65.686..88.526 | 327.806..441.787 | `fir + qcnn` | 14655.195 | 0.02237..0.03015 |
| Clocked | 0.977 | 82.577..111.290 | 179.543..241.971 | 65.686..88.526 | 327.806..441.787 | `fir + qcnn_im2col` | 10540.820 | 0.03110..0.04191 |
| Clocked | 0.9836 | 61.690..84.006 | 134.130..182.649 | 49.072..66.823 | 244.892..333.478 | `fir + qcnn` | 14655.195 | 0.01671..0.02275 |
| Clocked | 0.9836 | 61.690..84.006 | 134.130..182.649 | 49.072..66.823 | 244.892..333.478 | `fir + qcnn_im2col` | 10540.820 | 0.02323..0.03164 |
| Gated | 0.9455 | 11.118..12.967 | 85.287..98.225 | 31.591..36.701 | 127.996..147.892 | `fir + qcnn` | 14655.195 | 0.00873..0.01009 |
| Gated | 0.9455 | 11.118..12.967 | 85.287..98.225 | 31.591..36.701 | 127.996..147.892 | `fir + qcnn_im2col` | 10540.820 | 0.01214..0.01403 |
| Gated | 0.977 | 5.249..6.113 | 40.491..46.496 | 14.673..17.053 | 60.413..69.662 | `fir + qcnn` | 14655.195 | 0.00412..0.00475 |
| Gated | 0.977 | 5.249..6.113 | 40.491..46.496 | 14.673..17.053 | 60.413..69.662 | `fir + qcnn_im2col` | 10540.820 | 0.00573..0.00661 |
| Gated | 0.9836 | 4.019..4.677 | 31.106..35.657 | 11.128..12.936 | 46.253..53.270 | `fir + qcnn` | 14655.195 | 0.00316..0.00363 |
| Gated | 0.9836 | 4.019..4.677 | 31.106..35.657 | 11.128..12.936 | 46.253..53.270 | `fir + qcnn_im2col` | 10540.820 | 0.00439..0.00505 |

### stage2-1MHz (UNCALIBRATED (stage2-1MHz, sim inputs; gate open))

| Mode | η | Q15 FIR (nJ) | Conv (nJ) | Gemm (nJ) | Inference (nJ) | Baseline A | Baseline A (nJ) | Ratio [I] |
|---|---|---|---|---|---|---|---|---|
| Clocked | 0.9624 | 106.795..134.898 | 232.199..293.300 | 84.951..107.305 | 423.945..535.502 | `fir + qcnn` | 14655.195 | 0.02893..0.03654 |
| Clocked | 0.9624 | 106.795..134.898 | 232.199..293.300 | 84.951..107.305 | 423.945..535.502 | `fir + qcnn_im2col` | 10540.820 | 0.04022..0.05080 |
| Clocked | 0.9768 | 73.590..91.553 | 160.002..199.059 | 58.537..72.826 | 292.128..363.439 | `fir + qcnn` | 14655.195 | 0.01993..0.02480 |
| Clocked | 0.9768 | 73.590..91.553 | 160.002..199.059 | 58.537..72.826 | 292.128..363.439 | `fir + qcnn_im2col` | 10540.820 | 0.02771..0.03448 |
| Clocked | 0.9826 | 60.215..74.095 | 130.922..161.101 | 47.898..58.939 | 239.035..294.135 | `fir + qcnn` | 14655.195 | 0.01631..0.02007 |
| Clocked | 0.9826 | 60.215..74.095 | 130.922..161.101 | 47.898..58.939 | 239.035..294.135 | `fir + qcnn_im2col` | 10540.820 | 0.02268..0.02790 |
| Gated | 0.9624 | 6.687..7.576 | 50.801..57.038 | 18.726..21.186 | 76.213..85.799 | `fir + qcnn` | 14655.195 | 0.00520..0.00585 |
| Gated | 0.9624 | 6.687..7.576 | 50.801..57.038 | 18.726..21.186 | 76.213..85.799 | `fir + qcnn_im2col` | 10540.820 | 0.00723..0.00814 |
| Gated | 0.9768 | 4.744..5.306 | 35.976..39.916 | 13.125..14.681 | 53.845..59.903 | `fir + qcnn` | 14655.195 | 0.00367..0.00409 |
| Gated | 0.9768 | 4.744..5.306 | 35.976..39.916 | 13.125..14.681 | 53.845..59.903 | `fir + qcnn_im2col` | 10540.820 | 0.00511..0.00568 |
| Gated | 0.9826 | 3.961..4.392 | 30.005..33.019 | 10.869..12.060 | 44.835..49.472 | `fir + qcnn` | 14655.195 | 0.00306..0.00338 |
| Gated | 0.9826 | 3.961..4.392 | 30.005..33.019 | 10.869..12.060 | 44.835..49.472 | `fir + qcnn_im2col` | 10540.820 | 0.00425..0.00469 |

### Continuous vs burst, one inference at 1 Hz [I]

Assumed: the FIR and every tile back to back on one tank, configuration load not priced [I]; the tank model of App 3 (`apps_tank`).

| Set | Label | Mode | η | Busy cycles | Period cycles | Peak load (pF) | Mean load (pF) | Ballast bits | Stored (pJ) | Loss/cycle (fJ) | τ (cycles) | Ring-up (cycles) | Fits | Continuous (nJ) | Burst (nJ) | Break-even idle cycles | Ledger (nJ) | Continuous total (nJ) | Burst total (nJ) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Clocked | 0.977 | 8384 | 10000000 | 39.608 | 39.608 | 0 | 524.657 | 1423.594 | 1016 | 5080 | yes | 14224.008 | 7.756 | 5448 | 327.806..441.787 | 14551.815..14665.795 | 335.563..449.544 |
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | Gated | 0.977 | 8384 | 10000000 | 16.597 | 12.097 | 14 | 224.687 | 596.235 | 1049 | 5244 | yes | 5957.969 | 3.966 | 5621 | 60.413..69.662 | 6018.382..6027.631 | 64.379..73.628 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Clocked | 0.9768 | 8384 | 1000000 | 39.608 | 39.608 | 0 | 385.463 | 1045.912 | 1166 | 5832 | yes | 1037.143 | 6.485 | 6201 | 292.128..363.439 | 1329.272..1400.582 | 298.613..369.924 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | Gated | 0.9768 | 8384 | 1000000 | 16.597 | 12.097 | 14 | 165.076 | 438.052 | 1206 | 6029 | yes | 434.831 | 3.258 | 6406 | 53.845..59.903 | 488.676..494.734 | 57.102..63.160 |
