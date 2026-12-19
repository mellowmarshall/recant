# Reference applications in Recant

The Track 5 reference applications (#5 §5), written in Recant source. Each one has a test in `crates/recant-cli/tests/cli/` that compares it bit for bit with a Rust reference built from `recant_workloads`, on R-MIR and PISA-T, with and without `--opt`.

## `grid_phasor.rc`: grid power-quality monitor (#45, #2046)

One run of `main` is one frame, one grid cycle:

1. `in_exch` reads `N = 64` Q15 samples. Each word must be a sign-extended Q15 value (`0..=0x7FFF` or `0xFFFF8000..=0xFFFFFFFF`); another word stops the frame with SAssert. The sampling is locked to the grid (3200 samples per second at 50 Hz, 3840 at 60 Hz), so the fundamental is bin 1 and harmonic `h` is bin `h`.
2. `std/fft.rc` `fft_q15_keep::<64>` transforms them and keeps its stage layers in the setup's work record, so each stage runs once forward and once in the undo.
3. `harmonic_mag2` gives the squared magnitudes `P1`, `P3`, `P5` and `P7`.
4. `harmonic_flags` compares them with the IEEE 519-2014 limits for a bus at or below 1 kV (`recant_workloads::harmonic::IEEE519[0]`): bit 0 is set when THD over the 3rd, 5th and 7th harmonics is more than 8 %, and bit `h` is set when harmonic `h` is more than 5 %.
5. `pack_record` writes the fifteen-word telemetry record (below).
6. `frame_nonce` makes the nonce of the frame: `link_nonce` with `frame_seq` XORed into word 2.
7. `std/aead.rc` `aead_seal::<1, 15>` seals the record with AEAD_CHACHA20_POLY1305 (RFC 8439): ChaCha20 encryption and a Poly1305 tag. The additional data is empty.
8. `out_commit` sends the fifteen ciphertext words, then the four tag words.

Then `main` burns the samples and adds 1 to `frame_seq`. At the end of a frame, the store is the start store with `frame_seq + 1`, so the next frame can start.

| Record word | Contents |
|---|---|
| 0 | tag `0x00020040`: format 2, `N = 64` |
| 1 | `frame_seq` |
| 2 to 9 | real and imaginary parts of bins 1, 3, 5 and 7, as two's complement words |
| 10 to 13 | `P1`, `P3`, `P5`, `P7` |
| 14 | flags, in the layout of `recant_workloads::harmonic::Detection::flags` |

The packet of a frame is nineteen words: the ciphertext of record words 0 to 14 (60 bytes), then the 16-byte tag as four little-endian words.

### Key, nonce and tag

The key is `secret`. Law L8 then makes sure that no branch, address, erasure or public word depends on it. `aead_seal` releases only the ciphertext and the tag, each word through one `declassify`.

The nonce of frame `s` is `link_nonce` with `s` XORed into word 2. TLS 1.3 makes its record nonce in the same way: a fixed IV, XOR the record number (RFC 8446 section 5.3). Here the number is 32 bits and little-endian. The AEAD uses ChaCha20 block 0 for the one-time Poly1305 key and block 1 for the record, so the frame number cannot be the block counter, as it was in format 1.

The receiver counts the frames too, and opens frame `s` with the nonce of `s` (`std/aead.rc` `aead_open`). Thus a changed, replayed or reordered packet fails its tag: `aead_open` gives `ok = 0` and a zero record. A nonce must not repeat under one key. Two frame numbers give two nonces, so **one key seals at most 2^32 frames**. Give the device a new key before `frame_seq` comes back to a number that the key sealed: at its wrap from 0xFFFFFFFF to 0 (the program does not stop there), and at a restart, unless `frame_seq` survives it. A repeated nonce repeats the one-time Poly1305 key too, so it allows forgery as well as the XOR of two plaintexts.

`frame_seq` is only in the encrypted record and the additional data is empty, so a receiver that misses one packet counts one frame behind, and every later packet fails its tag until the two counts agree again. A link that loses packets must send `frame_seq` in clear as the additional data, or let the receiver try the next few numbers.

Format 1 had the IEEE CRC-32 of words 0 to 14 in word 15. Format 2 drops it. The Poly1305 tag also finds transmission errors, and an active attacker cannot forge it. A CRC under ChaCha20 does not stop an attacker: CRC-32 is linear and ChaCha20 XORs a key stream, so an attacker who changes ciphertext bits can change the encrypted CRC to match.

### Run it

```sh
FRAME=$(python3 -c "import math; print(','.join(str(round(26214 * math.cos(2 * math.pi * n / 64)) & 0xFFFFFFFF) for n in range(64)))")
LIMITS="--fuel 10000000 --budget 10000000 --steps 10000000"
recant run spec/apps/grid_phasor.rc --engine both --input "$FRAME" --set frame_seq=1 --named $LIMITS
recant profile spec/apps/grid_phasor.rc --core --input "$FRAME" --set frame_seq=1 $LIMITS
recant profile spec/apps/grid_phasor.rc --core --params crates/recant-energy/params/stage2_1mhz.params --input "$FRAME" --set frame_seq=1 $LIMITS
cargo test -p recant-cli --test cli -- --ignored tier2_app_grid_phasor
```

Set the key and the nonce with `--set device_key[0]=...` and `--set link_nonce[0]=...`. One frame is 1,146,417 PISA-T instructions. This is more than the 1,000,000 steps of `recant test`, so the frames run in the Tier 2 test with `--steps`. The test runs eight frames: the four `harmonic::TEST_WAVEFORMS`, three waveforms that trip only bit 3, only bit 7 and only the THD bit, and one random full-range frame. Each packet must be equal to `recant_workloads::aead::seal` of the reference record. `--opt` does not change this program (its R-MIR and PISA-T are byte-identical), so only the random frame also runs with `--opt`. Then a receiver that calls `aead_open` opens the packets of the first and the random frame on both engines: each gives `ok = 1` and the record, and gives `ok = 0` and a zero record when one ciphertext bit or one tag bit is changed. The Tier 1 tests check format, lint, docs, the `#[budget]` limits, the erased bits of each procedure, and the Q15 range.

### Ledger of one frame

`recant profile --core`, on the frame above (a cosine at 0.8 of full scale). Energy is per frame, in µJ (low..high), at the three η of each set.

| | 10 MHz (`stage2-10MHz`, CALIBRATED) | 1 MHz (`stage2-1MHz`, UNCALIBRATED) |
|---|---|---|
| Cycles | 5,732,091 | 5,732,091 |
| Instructions retired | 1,146,417 | 1,146,417 |
| Time per frame | 0.57 s | 5.73 s |
| Frames per second, one context | 1.74 | 0.174 |
| η | 0.9455, 0.977, 0.9836 | 0.9624, 0.9768, 0.9826 |
| Core, all contexts held | 41.8..45.5, 19.4..21.0, 14.7..15.9 | 24.8..26.7, 17.4..18.6, 14.5..15.3 |
| Core, idle contexts stopped | 15.3..17.0, 7.1..7.9, 5.4..6.0 | 9.2..10.0, 6.5..7.0, 5.4..5.8 |
| Restated core, all held | 51.8..59.3, 23.9..27.4, 18.1..20.7 | 30.7..34.3, 21.4..23.7, 17.7..19.5 |
| Data-bank bits | 44,288 | 44,288 |
| Data banks (apart) | 262.5..282.3, 122.1..130.5, 92.7..98.7 | 155.9..165.8, 109.6..115.7, 91.0..95.5 |
| IF, MEM (apart) | 0.37..0.92, 0.07..0.18 | 19.8..58.0, 3.9..11.3 |
| Erased bits | 1984 (62 words) | 1984 (62 words) |
| Erasure energy (apart) | 0.00094..0.00243 | 0.00094..0.00243 |

The AEAD seal, forward and undo, is 425,238 of the frame's PISA-T instructions (37 %): the frame minus the same frame without the seal. The CRC-32 and the ChaCha20 of format 1 were 425,019, and the whole frame is 0.24 % longer than in format 1 (1,161,785 instructions). The seal's state, MAC data and Poly1305 history add 9,728 data-bank bits (34,560 before), and the data banks are the largest energy term.

**One core cannot keep up with a 50 Hz grid.** It does 1.74 frames per second at 10 MHz and 0.174 at 1 MHz, but the grid gives 50 cycles per second (60 at 60 Hz). Thus at 10 MHz one core examines one grid cycle in 29 (one in 34 at 60 Hz). The core has five contexts. One frame uses one context, and each context retires one instruction in five cycles. If each of the five contexts runs its own frame, the limit is about 8.7 frames per second at 10 MHz. That figure is an estimate; the profile measures one context.

### Erased bits

| Step | Procedure | Erased bits |
|---|---|---|
| Read the samples | `frame`, `in_exch` | 0 |
| FFT, powers, flags, record, nonce, AEAD seal | the `with` setup of `frame` | 0 |
| Commit nineteen words | `frame`, `out_commit` | 0 |
| Undo the setup | `frame` | 0 |
| Burn the samples | `main` | 2048 by the word count (`#[budget(erased_bits <= N * 32)]`); 1984 measured |
| Next frame number | `main` | 0 |

`recant cost` gives 0 erased bits for every procedure except `main`. The only burn is in `main`: it erases the 64 samples after the commit. The samples come in through the input horizon, and nothing that the program keeps can compute them again. The next frame needs zero sample words: if a sample word is not zero, the frame stops with SAssert at `delocal s = 0`, where it reads that sample. The other choice is to send the samples out with `out_commit`, which puts 64 more words on the link per frame. The core counts 32 bits for each word that it erases. A word that holds 0 erases nothing: the clean cosine has two zero samples, so it erases 62 words. The backend also burns one zero temporary for each `burn`, so 128 `BURN` instructions retire.

### Uncompute or burn

Everything between the two horizons is uncomputed, not burned. This doubles the work of the setup. One `fft_q15_keep::<64>` is about 221,000 instructions, so the undo of the FFT is about 19 % of the frame's cycles.

With these prices, the energy is almost all held state, paid for each cycle: the contexts, and the 44,288 data-bank bits of the samples, the FFT work, the record and the AEAD's state, MAC data and Poly1305 history. If the frame burned the 128 spectrum words and the 384 words of the kept FFT work instead of the undo of the FFT, it would erase 16,384 more bits (about 8 to 20 nJ at the price above). It would also have about 19 % fewer cycles, and thus less held-state energy. With these prices, the burn costs less than the uncompute.

This app keeps the uncompute. This is exactly the recant-or-burn choice that the pebbler of #2008 (`--opt-pebble`) is built to price, for each value.

## `leak_locator.rc`: acoustic leak locator (#2171)

Two sensors sit on a buried water main, one at each side of a leak. The leak noise reaches the nearer sensor first, and the delay between the two signals gives the place of the leak. One run of `main` is one frame, a window of `N = 32` samples from each sensor, taken at the same instants:

1. `in_exch` reads the 32 Q15 samples of sensor A, then the 32 of sensor B (`read_window`, once for each window). Each word must be a sign-extended Q15 value (`0..=0x7FFF` or `0xFFFF8000..=0xFFFFFFFF`); another word stops the frame with SAssert.
2. `std/fir_q15.rc` `fir_q15_keep::<32, 13>` filters each window with the same band-pass FIR, bit-exact with `recant_workloads::fir::filter`. The 13 taps are a Hamming-window design from 0.05 to 0.25 of the sample rate (for example 200 Hz to 1 kHz at 4 kHz), scaled to gain 1 at 0.15: -7.1 dB at 0, -13 dB at 0.3, and below -45 dB from 0.4. The taps are symmetric, so both windows get the same delay of 6 samples and the lag does not change.
3. `std/xcorr.rc` `xcorr_peak_keep::<32, 32>` correlates the filtered windows `a` and `b` in the direct form, bit-exact with `recant_workloads::xcorr::direct`, and gives the lag of the peak (`peak_lag`, the smallest lag on a tie). The lags are -31 to 31. A lag `D > 0` means that the noise reaches A `D` samples after B; `D < 0` means that it reaches A first. The #2132 ledger shows that the FFT form costs more at every size that `std/fft.rc` supports.
4. `window_energy` gives the energy of each filtered window. `pack_record` writes the nine-word telemetry record (below).
5. `frame_nonce` makes the nonce of the frame: `link_nonce` with `frame_seq` XORed into word 2.
6. `std/aead.rc` `aead_seal::<1, 9>` seals the record with AEAD_CHACHA20_POLY1305 (RFC 8439). The additional data is empty.
7. `out_commit` sends the nine ciphertext words, then the four tag words.

Then `main` burns the 64 samples and adds 1 to `frame_seq`. At the end of a frame, the store is the start store with `frame_seq + 1`, so the next frame can start.

| Record word | Contents |
|---|---|
| 0 | tag `0x00010020`: format 1, `N = 32` |
| 1 | `frame_seq` |
| 2 | peak lag, as a two's complement word |
| 3, 4 | peak value `r[lag]`, the largest sum `sum a[n + lag] b[n]`, as a 64-bit two's complement value, low word first |
| 5, 6 | energy of window A, `sum a[n]^2`, as a 64-bit unsigned value, low word first |
| 7, 8 | energy of window B, `sum b[n]^2`, as a 64-bit unsigned value, low word first |

Here `a` and `b` are the filtered windows. Each sum is exact: a product of two Q15 values is at most 2^30 in magnitude, so a sum of 32 products fits 36 bits. The receiver can thus compute the normalized correlation `r[lag] / sqrt(E_A E_B)`, which is 1 for two equal windows. The packet of a frame is thirteen words: the ciphertext of record words 0 to 8 (36 bytes), then the 16-byte tag as four little-endian words.

A lag of `D` samples is a delay of `D / fs` at the sample rate `fs`. The place of the leak follows from it, the distance between the sensors and the speed of sound in the pipe; the receiver computes it, not the app. A window of 32 samples sees only delays of at most 31 samples. One frame correlates one window; a receiver can sum the correlation of many frames, but the record carries only the peak of one.

### Key, nonce and tag

These are as in `grid_phasor.rc` above. The key `device_key` is `secret` (Law L8), and `aead_seal` releases only the ciphertext and the tag, each word through one `declassify`. The nonce of frame `s` is `link_nonce` with `s` XORed into word 2, and the receiver opens frame `s` with the nonce of `s` (`std/aead.rc` `aead_open`), so a changed, replayed or reordered packet fails its tag. **One key seals at most 2^32 frames**: give the device a new key before `frame_seq` comes back to a number that the key sealed (at its wrap from 0xFFFFFFFF to 0, and at a restart, unless `frame_seq` survives it). `frame_seq` is only in the encrypted record, so a receiver that misses one packet must try the next few numbers, or the link must send `frame_seq` in clear as the additional data.

### Run it

```sh
FRAME=$(python3 -c "import math; b = [round(16384 * math.sin(0.3 * math.pi * n)) if 8 <= n < 24 else 0 for n in range(32)]; a = [0] * 5 + b[:27]; print(','.join(str(v & 0xFFFFFFFF) for v in a + b))")
LIMITS="--fuel 10000000 --budget 10000000 --steps 10000000"
recant run spec/apps/leak_locator.rc --engine both --input "$FRAME" --set frame_seq=1 --named $LIMITS
recant profile spec/apps/leak_locator.rc --core --input "$FRAME" --set frame_seq=1 $LIMITS
recant profile spec/apps/leak_locator.rc --core --params crates/recant-energy/params/stage2_1mhz.params --input "$FRAME" --set frame_seq=1 $LIMITS
cargo test -p recant-cli --test cli -- --ignored tier2_app_leak_locator
```

The frame is a burst of 16 samples of a tone at 0.15 of the sample rate on sensor B, and the same burst 5 samples later on sensor A, so the peak lag is 5. Set the key and the nonce with `--set device_key[0]=...` and `--set link_nonce[0]=...`. One frame is 1,995,974 PISA-T instructions. This is more than the 1,000,000 steps of `recant test`, so the frames run in the Tier 2 test with `--steps`. The test runs seven frames: a noise burst and its copy delayed by 6, -5 and 0 samples, a delayed copy with added noise, two windows with no common signal, a full-range random frame, and a delayed copy under a random key at frame number 0xFFFFFFFF. It checks the intended peak lag of each delayed frame in the reference, and each packet must be equal to `recant_workloads::aead::seal` of the reference record. Only the random frame also runs with `--opt`. Then a receiver that calls `aead_open` opens the packets of the first and the last frame on both engines: each gives `ok = 1` and the record, and gives `ok = 0` and a zero record when one ciphertext bit or one tag bit is changed. The Tier 1 tests check format, lint, docs, the `#[budget]` limits, the erased bits and I/O crossings of each procedure, and the Q15 range of the words of both windows.

### Ledger of one frame

`recant profile --core`, on the frame above. Energy is per frame, in µJ (low..high), at the three η of each set.

| | 10 MHz (`stage2-10MHz`, CALIBRATED) | 1 MHz (`stage2-1MHz`, UNCALIBRATED) |
|---|---|---|
| Cycles | 9,979,876 | 9,979,876 |
| Instructions retired | 1,995,974 | 1,995,974 |
| Time per frame | 1.00 s | 9.98 s |
| Frames per second, one context | 1.00 | 0.100 |
| η | 0.9455, 0.977, 0.9836 | 0.9624, 0.9768, 0.9826 |
| Core, all contexts held | 72.9..79.3, 33.9..36.6, 25.7..27.7 | 43.2..46.4, 30.4..32.3, 25.2..26.7 |
| Core, idle contexts stopped | 26.7..29.6, 12.4..13.7, 9.4..10.4 | 16.0..17.4, 11.2..12.1, 9.3..10.0 |
| Restated core, all held | 90.2..103.3, 41.7..47.7, 31.5..36.1 | 53.4..59.7, 37.3..41.3, 30.9..33.9 |
| Data-bank bits | 31,680 | 31,680 |
| Data banks (apart) | 326.9..351.5, 152.1..162.5, 115.5..122.9 | 194.2..206.5, 136.5..144.1, 113.3..119.0 |
| IF, MEM (apart) | 0.64..1.60, 0.087..0.215 | 34.5..100.9, 4.6..13.6 |
| Erased bits | 896 (28 words) | 896 (28 words) |
| Erasure energy (apart) | 0.00042..0.00110 | 0.00042..0.00110 |

Measured alone, in a program that runs only that step in the setup of a `with` (forward and undo): one window of `fir_q15_keep::<32, 13>` is 352,508 PISA-T instructions, so the two windows are about 35 % of the frame, and `xcorr_peak_keep::<32, 32>` is 791,470 (about 40 %). The rest, about 25 %, is the AEAD seal, the energies, the record, the I/O and the burn.

**One core does about one frame per second at 10 MHz.** At a sample rate of 4 kHz, a window of 32 samples is 8 ms, so one core examines one window in 125. This is sufficient only if the leak noise does not change between the frames. The core has five contexts; if each runs its own frame, the limit is about five frames per second at 10 MHz. That figure is an estimate; the profile measures one context.

The block FIR alone, `fir_q15::<N, K>` on random Q15 taps and samples (`recant profile` and `recant profile --core`, 10 MHz set):

| `N`, `K` | R-MIR steps | PISA-T instructions | Core cycles |
|---|---|---|---|
| 16, 15 | 16,048 | 140,762 | 703,811 |
| 5, 9 | 3,372 | 31,383 | 156,916 |
| 8, 1 | 3,148 | 29,873 | 149,366 |
| 16, 4 | 9,494 | 85,400 | 427,001 |
| 32, 13 | 35,742 | 307,291 | 1,536,456 |
| 32, 32 | 51,278 | 387,032 | 1,935,161 |

`fir_q15` runs its sums forward and back in its own `with`, so each is two passes over the products. In a caller's `with`, `fir_q15_keep` does the same work with one pass in the setup and one in the undo.

### Erased bits

| Step | Procedure | Erased bits |
|---|---|---|
| Read the samples | `read_window`, `in_exch` | 0 |
| FIR, correlation, energies, record, nonce, AEAD seal | the `with` setup of `frame` | 0 |
| Commit thirteen words | `frame`, `out_commit` | 0 |
| Undo the setup | `frame` | 0 |
| Burn the samples | `main` | 2048 by the word count (`#[budget(erased_bits <= 2 * N * 32)]`); 896 measured |
| Next frame number | `main` | 0 |

`recant cost` gives 0 erased bits for every procedure except `main`. The only burn is in `main`: it erases the 64 samples after the commit, as in `grid_phasor.rc`. The core counts 32 bits for each word that it erases, and a word that holds 0 erases nothing: the frame above has 36 zero samples, so it erases 28 words. Everything between the two horizons is uncomputed, not burned.

## `beamformer.rc`: multi-channel acoustic beamformer (#2176)

A line of `M = 4` hydrophones or geophones at equal spacing `d` listens for a source, for example on a glider or another long-horizon vehicle. A plane wave from the bearing `θ` (0 is broadside) reaches each sensor `s = d sin(θ) fs / c` samples after the sensor before it, at the sample rate `fs` and the speed of sound `c`. A delay-and-sum beamformer delays each channel to undo this and adds the channels: the beam that matches the wave adds it in phase and has the most power. One run of `main` is one frame, a window of `N = 32` samples from each sensor, taken at the same instants:

1. `in_exch` reads the 32 Q15 samples of sensor 0, then those of sensors 1, 2 and 3 (`read_samples`). Each word must be a sign-extended Q15 value (`0..=0x7FFF` or `0xFFFF8000..=0xFFFFFFFF`); another word stops the frame with SAssert.
2. `std/beamform.rc` `beamform_keep::<4, 32, 9>` makes `B = 9` beams with the steering table below, the power of each beam and the peak beam, bit-exact with `recant_workloads::beamform` (`beams`, `powers` and `peak`).
3. `pack_record` writes the 23-word telemetry record (below).
4. `frame_nonce` makes the nonce of the frame: `link_nonce` with `frame_seq` XORed into word 2.
5. `std/aead.rc` `aead_seal::<1, 23>` seals the record with AEAD_CHACHA20_POLY1305 (RFC 8439). The additional data is empty.
6. `out_commit` sends the 23 ciphertext words, then the four tag words.

Then `main` burns the 128 samples and adds 1 to `frame_seq`. At the end of a frame, the store is the start store with `frame_seq + 1`, so the next frame can start.

Beam `b` is the delay `s = b - 4` between neighbors, from -4 (beam 0) to 4 (beam 8); beam 4 is broadside. For `s >= 0` sensor `m` is delayed by `(3 - m) s` samples, and for `s < 0` by `m |s|` (`recant_workloads::beamform::steering(4, 4)`):

| Beam `b` | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |
|---|---|---|---|---|---|---|---|---|---|
| `s` | -4 | -3 | -2 | -1 | 0 | 1 | 2 | 3 | 4 |
| Delays of sensors 0 to 3 | 0, 4, 8, 12 | 0, 3, 6, 9 | 0, 2, 4, 6 | 0, 1, 2, 3 | 0, 0, 0, 0 | 3, 2, 1, 0 | 6, 4, 2, 0 | 9, 6, 3, 0 | 12, 8, 4, 0 |

Beam `b` is `y_b[n] = sum x_m[n - d]` over the sensors `m` with `n >= d`, `d` the delay of sensor `m` (samples before the window are zero), and its power is `P_b = sum y_b[n]^2` over the 32 samples. The peak beam is the beam with the largest power; on a tie, the smallest beam number. Each sum is exact. A sample is at most `2^15` in magnitude, so `|y_b[n]| <= 4 * 2^15 = 2^17` (an `i32`) and `P_b <= 32 * 2^34 = 2^39` (a `u64`). With every sample at -32768, beam 4 reaches both bounds. There is no rounding and no saturation.

If `d fs / c = 4`, beam `b` looks at `sin θ = (b - 4) / 4`: 0°, ±14.5°, ±30°, ±48.6° and ±90° (the two ends of the line). For example, in water (`c` about 1500 m/s) at `fs = 8` kHz the spacing is 0.75 m. A frequency above `c / (2 d)` (1 kHz here) gives grating lobes, so filter the samples to the band first, or use a smaller `d` and fewer beams.

| Record word | Contents |
|---|---|
| 0 | tag `0x00014920`: format 1 in bits 16 to 31, `M = 4` in bits 12 to 15, `B = 9` in bits 8 to 11, `N = 32` in bits 0 to 7 |
| 1 | `frame_seq` |
| 2 | peak beam, 0 to 8 |
| 3, 4 | power of the peak beam, as a 64-bit unsigned value, low word first |
| `5 + 2 b`, `6 + 2 b` | power of beam `b`, for `b` from 0 to 8, as a 64-bit unsigned value, low word first |

The packet of a frame is 27 words: the ciphertext of record words 0 to 22 (92 bytes), then the 16-byte tag as four little-endian words.

The parameters: four sensors and 32 samples give 128 input words, and the nine beams are every integer delay from -4 to 4, which covers the half plane when `d fs / c = 4`. The largest delay is 12 samples, so every beam has at least 20 samples with all four sensors. The beam sums cost about `B M N` additions; more sensors, samples or beams make the frame larger than 2,000,000 PISA-T instructions, the limit of a `recant profile --core` run.

### Key, nonce and tag

These are as in `grid_phasor.rc` above. The key `device_key` is `secret` (Law L8), and `aead_seal` releases only the ciphertext and the tag, each word through one `declassify`. The nonce of frame `s` is `link_nonce` with `s` XORed into word 2, and the receiver opens frame `s` with the nonce of `s` (`std/aead.rc` `aead_open`), so a changed, replayed or reordered packet fails its tag. **One key seals at most 2^32 frames**: give the device a new key before `frame_seq` comes back to a number that the key sealed (at its wrap from 0xFFFFFFFF to 0, and at a restart, unless `frame_seq` survives it). `frame_seq` is only in the encrypted record, so a receiver that misses one packet must try the next few numbers, or the link must send `frame_seq` in clear as the additional data.

### Run it

```sh
FRAME=$(python3 -c "s = [((n * 2654435761 >> 8) & 0xFFFF) - 32768 >> 2 for n in range(48)]; print(','.join(str(s[6 + n - 2 * m] & 0xFFFFFFFF) for m in range(4) for n in range(32)))")
LIMITS="--fuel 10000000 --budget 10000000 --steps 10000000"
recant run spec/apps/beamformer.rc --engine both --input "$FRAME" --set frame_seq=1 --named $LIMITS
recant profile spec/apps/beamformer.rc --core --input "$FRAME" --set frame_seq=1 $LIMITS
recant profile spec/apps/beamformer.rc --core --params crates/recant-energy/params/stage2_1mhz.params --input "$FRAME" --set frame_seq=1 $LIMITS
cargo test -p recant-cli --test cli -- --ignored tier2_app_beamformer
```

The frame is hashed noise at a quarter of full scale that reaches each sensor 2 samples after the one before it, so the peak beam is 6. Set the key and the nonce with `--set device_key[0]=...` and `--set link_nonce[0]=...`. One frame is 1,726,011 PISA-T instructions. This is more than the 1,000,000 steps of `recant test`, so the frames run in the Tier 2 test with `--steps`. The test runs nine frames: the frame above, a noise wave at each end beam (0 and 8) and at broadside (4), a wave plus the same windows in the reverse sensor order (beams 3 and 5 are equal and the largest, so the peak is 3), a full-range random frame, zero input (all powers 0, so the peak is 0), full scale of 32767, and full scale of -32768 (each sum of beam 4 at its bound) under a random key at frame number 0xFFFFFFFF. It checks the intended peak of each frame in the reference, and each packet must be equal to `recant_workloads::aead::seal` of the reference record. Only the random frame also runs with `--opt`. Then a receiver that calls `aead_open` opens the packets of the first and the last frame on both engines: each gives `ok = 1` and the record, and gives `ok = 0` and a zero record when one ciphertext bit or one tag bit is changed. The Tier 1 tests check format, lint, docs, the `#[budget]` limits, the erased bits and I/O crossings of each procedure, and the Q15 range of the words of the first and the last window.

### Ledger of one frame

`recant profile --core`, on the frame above. Energy is per frame, in µJ (low..high), at the three η of each set.

| | 10 MHz (`stage2-10MHz`, CALIBRATED) | 1 MHz (`stage2-1MHz`, UNCALIBRATED) |
|---|---|---|
| Cycles | 8,630,061 | 8,630,061 |
| Instructions retired | 1,726,011 | 1,726,011 |
| Time per frame | 0.86 s | 8.63 s |
| Frames per second, one context | 1.16 | 0.116 |
| η | 0.9455, 0.977, 0.9836 | 0.9624, 0.9768, 0.9826 |
| Core, all contexts held | 63.0..68.5, 29.3..31.7, 22.2..23.9 | 37.4..40.1, 26.3..28.0, 21.8..23.1 |
| Core, idle contexts stopped | 23.1..25.6, 10.7..11.9, 8.1..9.0 | 13.8..15.0, 9.7..10.5, 8.1..8.7 |
| Restated core, all held | 78.0..89.4, 36.0..41.3, 27.2..31.2 | 46.2..51.6, 32.3..35.7, 26.7..29.3 |
| Data-bank bits | 34,304 | 34,304 |
| Data banks (apart) | 306.1..329.2, 142.4..152.2, 108.1..115.1 | 181.8..193.3, 127.8..134.9, 106.1..111.4 |
| IF, MEM (apart) | 0.56..1.38, 0.091..0.225 | 29.8..87.3, 4.9..14.2 |
| Erased bits | 4096 (128 words) | 4096 (128 words) |
| Erasure energy (apart) | 0.00194..0.00502 | 0.00194..0.00502 |

Measured alone, in a program that runs only that step in the setup of a `with` (forward and undo), with the final `HALT` counted: `beamform_keep::<4, 32, 9>` is 881,639 PISA-T steps (about 51 % of the frame), and of these the beam sums with their range check (`beam_sum`) are 591,027. `aead_seal::<1, 23>` is about 28 % of the frame. The rest, about 21 %, is the I/O, the record, the nonce and the burn.

**One core does about one frame per second at 10 MHz.** At 8 kHz, a window of 32 samples is 4 ms, so one core examines one window in 216. This is sufficient for a slow source, such as a vessel or a whale call that lasts many windows. The core has five contexts; if each runs its own frame, the limit is about 5.8 frames per second at 10 MHz. That figure is an estimate; the profile measures one context.

### Erased bits

| Step | Procedure | Erased bits |
|---|---|---|
| Read the samples | `read_samples`, `in_exch` | 0 |
| Beams, powers, peak, record, nonce, AEAD seal | the `with` setup of `frame` | 0 |
| Commit 27 words | `frame`, `out_commit` | 0 |
| Undo the setup | `frame` | 0 |
| Burn the samples | `main` | 4096 by the word count (`#[budget(erased_bits <= M * N * 32)]`); 4096 measured |
| Next frame number | `main` | 0 |

`recant cost` gives 0 erased bits for every procedure except `main`. The only burn is in `main`: it erases the 128 samples after the commit, as in `grid_phasor.rc`. The core counts 32 bits for each word that it erases, and a word that holds 0 erases nothing: the frame above has no zero sample, so it erases all 128 words. Everything between the two horizons is uncomputed, not burned.

## `spike_sorter.rc`: multi-channel neural spike sorter with a seizure flag (#2180)

An implanted or cortical neural interface records `C = 4` electrode channels. It must send few bits over its radio link, so it detects the action potentials (spikes) on the implant, sorts each one to a stored template (a neuron), and sends only the result. It also watches one channel for the rhythm of a seizure. One run of `main` is one frame, a window of `N = 32` samples from each channel, taken at the same instants:

1. `in_exch` reads the 32 Q15 samples of channel 0, then those of channels 1, 2 and 3 (`read_samples`). Each word must be a sign-extended Q15 value (`0..=0x7FFF` or `0xFFFF8000..=0xFFFFFFFF`); another word stops the frame with SAssert.
2. `std/spike.rc` `spike_sort_keep::<4, 32, 8, 3, 2, 4>` detects and sorts the spike of each channel (below), bit-exact with `recant_workloads::spike::sort`.
3. `seizure_keep` copies channel 0, runs `std/wavelet.rc` `d4_forward_levels::<32, 3>` on the copy, adds the seizure energy (below) and sets the seizure flag when the energy is more than `LIMIT = 1000000000`. The energy is bit-exact with `recant_workloads::spike::detail_energy`, which runs `recant_workloads::wavelet::d4_forward_int_inplace` on each level.
4. `pack_record` writes the 25-word telemetry record (below).
5. `frame_nonce` makes the nonce of the frame: `link_nonce` with `frame_seq` XORed into word 2.
6. `std/aead.rc` `aead_seal::<1, 25>` seals the record with AEAD_CHACHA20_POLY1305 (RFC 8439). The additional data is empty.
7. `out_commit` sends the 25 ciphertext words, then the four tag words.

Then `main` burns the 128 samples and adds 1 to `frame_seq`. At the end of a frame, the store is the start store with `frame_seq + 1`, so the next frame can start.

**Detector.** A snippet is `W = 8` samples, `P = 2` before the alignment point and 5 after it. A full snippet fits in the window exactly when the alignment point is in samples 2 to 26 (`P` to `N - W + P`), the alignment range, so the detector looks only at these samples. The crossing is the first sample of the alignment range that is strictly below the threshold `THR = -8000`; a sample of -8000 is not a crossing, and -8001 is. The alignment point is the smallest of the `S = 4` samples from the crossing on, cut at sample 26; on a tie, the first. A channel with no crossing in the alignment range has no spike. A crossing before sample 2 or after sample 26 is not a spike in this frame, so a snippet never needs a sample outside the window.

**Classifier.** The distance of the snippet `s` to template `k` is `D_k = sum (s[t] - T_k[t])^2` over its 8 samples, exact. The class is the template with the smallest distance; on a tie, the smallest class number. The three templates are public constants, each with its trough at snippet sample 2:

| Class | Template, Q15 | Shape |
|---|---|---|
| 0 | -1500, -7000, -20000, -9000, 4000, 7000, 4000, 1000 | narrow, large |
| 1 | -500, -3500, -11000, -8000, -3000, 1500, 2500, 1000 | small |
| 2 | -3000, -9000, -14000, -12000, -6000, 5000, 10000, 6000 | wide, with a large after-potential |

**Seizure energy.** Three levels of the integer D4 lifting on channel 0 put the detail of level `l` (counted from 0) at the odd multiples of `2^l`. The energy is the sum of the squares of the details of levels 1 and 2: samples 2, 6, ..., 30 and 4, 12, 20, 28 of the transform, 12 coefficients. At 8 kHz these levels cover about 0.5 to 2 kHz (the D4 bands overlap). A window of 4 ms cannot show the slow rhythms of a seizure (below about 100 Hz): a real detector counts the flag over many frames or uses a longer, decimated window. The flag shows the method and its cost.

**Word sizes.** Each sum is exact; there is no rounding and no saturation. A difference of two Q15 values is at most 65535 in magnitude, so a distance is at most `8 * 65535^2 = 34358689800`, below `2^35`, and the record holds it in two words. The bound is reached only when each difference is -65535 (sample -32768, template 32767) or 65535 (sample 32767, template -32768): the `std/spike.rc` tests reach it with each sign, with one template at full scale and the threshold 32768. The app's templates are not at full scale, so its distances stay below the bound. With every sample at -32768, each channel is class 1 and its distance needs the high word. A level of the lifting keeps its outputs below 8 times the bound of its inputs (the docs of `recant_workloads::spike`), so after three levels every coefficient is below `2^24` in magnitude, each square is below `2^48`, and the energy is below `12 * 2^48 < 2^52`. These two are upper bounds, not reached values. The record holds the energy in two words.

| Record word | Contents |
|---|---|
| 0 | tag `0x01084320`: format 1 in bits 24 to 31, `W = 8` in bits 16 to 23, `C = 4` in bits 12 to 15, `K = 3` in bits 8 to 11, `N = 32` in bits 0 to 7 |
| 1 | `frame_seq` |
| `2 + 5 c` | spike flag of channel `c`: 1 for a spike, 0 for none |
| `3 + 5 c` | alignment point, 2 to 26 (0 for no spike) |
| `4 + 5 c` | class, 0 to 2 (0 for no spike) |
| `5 + 5 c`, `6 + 5 c` | distance to that class, as a 64-bit unsigned value, low word first (0 for no spike) |
| 22, 23 | seizure energy, as a 64-bit unsigned value, low word first |
| 24 | seizure flag: 1 when the energy is more than 1000000000, else 0 |

The packet of a frame is 29 words: the ciphertext of record words 0 to 24 (100 bytes), then the 16-byte tag as four little-endian words.

The parameters: at 8 kHz, a window of 32 samples is 4 ms and a snippet of 8 samples is 1 ms, about the width of the trough and the repolarization of a spike. Four channels and 32 samples give 128 input words, as in `beamformer.rc`. Three templates (units) for each electrode is a small sorter. The search span of 4 samples (0.5 ms) lets the alignment move from the crossing to the trough. A real implant sets the threshold from the noise, for example 4 to 5 times its standard deviation; -8000 is about a quarter of full scale. Three levels keep every coefficient below `2^24` (above), and `recant_workloads::spike::detail_energy` takes at most three. A crossing at samples 0, 1 or 27 to 31 of a window gives no spike, because a full snippet does not fit there. These are 7 of the 32 positions (about 22 %). This app does not overlap its windows, so the next window does not find such a spike. With an overlap of 7 samples, every position is in the search range (samples 2 to 26) of one window. The detector and the sorter cost little (below); the AEAD seal costs most of the frame. More channels, samples, templates or levels make the frame larger, up to the limit of 2,000,000 PISA-T instructions of a `recant profile --core` run.

### Key, nonce and tag

These are as in `beamformer.rc` above. The key `device_key` is `secret` (Law L8), and `aead_seal` releases only the ciphertext and the tag, each word through one `declassify`. The templates, the threshold and the limit are public constants. The nonce of frame `s` is `link_nonce` with `s` XORed into word 2, and the receiver opens frame `s` with the nonce of `s` (`std/aead.rc` `aead_open`), so a changed, replayed or reordered packet fails its tag. **One key seals at most 2^32 frames**: give the device a new key before `frame_seq` comes back to a number that the key sealed.

### Run it

```sh
FRAME=$(python3 -c "T = [[-1500, -7000, -20000, -9000, 4000, 7000, 4000, 1000], [-500, -3500, -11000, -8000, -3000, 1500, 2500, 1000], [-3000, -9000, -14000, -12000, -6000, 5000, 10000, 6000]]; x = [(((n * 2654435761 >> 8) & 0xFFFF) - 32768) >> 6 for n in range(128)]; [x.__setitem__(32 * c + 4 + 7 * c + t, x[32 * c + 4 + 7 * c + t] + T[c][t]) for c in range(3) for t in range(8)]; print(','.join(str(v & 0xFFFFFFFF) for v in x))")
LIMITS="--fuel 10000000 --budget 10000000 --steps 10000000"
recant run spec/apps/spike_sorter.rc --engine both --input "$FRAME" --set frame_seq=1 --named $LIMITS
recant profile spec/apps/spike_sorter.rc --core --input "$FRAME" --set frame_seq=1 $LIMITS
recant profile spec/apps/spike_sorter.rc --core --params crates/recant-energy/params/stage2_1mhz.params --input "$FRAME" --set frame_seq=1 $LIMITS
cargo test -p recant-cli --test cli -- --ignored tier2_app_spike_sorter
```

The frame is hashed noise below 2^9 in magnitude on every channel, with template `c` added on channel `c` for `c` from 0 to 2, its trough at sample `6 + 7 c`. So channels 0, 1 and 2 have a spike of class 0, 1 and 2 at samples 6, 13 and 20, channel 3 has no spike, and the seizure flag is 0. Set the key and the nonce with `--set device_key[0]=...` and `--set link_nonce[0]=...`. One frame is 1,181,472 PISA-T steps with the final `HALT` (1,181,471 instructions retired, without it). This is more than the 1,000,000 steps of `recant test`, so the frames run in the Tier 2 test with `--steps`. The test runs twelve frames and checks in the reference that each reaches its case: the frame above; quiet noise (no spike on any channel); a spike at each end of the alignment range (samples 2 and 26), a channel with crossings only outside it, and a span cut at sample 26; a tie of templates 0 and 1 (class 0), a sample at -8000 (no spike) and one at -8001 (a spike); a seizure energy of 999999999, 1000000000 and 1000000001 (flag 0, 0 and 1), each window made from chosen wavelet coefficients by the exact inverse lifting; an oscillation of period 8 samples (flag 1); a full-range random frame; zero input; full scale of 32767 (no spike); and full scale of -32768 under a random key at frame number 0xFFFFFFFF. Each packet must be equal to `recant_workloads::aead::seal` of the reference record. Only the random frame also runs with `--opt`. Then a receiver that calls `aead_open` opens the packets of the first and the last frame on both engines: each gives `ok = 1` and the record, and gives `ok = 0` and a zero record when one ciphertext bit or one tag bit is changed. The Tier 1 tests check format, lint, docs, the `#[budget]` limits, the erased bits and I/O crossings of each procedure, and the Q15 range of the words of the first and the last window.

### Ledger of one frame

`recant profile --core`, on the frame above. Energy is per frame, in µJ (low..high), at the three η of each set.

| | 10 MHz (`stage2-10MHz`, CALIBRATED) | 1 MHz (`stage2-1MHz`, UNCALIBRATED) |
|---|---|---|
| Cycles | 5,907,361 | 5,907,361 |
| Instructions retired | 1,181,471 | 1,181,471 |
| Time per frame | 0.59 s | 5.91 s |
| Frames per second, one context | 1.69 | 0.169 |
| η | 0.9455, 0.977, 0.9836 | 0.9624, 0.9768, 0.9826 |
| Core, all contexts held | 43.1..46.9, 20.0..21.7, 15.2..16.4 | 25.6..27.5, 18.0..19.1, 14.9..15.8 |
| Core, idle contexts stopped | 15.8..17.5, 7.3..8.1, 5.6..6.1 | 9.4..10.3, 6.7..7.2, 5.5..5.9 |
| Restated core, all held | 53.4..61.2, 24.7..28.2, 18.6..21.3 | 31.6..35.4, 22.1..24.5, 18.3..20.1 |
| Data-bank bits | 29,024 | 29,024 |
| Data banks (apart) | 177.3..190.6, 82.5..88.1, 62.6..66.6 | 105.3..112.0, 74.0..78.1, 61.4..64.5 |
| IF, MEM (apart) | 0.38..0.95, 0.081..0.202 | 20.4..59.7, 4.4..12.7 |
| Erased bits | 4096 (128 words) | 4096 (128 words) |
| Erasure energy (apart) | 0.00194..0.00502 | 0.00194..0.00502 |

Measured alone with `recant profile` on the frame above, in a program that runs only that step in the setup of a `with` (forward and undo), with the final `HALT` of that program counted: `spike_sort_keep::<4, 32, 8, 3, 2, 4>` with its threshold and template `let`s is 305,116 PISA-T steps (about 26 % of the frame), `seizure_keep` (the copy, the three wavelet levels, the energy and the flag) is 67,542 (about 6 %). `aead_seal::<1, 25>` is about 45 % of the frame. The rest, about 24 %, is the I/O, the record, the nonce, the commits and the burn.

**One core does about 1.7 frames per second at 10 MHz.** At 8 kHz, a window of 32 samples is 4 ms, so one core examines one window in about 148. This is sufficient to count the spikes of a few active units at a low duty cycle, not to sort every spike of a busy channel. The core has five contexts; if each runs its own frame, the limit is about 8.5 frames per second at 10 MHz. That figure is an estimate; the profile measures one context.

### Erased bits

| Step | Procedure | Erased bits |
|---|---|---|
| Read the samples | `read_samples`, `in_exch` | 0 |
| Detect, sort, seizure energy, record, nonce, AEAD seal | the `with` setup of `frame` | 0 |
| Commit 29 words | `frame`, `out_commit` | 0 |
| Undo the setup | `frame` | 0 |
| Burn the samples | `main` | 4096 by the word count (`#[budget(erased_bits <= C * N * 32)]`); 4096 measured |
| Next frame number | `main` | 0 |

`recant cost` gives 0 erased bits for every procedure except `main`. The only burn is in `main`: it erases the 128 samples after the commit, as in `grid_phasor.rc`. The core counts 32 bits for each word that it erases, and a word that holds 0 erases nothing: the frame above has no zero sample, so it erases all 128 words. Everything between the two horizons is uncomputed, not burned.

## `authenticator.rc`: challenge-response edge authenticator (#2183)

A sensor, a tag or a lock must prove to a verifier that it is the device that it claims to be. The device and the verifier share a secret key. The verifier sends a new random challenge, and the device sends back a tag that only a holder of the key can compute. The key never leaves the device. One run of `main` is one authentication:

1. `in_exch` reads the challenge of the verifier, eight words (256 bits), into `challenge` (`read_challenge`).
2. `pack_message` makes the message: the public device identifier `device_id`, the counter `counter` and the challenge.
3. `std/hmac.rc` `hmac_sha256_keep::<11>` computes the HMAC-SHA-256 tag (RFC 2104, FIPS 198-1) of the 44-byte message under the secret key `device_key`, bit-exact with `recant_workloads::hmac::hmac_sha256`. It uses four SHA-256 compressions: the inner key block, the inner data block, the outer key block and the outer data block.
4. `release_tag` releases the eight tag words, each through one `declassify`.
5. `out_commit` sends the counter, then the eight tag words.

Then `main` burns the challenge and adds 1 to `counter`. At the end of a run, the store is the start store with `counter + 1`, so the next run can start.

| Message word | Contents |
|---|---|
| 0, 1 | `device_id`, 64 bits |
| 2 | `counter` |
| 3 to 10 | the challenge |

| Response word | Contents |
|---|---|
| 0 | `counter` |
| 1 to 8 | the HMAC-SHA-256 tag |

All words are big-endian, as SHA-256 reads them: the message is the 44 bytes of words 0 to 10 in order, and the tag is the 32 bytes of words 1 to 8 in order.

**Why HMAC and not X25519.** `std/x25519.rc` exists (#2127), but one scalar multiplication is about 130 million PISA-T steps, far above the 2,000,000 steps of one `recant profile --core` run, so an application built on it cannot have a measured ledger. A symmetric challenge-response authenticator serves the same market and fits the limit: the device proves that it holds a key, and the key never leaves it.

### Key, counter and verifier

The key is `secret` (Law L8): no branch, address, erasure or public word depends on it, and only the tag leaves, each word through one `declassify`. `device_key` is the RFC 2104 key block `K0`, sixteen big-endian words: a key of 0 to 64 bytes, followed by zero bytes. `std/hmac.rc` does not support a key longer than 64 bytes (RFC 2104 hashes such a key first). Use a random key of 32 bytes or more, one for each device.

The verifier keeps the key, the identifier and the last counter that it accepted from each device. It sends a new random challenge for each authentication, computes the HMAC-SHA-256 tag of the identifier, the received counter and its challenge again (`std/hmac.rc` `hmac_sha256_verify` releases only whether the tags are equal), and accepts the response only when all eight tag words are equal and the received counter is more than the last counter that it accepted. A response with one changed tag bit or a changed counter fails the tag. The challenge makes each response new: a recorded response does not answer a new challenge. The counter is a second check: the verifier refuses a response whose counter is not more than the last accepted one, also when a challenge repeats.

`counter` is a 32-bit word, and it wraps from 0xFFFFFFFF to 0 (the program does not stop there). After the wrap, a verifier that requires a larger counter refuses every response. Thus **one key signs at most 2^32 responses**: give the device a new key before `counter` wraps, and at a restart unless `counter` survives it.

### Run it

```sh
KEY="--set device_key[0]=0x00010203 --set device_key[1]=0x04050607 --set device_key[2]=0x08090A0B --set device_key[3]=0x0C0D0E0F --set device_key[4]=0x10111213 --set device_key[5]=0x14151617 --set device_key[6]=0x18191A1B --set device_key[7]=0x1C1D1E1F"
ID="--set device_id[0]=0x00112233 --set device_id[1]=0x44556677 --set counter=1"
LIMITS="--fuel 10000000 --budget 10000000 --steps 10000000"
recant run spec/apps/authenticator.rc --engine both --input 1,2,3,4,5,6,7,8 $KEY $ID --named $LIMITS
recant profile spec/apps/authenticator.rc --core --input 1,2,3,4,5,6,7,8 $KEY $ID $LIMITS
recant profile spec/apps/authenticator.rc --core --params crates/recant-energy/params/stage2_1mhz.params --input 1,2,3,4,5,6,7,8 $KEY $ID $LIMITS
cargo test -p recant-cli --test cli -- --ignored tier2_app_authenticator
```

The key is the 32 bytes 0x00 to 0x1F, the challenge is the words 1 to 8, and the counter is 1. One run is 980,278 PISA-T steps with the final `HALT` (980,277 instructions retired, without it). This is less than the 2,000,000 steps of a `recant profile --core` run, and near the 1,000,000 steps of `recant test`, so the runs are in the Tier 2 test through `recant run --steps`. The test runs seven authentications: the run above; a random key of exactly 64 bytes; the 4-byte key `Jefe`; an empty key with a zero identifier and a zero challenge; the counter at 0xFFFFFFFF (the next counter is 0) and the next run with the same challenge at counter 0, whose tags differ; and a random key, identifier, counter and challenge. Each response must be equal, word by word, to the counter and `recant_workloads::hmac::hmac_sha256` of the message. Only the random run also runs with `--opt`. Then a verifier that calls `hmac_sha256_verify` checks the responses of the first run and of the run at 0xFFFFFFFF on both engines: each gives `ok = 1`, and `ok = 0` with one tag bit changed or with the counter changed by 1. The Tier 1 tests check format, lint, docs, the `#[budget]` limits, the erased bits and I/O crossings of each procedure, the stop on a nonzero challenge word before a run (SAssert), and the stop on an input of fewer than eight words (SIn).

### Ledger of one run

`recant profile --core`, on the run above. Energy is per run, in µJ (low..high), at the three η of each set.

| | 10 MHz (`stage2-10MHz`, CALIBRATED) | 1 MHz (`stage2-1MHz`, UNCALIBRATED) |
|---|---|---|
| Cycles | 4,901,391 | 4,901,391 |
| Instructions retired | 980,277 | 980,277 |
| Time per run | 0.49 s | 4.90 s |
| Runs per second, one context | 2.04 | 0.204 |
| η | 0.9455, 0.977, 0.9836 | 0.9624, 0.9768, 0.9826 |
| Core, all contexts held | 35.8..38.9, 16.6..18.0, 12.6..13.6 | 21.2..22.8, 14.9..15.9, 12.4..13.1 |
| Core, idle contexts stopped | 13.1..14.6, 6.1..6.7, 4.6..5.1 | 7.8..8.5, 5.5..6.0, 4.6..4.9 |
| Restated core, all held | 44.3..50.7, 20.5..23.4, 15.5..17.7 | 26.2..29.3, 18.3..20.3, 15.2..16.7 |
| Data-bank bits | 11,328 | 11,328 |
| Data banks (apart) | 57.4..61.7, 26.7..28.5, 20.3..21.6 | 34.1..36.3, 24.0..25.3, 19.9..20.9 |
| IF, MEM (apart) | 0.32..0.79, 0.017..0.041 | 16.9..49.6, 0.9..2.6 |
| Erased bits | 256 (8 words) | 256 (8 words) |
| Erasure energy (apart) | 0.00012..0.00031 | 0.00012..0.00031 |

One SHA-256 compression, `std/sha2.rc` `sha256_compress_ct`, is about 114,500 PISA-T steps, about 12 % of the run: the difference between a program that calls it twice and a program that calls it once. The run makes eight passes of it, four forward in the setup and four in the undo, so the compressions are about 93 % of the run. The rest, about 7 %, is the I/O, the message, the key blocks, the padding, the release of the tag and the burn.

**One core does about two authentications per second at 10 MHz.** This is sufficient for a lock, a meter or a sensor that authenticates at each connection or every few seconds. The core has five contexts; if each runs its own authentication, the limit is about ten per second at 10 MHz. That figure is an estimate; the profile measures one context. The two chaining values after the inner and the outer key block depend only on the key, so a device can keep them and make two compressions per run, not four. This app does not, so the key is the only secret that it stores.

### Erased bits

| Step | Procedure | Erased bits |
|---|---|---|
| Read the challenge | `read_challenge`, `in_exch` | 0 |
| Message, HMAC-SHA-256, release of the tag | the `with` setup of `authenticate` | 0 |
| Commit nine words | `authenticate`, `out_commit` | 0 |
| Undo the setup | `authenticate` | 0 |
| Burn the challenge | `main` | 256 by the word count (`#[budget(erased_bits <= CH * 32)]`); 256 measured |
| Next counter | `main` | 0 |

`recant cost` gives 0 erased bits for every procedure except `main`. The only burn is in `main`: it erases the eight challenge words after the commit. The challenge comes in through the input horizon, and nothing that the program keeps can compute it again. The next run needs zero challenge words: if a challenge word is not zero, the run stops with SAssert at `delocal c = 0`, where it reads that word. The core counts 32 bits for each word that it erases, and a word that holds 0 erases nothing: the challenge above has no zero word, so it erases all 8 words. Everything between the two horizons is uncomputed, not burned.

## `auv_nav_tick.rc`: AUV navigation and control tick (#2187)

An autonomous underwater vehicle (or a drone) must know where it is and drive its thrusters to a setpoint. A beacon at a known position gives the range and the bearing to the vehicle. An extended Kalman filter (EKF) merges each fix with a constant-velocity model, and a cascaded PID controller for each axis changes the position error into a thrust command. One run of `main` is one control tick, bit-exact with `recant_workloads::auv_tick::AuvTick::tick`:

1. `in_exch` reads four words: the range and the bearing into `fix`, and the position setpoint into `goal` (`read_tick`).
2. `std/ekf_q16.rc` `ekf_q16_predict_work` predicts the filter state `nav_x` and the covariance `nav_p` with the transition `model_f` and the process noise `model_q` into `pred_x`, `pred_p` and the status `pred_st`. Then `ekf_q16_update_work` merges the fix with the measurement noise `model_r` and the beacon position `beacon`. The two calls keep their forward work in `pred_work`, `upd_work` and `upd_post` and do not uncompute it (see below). An error leaves the state unchanged, and the tick goes on.
3. For each axis (`axis::<0>`, `axis::<1>`), the position loop (`pos_cfg`) changes the setpoint and the position into a velocity setpoint, and the velocity loop (`vel_cfg`) changes that setpoint and the velocity into the thrust command. Each loop is one `std/pid_q15.rc` `pid_q15_step`, bit-exact with `recant_workloads::pid::PidQ15::step`.
4. `out_commit` sends five words: the two thrust commands and three status words.

Then `main` burns the forward work of the filter (`pred_work`, `upd_work`, `upd_post`), the previous filter state and predicted state (`nav_x`, `pred_x`) while swapping in `next_x`, the previous and predicted covariance (`nav_p`, `pred_p`) while swapping in `next_p`, the previous controller states (`ctl`) while swapping in `next_ctl`, the consumed input (`fix`, `goal`), the update status and kind (`upd`), and the prediction status (`pred_st`). At the end of a run, the store has the zero buffers and the zero work records again, so the next tick can start.

**Forward work and burns (#2190).** `ekf_q16_predict` and `ekf_q16_update` erase nothing, because each puts its forward work in the setup of a `with`: the arithmetic runs forward and then backward. The tick uses the forward-work forms `ekf_q16_predict_work` and `ekf_q16_update_work`. They do the same arithmetic one time (the same procedures `prd_fwd` and `upd_fwd`) and keep the forward work in records that the caller gives: `pred_work` (467 words), `upd_work` (968 words) and `upd_post` (608 words; a record has at most 1024 leaf fields). `tick` still erases nothing. After the commit, `main` burns these records and the prediction outputs: a `burn` of a record place burns each word of the record (#2192), so `main` burns each work record with one statement. On Recant-Core a burned word costs about the energy of one to a few steps, and the uncompute runs cost about 1,060,000 steps. Thus one tick is 771,724 PISA-T steps, 58 % fewer than the 1,841,678 steps with the zero-erasure forms. The burns add 4,276 PISA-T steps and 0.014..0.036 µJ.

| Input word | Contents |
|---|---|
| 0 | range to the beacon, Q16.16 m |
| 1 | bearing to the beacon, Q16.16 rad |
| 2, 3 | position setpoint `(x, y)`, Q16.16 m |

| Output word | Contents |
|---|---|
| 0, 1 | thrust commands of x and y, Q15, sign-extended |
| 2 | prediction status: 0, or 1 on overflow |
| 3 | update status: 0, 1 on overflow, 3 when `S` is not positive definite |
| 4 | update kind: 0 none, 1 the range alone, 2 the range and the bearing |

### Filter, controllers and conversion

The filter state is `[p_x, p_y, v_x, v_y]` in Q16.16, the covariance and the noise matrices are Q32.32. The controllers use Q15 signals and Q16.16 gains (`pid::PidQ15Cfg`): the derivative is on the measurement, the first step of a loop has no derivative, the integrator stays in `[min(out_min, 0), max(out_max, 0)]` (in Q15, shifted by 16), and the output rounds half up and saturates to `[out_min, out_max]`. `ctl` keeps the four loop states in the order position x, position y, velocity x, velocity y; all zero is a new loop.

`q15_of` changes a Q16.16 value into a Q15 signal: `floor((v + 2^(S - 1)) / 2^S)`, **saturated, not wrapped**, to `-32768..=32767`. A position uses `S = 8` (`POS_SHIFT`, full scale 128 m, 1/256 m a step), a velocity `S = 4` (`VEL_SHIFT`, full scale 8 m/s, 1/4096 m/s a step). A vehicle farther than 128 m from the origin, or faster than 8 m/s, sees a saturated signal, not a wrapped one: the command goes on in the correct direction. The velocity setpoint from the position loop is in the units of the velocity signal.

`std/pid_q15.rc` stops (SAssert) when a signal or a limit is outside the Q15 range, when `out_min > out_max`, when the loop state is not a valid first or later state, or when the integrator is outside `-2^31..2^31` (every integrator that a step makes is inside). It requires, and does not check, zero outputs; a tick always gives it zero outputs.

### Run it

```sh
NAV="--set nav_x[0]=1179648 --set nav_x[1]=786432 --set nav_p[0]=17179869184 --set nav_p[5]=17179869184 --set nav_p[10]=4294967296 --set nav_p[15]=4294967296"
MODEL="--set model_f[0]=65536 --set model_f[2]=65536 --set model_f[5]=65536 --set model_f[7]=65536 --set model_f[10]=65536 --set model_f[15]=65536 --set model_q[0]=42949672 --set model_q[5]=42949672 --set model_q[10]=42949672 --set model_q[15]=42949672 --set model_r[0]=1073741824 --set model_r[3]=429496"
GAINS="--set pos_cfg.kp=32768 --set pos_cfg.ki=655 --set pos_cfg.kd=6554 --set pos_cfg.out_min=-16384 --set pos_cfg.out_max=16384 --set vel_cfg.kp=524288 --set vel_cfg.ki=3277 --set vel_cfg.kd=3277 --set vel_cfg.out_min=-32768 --set vel_cfg.out_max=32767"
LIMITS="--fuel 100000000 --budget 100000000 --steps 2000000"
recant run spec/apps/auv_nav_tick.rc --engine both --input 1465430,30386,1310720,655360 $NAV $MODEL $GAINS --named $LIMITS
recant profile spec/apps/auv_nav_tick.rc --core --input 1465430,30386,1310720,655360 $NAV $MODEL $GAINS $LIMITS
recant profile spec/apps/auv_nav_tick.rc --core --params crates/recant-energy/params/stage2_1mhz.params --input 1465430,30386,1310720,655360 $NAV $MODEL $GAINS $LIMITS
cargo test -p recant-cli --test cli -- --ignored tier2_app_auv_nav_tick
```

The vehicle is at (18, 12) m at rest with `P = diag(4, 4, 1, 1)`. The model has a 1 s step, `Q = diag(0.01)`, `R = diag(0.25, 0.0001)`, and the beacon at the origin. The fix is the range and bearing of (20, 10) m from `recant_workloads::cordic::vector`, and the setpoint is (20, 10) m. The tick sends the thrust commands -13,496 and 11,824 (0xFFFFCB48 and 0x00002E30) with the status words 0, 0 and 2. One tick is 771,724 PISA-T steps with the final `HALT` (771,723 instructions retired, without it). The store is 2,696 words (2,491 variables and 205 words of local memory), well below the 32,767 words of PISA-T. Each `recant` call on the app analyses all of `std/ekf_q16.rc` and takes more than 10 s, so the runs are in the Tier 2 test through `recant run --steps`.

The first Tier 2 test runs seven ticks on both engines. Three ticks are chained from the start above: each starts from the store that the previous Recant run left, and the third has the setpoint (200, -200) m, so both thrust commands saturate (32,767 and -32,768). Four more ticks reach each status: a prediction overflow (status 1, 0, 0) at 9 and -9 m/s, so both velocity signals saturate, an update with the range alone (0, 0, 1), an update whose `S` is not positive definite (0, 3, 0), and an update overflow (0, 1, 0). Each output and each next state must be equal to `AuvTick::tick`, and after each tick every scratch word and every word of the work records must be zero. A second Tier 2 test runs the first tick with `--opt`. Two more Tier 2 tests check lint, docs, the `#[budget]` limits, the erased bits and I/O crossings of each procedure, the stop on a nonzero `fix` or `goal` word before a tick (SAssert), and the stop on an input of fewer than four words (SIn). Each `recant` call on the app analyses all of `std/ekf_q16.rc` and takes more than 10 s, so the Tier 1 test checks only the format, the `BURN` constant, and that the source states each `#[budget]` limit one time.

### Ledger of one tick

`recant profile --core`, on the tick above. Energy is per tick, in µJ (low..high), at the three η of each set.

| | 10 MHz (`stage2-10MHz`, CALIBRATED) | 1 MHz (`stage2-1MHz`, UNCALIBRATED) |
|---|---|---|
| Cycles | 3,858,621 | 3,858,621 |
| Instructions retired | 771,723 | 771,723 |
| Time per tick | 0.39 s | 3.86 s |
| Ticks per second, one context | 2.59 | 0.259 |
| η | 0.9455, 0.977, 0.9836 | 0.9624, 0.9768, 0.9826 |
| Core, all contexts held | 28.2..30.6, 13.1..14.2, 9.9..10.7 | 16.7..17.9, 11.7..12.5, 9.7..10.3 |
| Core, idle contexts stopped | 10.3..11.5, 4.8..5.3, 3.6..4.0 | 6.2..6.7, 4.3..4.7, 3.6..3.9 |
| Restated core, all held | 34.9..40.0, 16.1..18.5, 12.2..13.9 | 20.7..23.1, 14.4..16.0, 11.9..13.1 |
| Data-bank bits | 88,320 | 88,320 |
| Data banks (apart) | 352.4..378.9, 164.0..175.1, 124.5..132.5 | 209.3..222.5, 147.2..155.3, 122.1..128.2 |
| IF, MEM (apart) | 0.25..0.62, 0.041..0.101 | 13.3..39.0, 2.2..6.4 |
| Erased bits | 29,312 (916 words) | 29,312 (916 words) |
| Erasure energy (apart) | 0.014..0.036 | 0.014..0.036 |

Before the forward-work forms, the tick was 9,208,391 cycles: 0.92 s at 10 MHz, 67.2..73.1 µJ for the core with all contexts held at η 0.9455, and 352 erased bits. Now the core energy of a tick is about 58 % less, and the erasure energy rises from 0.0002..0.0004 µJ to 0.014..0.036 µJ.

**One core does about 2.6 ticks per second at 10 MHz.** This is sufficient for the 1 s model step above: a slow survey vehicle can use it, a fast drone cannot. At 1 MHz a tick takes about 3.9 s. The core has five contexts; if each runs its own vehicle, the limit is about 13 ticks per second at 10 MHz. That figure is an estimate; the profile measures one context.

### Erased bits

| Step | Procedure | Erased bits |
|---|---|---|
| Read the fix and the setpoint | `read_tick`, `in_exch` | 0 |
| Predict, keep the forward work | `tick`, `ekf_q16_predict_work` | 0 |
| Update, keep the forward work | `tick`, `ekf_q16_update_work` | 0 |
| Two cascades, two commands | `axis`, `out_commit` | 0 |
| Commit three status words | `tick`, `out_commit` | 0 |
| Burn the previous states, the input and the status | `main` | 1,856 by the word count |
| Burn the prediction outputs | `main` | 1,184 by the word count |
| Burn the forward work | `main` | 65,376 by the word count |
| All burns | `main` | 68,416 by the word count (`#[budget(erased_bits <= BURN)]`); 29,312 measured |
| Swap the next states into place | `main` | 0 |

`recant cost` gives 0 erased bits for every procedure except `main`. A `burn` of a record place burns each word of the record in declaration order (#2192), so `main` burns `pred_work`, `upd_work` and `upd_post` directly after `tick`. All burns come after the commit: the forward work (2,043 words: `pred_work` 467, `upd_work` 968, `upd_post` 608), then the previous filter state (4 words) and predicted state (4 words) while swapping in `next_x`, the previous covariance (16 values of 64 bits) and predicted covariance (16 values of 64 bits) while swapping in `next_p`, the four previous controller states (4 values of 128 bits) while swapping in `next_ctl`, the input (4 words), the update status and kind (2 words) and the prediction status (1 word), 2,138 words of 32 bits in all. A new state cannot compute the previous state again, so the previous state must go. The forward work can be uncomputed, but its burn costs less than its uncompute run. The core counts 32 bits for each word that it erases, and a word that holds 0 erases nothing: in the tick above, 916 words are not zero (29,312 bits), most of them in the forward work. A later tick erases more, up to the 68,416 bits of `BURN`: its controller states are not zero, and more words of the filter state, the covariance and the forward work are not zero. The next tick needs zero `fix`, `goal`, `pred_x`, `pred_p`, `pred_st`, `pred_work`, `upd_work`, `upd_post`, `next_x`, `next_p`, `next_ctl` and `upd`: if a `fix` or `goal` word is not zero, the tick stops with SAssert at `delocal w = 0` in `read_tick`, where it reads that word. Everything between the two horizons erases nothing.

## `vibration_monitor.rc`: structural vibration monitor, App 3 (#48, #2201)

App 3 (`infra_vibration_anomaly`) was a Rust engine report only (`crates/recant-engine/src/apps_vib.rs`). This is the same inference in Recant: a Q15 FIR front end on a window of vibration samples, and the fixed INT8 anomaly classifier `recant_workloads::qcnn::Cnn::fixed()` on a 16 x 16 x 1 input. As in the report, the FIR does not feed the classifier. One run of `main` is one inference:

1. `read_input` reads `NS = 64` Q15 samples, then the `PIX = 256` int8 pixels of the input in NHWC order, through `in_exch`. A sample outside `-32768..=32767`, a pixel outside `-128..=127` or a nonzero target word stops the inference with SAssert.
2. `front` filters the samples with `std/fir_q15.rc` `fir_q15::<64, 16>` and the 16 taps of the report (Baseline A's symmetric low-pass) into `filtered`, bit-exact with `recant_workloads::fir::filter`.
3. The classifier runs its layers in order, each one its own procedure, and keeps each output in the store, as `Cnn::trace` does:

| Layer | Procedure | Output | Zero point | Work |
|---|---|---|---|---|
| conv1 | `conv1` | 16 x 16 x 4 (`conv1_out`) | -20 | 4 filters of 3 x 3 x 1, stride 1, padding 1 on each side, ReLU; 32 blocks of `R1 = 8` positions |
| pool1 | `pool1` | 8 x 8 x 4 (`pool1_out`) | -20 | 2 x 2 max pooling |
| conv2 | `conv2` | 4 x 4 x 8 (`conv2_out`) | -15 | 8 filters of 3 x 3 x 4, stride 2, padding 1 at the bottom and the right, ReLU; 8 blocks of `R2 = 2` positions |
| pool2 | `pool2` | 2 x 2 x 8 (`pool2_out`) | -15 | 2 x 2 max pooling |
| fc | `fc` | 4 logits (`logits`) | 3 | the 32 words of `pool2_out` in NHWC order are the one row of A; 4 x 32 weights, one multiplier for all, no activation |

4. `send` commits the 4 logits, each a sign-extended int8 word, through `out_commit`.

A convolution is `std/qconv.rc` im2col with the input zero point as the pad value, then `std/qgemm.rc` `qgemm` with per-channel requantization. ReLU is the clamp from the output zero point to 127. Each convolution pads its input once (`conv1_pad`, `conv2_pad`, in the setup of a `with`), then runs blocks of positions of one output row (`conv1_block`, `conv2_block`): `qconv_im2col_rows` copies the rows of the block, and `qgemm` adds the block's outputs to a zero local array that holds the block's output words of the layer, swapped in before and swapped back after. A block is less than 2 million PISA-T steps. The weights and biases are `const` tables from the integer formulas of `qcnn` (`w_L[i] = ((37 i + 11 L) mod 251) - 125`, `b_L[o] = (((97 o + 13 L) mod 201) - 100) 20`). The multipliers and shifts are the values that `quant::Requant::per_channel` gives from the float scales of `qcnn`, as constants, because Recant has no floating point.

| Input word | Contents |
|---|---|
| 0 to 63 | samples, Q15, sign-extended |
| 64 to 319 | pixels, int8, sign-extended, NHWC (row-major) |

| Output word | Contents |
|---|---|
| 0 to 3 | logits, int8, sign-extended |

Every procedure erases nothing, and `main` does not uncompute the inference: that would run it again. After a run, the store holds the input, the filtered window and each layer's output. The next inference needs these words zero: a nonzero input word stops `read_input` with SAssert.

### Run it

One inference is about 42 million PISA-T steps, so the tests do not run it whole. Each test runs one layer, one block of a convolution, the FIR or one I/O procedure, in a program that is the app's source with `main` replaced by that one call, with `--steps 2000000`. The input of each layer is the output of the layer before it in `Cnn::trace` (the first one's is `qcnn::input()`), and its output must equal the trace's, word for word, on R-MIR and PISA-T, forward and back. The blocks of a convolution are those of its layer procedure, and together they cover each output position once. `main` calls the layers in order on the globals that the tests check. Thus the inference equals `Cnn::fixed().forward`.

```sh
cargo test -p recant-cli --test cli -- app_vibration_monitor stdlib_qconv
cargo test -p recant-cli --test cli -- --ignored tier2_app_vibration_monitor
```

Each `recant` call that compiles the app takes about a second or more, so the Tier 1 test checks the seams and the geometry of the calls in Rust and the format. The first Tier 2 test runs the 32 conv1 blocks, the 8 conv2 blocks, pool1, pool2 and fc, and fc again with `--opt` (about 30 s; a convolution block with `--opt` takes minutes, so it does not run). The second runs the FIR on the report's signal, `read_input` and `send`, and the stops of `read_input`. The third checks the weights, biases, multipliers, shifts, zero points and taps against `Cnn::fixed()` and the report, then docs, lint and the erased bits.

### Ledger of one inference

The ledger is the sum of 48 `recant profile --core` runs, each of 2 million PISA-T steps or less, on the data of the trace (10 MHz set, `stage2-10MHz`, CALIBRATED). Each part runs in a program that is the app's source with `main` changed to `if whole { <the app's main> } else { <the part> }`, with `whole` false. Thus the compiler lays out the variables and gives the registers for the whole app, as for one inference. This matters: the PISA-T steps of a procedure change with the program around it. Conv1 block `(4, 8)` takes 808,658 instructions in a program that runs only that block, and 934,855 in the app's program; the FIR takes 749,741 and 940,069. Each block is the run of the padding and the block less the run of the padding alone (the padding runs once in a layer). Every block was measured: the conv1 blocks take 934,815 to 934,909 instructions (a spread of 94), the conv2 blocks 1,072,409 to 1,072,477 (a spread of 68). So the ledger is an estimate of about ±1 %: a part's steps change with the code around its call. A conv2 block with its padding takes 1,512,189 instructions when `conv2` runs it in its loop, and 1,522,598 on the ledger's path, 0.7 % more. The loops of `conv1` and `conv2` around their blocks are not in a part.

| Part | Runs | Instructions retired | Cycles |
|---|---|---|---|
| `read_input` (320 `in_exch`) | 1 | 69,590 | 347,956 |
| FIR, `fir_q15::<64, 16>` | 1 | 940,069 | 4,700,351 |
| conv1 padding and its undo | 1 | 489,425 | 2,447,131 |
| conv1 blocks | 32 | 29,915,438 | 149,577,190 |
| pool1 | 1 | 867,094 | 4,335,476 |
| conv2 padding and its undo | 1 | 492,409 | 2,462,051 |
| conv2 blocks | 8 | 8,579,520 | 42,897,600 |
| pool2 | 1 | 127,045 | 635,231 |
| fc, `qgemm_per_tensor::<1, 32, 4>` | 1 | 312,798 | 1,563,996 |
| `send` (4 `out_commit`) | 1 | 1,614 | 8,076 |
| **One inference** | 48 | **41,795,002** | **208,975,058** |

| | 10 MHz | 1 MHz |
|---|---|---|
| PISA-T steps (with the final `HALT`) | 41,795,003 | 41,795,003 |
| Cycles | 208,975,058 | 208,975,058 |
| Time per inference | 20.9 s | 209 s |
| Inferences per second, one context | 0.048 | 0.0048 |
| η (`stage2-10MHz`) | 0.9455, 0.977, 0.9836 | not measured |
| Core, all contexts held (µJ) | 1525.6..1659.6, 708.9..767.0, 537.7..579.9 | not measured |
| Core, idle contexts stopped (µJ) | 559.2..620.4, 259.7..287.0, 196.9..217.2 | not measured |
| Erased bits | 0 | 0 |

The conv1 blocks are 72 % of the inference. The #2201 measurement estimated about 28 to 30 million steps from the kernel tiles alone; the measured sum is about 41.8 million (±1 %). A conv1 block of 8 positions costs 934,855 instructions, against 682,474 for two `qgemm::<4, 9, 4>` tiles in their own program: the block adds the im2col copy of its rows, the swaps of its outputs, the copies of the constant tables, and the larger program. The two poolings are about 1.0 million (estimated 0.39 million), and the larger program adds to the FIR and the padding.

**One core does one inference in about 21 s at 10 MHz (about 3 per minute), and in about 3.5 minutes at 1 MHz.** This is not sufficient for the report's rate of one classification per second (`apps_vib::INFERENCE_HZ`, [I]): it is about 21 times too slow at 10 MHz. It is sufficient for a slow structural monitor that classifies once a minute or less often. The core has five contexts; if each runs its own inference, the limit is about 0.24 inferences per second at 10 MHz. That figure is an estimate; the profile measures one context.

### Erased bits

| Step | Procedure | Erased bits |
|---|---|---|
| Read the samples and the input | `read_input`, `in_exch` | 0 |
| FIR | `front` | 0 |
| Pad, blocks, undo the padding | `conv1`, `conv2` | 0 |
| Pooling | `pool1`, `pool2` | 0 |
| fc | `fc` | 0 |
| Commit the logits | `send`, `out_commit` | 0 |
| One inference | `main` | 0 |

`recant cost` gives 0 erased bits for every procedure, `main` included, and every part of the ledger erases 0 words. The inference keeps every layer's output and the input in the store. To start the next inference, the device must clear these 1,828 words (64 + 256 input words, 64 filtered words, 1,024 + 256 + 128 + 32 layer words, 4 logits); a burn of them is at most 58,496 bits by the word count, and it is not in the ledger above.
