<!-- GENERATED from crates/recant-cli by recant-battery-report; do not edit -->
# App 4 on the engine apps: generated numbers

App 4 (`system_battery_analyzer`, #54) on the live runs of App 1, App 2's native Kalman stream and App 3 (`crates/recant-cli/src/apps_battery.rs`) at the committed tables, against Baseline A's measured rows. `scripts/generate/all.sh` writes this file; `--check` fails if it is stale. App 2's `PidQ15::step` on Recant-Core is not in this file: its Tier 2 test renders it, as its tick needs the RV32IM IR of `recant-workloads` [I]. Every energy carries its price set's label: CALIBRATED where #23's gate is closed at the set's pick (`stage2-10MHz`), UNCALIBRATED where it is open (`stage2-1MHz`); a CALIBRATED set keeps every [I] input, each set's listed below; [I] marks an input or assumption, `not priced [I]` work outside the ledger.

Price sets:

- `stage2-10MHz`: CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: class forward, class uncompute, class burn, class park, class control, class io, assume levels-7/4, assume held-bits, assume adder-per-step, assume step-per-cycle, assume bank-20pF, assume bank-driver, assume bank-controller, assume bank-class-loads, assume ideal-drivers, assume exch-bank-slice, assume exch-ideal-periphery, assume exch-wire-pitch
- `stage2-1MHz`: UNCALIBRATED (stage2-1MHz, sim inputs; gate open); [I]: class forward, class uncompute, class burn, class park, class memory, class control, class io, assume levels-7/4, assume held-bits, assume adder-per-step, assume step-per-cycle, assume bank-20pF, assume bank-driver, assume bank-controller, assume bank-class-loads, assume ideal-drivers

## App 2 on the engine: per stream and per step

One event is one 12-step stream of `spec/lang/examples/scoped/ekf_1d_q16.rc` on 4 PEs, each `// run:` line of the file one checked record (bit-exact with the run line and the interpreter, registers and latches clean, the backward run back to the start). Per stream = the ledger plus one wake's burst tank (an UPPER BOUND); per step = per stream / 12. Baseline A's `ekf_q16` runs the 4-state range-bearing `EkfQ16`, another filter [I]: the ratio compares two filters, not one filter on two machines [I]. That filter as the Recant source `std/ekf_q16.rc` (#2022), bit-exact with `EkfQ16`, does not map onto the engine array (its store words pass the registers of the mapper's 12 PEs) [I]; App 2's control tick prices it on Recant-Core (`recant_cli::apps_auv`).

| Set | Label | Ledger rows | Recant per stream (nJ) | Recant per step (nJ) | Baseline A | Baseline A per stream (nJ) | Baseline A per step (nJ) | Compute ratio |
|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 6.505..332.970 | 0.542..27.748 | `ekf_q16` × 12 / 8 (`EkfQ16`, another filter [I]) | 28055.646 | 2337.970 | 0.0002..0.0119 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 6.071..188.137 | 0.506..15.678 | `ekf_q16` × 12 / 8 (`EkfQ16`, another filter [I]) | 28055.646 | 2337.970 | 0.0002..0.0067 |

## App 4: system_battery_analyzer (#54)

A CR2032 sensor node that wakes once per event, samples its ADC, runs one event of an app's compute and logs a frame to Tier-2 NVM, with or without an ambient harvester. Compute per event: the live runs of App 1: grid_phasor_monitor (#45); App 2 on the engine: `ekf_1d_q16.rc` (#46, #976); App 3: infra_vibration_anomaly, `qcnn` (#48); App 3 on `digits_cnn1d_qdq.onnx` (#48, #951); App 3 on `digits_cnn2d_qdq.onnx` (#48, #951); App 3 on `digits_resnet1d_qdq.onnx` (#48, #986), Recant against Baseline A; Recant's figure is the envelope of every ledger row of the set plus each mode's burst tank (an UPPER BOUND of one wake's tank cost), Baseline A's its cheapest measured rows. Every energy carries its set's label below: CALIBRATED at `stage2-10MHz` (#23's gate closed at 10 MHz), UNCALIBRATED at `stage2-1MHz` (gate open at 1 MHz); every [I] input stays [I]. Not priced: radio / RF transmission of the log frames not priced [I] outside the Radio TX section (its payload bits only, a LOWER BOUND [I]); DC-DC converter efficiency and quiescent loss beyond the stated sleep floor not priced [I]; sensor analog bias, warm-up and drift not priced [I]; harvester intermittency (dark hours, still machines), its storage capacitor's leakage and its cold start not priced [I] (every harvest is a mean); the cell's capacity fade under pulse load, temperature and its rising internal resistance not priced [I]; Tier-2 NVM program and erase energy of the log frames not priced [I]; board leakage not priced [I]; App 2 on the engine array runs the scalar steady-state Q16.16 Kalman filter `ekf_1d_q16.rc` (fixed gain, no Jacobian, no matrix inverse) while Baseline A's `ekf_q16` runs the 4-state range-bearing `EkfQ16`, another filter [I]: that ratio compares two filters, not one filter on two machines [I]; the 4-state filter itself, `std/ekf_q16.rc`, does not map onto the engine array and is priced on Recant-Core in App 2's tick only, not in these events [I]; the 6-DOF navigation EKF not priced on either side [I]; every compute boundary of Apps 1..3 as their sections state (configuration loads and input streaming, controller-side im2col and the ONNX stages App 3 marks controller-side).

### The system [I]

- Cell: Panasonic CR2032 (Li/MnO2), datasheet nominal: 225 mAh at 3 V = 2430.0 J usable; self-discharge 1%/year = 0.770 µW mean (not offset by a harvester: the cell is primary); shelf life 10 years, the cap of every lifetime.
- Per event, the same for Recant and Baseline A: wake 150.0 nJ, 3.0 nJ per ADC sample, sensor IO 60.0 nJ; sleep floor 0.450 µW. Load = rate × (compute + wake + samples × ADC + IO) + sleep; drain = max(0, load − harvest) + self-discharge; lifetime = cell energy / drain, capped by the shelf life.
- Event rates: 0.1, 1, 10, 100 Hz. A rate is INFEASIBLE for an arm when its active time per event is longer than the period.
- Tier-2 NVM log: 64 KiB region, wear-leveling efficiency 0.8, 8-byte frame header, one program of every page a frame touches per event; missions 5, 10 years.

| Harvester | Mean power (µW) | Conditions |
|---|---|---|
| none (battery only) | 0 | no harvester |
| indoor photovoltaic | 20 | about 1 cm² amorphous-Si cell at about 200 lux office light (class 10..50 µW) |
| wearable TEG | 30 | body-heat thermoelectric generator, ΔT about 1..2 K (class about 30 µW) |
| piezo vibration | 50 | cantilever at machine-vibration resonance, about 0.1 g (class 20..100 µW) |

| NVM | Endurance (cycles) | Page (bytes) |
|---|---|---|
| NOR Flash | 1e5 | 256 |
| ReRAM | 1e6 | 32 |
| MRAM / FRAM | 1e12 | 4 |

### Compute per event

| App | Unit | Set | Label | Ledger rows | Recant (nJ) | Recant active (ms) | Baseline A | Baseline A (nJ) | Baseline A active (ms) | Compute ratio | ADC samples | Wake + ADC + IO (nJ) | Frame (bytes) | Source |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | one grid cycle (Q15 FFT + harmonic detector + ChaCha20 + CRC-32) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 24.770..793.462 | 1.2099 | `fft + chacha20 + crc32_table` | 843.954 | 0.6622 | 0.0294..0.9402 | 64 | 402.0 | 126 | `recant_engine::apps_grid` rows and tank (Baseline A has no harmonic detector row: the ratio is conservative against Recant [I]) |
| App 1: grid_phasor_monitor (#45) | one grid cycle (Q15 FFT + harmonic detector + ChaCha20 + CRC-32) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 23.723..445.349 | 12.8888 | `fft + chacha20 + crc32_table` | 843.954 | 0.6622 | 0.0281..0.5277 | 64 | 402.0 | 126 | `recant_engine::apps_grid` rows and tank (Baseline A has no harmonic detector row: the ratio is conservative against Recant [I]) |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | one 12-step stream of the scalar Q16.16 Kalman filter on 4 PEs | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 6.505..332.970 | 0.8694 | `ekf_q16` × 12 / 8 (`EkfQ16`, another filter [I]) | 28055.646 | 22.7092 | 0.0002..0.0119 | 12 | 246.0 | 104 | `recant_cli::apps_battery_ekf` rows and tank (Baseline A runs `EkfQ16`, another filter [I]) |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | one 12-step stream of the scalar Q16.16 Kalman filter on 4 PEs | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 6.071..188.137 | 9.1600 | `ekf_q16` × 12 / 8 (`EkfQ16`, another filter [I]) | 28055.646 | 22.7092 | 0.0002..0.0067 | 12 | 246.0 | 104 | `recant_cli::apps_battery_ekf` rows and tank (Baseline A runs `EkfQ16`, another filter [I]) |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | one inference (Q15 FIR + the qcnn GEMM tiles and max-pooling runs) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 141.253..2275.107 | 2.5009 | `fir + qcnn_im2col` | 10540.758 | 8.5847 | 0.0134..0.2158 | 64 | 402.0 | 12 | `recant_engine::apps_vib` rows and tank |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | one inference (Q15 FIR + the qcnn GEMM tiles and max-pooling runs) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 136.882..1272.938 | 25.8081 | `fir + qcnn_im2col` | 10540.758 | 8.5847 | 0.0130..0.1208 | 64 | 402.0 | 12 | `recant_engine::apps_vib` rows and tank |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 27.834..592.318 | 1.0356 | `fir + qcnn_im2col` | 10540.758 | 8.5847 | 0.0026..0.0562 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 26.479..332.999 | 11.1410 | `fir + qcnn_im2col` | 10540.758 | 8.5847 | 0.0025..0.0316 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 39.329..792.661 | 1.2108 | `fir + qcnn_im2col` | 10540.758 | 8.5847 | 0.0037..0.0752 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 37.554..444.902 | 12.8930 | `fir + qcnn_im2col` | 10540.758 | 8.5847 | 0.0036..0.0422 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 57.633..1060.700 | 1.4381 | `fir + qcnn_im2col` | 10540.758 | 8.5847 | 0.0055..0.1006 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles and pool and Add runs) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 55.183..594.618 | 15.1811 | `fir + qcnn_im2col` | 10540.758 | 8.5847 | 0.0052..0.0564 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |

### Amdahl: compute-only against whole-system ratio

The system ratio is Recant's load over Baseline A's at the rate; the wake, ADC, IO and sleep floor are the same on both sides, so it lies between the compute ratio and 1 and nears 1 as they dominate.

| App | Set | Rate (Hz) | Fits | Compute ratio | System ratio | Recant load (µW) | Baseline A load (µW) |
|---|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 0.1 | both | 0.0294..0.9402 | 0.8574..0.9912 | 0.493..0.570 | 0.575 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 1 | both | 0.0294..0.9402 | 0.5170..0.9702 | 0.877..1.645 | 1.696 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | both | 0.0294..0.9402 | 0.3654..0.9609 | 4.718..12.405 | 12.910 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | both | 0.0294..0.9402 | 0.3449..0.9596 | 43.127..119.996 | 125.045 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | both | 0.0281..0.5277 | 0.8573..0.9306 | 0.493..0.535 | 0.575 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | both | 0.0281..0.5277 | 0.5164..0.7650 | 0.876..1.297 | 1.696 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | both | 0.0281..0.5277 | 0.3646..0.6912 | 4.707..8.923 | 12.910 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0281..0.5277 | 0.3441..0.6812 | 43.022..85.185 | 125.045 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | both | 0.0002..0.0119 | 0.1449..0.1548 | 0.475..0.508 | 3.280 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | both | 0.0002..0.0119 | 0.0244..0.0358 | 0.703..1.029 | 28.752 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | both | 0.0002..0.0119 | 0.0105..0.0220 | 2.975..6.240 | 283.466 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | Baseline A INFEASIBLE | 0.0002..0.0119 | 0.0091..0.0206 | 25.700..58.347 | 2830.615 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | both | 0.0002..0.0067 | 0.1449..0.1504 | 0.475..0.493 | 3.280 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | both | 0.0002..0.0067 | 0.0244..0.0308 | 0.702..0.884 | 28.752 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | both | 0.0002..0.0067 | 0.0105..0.0169 | 2.971..4.791 | 283.466 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | Baseline A INFEASIBLE | 0.0002..0.0067 | 0.0091..0.0155 | 25.657..43.864 | 2830.615 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | both | 0.0134..0.2158 | 0.3266..0.4648 | 0.504..0.718 | 1.544 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | both | 0.0134..0.2158 | 0.0872..0.2745 | 0.993..3.127 | 11.393 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | both | 0.0134..0.2158 | 0.0535..0.2477 | 5.883..27.221 | 109.878 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | both | 0.0134..0.2158 | 0.0500..0.2450 | 54.775..268.161 | 1094.726 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | both | 0.0130..0.1208 | 0.3263..0.3999 | 0.504..0.617 | 1.544 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | both | 0.0130..0.1208 | 0.0868..0.1865 | 0.989..2.125 | 11.393 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | both | 0.0130..0.1208 | 0.0531..0.1565 | 5.839..17.199 | 109.878 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0130..0.1208 | 0.0496..0.1534 | 54.338..167.944 | 1094.726 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | both | 0.0026..0.0562 | 0.3192..0.3558 | 0.493..0.549 | 1.544 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | both | 0.0026..0.0562 | 0.0772..0.1268 | 0.880..1.444 | 11.393 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | both | 0.0026..0.0562 | 0.0432..0.0946 | 4.748..10.393 | 109.878 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | both | 0.0026..0.0562 | 0.0397..0.0912 | 43.433..99.882 | 1094.726 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | both | 0.0025..0.0316 | 0.3191..0.3390 | 0.493..0.523 | 1.544 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | both | 0.0025..0.0316 | 0.0771..0.1040 | 0.878..1.185 | 11.393 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | both | 0.0025..0.0316 | 0.0431..0.0710 | 4.735..7.800 | 109.878 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0025..0.0316 | 0.0396..0.0676 | 43.298..73.950 | 1094.726 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | both | 0.0037..0.0752 | 0.3200..0.3688 | 0.494..0.569 | 1.544 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | both | 0.0037..0.0752 | 0.0782..0.1444 | 0.891..1.645 | 11.393 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | both | 0.0037..0.0752 | 0.0443..0.1128 | 4.863..12.397 | 109.878 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | both | 0.0037..0.0752 | 0.0407..0.1095 | 44.583..119.916 | 1094.726 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | both | 0.0036..0.0422 | 0.3199..0.3462 | 0.494..0.535 | 1.544 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | both | 0.0036..0.0422 | 0.0781..0.1138 | 0.890..1.297 | 11.393 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | both | 0.0036..0.0422 | 0.0441..0.0812 | 4.846..8.919 | 109.878 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0036..0.0422 | 0.0406..0.0778 | 44.405..85.140 | 1094.726 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | both | 0.0055..0.1006 | 0.3212..0.3861 | 0.496..0.596 | 1.544 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | both | 0.0055..0.1006 | 0.0798..0.1679 | 0.910..1.913 | 11.393 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | both | 0.0055..0.1006 | 0.0459..0.1372 | 5.046..15.077 | 109.878 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | both | 0.0055..0.1006 | 0.0424..0.1340 | 46.413..146.720 | 1094.726 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | both | 0.0052..0.0564 | 0.3210..0.3559 | 0.496..0.550 | 1.544 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | both | 0.0052..0.0564 | 0.0796..0.1270 | 0.907..1.447 | 11.393 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | both | 0.0052..0.0564 | 0.0457..0.0948 | 5.022..10.416 | 109.878 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0052..0.0564 | 0.0422..0.0914 | 46.168..100.112 | 1094.726 |

### CR2032 lifetime

| App | Set | Rate (Hz) | Harvester | Recant (days) | Recant (years) | Recant | Baseline A (days) | Baseline A (years) | Baseline A |
|---|---|---|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | none (battery only) | 2134.784..3652.500 | 5.845..10.000 | BATTERY-LIMITED | 2055.987 | 5.629 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | none (battery only) | 232.888..640.704 | 0.638..1.754 | BATTERY-LIMITED | 223.542 | 0.612 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | indoor photovoltaic | 279.111..1176.924 | 0.764..3.222 | BATTERY-LIMITED | 265.793 | 0.728 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | wearable TEG | 309.862..2023.813 | 0.848..5.541 | BATTERY-LIMITED | 293.533 | 0.804 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | piezo vibration | 397.436..3652.500 | 1.088..10.000 | BATTERY-LIMITED..SELF-POWERED | 370.967 | 1.016 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | none (battery only) | 2901.425..3652.500 | 7.944..10.000 | BATTERY-LIMITED | 2055.987 | 5.629 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 223.542 | 0.612 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 265.793 | 0.728 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 293.533 | 0.804 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 370.967 | 1.016 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 952.690 | 2.608 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 2953.790 | 8.087 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 98.949 | 0.271 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 106.439 | 0.291 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 110.625 | 0.303 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 120.071 | 0.329 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | none (battery only) | 475.751..1062.505 | 1.303..2.909 | BATTERY-LIMITED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | indoor photovoltaic | 718.996..3652.500 | 1.969..10.000 | BATTERY-LIMITED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | wearable TEG | 965.928..3652.500 | 2.645..10.000 | BATTERY-LIMITED..SELF-POWERED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | piezo vibration | 3084.873..3652.500 | 8.446..10.000 | BATTERY-LIMITED..SELF-POWERED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 952.690 | 2.608 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 2953.790 | 8.087 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 98.949 | 0.271 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 106.439 | 0.291 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 110.625 | 0.303 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 120.071 | 0.329 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | none (battery only) | 630.129..1064.247 | 1.725..2.914 | BATTERY-LIMITED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | indoor photovoltaic | 1141.728..3652.500 | 3.126..10.000 | BATTERY-LIMITED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | wearable TEG | 1921.931..3652.500 | 5.262..10.000 | BATTERY-LIMITED..SELF-POWERED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | — | — | INFEASIBLE |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.383 | 6.331 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | none (battery only) | 1004.784..3652.500 | 2.751..10.000 | BATTERY-LIMITED | 254.185 | 0.696 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | indoor photovoltaic | 3519.545..3652.500 | 9.636..10.000 | BATTERY-LIMITED..SELF-POWERED | 310.267 | 0.849 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.739 | 0.955 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.745 | 1.270 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | none (battery only) | 104.581..506.343 | 0.286..1.386 | BATTERY-LIMITED | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | indoor photovoltaic | 112.983..791.243 | 0.309..2.166 | BATTERY-LIMITED | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | wearable TEG | 117.712..1100.985 | 0.322..3.014 | BATTERY-LIMITED | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | piezo vibration | 128.465..3652.500 | 0.352..10.000 | BATTERY-LIMITED | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.383 | 6.331 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | none (battery only) | 1565.161..3652.500 | 4.285..10.000 | BATTERY-LIMITED | 254.185 | 0.696 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.267 | 0.849 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.739 | 0.955 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.745 | 1.270 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.383 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | none (battery only) | 2519.438..3652.500 | 6.898..10.000 | BATTERY-LIMITED | 254.185 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.267 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.739 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.745 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | none (battery only) | 279.429..636.263 | 0.765..1.742 | BATTERY-LIMITED | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | indoor photovoltaic | 348.721..1162.026 | 0.955..3.181 | BATTERY-LIMITED | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | wearable TEG | 398.079..1980.158 | 1.090..5.421 | BATTERY-LIMITED | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | piezo vibration | 555.261..3652.500 | 1.520..10.000 | BATTERY-LIMITED..SELF-POWERED | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.383 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | none (battery only) | 3281.794..3652.500 | 8.985..10.000 | BATTERY-LIMITED | 254.185 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.267 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.739 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.745 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.383 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | none (battery only) | 2136.081..3652.500 | 5.848..10.000 | BATTERY-LIMITED | 254.185 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.267 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.739 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.745 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | none (battery only) | 233.042..620.136 | 0.638..1.698 | BATTERY-LIMITED | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | indoor photovoltaic | 279.333..1109.338 | 0.765..3.037 | BATTERY-LIMITED | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | wearable TEG | 310.136..1831.895 | 0.849..5.015 | BATTERY-LIMITED | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | piezo vibration | 397.886..3652.500 | 1.089..10.000 | BATTERY-LIMITED..SELF-POWERED | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.383 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | none (battery only) | 2902.763..3652.500 | 7.947..10.000 | BATTERY-LIMITED | 254.185 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.267 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.739 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.745 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.383 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | none (battery only) | 1774.782..3652.500 | 4.859..10.000 | BATTERY-LIMITED | 254.185 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.267 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.739 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.745 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | none (battery only) | 190.691..596.079 | 0.522..1.632 | BATTERY-LIMITED | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | indoor photovoltaic | 220.606..1034.641 | 0.604..2.833 | BATTERY-LIMITED | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | wearable TEG | 239.382..1636.760 | 0.655..4.481 | BATTERY-LIMITED | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | piezo vibration | 288.491..3652.500 | 0.790..10.000 | BATTERY-LIMITED..SELF-POWERED | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.383 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | none (battery only) | 2514.258..3652.500 | 6.884..10.000 | BATTERY-LIMITED | 254.185 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.267 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.739 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.745 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 26.901 | 0.074 | BATTERY-LIMITED |

### Energy-neutral break-even

The highest event rate each harvester carries with no drain on the cell but its self-discharge: (harvest − sleep) / whole event. Max rate = 1 / active time.

| App | Set | Harvester | Recant neutral (Hz) | Baseline A neutral (Hz) | Recant max rate (Hz) | Baseline A max rate (Hz) |
|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | indoor photovoltaic | 16.354..45.809 | 15.691 | 826.499 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | wearable TEG | 24.718..69.241 | 23.717 | 826.499 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | piezo vibration | 41.448..116.105 | 39.769 | 826.499 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | indoor photovoltaic | 23.072..45.922 | 15.691 | 77.587 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | wearable TEG | 34.873..69.411 | 23.717 | 77.587 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | piezo vibration | 58.476..116.390 | 39.769 | 77.587 | 1510.054 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | indoor photovoltaic | 33.767..77.424 | 0.691 | 1150.255 | 44.035 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | wearable TEG | 51.039..117.028 | 1.044 | 1150.255 | 44.035 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | piezo vibration | 85.583..196.234 | 1.751 | 1150.255 | 44.035 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | indoor photovoltaic | 45.032..77.557 | 0.691 | 109.170 | 44.035 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | wearable TEG | 68.066..117.229 | 1.044 | 109.170 | 44.035 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | piezo vibration | 114.134..196.572 | 1.751 | 109.170 | 44.035 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | indoor photovoltaic | 7.303..35.987 | 1.787 | 399.853 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | wearable TEG | 11.038..54.395 | 2.700 | 399.853 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | piezo vibration | 18.509..91.210 | 4.528 | 399.853 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | indoor photovoltaic | 11.672..36.279 | 1.787 | 38.748 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | wearable TEG | 17.642..54.836 | 2.700 | 38.748 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | piezo vibration | 29.583..91.950 | 4.528 | 38.748 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | indoor photovoltaic | 19.662..45.483 | 1.787 | 965.623 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | wearable TEG | 29.719..68.747 | 2.700 | 965.623 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | piezo vibration | 49.833..115.277 | 4.528 | 965.623 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | indoor photovoltaic | 26.599..45.627 | 1.787 | 89.759 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | wearable TEG | 40.204..68.965 | 2.700 | 89.759 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | piezo vibration | 67.415..115.642 | 4.528 | 89.759 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | indoor photovoltaic | 16.364..44.298 | 1.787 | 825.899 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | wearable TEG | 24.735..66.957 | 2.700 | 825.899 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | piezo vibration | 41.476..112.274 | 4.528 | 825.899 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | indoor photovoltaic | 23.084..44.477 | 1.787 | 77.562 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | wearable TEG | 34.892..67.227 | 2.700 | 77.562 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | piezo vibration | 58.507..112.728 | 4.528 | 77.562 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | indoor photovoltaic | 13.366..42.534 | 1.787 | 695.350 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | wearable TEG | 20.202..64.290 | 2.700 | 695.350 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | piezo vibration | 33.876..107.803 | 4.528 | 695.350 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | indoor photovoltaic | 19.616..42.762 | 1.787 | 65.872 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | wearable TEG | 29.650..64.635 | 2.700 | 65.872 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | piezo vibration | 49.718..108.381 | 4.528 | 65.872 | 116.486 |

### Tier-2 NVM write endurance

The same on both sides: the frame and the rate set the wear.

| App | Frame (bytes) | NVM | Rate (Hz) | Pages / event | Page writes / year | Years to wear-out | 5-year | 10-year |
|---|---|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | 126 | NOR Flash | 0.1 | 1 | 3.156e6 | 6.490 | PASS | FAIL |
| App 1: grid_phasor_monitor (#45) | 126 | NOR Flash | 1 | 1 | 3.156e7 | 0.649 | FAIL | FAIL |
| App 1: grid_phasor_monitor (#45) | 126 | NOR Flash | 10 | 1 | 3.156e8 | 0.065 | FAIL | FAIL |
| App 1: grid_phasor_monitor (#45) | 126 | NOR Flash | 100 | 1 | 3.156e9 | 0.006 | FAIL | FAIL |
| App 1: grid_phasor_monitor (#45) | 126 | ReRAM | 0.1 | 4 | 1.262e7 | 129.794 | PASS | PASS |
| App 1: grid_phasor_monitor (#45) | 126 | ReRAM | 1 | 4 | 1.262e8 | 12.979 | PASS | PASS |
| App 1: grid_phasor_monitor (#45) | 126 | ReRAM | 10 | 4 | 1.262e9 | 1.298 | FAIL | FAIL |
| App 1: grid_phasor_monitor (#45) | 126 | ReRAM | 100 | 4 | 1.262e10 | 0.130 | FAIL | FAIL |
| App 1: grid_phasor_monitor (#45) | 126 | MRAM / FRAM | 0.1 | 32 | 1.010e8 | 1.298e8 | PASS | PASS |
| App 1: grid_phasor_monitor (#45) | 126 | MRAM / FRAM | 1 | 32 | 1.010e9 | 1.298e7 | PASS | PASS |
| App 1: grid_phasor_monitor (#45) | 126 | MRAM / FRAM | 10 | 32 | 1.010e10 | 1.298e6 | PASS | PASS |
| App 1: grid_phasor_monitor (#45) | 126 | MRAM / FRAM | 100 | 32 | 1.010e11 | 129794.408 | PASS | PASS |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | NOR Flash | 0.1 | 1 | 3.156e6 | 6.490 | PASS | FAIL |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | NOR Flash | 1 | 1 | 3.156e7 | 0.649 | FAIL | FAIL |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | NOR Flash | 10 | 1 | 3.156e8 | 0.065 | FAIL | FAIL |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | NOR Flash | 100 | 1 | 3.156e9 | 0.006 | FAIL | FAIL |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | ReRAM | 0.1 | 4 | 1.262e7 | 129.794 | PASS | PASS |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | ReRAM | 1 | 4 | 1.262e8 | 12.979 | PASS | PASS |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | ReRAM | 10 | 4 | 1.262e9 | 1.298 | FAIL | FAIL |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | ReRAM | 100 | 4 | 1.262e10 | 0.130 | FAIL | FAIL |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | MRAM / FRAM | 0.1 | 26 | 8.205e7 | 1.597e8 | PASS | PASS |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | MRAM / FRAM | 1 | 26 | 8.205e8 | 1.597e7 | PASS | PASS |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | MRAM / FRAM | 10 | 26 | 8.205e9 | 1.597e6 | PASS | PASS |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | 104 | MRAM / FRAM | 100 | 26 | 8.205e10 | 159746.963 | PASS | PASS |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | NOR Flash | 0.1 | 1 | 3.156e6 | 6.490 | PASS | FAIL |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | NOR Flash | 1 | 1 | 3.156e7 | 0.649 | FAIL | FAIL |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | NOR Flash | 10 | 1 | 3.156e8 | 0.065 | FAIL | FAIL |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | NOR Flash | 100 | 1 | 3.156e9 | 0.006 | FAIL | FAIL |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | ReRAM | 0.1 | 1 | 3.156e6 | 519.178 | PASS | PASS |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | ReRAM | 1 | 1 | 3.156e7 | 51.918 | PASS | PASS |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | ReRAM | 10 | 1 | 3.156e8 | 5.192 | PASS | FAIL |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | ReRAM | 100 | 1 | 3.156e9 | 0.519 | FAIL | FAIL |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | MRAM / FRAM | 0.1 | 3 | 9.467e6 | 1.384e9 | PASS | PASS |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | MRAM / FRAM | 1 | 3 | 9.467e7 | 1.384e8 | PASS | PASS |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | MRAM / FRAM | 10 | 3 | 9.467e8 | 1.384e7 | PASS | PASS |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | 12 | MRAM / FRAM | 100 | 3 | 9.467e9 | 1.384e6 | PASS | PASS |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | NOR Flash | 0.1 | 1 | 3.156e6 | 6.490 | PASS | FAIL |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | NOR Flash | 1 | 1 | 3.156e7 | 0.649 | FAIL | FAIL |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | NOR Flash | 10 | 1 | 3.156e8 | 0.065 | FAIL | FAIL |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | NOR Flash | 100 | 1 | 3.156e9 | 0.006 | FAIL | FAIL |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | ReRAM | 0.1 | 1 | 3.156e6 | 519.178 | PASS | PASS |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | ReRAM | 1 | 1 | 3.156e7 | 51.918 | PASS | PASS |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | ReRAM | 10 | 1 | 3.156e8 | 5.192 | PASS | FAIL |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | ReRAM | 100 | 1 | 3.156e9 | 0.519 | FAIL | FAIL |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | MRAM / FRAM | 0.1 | 5 | 1.578e7 | 8.307e8 | PASS | PASS |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | MRAM / FRAM | 1 | 5 | 1.578e8 | 8.307e7 | PASS | PASS |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | MRAM / FRAM | 10 | 5 | 1.578e9 | 8.307e6 | PASS | PASS |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | 18 | MRAM / FRAM | 100 | 5 | 1.578e10 | 830684.209 | PASS | PASS |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | NOR Flash | 0.1 | 1 | 3.156e6 | 6.490 | PASS | FAIL |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | NOR Flash | 1 | 1 | 3.156e7 | 0.649 | FAIL | FAIL |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | NOR Flash | 10 | 1 | 3.156e8 | 0.065 | FAIL | FAIL |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | NOR Flash | 100 | 1 | 3.156e9 | 0.006 | FAIL | FAIL |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | ReRAM | 0.1 | 1 | 3.156e6 | 519.178 | PASS | PASS |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | ReRAM | 1 | 1 | 3.156e7 | 51.918 | PASS | PASS |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | ReRAM | 10 | 1 | 3.156e8 | 5.192 | PASS | FAIL |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | ReRAM | 100 | 1 | 3.156e9 | 0.519 | FAIL | FAIL |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | MRAM / FRAM | 0.1 | 5 | 1.578e7 | 8.307e8 | PASS | PASS |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | MRAM / FRAM | 1 | 5 | 1.578e8 | 8.307e7 | PASS | PASS |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | MRAM / FRAM | 10 | 5 | 1.578e9 | 8.307e6 | PASS | PASS |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | 18 | MRAM / FRAM | 100 | 5 | 1.578e10 | 830684.209 | PASS | PASS |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | NOR Flash | 0.1 | 1 | 3.156e6 | 6.490 | PASS | FAIL |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | NOR Flash | 1 | 1 | 3.156e7 | 0.649 | FAIL | FAIL |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | NOR Flash | 10 | 1 | 3.156e8 | 0.065 | FAIL | FAIL |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | NOR Flash | 100 | 1 | 3.156e9 | 0.006 | FAIL | FAIL |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | ReRAM | 0.1 | 1 | 3.156e6 | 519.178 | PASS | PASS |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | ReRAM | 1 | 1 | 3.156e7 | 51.918 | PASS | PASS |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | ReRAM | 10 | 1 | 3.156e8 | 5.192 | PASS | FAIL |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | ReRAM | 100 | 1 | 3.156e9 | 0.519 | FAIL | FAIL |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | MRAM / FRAM | 0.1 | 5 | 1.578e7 | 8.307e8 | PASS | PASS |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | MRAM / FRAM | 1 | 5 | 1.578e8 | 8.307e7 | PASS | PASS |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | MRAM / FRAM | 10 | 5 | 1.578e9 | 8.307e6 | PASS | PASS |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | 18 | MRAM / FRAM | 100 | 5 | 1.578e10 | 830684.209 | PASS | PASS |

### Radio TX [I]

Each event sends one frame: nRF52-class BLE at 1 Mbps and 0 dBm, DC/DC on, 14..32 nJ per payload bit [I], the same for Recant and Baseline A. Only the payload's bits are priced (BLE preamble, access address, header, MIC and CRC, connection events, receive windows and the radio's start not priced [I]), so each radio figure is a LOWER BOUND. TX: the logged frame (App 3's is its verdict) or the raw frame, the 8-byte header and every ADC sample of the event at 2 bytes (Q15) [I]. With the radio the system ratio is (Recant + overhead + radio) / (Baseline A + overhead + radio) at the rate; each band spans the compute's ends and the radio's ends.

#### Frame size against the advantage

Each app at its first set: the system ratio without and with the radio at the top rates. A frame whose radio energy is far above Baseline A's compute takes the ratio to 1 (no system advantage); a short verdict keeps it.

| App | Set | TX | Bytes on air | Compute ratio | no radio at 10 Hz | no radio at 100 Hz | with radio at 10 Hz | with radio at 100 Hz |
|---|---|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | logged frame | 126 | 0.0294..0.9402 | 0.3654..0.9609 | 0.3449..0.9596 | 0.9468..0.9985 | 0.9467..0.9985 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | raw frame | 136 | 0.0294..0.9402 | 0.3654..0.9609 | 0.3449..0.9596 | 0.9504..0.9986 | 0.9503..0.9986 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | logged frame | 104 | 0.0002..0.0119 | 0.0105..0.0220 | 0.0091..0.0206 | 0.2987..0.4957 | 0.2980..0.4953 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | raw frame | 32 | 0.0002..0.0119 | 0.0105..0.0220 | 0.0091..0.0206 | 0.1216..0.2413 | 0.1204..0.2404 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | logged frame | 12 | 0.0134..0.2158 | 0.0535..0.2477 | 0.0500..0.2450 | 0.1567..0.4121 | 0.1539..0.4104 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | raw frame | 136 | 0.0134..0.2158 | 0.0535..0.2477 | 0.0500..0.2450 | 0.6034..0.8195 | 0.6028..0.8194 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 18 | 0.0026..0.0562 | 0.0432..0.0946 | 0.0397..0.0912 | 0.1915..0.3621 | 0.1890..0.3604 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 136 | 0.0026..0.0562 | 0.0432..0.0946 | 0.0397..0.0912 | 0.5990..0.7828 | 0.5984..0.7826 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 18 | 0.0037..0.0752 | 0.0443..0.1128 | 0.0407..0.1095 | 0.1924..0.3750 | 0.1899..0.3733 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 136 | 0.0037..0.0752 | 0.0443..0.1128 | 0.0407..0.1095 | 0.5995..0.7872 | 0.5989..0.7870 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | logged frame | 18 | 0.0055..0.1006 | 0.0459..0.1372 | 0.0424..0.1340 | 0.1938..0.3921 | 0.1913..0.3906 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | raw frame | 136 | 0.0055..0.1006 | 0.0459..0.1372 | 0.0424..0.1340 | 0.6002..0.7930 | 0.5996..0.7928 |

#### Per event

Compute + sensor = compute plus the wake, ADC and IO overhead. Neutral = the piezo vibration harvest's (50 µW) energy-neutral rate with the radio in the event.

| App | Set | TX | Bytes on air | Radio (nJ) [I] | Recant compute + sensor (nJ) | Baseline A compute + sensor (nJ) | Radio / Recant compute + sensor | Recant neutral with radio (Hz) | Baseline A neutral with radio (Hz) |
|---|---|---|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | logged frame | 126 | 14112.0..32256.0 | 426.770..1195.462 | 1245.954 | 11.805..75.582 | 1.481..3.408 | 1.479..3.226 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | raw frame | 136 | 15232.0..34816.0 | 426.770..1195.462 | 1245.954 | 12.742..81.580 | 1.376..3.164 | 1.374..3.007 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | logged frame | 126 | 14112.0..32256.0 | 425.723..847.349 | 1245.954 | 16.654..75.768 | 1.497..3.408 | 1.479..3.226 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | raw frame | 136 | 15232.0..34816.0 | 425.723..847.349 | 1245.954 | 17.976..81.781 | 1.389..3.165 | 1.374..3.007 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | logged frame | 104 | 11648.0..26624.0 | 252.505..578.970 | 28301.646 | 20.118..105.440 | 1.821..4.164 | 0.902..1.240 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | raw frame | 32 | 3584.0..8192.0 | 252.505..578.970 | 28301.646 | 6.190..32.443 | 5.649..12.915 | 1.358..1.554 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | logged frame | 104 | 11648.0..26624.0 | 252.071..434.137 | 28301.646 | 26.830..105.621 | 1.831..4.164 | 0.902..1.240 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | raw frame | 32 | 3584.0..8192.0 | 252.071..434.137 | 28301.646 | 8.255..32.499 | 5.744..12.917 | 1.358..1.554 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | logged frame | 12 | 1344.0..3072.0 | 543.253..2677.107 | 10942.758 | 0.502..5.655 | 8.619..26.255 | 3.536..4.033 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | raw frame | 136 | 15232.0..34816.0 | 543.253..2677.107 | 10942.758 | 5.690..64.088 | 1.322..3.141 | 1.083..1.893 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | logged frame | 12 | 1344.0..3072.0 | 538.882..1674.938 | 10942.758 | 0.802..5.701 | 10.438..26.316 | 3.536..4.033 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | raw frame | 136 | 15232.0..34816.0 | 538.882..1674.938 | 10942.758 | 9.094..64.608 | 1.358..3.142 | 1.083..1.893 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 18 | 2016.0..4608.0 | 429.834..994.318 | 10942.758 | 2.028..10.720 | 8.845..20.259 | 3.186..3.824 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 136 | 15232.0..34816.0 | 429.834..994.318 | 10942.758 | 15.319..80.999 | 1.384..3.164 | 1.083..1.893 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 18 | 2016.0..4608.0 | 428.479..734.999 | 10942.758 | 2.743..10.754 | 9.274..20.270 | 3.186..3.824 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 136 | 15232.0..34816.0 | 428.479..734.999 | 10942.758 | 20.724..81.255 | 1.394..3.164 | 1.083..1.893 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 18 | 2016.0..4608.0 | 441.329..1194.661 | 10942.758 | 1.688..10.441 | 8.539..20.164 | 3.186..3.824 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 136 | 15232.0..34816.0 | 441.329..1194.661 | 10942.758 | 12.750..78.889 | 1.376..3.161 | 1.083..1.893 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 18 | 2016.0..4608.0 | 439.554..846.902 | 10942.758 | 2.380..10.483 | 9.084..20.179 | 3.186..3.824 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 136 | 15232.0..34816.0 | 439.554..846.902 | 10942.758 | 17.986..79.208 | 1.389..3.162 | 1.083..1.893 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | logged frame | 18 | 2016.0..4608.0 | 459.633..1462.700 | 10942.758 | 1.378..10.025 | 8.162..20.015 | 3.186..3.824 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | raw frame | 136 | 15232.0..34816.0 | 459.633..1462.700 | 10942.758 | 10.414..75.747 | 1.366..3.158 | 1.083..1.893 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | logged frame | 18 | 2016.0..4608.0 | 457.183..996.618 | 10942.758 | 2.023..10.079 | 8.841..20.035 | 3.186..3.824 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | raw frame | 136 | 15232.0..34816.0 | 457.183..996.618 | 10942.758 | 15.284..76.153 | 1.384..3.158 | 1.083..1.893 |

#### Radio-inclusive system by rate

Battery only (no harvester): the CR2032 lifetime with the radio in each side's event.

| App | Set | TX | Rate (Hz) | System ratio, no radio | System ratio, with radio | Recant with radio (years) | Recant | Baseline A with radio (years) | Baseline A |
|---|---|---|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | logged frame | 0.1 | 0.8574..0.9912 | 0.9587..0.9987 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | logged frame | 1 | 0.5170..0.9702 | 0.9482..0.9985 | 2.221..4.886 | BATTERY-LIMITED | 2.218..4.645 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | logged frame | 10 | 0.3654..0.9609 | 0.9468..0.9985 | 0.229..0.525 | BATTERY-LIMITED | 0.229..0.497 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | logged frame | 100 | 0.3449..0.9596 | 0.9467..0.9985 | 0.023..0.053 | BATTERY-LIMITED | 0.023..0.050 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | raw frame | 0.1 | 0.8574..0.9912 | 0.9610..0.9988 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | raw frame | 1 | 0.5170..0.9702 | 0.9516..0.9986 | 2.068..4.562 | BATTERY-LIMITED | 2.065..4.351 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | raw frame | 10 | 0.3654..0.9609 | 0.9504..0.9986 | 0.213..0.488 | BATTERY-LIMITED | 0.213..0.464 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | raw frame | 100 | 0.3449..0.9596 | 0.9503..0.9986 | 0.021..0.049 | BATTERY-LIMITED | 0.021..0.047 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | logged frame | 0.1 | 0.8573..0.9306 | 0.9587..0.9895 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | logged frame | 1 | 0.5164..0.7650 | 0.9481..0.9883 | 2.243..4.887 | BATTERY-LIMITED | 2.218..4.645 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | logged frame | 10 | 0.3646..0.6912 | 0.9467..0.9881 | 0.232..0.525 | BATTERY-LIMITED | 0.229..0.497 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | logged frame | 100 | 0.3441..0.6812 | 0.9466..0.9881 | — | INFEASIBLE | 0.023..0.050 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | raw frame | 0.1 | 0.8573..0.9306 | 0.9609..0.9902 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | raw frame | 1 | 0.5164..0.7650 | 0.9515..0.9891 | 2.088..4.562 | BATTERY-LIMITED | 2.065..4.351 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | raw frame | 10 | 0.3646..0.6912 | 0.9504..0.9890 | 0.215..0.488 | BATTERY-LIMITED | 0.213..0.464 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | raw frame | 100 | 0.3441..0.6812 | 0.9502..0.9889 | — | INFEASIBLE | 0.021..0.047 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | logged frame | 0.1 | 0.1449..0.1548 | 0.3690..0.5335 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | logged frame | 1 | 0.0244..0.0358 | 0.3057..0.4994 | 2.709..5.869 | BATTERY-LIMITED | 1.371..1.870 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | logged frame | 10 | 0.0105..0.0220 | 0.2987..0.4957 | 0.282..0.640 | BATTERY-LIMITED | 0.140..0.192 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | logged frame | 100 | 0.0091..0.0206 | 0.2980..0.4953 | 0.028..0.065 | BATTERY-LIMITED | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | raw frame | 0.1 | 0.1449..0.1548 | 0.2291..0.3237 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | raw frame | 1 | 0.0244..0.0358 | 0.1326..0.2496 | 7.707..10.000 | BATTERY-LIMITED | 2.042..2.326 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | raw frame | 10 | 0.0105..0.0220 | 0.1216..0.2413 | 0.866..1.945 | BATTERY-LIMITED | 0.210..0.241 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | raw frame | 100 | 0.0091..0.0206 | 0.1204..0.2404 | 0.088..0.200 | BATTERY-LIMITED | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | logged frame | 0.1 | 0.1449..0.1504 | 0.3690..0.5311 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | logged frame | 1 | 0.0244..0.0308 | 0.3057..0.4968 | 2.723..5.869 | BATTERY-LIMITED | 1.371..1.870 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | logged frame | 10 | 0.0105..0.0169 | 0.2987..0.4930 | 0.283..0.641 | BATTERY-LIMITED | 0.140..0.192 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | logged frame | 100 | 0.0091..0.0155 | 0.2980..0.4927 | 0.028..0.065 | BATTERY-LIMITED | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | raw frame | 0.1 | 0.1449..0.1504 | 0.2291..0.3202 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | raw frame | 1 | 0.0244..0.0308 | 0.1325..0.2457 | 7.821..10.000 | BATTERY-LIMITED | 2.042..2.326 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | raw frame | 10 | 0.0105..0.0169 | 0.1215..0.2373 | 0.880..1.945 | BATTERY-LIMITED | 0.210..0.241 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | raw frame | 100 | 0.0091..0.0155 | 0.1204..0.2365 | 0.089..0.200 | BATTERY-LIMITED | — | INFEASIBLE |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | logged frame | 0.1 | 0.3266..0.4648 | 0.3805..0.5536 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | logged frame | 1 | 0.0872..0.2745 | 0.1835..0.4286 | 10.000 | BATTERY-LIMITED | 5.054..5.701 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | logged frame | 10 | 0.0535..0.2477 | 0.1567..0.4121 | 1.312..3.832 | BATTERY-LIMITED | 0.545..0.621 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | logged frame | 100 | 0.0500..0.2450 | 0.1539..0.4104 | 0.134..0.405 | BATTERY-LIMITED | 0.055..0.063 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | raw frame | 0.1 | 0.3266..0.4648 | 0.6610..0.8355 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | raw frame | 1 | 0.0872..0.2745 | 0.6094..0.8211 | 1.989..4.531 | BATTERY-LIMITED | 1.639..2.811 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | raw frame | 10 | 0.0535..0.2477 | 0.6034..0.8195 | 0.205..0.484 | BATTERY-LIMITED | 0.168..0.293 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | raw frame | 100 | 0.0500..0.2450 | 0.6028..0.8194 | 0.021..0.049 | BATTERY-LIMITED | 0.017..0.029 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | logged frame | 0.1 | 0.3263..0.3999 | 0.3802..0.4994 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | logged frame | 1 | 0.0868..0.1865 | 0.1832..0.3593 | 10.000 | BATTERY-LIMITED | 5.054..5.701 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | logged frame | 10 | 0.0531..0.1565 | 0.1563..0.3408 | 1.581..3.841 | BATTERY-LIMITED | 0.545..0.621 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | logged frame | 100 | 0.0496..0.1534 | 0.1536..0.3389 | — | INFEASIBLE | 0.055..0.063 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | raw frame | 0.1 | 0.3263..0.3999 | 0.6608..0.8156 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | raw frame | 1 | 0.0868..0.1865 | 0.6092..0.7994 | 2.042..4.532 | BATTERY-LIMITED | 1.639..2.811 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | raw frame | 10 | 0.0531..0.1565 | 0.6032..0.7977 | 0.210..0.485 | BATTERY-LIMITED | 0.168..0.293 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | raw frame | 100 | 0.0496..0.1534 | 0.6026..0.7975 | — | INFEASIBLE | 0.017..0.029 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 0.1 | 0.3192..0.3558 | 0.3978..0.5038 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 1 | 0.0772..0.1268 | 0.2160..0.3783 | 10.000 | BATTERY-LIMITED | 4.591..5.431 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 10 | 0.0432..0.0946 | 0.1915..0.3621 | 1.345..2.999 | BATTERY-LIMITED | 0.491..0.589 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 100 | 0.0397..0.0912 | 0.1890..0.3604 | 0.137..0.313 | BATTERY-LIMITED | 0.049..0.059 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 0.1 | 0.3192..0.3558 | 0.6573..0.8021 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 1 | 0.0772..0.1268 | 0.6051..0.7847 | 2.079..4.561 | BATTERY-LIMITED | 1.639..2.811 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 10 | 0.0432..0.0946 | 0.5990..0.7828 | 0.214..0.488 | BATTERY-LIMITED | 0.168..0.293 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 100 | 0.0397..0.0912 | 0.5984..0.7826 | 0.021..0.049 | BATTERY-LIMITED | 0.017..0.029 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 0.1 | 0.3191..0.3390 | 0.3978..0.4909 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 1 | 0.0771..0.1040 | 0.2159..0.3620 | 10.000 | BATTERY-LIMITED | 4.591..5.431 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 10 | 0.0431..0.0710 | 0.1914..0.3455 | 1.409..3.000 | BATTERY-LIMITED | 0.491..0.589 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 100 | 0.0396..0.0676 | 0.1889..0.3438 | — | INFEASIBLE | 0.049..0.059 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 0.1 | 0.3191..0.3390 | 0.6572..0.7969 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 1 | 0.0771..0.1040 | 0.6051..0.7791 | 2.094..4.562 | BATTERY-LIMITED | 1.639..2.811 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 10 | 0.0431..0.0710 | 0.5990..0.7771 | 0.216..0.488 | BATTERY-LIMITED | 0.168..0.293 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 100 | 0.0396..0.0676 | 0.5984..0.7769 | — | INFEASIBLE | 0.017..0.029 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 0.1 | 0.3200..0.3688 | 0.3985..0.5138 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 1 | 0.0782..0.1444 | 0.2168..0.3908 | 10.000 | BATTERY-LIMITED | 4.591..5.431 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 10 | 0.0443..0.1128 | 0.1924..0.3750 | 1.300..2.985 | BATTERY-LIMITED | 0.491..0.589 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | logged frame | 100 | 0.0407..0.1095 | 0.1899..0.3733 | 0.132..0.312 | BATTERY-LIMITED | 0.049..0.059 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 0.1 | 0.3200..0.3688 | 0.6577..0.8060 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 1 | 0.0782..0.1444 | 0.6056..0.7890 | 2.068..4.558 | BATTERY-LIMITED | 1.639..2.811 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 10 | 0.0443..0.1128 | 0.5995..0.7872 | 0.213..0.487 | BATTERY-LIMITED | 0.168..0.293 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | raw frame | 100 | 0.0407..0.1095 | 0.5989..0.7870 | 0.021..0.049 | BATTERY-LIMITED | 0.017..0.029 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 0.1 | 0.3199..0.3462 | 0.3984..0.4965 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 1 | 0.0781..0.1138 | 0.2167..0.3690 | 10.000 | BATTERY-LIMITED | 4.591..5.431 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 10 | 0.0441..0.0812 | 0.1923..0.3527 | 1.381..2.987 | BATTERY-LIMITED | 0.491..0.589 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | logged frame | 100 | 0.0406..0.0778 | 0.1898..0.3510 | — | INFEASIBLE | 0.049..0.059 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 0.1 | 0.3199..0.3462 | 0.6576..0.7991 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 1 | 0.0781..0.1138 | 0.6055..0.7815 | 2.088..4.559 | BATTERY-LIMITED | 1.639..2.811 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 10 | 0.0441..0.0812 | 0.5994..0.7796 | 0.215..0.488 | BATTERY-LIMITED | 0.168..0.293 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | raw frame | 100 | 0.0406..0.0778 | 0.5988..0.7794 | — | INFEASIBLE | 0.017..0.029 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | logged frame | 0.1 | 0.3212..0.3861 | 0.3995..0.5272 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | logged frame | 1 | 0.0798..0.1679 | 0.2182..0.4075 | 10.000 | BATTERY-LIMITED | 4.591..5.431 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | logged frame | 10 | 0.0459..0.1372 | 0.1938..0.3921 | 1.243..2.964 | BATTERY-LIMITED | 0.491..0.589 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | logged frame | 100 | 0.0424..0.1340 | 0.1913..0.3906 | 0.127..0.310 | BATTERY-LIMITED | 0.049..0.059 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | raw frame | 0.1 | 0.3212..0.3861 | 0.6582..0.8114 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | raw frame | 1 | 0.0798..0.1679 | 0.6063..0.7948 | 2.053..4.553 | BATTERY-LIMITED | 1.639..2.811 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | raw frame | 10 | 0.0459..0.1372 | 0.6002..0.7930 | 0.212..0.487 | BATTERY-LIMITED | 0.168..0.293 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | raw frame | 100 | 0.0424..0.1340 | 0.5996..0.7928 | 0.021..0.049 | BATTERY-LIMITED | 0.017..0.029 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | logged frame | 0.1 | 0.3210..0.3559 | 0.3994..0.5040 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | logged frame | 1 | 0.0796..0.1270 | 0.2180..0.3784 | 10.000 | BATTERY-LIMITED | 4.591..5.431 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | logged frame | 10 | 0.0457..0.0948 | 0.1937..0.3623 | 1.345..2.967 | BATTERY-LIMITED | 0.491..0.589 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | logged frame | 100 | 0.0422..0.0914 | 0.1911..0.3606 | — | INFEASIBLE | 0.049..0.059 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | raw frame | 0.1 | 0.3210..0.3559 | 0.6582..0.8021 | 10.000 | BATTERY-LIMITED | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | raw frame | 1 | 0.0796..0.1270 | 0.6062..0.7848 | 2.079..4.554 | BATTERY-LIMITED | 1.639..2.811 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | raw frame | 10 | 0.0457..0.0948 | 0.6001..0.7829 | 0.214..0.487 | BATTERY-LIMITED | 0.168..0.293 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | raw frame | 100 | 0.0422..0.0914 | 0.5995..0.7827 | — | INFEASIBLE | 0.017..0.029 | BATTERY-LIMITED |

## EXCH-RAM standing hold against App 3's window [SIM on I]

A working set held in the #740 EXCH-RAM bank, priced at each set whose pick has a bank slice (the sets without one keep the [I] memory class and are not shown). Held: every bit pays the bank's standing hold every cycle; stopped: every bit pays #301's stopped cycles and one restart. The bank's select and routing between slices are not priced [I] (as the set's `omitted` line states).

#### stage2-10MHz (CALIBRATED (stage2-10MHz, sim inputs; gate closed))

Hold 477.6..1965.7 aJ per held bit per cycle with its bank share (the set's `omitted` standing hold, from crates/recant-energy/data/lal2_exch_hier.tsv) [SIM on I]; stopped 0.867 aJ per bit per cycle, restart 0.155 aJ and switches 15155.5 aJ per stop (#301, `lal2_restart.tsv`; switches [I]). App 3 window: 25009 cycles (busy and ring-up) = 2.5009 ms at 10 MHz; App 3 compute 141.253..2275.107 nJ.

| Working set (KiB) | Bits | Held per window (nJ) | Held / App 3 compute | Held continuous (mW) | Stopped per window (nJ) | Stopped continuous (µW) |
|---|---|---|---|---|---|---|
| 1 | 8192 | 97.8..402.7 | 0.043..2.851 | 0.039..0.161 | 0.302 | 0.071 |
| 4 | 32768 | 391.4..1610.9 | 0.172..11.404 | 0.156..0.644 | 1.207 | 0.284 |
| 16 | 131072 | 1565.5..6443.7 | 0.688..45.618 | 0.626..2.577 | 4.830 | 1.137 |
| 64 | 524288 | 6262.2..25774.6 | 2.752..182.471 | 2.504..10.306 | 19.320 | 4.548 |

Cap: held unstopped, a working set of 0.35..23.25 KiB costs one App 3 window as much as App 3's whole compute, and 0.31..1.28 KiB held continuously draws the whole piezo vibration harvest (50 µW). A larger working set held unstopped costs more than the compute it serves: it must stop its idle sub-columns (#301).
