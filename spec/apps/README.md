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

Set the key and the nonce with `--set device_key[0]=...` and `--set link_nonce[0]=...`. One frame is 1,164,533 PISA-T instructions. This is more than the 1,000,000 steps of `recant test`, so the frames run in the Tier 2 test with `--steps`. The test runs eight frames: the four `harmonic::TEST_WAVEFORMS`, three waveforms that trip only bit 3, only bit 7 and only the THD bit, and one random full-range frame. Each packet must be equal to `recant_workloads::aead::seal` of the reference record. `--opt` does not change this program (its R-MIR and PISA-T are byte-identical), so only the random frame also runs with `--opt`. Then a receiver that calls `aead_open` opens the packets of the first and the random frame on both engines: each gives `ok = 1` and the record, and gives `ok = 0` and a zero record when one ciphertext bit or one tag bit is changed. The Tier 1 tests check format, lint, docs, the `#[budget]` limits, the erased bits of each procedure, and the Q15 range.

### Ledger of one frame

`recant profile --core`, on the frame above (a cosine at 0.8 of full scale). Energy is per frame, in µJ (low..high), at the three η of each set.

| | 10 MHz (`stage2-10MHz`, CALIBRATED) | 1 MHz (`stage2-1MHz`, UNCALIBRATED) |
|---|---|---|
| Cycles | 5,822,671 | 5,822,671 |
| Instructions retired | 1,164,533 | 1,164,533 |
| Time per frame | 0.58 s | 5.82 s |
| Frames per second, one context | 1.72 | 0.172 |
| η | 0.9455, 0.977, 0.9836 | 0.9624, 0.9768, 0.9826 |
| Core, all contexts held | 42.5..46.2, 19.8..21.4, 15.0..16.2 | 25.2..27.1, 17.7..18.9, 14.7..15.6 |
| Core, idle contexts stopped | 15.6..17.3, 7.2..8.0, 5.5..6.1 | 9.3..10.1, 6.6..7.1, 5.4..5.8 |
| Restated core, all held | 52.7..60.3, 24.3..27.8, 18.4..21.0 | 31.2..34.8, 21.8..24.1, 18.0..19.8 |
| Data-bank bits | 44,288 | 44,288 |
| Data banks (apart) | 266.7..286.7, 124.1..132.5, 94.2..100.2 | 158.4..168.4, 111.4..117.5, 92.4..97.0 |
| IF, MEM (apart) | 0.38..0.93, 0.08..0.19 | 20.1..58.9, 4.0..11.8 |
| Erased bits | 1984 (62 words) | 1984 (62 words) |
| Erasure energy (apart) | 0.00094..0.00243 | 0.00094..0.00243 |

The AEAD seal, forward and undo, is 425,238 of the frame's PISA-T instructions (37 %): the frame minus the same frame without the seal. The CRC-32 and the ChaCha20 of format 1 were 425,019, and the whole frame is 0.24 % longer than in format 1 (1,161,785 instructions). The seal's state, MAC data and Poly1305 history add 9,728 data-bank bits (34,560 before), and the data banks are the largest energy term.

**One core cannot keep up with a 50 Hz grid.** It does 1.72 frames per second at 10 MHz and 0.172 at 1 MHz, but the grid gives 50 cycles per second (60 at 60 Hz). Thus at 10 MHz one core examines one grid cycle in 29 (one in 35 at 60 Hz). The core has five contexts. One frame uses one context, and each context retires one instruction in five cycles. If each of the five contexts runs its own frame, the limit is about 8.6 frames per second at 10 MHz. That figure is an estimate; the profile measures one context.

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
