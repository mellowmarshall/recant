use super::run::{Error, Link, Run, Stage, execute};
use crate::qconv::{self, Conv2dParams, Filter, QTensor};
use crate::qgemm::{self, OutputQuant, QMatrix};
use crate::spatial_pipelines::{Schedule, SpatialPipelineError as Fault};
use alloc::vec::Vec;

fn volume(dims: &[usize]) -> Result<usize, Fault> {
    dims.iter()
        .try_fold(1usize, |n, d| n.checked_mul(*d))
        .ok_or(Fault::Size)
}

#[doc = "Convolve an INT8 NHWC tile. The first link streams the im2col matrix,"]
#[doc = "the second streams exact int32 accumulators. The sink requantizes by channel."]
#[doc = "Require nonempty tensors, a kernel that fits the padded tile and safe"]
#[doc = "int32 accumulation and scaling for every possible input byte."]
pub fn qconv_tile_island(
    input: &QTensor,
    filter: &Filter,
    bias: &[i32],
    params: &Conv2dParams,
    out: &OutputQuant,
    schedule: Schedule,
) -> Result<Run<QTensor>, Error> {
    let [batch, h, w, cin] = input.shape;
    let [cout, kh, kw, channels] = filter.shape;
    let [top, bottom, left, right] = params.pad;
    let padded = |size: usize, a, b| {
        size.checked_add(a)
            .and_then(|n| n.checked_add(b))
            .ok_or(Fault::Size)
    };
    let ph = padded(h, top, bottom)?;
    let pw = padded(w, left, right)?;
    if input.shape.contains(&0)
        || filter.shape.contains(&0)
        || volume(&input.shape)? != input.data.len()
        || volume(&filter.shape)? != filter.data.len()
        || channels != cin
        || bias.len() != cout
        || params.stride.contains(&0)
        || kh > ph
        || kw > pw
        || top >= kh
        || bottom >= kh
        || left >= kw
        || right >= kw
        || (out.requant.len() != 1 && out.requant.len() != cout)
        || out.act.min > out.act.max
    {
        return Err(Fault::InvalidInput.into());
    }
    let k = volume(&[kh, kw, cin])?;
    for (j, &b) in bias.iter().enumerate() {
        let shift = out.channel(j).shift;
        let bound = b.unsigned_abs() as u128 + k as u128 * 255 * 128;
        if !(-31..=31).contains(&shift) || bound << shift.max(0) > i32::MAX as u128 {
            return Err(Fault::InvalidInput.into());
        }
    }
    let [ho, wo] = params.output_size(h, w, kh, kw);
    let rows = volume(&[batch, ho, wo])?;
    let cols = volume(&[rows, k])?;
    let outputs = volume(&[rows, cout])?;
    let im2col = |words: &[i32]| {
        let data = words.iter().map(|&v| v as i8).collect();
        let tile = QTensor::new(input.shape, data, input.zero_point);
        let (patches, _) = qconv::im2col(&tile, kh, kw, params);
        patches.into_iter().map(i32::from).collect()
    };
    let mac = |words: &[i32]| {
        let data: Vec<_> = words.iter().map(|&v| v as i8).collect();
        let a = QMatrix {
            data: &data,
            rows,
            cols: k,
            zero_point: input.zero_point,
        };
        let w = QMatrix {
            data: &filter.data,
            rows: cout,
            cols: k,
            zero_point: 0,
        };
        qgemm::accumulate(&a, &w, bias)
    };
    let source: Vec<_> = input.data.iter().copied().map(i32::from).collect();
    execute(
        &source,
        &[
            Stage {
                reads: source.len(),
                writes: cols,
                link: Link::Wire,
                compute: &im2col,
                inverse: None,
            },
            Stage {
                reads: cols,
                writes: outputs,
                link: Link::Wire,
                compute: &mac,
                inverse: None,
            },
        ],
        outputs,
        schedule,
        |acc| {
            let data = acc
                .iter()
                .enumerate()
                .map(|(i, &v)| out.apply(v, i % cout))
                .collect();
            QTensor::new([batch, ho, wo, cout], data, out.zero_point)
        },
    )
}
