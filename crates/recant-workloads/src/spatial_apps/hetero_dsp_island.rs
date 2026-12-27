use super::run::{Error, Link, Run, Stage, execute};
use crate::fft::{self, Cq15};
use crate::quant::{Activation, Requant, requantize};
use crate::spatial_pipelines::{Schedule, SpatialPipelineError as Fault};
use crate::{crc32, fir, wavelet};
use alloc::vec::Vec;

#[doc = "Q15 to signed INT8 with one output unit per 256 coefficient units."]
pub const SCALE: Requant = Requant {
    multiplier: 1 << 30,
    shift: -7,
};

#[doc = "Filter one power-of-two Q15 frame from rest. Interleave the real and"]
#[doc = "imaginary FFT components before integer Haar lifting. Send the low band"]
#[doc = "then the detail band to the quantizer and commit the CRC in little-endian order."]
pub fn hetero_dsp_island(
    taps: &[i16],
    samples: &[i16],
    schedule: Schedule,
) -> Result<Run<u32>, Error> {
    let n = samples.len();
    if taps.is_empty()
        || taps.len() as u64 >= fir::MAX_TAPS
        || n < 2
        || !n.is_power_of_two()
        || n > fft::MAX_LEN
    {
        return Err(Fault::InvalidInput.into());
    }
    let filter = |words: &[i32]| {
        let signal: Vec<_> = words.iter().map(|&x| x as i16).collect();
        fir::filter(taps, &signal)
            .into_iter()
            .map(i32::from)
            .collect()
    };
    let spectrum = |words: &[i32]| {
        let signal: Vec<_> = words
            .iter()
            .map(|&x| Cq15 {
                re: x as i16,
                im: 0,
            })
            .collect();
        fft::fft_q15(&signal)
            .into_iter()
            .flat_map(|v| [i32::from(v.re), i32::from(v.im)])
            .collect()
    };
    let lift = |words: &[i32]| {
        let (mut low, detail) = wavelet::haar_forward_int(words);
        low.extend(detail);
        low
    };
    let unlift = |words: &[i32]| wavelet::haar_inverse_int(&words[..n], &words[n..]);
    let quantize = |words: &[i32]| {
        words
            .iter()
            .map(|&v| i32::from(requantize(v, SCALE, 0, Activation::NONE)))
            .collect()
    };
    let crc = |words: &[i32]| {
        let bytes: Vec<_> = words.iter().map(|&v| v as u8).collect();
        crc32::checksum(&bytes)
            .to_le_bytes()
            .map(i32::from)
            .to_vec()
    };
    let source: Vec<_> = samples.iter().copied().map(i32::from).collect();
    execute(
        &source,
        &[
            Stage {
                reads: n,
                writes: n,
                link: Link::Wire,
                compute: &filter,
                inverse: None,
            },
            Stage {
                reads: n,
                writes: 2 * n,
                link: Link::Interposer25D,
                compute: &spectrum,
                inverse: None,
            },
            Stage {
                reads: 2 * n,
                writes: 2 * n,
                link: Link::HybridBond3D,
                compute: &lift,
                inverse: Some(&unlift),
            },
            Stage {
                reads: 2 * n,
                writes: 2 * n,
                link: Link::WdmPhotonic,
                compute: &quantize,
                inverse: None,
            },
            Stage {
                reads: 2 * n,
                writes: 4,
                link: Link::Wire,
                compute: &crc,
                inverse: None,
            },
        ],
        4,
        schedule,
        |words| u32::from_le_bytes(core::array::from_fn(|i| words[i] as u8)),
    )
}
