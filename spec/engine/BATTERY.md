<!-- GENERATED from crates/recant-cli by recant-battery-report; do not edit -->
# App 4 on the engine apps: generated numbers

App 4 (`system_battery_analyzer`, #54) on the live runs of App 1, App 2's native Kalman stream and App 3 (`crates/recant-cli/src/apps_battery.rs`) at the committed tables, against Baseline A's measured rows. `scripts/generate/all.sh` writes this file; `--check` fails if it is stale. App 2's `PidQ15::step` on Recant-Core is not in this file: its Tier 2 test renders it, as its tick needs the RV32IM IR of `recant-workloads` [I]. Every energy carries its price set's label: CALIBRATED where #23's gate is closed at the set's pick (`stage2-10MHz`), UNCALIBRATED where it is open (`stage2-1MHz`); a CALIBRATED set keeps every [I] input, each set's listed below; [I] marks an input or assumption, `not priced [I]` work outside the ledger.

Price sets:

- `stage2-10MHz`: CALIBRATED (stage2-10MHz, sim inputs; gate closed); [I]: class forward, class uncompute, class burn, class park, class control, assume levels-7/4, assume held-bits, assume adder-per-step, assume step-per-cycle, assume bank-20pF, assume bank-driver, assume bank-controller, assume bank-class-loads, assume ideal-drivers, assume exch-bank-slice, assume exch-ideal-periphery, assume exch-wire-pitch
- `stage2-1MHz`: UNCALIBRATED (stage2-1MHz, sim inputs; gate open); [I]: class forward, class uncompute, class burn, class park, class memory, class control, assume levels-7/4, assume held-bits, assume adder-per-step, assume step-per-cycle, assume bank-20pF, assume bank-driver, assume bank-controller, assume bank-class-loads, assume ideal-drivers

## App 2 on the engine: per stream and per step

One event is one 12-step stream of `spec/lang/examples/scoped/ekf_1d_q16.rc` on 4 PEs, each `// run:` line of the file one checked record (bit-exact with the run line and the interpreter, registers and latches clean, the backward run back to the start). Per stream = the ledger plus one wake's burst tank (an UPPER BOUND); per step = per stream / 12. Baseline A's `ekf_q16` runs the 4-state range-bearing `EkfQ16`, another filter [I]: the ratio compares two filters, not one filter on two machines [I].

| Set | Label | Ledger rows | Recant per stream (nJ) | Recant per step (nJ) | Baseline A | Baseline A per stream (nJ) | Baseline A per step (nJ) | Compute ratio |
|---|---|---|---|---|---|---|---|---|
| stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 6.505..332.970 | 0.542..27.748 | `ekf_q16` × 12 / 8 (`EkfQ16`, another filter [I]) | 28064.059 | 2338.672 | 0.0002..0.0119 |
| stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 6.071..188.137 | 0.506..15.678 | `ekf_q16` × 12 / 8 (`EkfQ16`, another filter [I]) | 28064.059 | 2338.672 | 0.0002..0.0067 |

## App 4: system_battery_analyzer (#54)

A CR2032 sensor node that wakes once per event, samples its ADC, runs one event of an app's compute and logs a frame to Tier-2 NVM, with or without an ambient harvester. Compute per event: the live runs of App 1: grid_phasor_monitor (#45); App 2 on the engine: `ekf_1d_q16.rc` (#46, #976); App 3: infra_vibration_anomaly, `qcnn` (#48); App 3 on `digits_cnn1d_qdq.onnx` (#48, #951); App 3 on `digits_cnn2d_qdq.onnx` (#48, #951); App 3 on `digits_resnet1d_qdq.onnx` (#48, #986), Recant against Baseline A; Recant's figure is the envelope of every ledger row of the set plus each mode's burst tank (an UPPER BOUND of one wake's tank cost), Baseline A's its cheapest measured rows. Every energy carries its set's label below: CALIBRATED at `stage2-10MHz` (#23's gate closed at 10 MHz), UNCALIBRATED at `stage2-1MHz` (gate open at 1 MHz); every [I] input stays [I]. Not priced: radio / RF transmission of the log frames not priced [I]; DC-DC converter efficiency and quiescent loss beyond the stated sleep floor not priced [I]; sensor analog bias, warm-up and drift not priced [I]; harvester intermittency (dark hours, still machines), its storage capacitor's leakage and its cold start not priced [I] (every harvest is a mean); the cell's capacity fade under pulse load, temperature and its rising internal resistance not priced [I]; Tier-2 NVM program and erase energy of the log frames not priced [I]; board leakage not priced [I]; App 2 on the engine array runs the scalar steady-state Q16.16 Kalman filter `ekf_1d_q16.rc` (fixed gain, no Jacobian, no matrix inverse) while Baseline A's `ekf_q16` runs the 4-state range-bearing `EkfQ16`, another filter [I]: that ratio compares two filters, not one filter on two machines [I]; the 6-DOF navigation EKF not priced on either side [I]; every compute boundary of Apps 1..3 as their sections state (configuration loads and input streaming, controller-side im2col and pooling, `EkfQ16` on Recant).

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
| App 1: grid_phasor_monitor (#45) | one grid cycle (Q15 FFT + ChaCha20 + CRC-32) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 23.643..727.824 | 1.1524 | `fft + chacha20 + crc32_table` | 844.181 | 0.6622 | 0.0280..0.8622 | 64 | 402.0 | 126 | `recant_engine::apps_grid` rows and tank |
| App 1: grid_phasor_monitor (#45) | one grid cycle (Q15 FFT + ChaCha20 + CRC-32) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 22.691..408.687 | 12.3138 | `fft + chacha20 + crc32_table` | 844.181 | 0.6622 | 0.0269..0.4841 | 64 | 402.0 | 126 | `recant_engine::apps_grid` rows and tank |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | one 12-step stream of the scalar Q16.16 Kalman filter on 4 PEs | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 6.505..332.970 | 0.8694 | `ekf_q16` × 12 / 8 (`EkfQ16`, another filter [I]) | 28064.059 | 22.7089 | 0.0002..0.0119 | 12 | 246.0 | 104 | `recant_cli::apps_battery_ekf` rows and tank (Baseline A runs `EkfQ16`, another filter [I]) |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | one 12-step stream of the scalar Q16.16 Kalman filter on 4 PEs | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 6.071..188.137 | 9.1600 | `ekf_q16` × 12 / 8 (`EkfQ16`, another filter [I]) | 28064.059 | 22.7089 | 0.0002..0.0067 | 12 | 246.0 | 104 | `recant_cli::apps_battery_ekf` rows and tank (Baseline A runs `EkfQ16`, another filter [I]) |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | one inference (Q15 FIR + the qcnn GEMM tiles) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 134.739..2135.141 | 2.3785 | `fir + qcnn_im2col` | 10540.820 | 8.5847 | 0.0128..0.2026 | 64 | 402.0 | 12 | `recant_engine::apps_vib` rows and tank |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | one inference (Q15 FIR + the qcnn GEMM tiles) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 131.101..1194.759 | 24.5841 | `fir + qcnn_im2col` | 10540.820 | 8.5847 | 0.0124..0.1133 | 64 | 402.0 | 12 | `recant_engine::apps_vib` rows and tank |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 26.886..575.852 | 1.0212 | `fir + qcnn_im2col` | 10540.820 | 8.5847 | 0.0026..0.0546 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 25.632..323.801 | 10.9970 | `fir + qcnn_im2col` | 10540.820 | 8.5847 | 0.0024..0.0307 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 37.885..761.558 | 1.1836 | `fir + qcnn_im2col` | 10540.820 | 8.5847 | 0.0036..0.0722 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 36.271..427.529 | 12.6210 | `fir + qcnn_im2col` | 10540.820 | 8.5847 | 0.0034..0.0406 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles) | stage2-10MHz | CALIBRATED (stage2-10MHz, sim inputs; gate closed) | 6 | 50.219..966.475 | 1.3628 | `fir + qcnn_im2col` | 10540.820 | 8.5847 | 0.0048..0.0917 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | one inference (Q15 FIR + the ONNX CNN's GEMM tiles) | stage2-1MHz | UNCALIBRATED (stage2-1MHz, sim inputs; gate open) | 6 | 48.093..541.988 | 14.4130 | `fir + qcnn_im2col` | 10540.820 | 8.5847 | 0.0046..0.0514 | 64 | 402.0 | 18 | `recant_engine::apps_vib_onnx` rows and tank (Baseline A runs `qcnn`, another network [I]) |

### Amdahl: compute-only against whole-system ratio

The system ratio is Recant's load over Baseline A's at the rate; the wake, ADC, IO and sleep floor are the same on both sides, so it lies between the compute ratio and 1 and nears 1 as they dominate.

| App | Set | Rate (Hz) | Fits | Compute ratio | System ratio | Recant load (µW) | Baseline A load (µW) |
|---|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 0.1 | both | 0.0280..0.8622 | 0.8572..0.9798 | 0.493..0.563 | 0.575 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 1 | both | 0.0280..0.8622 | 0.5162..0.9314 | 0.876..1.580 | 1.696 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | both | 0.0280..0.8622 | 0.3645..0.9099 | 4.706..11.748 | 12.912 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | both | 0.0280..0.8622 | 0.3439..0.9070 | 43.014..113.432 | 125.068 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | both | 0.0269..0.4841 | 0.8570..0.9242 | 0.492..0.531 | 0.575 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | both | 0.0269..0.4841 | 0.5157..0.7433 | 0.875..1.261 | 1.696 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | both | 0.0269..0.4841 | 0.3638..0.6627 | 4.697..8.557 | 12.912 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0269..0.4841 | 0.3432..0.6518 | 42.919..81.519 | 125.068 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | both | 0.0002..0.0119 | 0.1448..0.1548 | 0.475..0.508 | 3.281 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | both | 0.0002..0.0119 | 0.0244..0.0358 | 0.703..1.029 | 28.760 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | both | 0.0002..0.0119 | 0.0105..0.0220 | 2.975..6.240 | 283.551 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | Baseline A INFEASIBLE | 0.0002..0.0119 | 0.0091..0.0206 | 25.700..58.347 | 2831.456 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | both | 0.0002..0.0067 | 0.1448..0.1504 | 0.475..0.493 | 3.281 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | both | 0.0002..0.0067 | 0.0244..0.0307 | 0.702..0.884 | 28.760 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | both | 0.0002..0.0067 | 0.0105..0.0169 | 2.971..4.791 | 283.551 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | Baseline A INFEASIBLE | 0.0002..0.0067 | 0.0091..0.0155 | 25.657..43.864 | 2831.456 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | both | 0.0128..0.2026 | 0.3262..0.4557 | 0.504..0.704 | 1.544 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | both | 0.0128..0.2026 | 0.0866..0.2622 | 0.987..2.987 | 11.393 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | both | 0.0128..0.2026 | 0.0529..0.2350 | 5.817..25.821 | 109.878 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | both | 0.0128..0.2026 | 0.0494..0.2322 | 54.124..254.164 | 1094.732 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | both | 0.0124..0.1133 | 0.3259..0.3948 | 0.503..0.610 | 1.544 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | both | 0.0124..0.1133 | 0.0863..0.1797 | 0.983..2.047 | 11.393 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | both | 0.0124..0.1133 | 0.0526..0.1494 | 5.781..16.418 | 109.878 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0124..0.1133 | 0.0491..0.1463 | 53.760..160.126 | 1094.732 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | both | 0.0026..0.0546 | 0.3192..0.3547 | 0.493..0.548 | 1.544 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | both | 0.0026..0.0546 | 0.0771..0.1253 | 0.879..1.428 | 11.393 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | both | 0.0026..0.0546 | 0.0431..0.0931 | 4.739..10.229 | 109.878 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | both | 0.0026..0.0546 | 0.0396..0.0897 | 43.339..98.235 | 1094.732 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | both | 0.0024..0.0307 | 0.3191..0.3384 | 0.493..0.523 | 1.544 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | both | 0.0024..0.0307 | 0.0770..0.1032 | 0.878..1.176 | 11.393 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | both | 0.0024..0.0307 | 0.0430..0.0702 | 4.726..7.708 | 109.878 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0024..0.0307 | 0.0395..0.0667 | 43.213..73.030 | 1094.732 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | both | 0.0036..0.0722 | 0.3199..0.3667 | 0.494..0.566 | 1.544 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | both | 0.0036..0.0722 | 0.0781..0.1416 | 0.890..1.614 | 11.393 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | both | 0.0036..0.0722 | 0.0441..0.1100 | 4.849..12.086 | 109.878 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | both | 0.0036..0.0722 | 0.0406..0.1067 | 44.438..116.806 | 1094.732 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | both | 0.0034..0.0406 | 0.3198..0.3451 | 0.494..0.533 | 1.544 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | both | 0.0034..0.0406 | 0.0780..0.1123 | 0.888..1.280 | 11.393 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | both | 0.0034..0.0406 | 0.0440..0.0796 | 4.833..8.745 | 109.878 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0034..0.0406 | 0.0404..0.0762 | 44.277..83.403 | 1094.732 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | both | 0.0048..0.0917 | 0.3207..0.3800 | 0.495..0.587 | 1.544 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | both | 0.0048..0.0917 | 0.0792..0.1596 | 0.902..1.818 | 11.393 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | both | 0.0048..0.0917 | 0.0453..0.1286 | 4.972..14.135 | 109.878 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | both | 0.0048..0.0917 | 0.0417..0.1254 | 45.672..137.297 | 1094.732 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | both | 0.0046..0.0514 | 0.3205..0.3525 | 0.495..0.544 | 1.544 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | both | 0.0046..0.0514 | 0.0790..0.1224 | 0.900..1.394 | 11.393 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | both | 0.0046..0.0514 | 0.0451..0.0900 | 4.951..9.890 | 109.878 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | Recant INFEASIBLE | 0.0046..0.0514 | 0.0415..0.0866 | 45.459..94.849 | 1094.732 |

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
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | none (battery only) | 2246.717..3652.500 | 6.151..10.000 | BATTERY-LIMITED | 2055.646 | 5.628 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | none (battery only) | 246.273..642.353 | 0.674..1.759 | BATTERY-LIMITED | 223.501 | 0.612 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | indoor photovoltaic | 298.559..1182.501 | 0.817..3.238 | BATTERY-LIMITED | 265.736 | 0.728 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | wearable TEG | 334.016..2040.360 | 0.914..5.586 | BATTERY-LIMITED | 293.464 | 0.803 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | 100 | piezo vibration | 438.067..3652.500 | 1.199..10.000 | BATTERY-LIMITED..SELF-POWERED | 370.856 | 1.015 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | none (battery only) | 3015.475..3652.500 | 8.256..10.000 | BATTERY-LIMITED | 2055.646 | 5.628 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 223.501 | 0.612 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 265.736 | 0.728 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 293.464 | 0.803 | BATTERY-LIMITED |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 370.856 | 1.015 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 952.419 | 2.608 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 2951.182 | 8.080 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 98.920 | 0.271 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 106.405 | 0.291 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 110.589 | 0.303 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 120.028 | 0.329 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | none (battery only) | 475.751..1062.505 | 1.303..2.909 | BATTERY-LIMITED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | indoor photovoltaic | 718.996..3652.500 | 1.969..10.000 | BATTERY-LIMITED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | wearable TEG | 965.928..3652.500 | 2.645..10.000 | BATTERY-LIMITED..SELF-POWERED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | 100 | piezo vibration | 3084.873..3652.500 | 8.446..10.000 | BATTERY-LIMITED..SELF-POWERED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 952.419 | 2.608 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 2951.182 | 8.080 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 98.920 | 0.271 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 106.405 | 0.291 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 110.589 | 0.303 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 120.028 | 0.329 | BATTERY-LIMITED |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | none (battery only) | 630.129..1064.247 | 1.725..2.914 | BATTERY-LIMITED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | indoor photovoltaic | 1141.728..3652.500 | 3.126..10.000 | BATTERY-LIMITED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | wearable TEG | 1921.931..3652.500 | 5.262..10.000 | BATTERY-LIMITED..SELF-POWERED | — | — | INFEASIBLE |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | 100 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | — | — | INFEASIBLE |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.371 | 6.331 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | none (battery only) | 1057.671..3652.500 | 2.896..10.000 | BATTERY-LIMITED | 254.184 | 0.696 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | BATTERY-LIMITED..SELF-POWERED | 310.265 | 0.849 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.737 | 0.955 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.740 | 1.270 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | none (battery only) | 110.323..512.352 | 0.302..1.403 | BATTERY-LIMITED | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | indoor photovoltaic | 119.714..806.014 | 0.328..2.207 | BATTERY-LIMITED | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | wearable TEG | 125.037..1129.793 | 0.342..3.093 | BATTERY-LIMITED | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | 100 | piezo vibration | 137.239..3652.500 | 0.376..10.000 | BATTERY-LIMITED | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.371 | 6.331 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | none (battery only) | 1636.353..3652.500 | 4.480..10.000 | BATTERY-LIMITED | 254.184 | 0.696 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.265 | 0.849 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.737 | 0.955 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.740 | 1.270 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.371 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | none (battery only) | 2557.158..3652.500 | 7.001..10.000 | BATTERY-LIMITED | 254.184 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.265 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.737 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.740 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | none (battery only) | 284.076..637.631 | 0.778..1.746 | BATTERY-LIMITED | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | indoor photovoltaic | 355.989..1166.597 | 0.975..3.194 | BATTERY-LIMITED | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | wearable TEG | 407.578..1993.467 | 1.116..5.458 | BATTERY-LIMITED | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | piezo vibration | 573.919..3652.500 | 1.571..10.000 | BATTERY-LIMITED..SELF-POWERED | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.371 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | none (battery only) | 3317.398..3652.500 | 9.083..10.000 | BATTERY-LIMITED | 254.184 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.265 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.737 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.740 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.371 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | none (battery only) | 2187.763..3652.500 | 5.990..10.000 | BATTERY-LIMITED | 254.184 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.265 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.737 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.740 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | none (battery only) | 239.207..622.117 | 0.655..1.703 | BATTERY-LIMITED | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | indoor photovoltaic | 288.237..1115.695 | 0.789..3.055 | BATTERY-LIMITED | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | wearable TEG | 321.150..1849.293 | 0.879..5.063 | BATTERY-LIMITED | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | 100 | piezo vibration | 416.199..3652.500 | 1.139..10.000 | BATTERY-LIMITED..SELF-POWERED | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.371 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | none (battery only) | 2955.762..3652.500 | 8.092..10.000 | BATTERY-LIMITED | 254.184 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.265 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.737 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.740 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.371 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | none (battery only) | 1886.980..3652.500 | 5.166..10.000 | BATTERY-LIMITED | 254.184 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.265 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.737 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.740 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | none (battery only) | 203.705..605.596 | 0.558..1.658 | BATTERY-LIMITED | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | indoor photovoltaic | 238.211..1063.654 | 0.652..2.912 | BATTERY-LIMITED | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | wearable TEG | 260.254..1710.571 | 0.713..4.683 | BATTERY-LIMITED | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | 100 | piezo vibration | 319.357..3652.500 | 0.874..10.000 | BATTERY-LIMITED..SELF-POWERED | 26.901 | 0.074 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 3652.500 | 10.000 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 0.1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | none (battery only) | 3652.500 | 10.000 | BATTERY-LIMITED | 2312.371 | 6.331 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 1 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 3652.500 | 10.000 | SELF-POWERED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | none (battery only) | 2638.393..3652.500 | 7.224..10.000 | BATTERY-LIMITED | 254.184 | 0.696 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | indoor photovoltaic | 3652.500 | 10.000 | SELF-POWERED | 310.265 | 0.849 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | wearable TEG | 3652.500 | 10.000 | SELF-POWERED | 348.737 | 0.955 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 10 | piezo vibration | 3652.500 | 10.000 | SELF-POWERED | 463.740 | 1.270 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | none (battery only) | — | — | INFEASIBLE | 25.673 | 0.070 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | indoor photovoltaic | — | — | INFEASIBLE | 26.151 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | wearable TEG | — | — | INFEASIBLE | 26.396 | 0.072 | BATTERY-LIMITED |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | 100 | piezo vibration | — | — | INFEASIBLE | 26.901 | 0.074 | BATTERY-LIMITED |

### Energy-neutral break-even

The highest event rate each harvester carries with no drain on the cell but its self-discharge: (harvest − sleep) / whole event. Max rate = 1 / active time.

| App | Set | Harvester | Recant neutral (Hz) | Baseline A neutral (Hz) | Recant max rate (Hz) | Baseline A max rate (Hz) |
|---|---|---|---|---|---|---|
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | indoor photovoltaic | 17.304..45.930 | 15.688 | 867.737 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | wearable TEG | 26.155..69.424 | 23.712 | 867.737 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-10MHz | piezo vibration | 43.856..116.412 | 39.761 | 867.737 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | indoor photovoltaic | 24.115..46.033 | 15.688 | 81.210 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | wearable TEG | 36.451..69.580 | 23.712 | 81.210 | 1510.054 |
| App 1: grid_phasor_monitor (#45) | stage2-1MHz | piezo vibration | 61.121..116.673 | 39.761 | 81.210 | 1510.054 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | indoor photovoltaic | 33.767..77.424 | 0.691 | 1150.255 | 44.036 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | wearable TEG | 51.039..117.028 | 1.044 | 1150.255 | 44.036 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-10MHz | piezo vibration | 85.583..196.234 | 1.750 | 1150.255 | 44.036 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | indoor photovoltaic | 45.032..77.557 | 0.691 | 109.170 | 44.036 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | wearable TEG | 68.066..117.229 | 1.044 | 109.170 | 44.036 |
| App 2 on the engine: `ekf_1d_q16.rc` (#46, #976) | stage2-1MHz | piezo vibration | 114.134..196.572 | 1.750 | 109.170 | 44.036 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | indoor photovoltaic | 7.706..36.424 | 1.787 | 420.429 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | wearable TEG | 11.647..55.055 | 2.700 | 420.429 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-10MHz | piezo vibration | 19.530..92.317 | 4.528 | 420.429 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | indoor photovoltaic | 12.244..36.672 | 1.787 | 40.677 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | wearable TEG | 18.506..55.430 | 2.700 | 40.677 | 116.486 |
| App 3: infra_vibration_anomaly, `qcnn` (#48) | stage2-1MHz | piezo vibration | 31.032..92.947 | 4.528 | 40.677 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | indoor photovoltaic | 19.993..45.583 | 1.787 | 979.239 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | wearable TEG | 30.219..68.899 | 2.700 | 979.239 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-10MHz | piezo vibration | 50.672..115.532 | 4.528 | 979.239 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | indoor photovoltaic | 26.936..45.717 | 1.787 | 90.934 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | wearable TEG | 40.714..69.102 | 2.700 | 90.934 | 116.486 |
| App 3 on `digits_cnn1d_qdq.onnx` (#48, #951) | stage2-1MHz | piezo vibration | 68.269..115.871 | 4.528 | 90.934 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | indoor photovoltaic | 16.802..44.443 | 1.787 | 844.879 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | wearable TEG | 25.396..67.177 | 2.700 | 844.879 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-10MHz | piezo vibration | 42.585..112.643 | 4.528 | 844.879 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | indoor photovoltaic | 23.568..44.607 | 1.787 | 79.233 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | wearable TEG | 35.623..67.424 | 2.700 | 79.233 | 116.486 |
| App 3 on `digits_cnn2d_qdq.onnx` (#48, #951) | stage2-1MHz | piezo vibration | 59.733..113.058 | 4.528 | 79.233 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | indoor photovoltaic | 14.286..43.231 | 1.787 | 733.783 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | wearable TEG | 21.593..65.345 | 2.700 | 733.783 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-10MHz | piezo vibration | 36.208..109.571 | 4.528 | 733.783 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | indoor photovoltaic | 20.710..43.436 | 1.787 | 69.382 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | wearable TEG | 31.303..65.653 | 2.700 | 69.382 | 116.486 |
| App 3 on `digits_resnet1d_qdq.onnx` (#48, #986) | stage2-1MHz | piezo vibration | 52.490..110.088 | 4.528 | 69.382 | 116.486 |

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
