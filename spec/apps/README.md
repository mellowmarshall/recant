# Reference applications in Recant

The Track 5 reference applications (#5 §5), written in Recant source. Each one has a test in `crates/recant-cli/tests/cli/` that compares it bit for bit with a Rust reference built from `recant_workloads`, on R-MIR and PISA-T, with and without `--opt`.

## `grid_phasor.rc`: grid power-quality monitor (#45, #2046)

One run of `main` is one frame, one grid cycle:

1. `in_exch` reads `N = 64` Q15 samples. Each word must be a sign-extended Q15 value (`0..=0x7FFF` or `0xFFFF8000..=0xFFFFFFFF`); another word stops the frame with SAssert. The sampling is locked to the grid (3200 samples per second at 50 Hz, 3840 at 60 Hz), so the fundamental is bin 1 and harmonic `h` is bin `h`.
2. `std/fft.rc` `fft_q15::<64>` transforms them.
3. `harmonic_mag2` gives the squared magnitudes `P1`, `P3`, `P5` and `P7`.
4. `harmonic_flags` compares them with the IEEE 519-2014 limits for a bus at or below 1 kV (`recant_workloads::harmonic::IEEE519[0]`): bit 0 is set when THD over the 3rd, 5th and 7th harmonics is more than 8 %, and bit `h` is set when harmonic `h` is more than 5 %.
5. `pack_record` writes the sixteen-word telemetry record (below).
6. `record_crc` puts the IEEE CRC-32 of bytes 0 to 59 in word 15 (`std/hash.rc` `crc32_byte`).
7. `chacha20_xor_ct` encrypts the record with ChaCha20 (RFC 8439). The block counter is `frame_seq`.
8. `out_commit` sends the sixteen ciphertext words.

Then `main` burns the samples and adds 1 to `frame_seq`. At the end of a frame, the store is the start store with `frame_seq + 1`, so the next frame can start.

| Record word | Contents |
|---|---|
| 0 | tag `0x00010040`: format 1, `N = 64` |
| 1 | `frame_seq` |
| 2 to 9 | real and imaginary parts of bins 1, 3, 5 and 7, as two's complement words |
| 10 to 13 | `P1`, `P3`, `P5`, `P7` |
| 14 | flags, in the layout of `recant_workloads::harmonic::Detection::flags` |
| 15 | CRC-32 of words 0 to 14, little-endian bytes |

The key is `secret`. Law L8 then makes sure that no branch, address, erasure or public word depends on it. Only the ciphertext is released, with `declassify`, at the commit. `std/hash.rc` `chacha20_block` declares its key public and refuses a secret one (R-SEC-004). Thus the app builds the block from the secret quarter round of `std/crypto.rc`. ChaCha20 has no table and no branch, so the secret path costs the same as a public path. Use each key and nonce for fewer than 2^32 frames: the counter must not repeat.

### Run it

```sh
FRAME=$(python3 -c "import math; print(','.join(str(round(26214 * math.cos(2 * math.pi * n / 64)) & 0xFFFFFFFF) for n in range(64)))")
LIMITS="--fuel 10000000 --budget 10000000 --steps 10000000"
recant run spec/apps/grid_phasor.rc --engine both --input "$FRAME" --set frame_seq=1 --named $LIMITS
recant profile spec/apps/grid_phasor.rc --core --input "$FRAME" --set frame_seq=1 $LIMITS
recant profile spec/apps/grid_phasor.rc --core --params crates/recant-energy/params/stage2_1mhz.params --input "$FRAME" --set frame_seq=1 $LIMITS
cargo test -p recant-cli --test cli -- --ignored tier2_app_grid_phasor
```

Set the key and the nonce with `--set device_key[0]=...` and `--set link_nonce[0]=...`. One frame is 3,300,514 PISA-T instructions. This is more than the 1,000,000 steps of `recant test`, so the frames run in the Tier 2 test with `--steps`. The test runs eight frames: the four `harmonic::TEST_WAVEFORMS`, three waveforms that trip only bit 3, only bit 7 and only the THD bit, and one random full-range frame. `--opt` does not change this program (its R-MIR and PISA-T are byte-identical), so only the random frame also runs with `--opt`. The Tier 1 tests check format, lint, docs, the `#[budget]` limits, the erased bits of each procedure, and the Q15 range.

### Ledger of one frame

`recant profile --core`, on the frame above (a cosine at 0.8 of full scale). Energy is per frame, in µJ (low..high), at the three η of each set.

| | 10 MHz (`stage2-10MHz`, CALIBRATED) | 1 MHz (`stage2-1MHz`, UNCALIBRATED) |
|---|---|---|
| Cycles | 16,502,576 | 16,502,576 |
| Instructions retired | 3,300,514 | 3,300,514 |
| Time per frame | 1.65 s | 16.5 s |
| Frames per second, one context | 0.61 | 0.061 |
| η | 0.9455, 0.977, 0.9836 | 0.9624, 0.9768, 0.9826 |
| Core, all contexts held | 120.5..131.1, 56.0..60.6, 42.5..45.8 | 71.5..76.7, 50.2..53.5, 41.7..44.1 |
| Core, idle contexts stopped | 44.2..49.0, 20.5..22.7, 15.5..17.2 | 26.4..28.8, 18.6..20.1, 15.4..16.6 |
| Restated core, all held | 149.2..170.9, 68.9..78.9, 52.1..59.6 | 88.3..98.8, 61.7..68.3, 51.0..56.1 |
| Data banks (apart) | 831.7..894.3, 386.9..413.4, 293.8..312.6 | 494.0..525.2, 347.3..366.5, 288.2..302.6 |
| IF, MEM (apart) | 1.07..2.64, 0.14..0.35 | 57.0..166.9, 7.5..22.0 |
| Erased bits | 1984 (62 words) | 1984 (62 words) |
| Erasure energy (apart) | 0.00094..0.00243 | 0.00094..0.00243 |

**One core cannot keep up with a 50 Hz grid.** It does 0.61 frames per second at 10 MHz and 0.061 at 1 MHz, but the grid gives 50 cycles per second (60 at 60 Hz). Thus at 10 MHz one core examines one grid cycle in 83 (one in 99 at 60 Hz). The core has five contexts. One frame uses one context, and each context retires one instruction in five cycles. If each of the five contexts runs its own frame, the limit is about 3.0 frames per second at 10 MHz. That figure is an estimate; the profile measures one context.

### Erased bits

| Step | Procedure | Erased bits |
|---|---|---|
| Read the samples | `frame`, `in_exch` | 0 |
| FFT, powers, flags, record, CRC, ChaCha20 | the `with` setup of `frame` | 0 |
| Commit sixteen words | `frame`, `out_commit` | 0 |
| Undo the setup | `frame` | 0 |
| Burn the samples | `main` | 2048 by the word count (`#[budget(erased_bits <= N * 32)]`); 1984 measured |
| Next frame number | `main` | 0 |

`recant cost` gives 0 erased bits for every procedure except `main`. The only burn is in `main`: it erases the 64 samples after the commit. The samples come in through the input horizon, and nothing that the program keeps can compute them again. The next frame needs zero sample words: if a sample word is not zero, the frame stops with SAssert at `delocal s = 0`, where it reads that sample. The other choice is to send the samples out with `out_commit`, which puts 64 more words on the link per frame. The core counts 32 bits for each word that it erases. A word that holds 0 erases nothing: the clean cosine has two zero samples, so it erases 62 words. The backend also burns one zero temporary for each `burn`, so 128 `BURN` instructions retire.

### Uncompute or burn

Everything between the two horizons is uncomputed, not burned. This doubles the work of the setup. One `fft_q15::<64>` is about 1.34 million instructions, so the undo of the FFT is about 40 % of the frame's cycles.

With these prices, the energy is almost all held state, paid for each cycle: the contexts, and the 48,736 data-bank bits of the samples, the FFT scratch, the record and the key stream. If the frame burned the 128 spectrum words instead of the undo of the FFT, it would erase 4096 more bits (about 2 to 5 nJ at the price above). It would also have about 40 % fewer cycles, and thus less held-state energy. With these prices, the burn costs less than the uncompute.

This app keeps the uncompute. This is exactly the recant-or-burn choice that the pebbler of #2008 (`--opt-pebble`, not yet on main) is built to price, for each value.
