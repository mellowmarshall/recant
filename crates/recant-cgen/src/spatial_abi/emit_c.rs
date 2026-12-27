use super::spec::{ABI_VERSION, AbiError, Layout};
use crate::spatial::{Runtime, SpatialCgenError, tables};
use recant_mir::spatial::{SpatialProgram, cost::CostReport};
use std::fmt::{Display, Write};

pub(super) fn header(prefix: &str) -> String {
    r#"#ifndef RECANT_@_ABI_H
#define RECANT_@_ABI_H
#include <stddef.h>
#include <stdint.h>
#define @_ABI_VERSION $VERSIONu

#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
    @_OK = 0,
    @_ERR_NULL = 1,
    @_ERR_BOUNDS = 2,
    @_ERR_COMMIT_IRREVERSIBLE = 3,
    @_ERR_DEADLOCK = 4,
    @_ERR_ZERO_TARGET = 5,
    @_ERR_WORD_WIDTH = 6,
    @_ERR_THREAD = 7,
    @_ERR_ROUNDTRIP_MISMATCH = 8
} @_status;

typedef struct {
    uint32_t abi_version, has_commit;
    size_t region_count, channel_count, register_count, queue_capacity, receipt_count, step_count;
    const uint32_t *region_ids, *channel_ids, *word_bits;
    const size_t *register_counts, *channel_capacities;
} @_metadata;

typedef struct {
    uint32_t channel_id, word;
} @_receipt;

typedef struct {
    uint32_t *registers;
    size_t register_count;
    uint32_t *queues;
    size_t queue_capacity;
    const size_t *lengths;
    size_t channel_count;
    @_receipt *receipts;
    size_t receipt_capacity;
} @_state;

typedef struct {
    uint64_t forward_transfers, backward_transfers, backpressure_spins, commit_receipts;
    uint64_t cost_words, cost_conversions, cost_latency_ps;
    double cost_pj;
} @_telemetry;

const @_metadata *@_info(void);
const char *@_status_str(int status);
@_status @_run_forward(const @_state *state, @_telemetry *out);
@_status @_run_backward(const @_state *state, @_telemetry *out);
@_status @_run_roundtrip(const @_state *state, @_telemetry *out);

#ifdef __cplusplus
}
#endif
#endif
"#
    .replace("$VERSION", &ABI_VERSION.to_string())
    .replace('@', prefix)
}

fn array(out: &mut String, ty: &str, name: &str, values: &[impl Display]) {
    let _ = writeln!(out, "static const {ty} {name}[] = {{");
    for chunk in values.chunks(16) {
        for value in chunk {
            let _ = write!(out, " {value}u,");
        }
        out.push('\n');
    }
    out.push_str(" 0\n};\n");
}

pub(super) fn source(
    program: &SpatialProgram,
    prefix: &str,
    layout: &Layout,
    costs: &CostReport,
) -> Result<String, AbiError> {
    let mut out = format!("#include \"{prefix}.h\"\n");
    out.push_str(include_str!("../spatial_mt/types.h"));
    tables::write(&mut out, program, costs, Runtime::Library)
        .map_err(|e| AbiError::Program(SpatialCgenError::Invalid(e)))?;
    out.push_str(include_str!("../spatial/local.c"));
    out.push_str(include_str!("../spatial_mt/runtime.c"));
    array(&mut out, "uint32_t", "region_ids", &layout.region_ids);
    array(&mut out, "uint32_t", "channel_ids", &layout.channel_ids);
    array(&mut out, "uint32_t", "word_bits", &layout.word_bits);
    array(
        &mut out,
        "size_t",
        "register_counts",
        &layout.register_counts,
    );
    array(
        &mut out,
        "size_t",
        "channel_capacities",
        &layout.channel_capacities,
    );
    let _ = writeln!(
        out,
        r#"_Static_assert({storage}u <= PTRDIFF_MAX / sizeof(uint32_t), "spatial storage overflow");
static const size_t storage_words = {storage}u;
static const {prefix}_metadata metadata = {{
    {prefix}_ABI_VERSION, {commit}u, {regions}u, {channels}u, {regs}u, {slots}u,
    {receipts}u, {steps}u, region_ids, channel_ids, word_bits, register_counts, channel_capacities
}};
static const {prefix}_telemetry costs = {{
    .cost_words = UINT64_C({words}), .cost_conversions = UINT64_C({conversions}),
    .cost_latency_ps = UINT64_C({latency}), .cost_pj = {energy:?}
}};"#,
        storage = layout.storage_words,
        commit = u8::from(layout.receipt_count != 0),
        regions = layout.region_ids.len(),
        channels = layout.channel_ids.len(),
        regs = layout.register_count,
        slots = layout.queue_capacity,
        receipts = layout.receipt_count,
        steps = program.regions.iter().map(|r| r.ops.len()).sum::<usize>(),
        words = costs.total_words,
        conversions = costs.total_conversions,
        latency = costs.total_latency_ps,
        energy = costs.total_pj
    );
    out.push_str(&include_str!("host.c").replace('@', prefix));
    Ok(out)
}
