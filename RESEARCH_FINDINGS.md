# Recant Silicon & Physics Research Findings

This document records the complete engineering and physical findings from the Recant reversible/adiabatic silicon research program — covering **both verified circuit wins** and **rigorously falsified hypotheses** across `180 nm` (`GF180MCU`), `130 nm` (`IHP SG13G2`), `22 nm` FD-SOI (`BSIM-IMG`), and `7 nm` FinFET (`ASAP7` `BSIM-CMG`), plus non-resonant AI-compute alternatives and three uncharted room-temperature physical-computing bets.

It is published openly as a scientific and engineering record so future teams can build on what worked and avoid re-spending months on physical walls already bounded here.

---

## 1. Executive Scoreboard

| Research Program / Hypothesis | Target | Final Verdict | Headline Verified Result |
|---|---|---|---|
| **Recant Language, Self-Host & Verifier** | Reversible/constant-time DSL + Z3 + C99/C11 | **SHIPPED** | `1.32M` LOC Rust (`34` crates; `unsafe_code = "forbid"` on all `32` compiler/host crates), `102k` LOC Stage-2 fixed-point `.rc` self-host, `73` diagnostics, LSP v5, 7-lang FFI bindgen |
| **`180 nm` (`GF180MCU`) `R4LAL-2S` + `HYP-S06` Lock (`1 MHz`)** | Autonomous multi-phase charge-recovery silicon | **SUB-MACRO WIN (`180 nm`)** | `0`-DRC (`9K`/`11K`), deep LVS `MATCH`, 2.5D RC PEX; `98.3–99.6 fJ/MAC` sub-macro battery-only (`Q=485`; `104.7 fJ` w/ disabled obs; `125.2–154.8 fJ` w/ unoptimized drawn top-level comb), `1.07 fJ/op` XOR2 (`99.5%` rec. at `248 kHz`), `6/6` pad-only auto-trim, `10/10` 4-phase supervisor co-sim |
| **`GF180MCU` Run 4 Top-Level Tape-Out (`RUN4_COB_TOP_V3`)** | Foundry shuttle freeze | **HOLD / PAUSED** | Core sub-macros passed hostile audit; top-level assembly blocked on `5 P0` integration/ESD/precheck defects & `17.8–22.2 Ω` Bank B comb; tape-out paused to test modern nodes |
| **`130 nm` (`IHP SG13G2`) & `22 nm` FD-SOI Scaling** | Node scaling (`10–500 MHz`) | **DIMINISHING / LOSSES AT SPEED** | `130 nm`: `10 MHz` MAC `1.99–2.47×` TT / `1.57–2.00×` SS (`50 MHz` MAC cut to `0.96×`, excluded from frozen endurance; XOR `4.80–5.65×` at `10 MHz`, `3.25×` at `50 MHz`). `22 nm` FD-SOI matched-bias: `100 MHz TT Q=250` (`+1.5 V` FBB) peaks `1.64–1.81×` (`SS` failed endurance), `250 MHz TT` (`+1.8 V`) drops to `0.93–1.06×`, `500 MHz TT` (`+1.8 V`, `0.80–0.88×`) & `250 MHz FF` (`0 V`, `0.77–0.88×`) lose; flip-well FBB+RBB blocked by `-0.3 V` diode limit |
| **`7 nm` (`ASAP7`) Standalone `R4LAL-2S` MAC** | Drop-in reversible AI logic | **NO-GO / DROPPED** | `13.85–18.69 fJ/MAC` post-PEX with `2.05×` area tax; loses to `450–500 mV` LVT `50%`-sparse post-PEX CMOS (`11.67–14.50 fJ`) and nominal zero-mismatch `240–290 mV` SLVT schematic (`3.52–5.09 fJ`) |
| **`7 nm` (`ASAP7`) Passive-Edge Hybrid 3D AI Cube (`HYP-S09`)** | `10T_LL` R-SRAM + `512`-lane RBUS + dense CMOS MAC | **NO-GO** | Beats `2D+LPDDR5X`/GPUs `15–87×` via **3D SRAM + quantization**, NOT resonance; vs fair iso-`250 MHz` `3D-CMOS`, loses on `70B/128K` battery (`121.6 h` vs `127.1 h`) and `$/M-tok` (`$0.388` vs `$0.248`); `0/180` unassisted `6σ` memory closure through `700 mV` |
| **Non-Resonant Alternatives (`Option C`: Analog CIM, Packings, ETG, Auto-Search)** | `>= 5×` system AI compute win | **NO-GO** | Amdahl ceiling caps handheld `70B/128K` battery at `1.82×` even at `0` dynamic energy (`55.1%` standby/board); ADC/cap-area/perplexity hurt CIM; `4×4`/`8×8` packings cause net gate loss; ETG hits `<= 2.5%` wire share |
| **Uncharted Bet 1 (`HYP-S10`): Reactive Capacitive-Weight FeFET/MOM CIM** | `5–10×` ADC-free resonant CIM | **NO-GO** | `6` joint `P0`s: unmetered gate `CV²`, fixed-chip corner startup failures, `22.6–27.3%` tile-local binary sign error on `N=4096`, FeFET `6σ` `V_th` window contradiction, `59 fJ/mm` wire budget blow-up |
| **Uncharted Bet 2 (`HYP-S11`): Room-Temp `ScAlN BAW`/`LC` Resonators & EP** | High-`Q` coupled-resonator AI | **NO-GO** | **Resonator-Deletion Bound:** baseband RC node beats BAW `15–31×` (`~0.08` vs `1.2–2.5 fJ/MAC`); exact 3rd-order BVD pole ceiling (`Q_L >= 2 C_tot/C_m`, `0%` hit at `σ_f/f >= 0.25%`); LC area `98–391×` worse; EP `52.7×` depth decay at `L=4` |
| **Uncharted Bet 3 (`HYP-S12`): `HR-SOI` Cavity Parametron & `SOI-MEMS` `CAL`** | Zero-materials-R&D `300 K` high-`Q` logic | **NO-GO (Compute)** | `HR-SOI` parametron loses `55–558×` energy & `3.06×10^12×` density vs `7 nm` CMOS (shared-cavity adiabatic CMOS caps at `2.01–3.09×` < `5×`); `SOI-MEMS` `CAL` loses `27–109×` at `50–200 MHz` via motional back-injection (`k_back = 2 F κ² V_B² / C_rail`) and `4.5–6.0×10^5×` density at `2 MHz` |

---

## 2. Verification Discipline & Anti-Cheat Gates

Many published adiabatic/reversible circuit claims collapse when moved from ideal sinusoidal voltage sources to autonomous closed-loop silicon. Every physics claim in this program was subjected to mandatory anti-cheat gates and independent cross-family hostile review:

1. **Strict Autonomous Transient SPICE (`ngspice-45.2` + `OSDI`):** `method=trap` only (no artificial `method=gear` numerical damping), zero `.ic`, zero `.nodeset`, zero `UIC`, single DC supply battery, strictly positive minimum battery current (`min I_bat > 0`, forbidding hidden reactive energy export), `>= 100–1,000` settled cycles, and a **5-term signed energy conservation ledger** (`|residual| <= 0.25%`).
2. **Physical Silicon Signoff:** Official foundry DRC decks (`gf180mcu` `9K` & `11K`, `asap7.lydrc` `0/258` categories), KLayout deep LVS (`MATCH`), and 2.5D RC parasitic extraction (`setRC.tcl` / `rcx_patterns.rules`).
3. **Equal-Density Honest Baselines:** Static CMOS baselines were laid out at equal cell density and clocked at the **same** low frequency and `V_dd` as the resonant circuit (eliminating unfair comparisons against hot `1–2 GHz` nominal-voltage CMOS).
4. **Statistical Yield (`3σ–6σ` Pelgrom `V_th` Mismatch):** Direct Monte Carlo and single-device `±6σ` axis sweeps across `TT`, `SS`, and `FF` corners and `-40 °C` to `+125 °C`.

---

## 3. What Actually Worked: `180 nm` (`GF180MCU`) Autonomous Resonant Silicon

At mature `180 nm` (`1.2–1.8 V`, `1 MHz`, external high-`Q` inductors `Q = 220–500`), capacitive `CV²` energy strongly dominates transistor threshold and leakage losses, and real autonomous recovery works:

- **Topology selection:** Legacy adiabatic families (`PFAL`, `ECRL`, `2N-2N2P`) lost `4.0–5.5×` energy on `GF180` and lacked clean bidirectional reversal; a 1-coil 2-phase MAC failed race margins under coupling/`FF`. Split-level charge-recovery logic (`R4LAL-2S`) with 4-phase quadrature tanks won cleanly.
- **Extracted `0`-DRC / LVS `MATCH` macros:**
  - `XOR2` (`1,347 µm²`): `3.59–6.03 fJ/op` at `1 MHz` (`Q = 250 / 80`) and **`1.070 fJ/op` (`99.504%` running battery recovery)** at `248 kHz Q = 500` (`50/50` SS Monte Carlo pass).
  - `R4LAL_2S_MAC_ROW_HIER_V2` (`192` PEs, `1.01 mm²` per 96 PEs): `43.82 fJ/MAC` at `1.012 MHz Q = 500` (`37.28 fJ/MAC` at `505 kHz`, `99.31%` recovery) and `98.23 fJ/MAC` even on an ungapped `Q = 74.5` ferrite core.
  - Against a real equal-density `0`-DRC/LVS `GF180` static CMOS baseline (`CMOS_STATIC_ROW_DENSE`, `123.54 fJ/MAC` at `0.70 V 1 MHz TT`), the autonomous **`HYP-S06` hybrid-window + low-crowbar quadrature lock** achieved **`98.28–99.56 fJ/MAC` TT sub-macro PEX battery-only at `Q = 485`** (`104.70 fJ/MAC` with disabled obs buffer; `1.24–1.26×` bare vs `0.70 V` CMOS, `1.46×` with `85%` CMOS DC-DC, and `>3×` vs nominal `1.2–1.8 V` CMOS), with `6/6` live pad-only auto-trim convergence in 2 updates across `TT/SS/FF` and `±5%` coil mismatch, plus `10/10` live co-simulation with a 400-MOS 4-phase supervisor (`0.617 µs` fault trip, `0.872` crest tap). *(In the unoptimized `RUN4_COB_TOP_V3` top-level layout, the drawn `17.8–22.2 Ω` Bank B clock comb raised `TT Q=485` energy to `125.2–154.75 fJ/MAC`, demonstrating how top-level resistive distribution erodes sub-macro recovery if left untapered.)*
- **Switchless reversal (`DIR`):** Logic-side direction reversal (`0/86,400` bad rails across `12/12` runs) eliminated output-side clock crossbar switches completely.
- **Early architectural impossibility proofs:**
  - **Zero-garbage local carry-save MAC impossibility:** Proven mathematically that zero-garbage local `(S, C)` carry-save reversible multiplication is impossible, forcing `Nets × Cycles = O(N²)` spacetime scaling and favoring narrow `2–4`-bit sliced lanes.
  - **Global reticle locking impossibility:** Weak-coupled resonant locking across `10,000` reticle tiles fails physically (`4.61 GHz` median coupling requirement), proving multi-island **GALS** architectures (reflected in Recant Edition `"2028"`) are mandatory for large resonant dies.
  - **`77 K` cryo-CMOS wall-plug:** Fails system break-even (`2–3×` ceiling) once `~14 W/W` refrigeration overhead is counted.
- **End-to-end compiler-to-SPICE parity:** Compiled `.rc` kernels (`cuccaro_maj`, `rev_accum2`) through `recant` -> R-MIR -> `0`-DRC/LVS GDSII -> 2.5D PEX -> autonomous `ngspice` achieved `12/12` `100%` forward+reverse bit-exact parity (`7.5–10.1×` below `1.20 V` compiled PEX CMOS).

---

## 4. Why Resonant Silicon Failed at `7 nm` (`ASAP7`) for AI Compute

Moving from `180 nm` (`1.8 V`, `1 MHz`, `Q = 500`) to `130 nm` -> `22 nm` FD-SOI -> `7 nm` FinFET (`0.45–0.60 V`, `200–500 MHz`, `Q = 60–100`) exposed **three hard physical walls** that steadily compressed the advantage to near zero:

$$\frac{E_{\text{res}}}{E_{\text{cmos}}} \approx \frac{1}{\alpha}\left(\frac{\pi^2 R C}{T} + \frac{\pi}{2Q} + \frac{E_{\text{pilot}}}{CV^2}\right) + \frac{P_{\text{leak}} \cdot T}{\alpha CV^2}$$

1. **Voltage scaling eats `CV²` while wire `R` and `V_th` stay large:** At `7 nm`, `V_dd` drops to `0.45–0.60 V` while 64-row bitline resistance reaches `1.27 kΩ` and FinFET `V_th` remains `~0.25–0.35 V`. Slow clocks (`200–250 MHz`) let standard static CMOS lower `V_dd` right alongside resonant circuits.
2. **Finite on-package `Q` (`60–100`) taxes every cycle regardless of sparsity (`α`):** Even with ideal switches, a `Q = 60` tank loses `π/(2Q) ≈ 2.6%` per half-cycle on every clocked node every cycle. Static CMOS pays zero dynamic energy when activations/weights are zero (`α <= 0.5`), whereas resonant dual-rail logic and resonant buses pay tank and pilot overhead unconditionally.
3. **Area & yield penalties overwhelm narrow macro wins:**
   - Real `0`-DRC/LVS/PEX `ASAP7` `R4LAL-2S` MACs paid a `2.054×` area penalty and burned `13.85–18.69 fJ/MAC`, losing to dense low-`V` CMOS (`11.67–14.50 fJ/MAC` at `50%` sparsity).
   - Dropping reversible logic and keeping only resonant memory (`10T_LL` R-SRAM, cutting `7 nm` hold leakage `17.7×` to `5.56 µW/MiB` at `25 °C` with `300 mV` bank headers) + a `512`-lane resonant global bus produced a **Hybrid 3D Tile** (`26.64` vs `30.15 fJ`, `1.13×` at `250 MHz 500 mV Q=60 α=0.5`), while paying `1.68×` more SRAM silicon area (`0.597×` density) and failing cold slow corner (`SS -40 °C`) pilot margin.
   - **System-level reckoning:** Against a fair **iso-`250 MHz`, `500 mV` `3D-CMOS` (`6T_LL`)** cube on `70B / 128K` edge decode (`30 tok/s`), the resonant Hybrid cube **lost** on battery runtime (`121.6 h` vs `127.1 h`) and `5 W` solar cost (`$0.388` vs `$0.248 / M-tok`). Nearly **100%** of the `15–87×` headline gain over GPUs/`LPDDR5X` came from **non-adiabatic 12-layer hybrid-bonded 3D SRAM + `W1.58` quantization + low-voltage clocking**, not resonant recovery.
   - **Statistical `6σ` yield wall (`Track 18B`):** While `180–350 mV` CMOS logic failed `0/50` Monte Carlo trials (disproving zero-mismatch sub-threshold baselines) and `10T` decisively beat `6T` on `6σ` DC read stability (`0/1,024` vs `30/64` failures), **`0/180` unassisted `6T`/`10T` conditions cleared all directed `6σ` write/read tests through `700 mV`**, and un-gated `600 mV` `FF 70 °C` `10T` standby reached `4.81 W / 16.4 GiB` -> firm **`NO-GO`**.

---

## 5. Non-Resonant AI Compute Audit (`Option C`)

Two independent audits evaluated dropping resonant circuits entirely to attack the remaining digital energy wall in standard CMOS:

- **Amdahl's Law ceiling (`70B/128K`, `30 tok/s`, iso-`250 MHz` `3D-CMOS`):** Standby retention (`6.26 mJ/tok`) plus logic standby and board overhead (`8.18 mJ/tok`) represent **`55.1%` of total energy** (`14.44` of `26.23 mJ/tok`). Eliminating 100% of weight MACs yields `1.05×` battery life; eliminating 100% of attention yields `1.57–1.58×`; eliminating **100% of all dynamic switching energy** caps battery gain at **`1.82×`**.
- **Charge-domain analog CIM (`C1`):** Dynamic KV append energy (`0.28 nJ/tok`) is small, but SAR ADC conversion (`34–215 fJ/MAC` at `6`-bit ENOB across `INT4`/`NVFP4`), capacitor area (`3,020–16,570 mm²` for KV alone at `2 fF/µm²`), analog KV perplexity collapse (`11.06 -> 33.91` without digital outlier protection), and Amdahl's Law cap even an idealized `6.67 fJ/MAC` (`300 TOPS/W`) core to `3.55×` dynamic / `1.48×` battery.
- **Algorithms, finite-tile polynomial packings & ETG/ATG (`C2`):** Sparse/linear attention already ships in frontier models (DeepSeek-V3.2/V4, Qwen, GLM, Kimi Linear) with no hardware moat. Rank-48 `4×4` (`1.33×` fewer multiplies, `204` additions) and `8×8` (`1.52×`, `1,536` additions) packings widen 8-bit operands to `13–15` bits (`1.95–2.26×` more multiplier gates = net hardware loss). ETG/ATG wire-perimeter bounds target wires (`2.5%` of total energy; `0.00%` wirelength reduction measured on `systolic_8x8`).
- **Automated evolutionary + formal search (`C3`):** On tuned classical CMOS/GPU kernels, evolutionary search yields `14%–32%` local improvements (our Track 1 achieved `14.44%`), not structural `>= 5×` breakthroughs.

---

## 6. Three Uncharted Room-Temperature Physics Bets (All Unanimous `NO-GO`)

Before concluding the hardware program, we executed three clean-sheet room-temperature physical-computing falsification sprints, each verified by paired independent hostile reviews:

1. **Bet 1 (`HYP-S10`) — Non-Volatile Reactive Capacitive-Weight Matrix Computing (`FeFET`-gated MOM / `HZO` FeCAP + Resonant Return + ADC-Free Chaining):**
   - Ideal lumped LC (`Q = 50–200`) did cut static-load crossbar drive `8.4–13.9×` (`0.1414 -> 0.0102–0.0132 fJ/MAC` at `250 MHz TT`), **but failed the `5–10×` system kill gate on six `P0` defects:** unmetered gate `CV²` (`+18–37%`), fixed-hardware corner failures (`SS` `0 mV` startup, `FF` `min I_bat = -23.3 µA`, `SS -40 °C` `8.2 mV`), `16–24+ LSB` fixed-`C_cm` `6σ` offsets, **`22.6%–27.3%` structural binary sign error** when thresholding `N = 4096` dot products at tile granularity (`64–256`), FeFET `6σ` `V_th` window impossibility (`σ_Vth <= 66.7 mV` vs `100–200 mV` real HZO spread; `7–10 nm` HZO exceeds `27 nm` fin pitch), and `59 fJ/mm` `M5` wire energy erasing tile margins.
2. **Bet 2 (`HYP-S11`) — Room-Temperature High-`Q` (`ScAlN BAW` / `LC`) Coupled Resonators & Equilibrium Propagation:**
   - **Resonator-Deletion Bound:** Deleting the BAW resonator and summing the exact same FeFET weights directly into a baseband RC node drops pre-readout MAC energy `15–31×` (`1.2–2.5 -> ~0.08 fJ/MAC`).
   - **Exact 3rd-Order BVD Pole Ceiling:** `Q_L >= 2 C_tot / C_m` and `κ/ω <= C_m / (4 C_tot)` force coupling collapse across all tested BAW topologies (`0.00%` `GS_hit` at `σ_f/f >= 0.25%` over `620` live 16-node SPICE sweeps). `42.2 nH` LC coils cost `98–391×` the area of `0.15 µm²` 1-bit CMOS, and Equilibrium Propagation suffered `52.7×` nudge decay by depth `L = 4` (`SNR = 0.054`, requiring `>= 343` averages/step).
3. **Bet 3 (`HYP-S12`) — Zero-Materials-R&D `300 K` High-`Q` Attack (`HR-SOI` Cavity Parametron & Plain-Si `SOI-MEMS` Contactless `CAL`):**
   - **`HR-SOI` varactor + machined silver helical cavity parametron:** Verified `ΔC(data) = 0`, but per-gate parametrons lose **`55–558×` energy** (`17.0–111.3 fJ/MAJ3`, still `24.6–123×` worse even at ideal `100%` recovery) and **`3.06×10^{12}×` density** vs `600–700 mV` `7 nm` `ASAP7` `12T MAJ3` (`199.3–311.0 aJ`). A shared-cavity `7 nm` dual-rail adiabatic CMOS counter-hypothesis topped out at `2.01–3.09×` (`< 5×`).
   - **Plain-silicon `SOI-MEMS` contactless 4-terminal `CAL`:** Mechanical `Q` survives (`916–5,570`), but closed-loop comb-drive motional back-injection (**`k_back = 2 F κ² V_B² / C_rail`**) and reciprocal 2-stage stability forbid linear restoration, causing **`27–109×` energy loss** at `50–200 MHz` (`5.40–21.8 fJ`, `E = 1.7–8.2 GV/m`). Duffing nonlinear restoration rescues `4/4` native `MAJ3` at `10 MHz` (`B2_DUFF_maj3`) and passes `11/11` untrimmed global + local mismatch corner tests at `2 MHz` `g_0 = 80 nm` (`MAJ110`, `94.7–131.0 aJ` `B1`-equiv = `1.5–3.3×` energy), but pays **`4.5–6.0×10^5×` lower density** than `7 nm` CMOS — strictly a niche research direction for `0 pW` standby sensors, not general or AI compute.

---

## 7. Where These Techniques *Do* Remain Physically Viable

Inverting the exact inequalities above identifies the domains where our circuit and compiler work still has strong physics-to-economics alignment:

### Resonant Charge Recovery (`High V`, `Large C`, `High Q`, `High α`, Small Driver IC -> Large External Load)
1. **Piezoelectric, Ultrasonic & MEMS Capacitive Drivers (`30–200 V`, `nF–µF`, `kHz–10 MHz`):** Handheld medical ultrasound arrays (`2–10 MHz`), MEMS speakers/micro-coolers, piezo haptics, focus-tunable lenses, and industrial inkjet printheads, where `80–95%` of drive power is reactive `CV²f` and zero `10T` SRAM density penalty exists.
2. **Cryogenic CMOS (`4 K`) Quantum Control Electronics:** Leakage drops near zero, superconducting/cryo inductors achieve `Q = 1,000–10,000+`, `1–50 MHz` mux/readout clocks match adiabatic sweet spots, and every `1 mW` saved at `4 K` saves `~1 W` of room-temperature cryo cooling.
3. **High-Refresh Microdisplay & Optical Phased Array Column Drivers (`5–15 V`, `pF–nF`):** AR/VR backplanes, spatial light modulators, and solid-state LiDAR OPAs under tight thermal ceilings.
4. **High-Voltage Radiation-Hard `180 nm` Sensor ASICs:** Directly leverages the verified `GF180` `1 MHz` autonomous lock and `0`-DRC macros.

### Recant Compiler, Formal Verification & EDA Methodology (Zero Custom Fab)
1. **Embeddable Constant-Time & Verified Kernels:** Cryptographic primitives, lossless DSP/wavelets, and codecs compiled via `recant cgen` / `recant bindgen` into Rust, C/C++, Go, and TS/JS hosts.
2. **Zero-Knowledge (ZK) & Fully Homomorphic Encryption (FHE) Circuit Synthesis:** Unlike `7 nm` CMOS, linear additions in R1CS/PLONK/FHE are free while non-linear multiplies dominate by `100–1,000×` — directly matching algebraic history decoding, polynomial packings, and Z3/Lean circuit discovery.
3. **Fault-Tolerant Quantum Circuit Compilation:** Unitary physics enforces mandatory reversibility (no static CMOS competitor), making `Toffoli × ancilla` optimization directly valuable.
4. **Autonomous Physics-Grounded Analog/Mixed-Signal Signoff Verification:** Enforcing DRC/LVS/PEX, signed energy conservation ledgers, and `6σ` mismatch checks automatically catches subtle failure modes before tape-out.
