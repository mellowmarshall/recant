#![doc = "Checked buffer layout and symbol names shared by the three hosts."]

use crate::spatial::{SpatialCgenError, checked_costs};
use recant_mir::spatial::{ChannelOp, SpatialProgram, cost::CostReport};
use std::collections::BTreeMap;
use std::fmt;

/// Binary interface revision. The edition identifies the spatial language.
pub const ABI_VERSION: u32 = 1;

/// An emission error detected before the native compiler is invoked.
#[derive(Debug, PartialEq, Eq)]
pub enum AbiError {
    /// A malformed identifier or a reserved host keyword.
    Prefix,
    /// A rejected spatial network or instruction.
    Program(SpatialCgenError),
    /// A buffer, ring cursor or telemetry field is unrepresentable.
    Overflow,
}

impl fmt::Display for AbiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Prefix => f.write_str("invalid or reserved spatial ABI prefix"),
            Self::Program(e) => e.fmt(f),
            Self::Overflow => f.write_str("spatial ABI size overflow"),
        }
    }
}

impl std::error::Error for AbiError {}

/// Offsets are prefix sums of the counts. All sizes count elements.
#[derive(Debug, PartialEq, Eq)]
pub struct Layout {
    /// Stable region IDs in trace declaration order.
    pub region_ids: Vec<u32>,
    /// Register count of each region.
    pub register_counts: Vec<usize>,
    /// Total number of register words.
    pub register_count: usize,
    /// Stable channel IDs in ascending order.
    pub channel_ids: Vec<u32>,
    /// Reserved FIFO slots for each channel.
    pub channel_capacities: Vec<usize>,
    /// Physical width of each link.
    pub word_bits: Vec<u16>,
    /// Total number of FIFO slots.
    pub queue_capacity: usize,
    /// Number of irreversible commits. A nonzero count disables both inverse modes.
    pub receipt_count: usize,
    pub(super) storage_words: usize,
}

const KEYWORDS: &str = "
    _Alignas _Alignof _Atomic _Bool _Complex _Generic _Imaginary _Noreturn _Static_assert
    _Thread_local _BitInt _Decimal32 _Decimal64 _Decimal128
    alignas alignof and and_eq asm auto bitand bitor bool break case catch char char8_t
    char16_t char32_t class compl concept const consteval constexpr constinit const_cast
    continue co_await co_return co_yield decltype default delete do double dynamic_cast
    else enum explicit export extern false float for friend goto if inline int long
    mutable namespace new noexcept not not_eq nullptr operator or or_eq private protected
    public register reinterpret_cast requires restrict return short signed sizeof static
    static_assert static_cast struct switch template this thread_local throw true try
    typedef typeid typename typeof typeof_unqual union unsigned using virtual void volatile
    wchar_t while xor xor_eq final override import module
    False None True as assert async await def del elif except finally from global in is
    lambda nonlocal pass raise with yield match
";

fn valid_prefix(prefix: &str) -> bool {
    let mut bytes = prefix.bytes();
    matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && !KEYWORDS.split_ascii_whitespace().any(|s| s == prefix)
}

fn total(counts: &[usize]) -> Result<usize, AbiError> {
    counts.iter().try_fold(0usize, |sum, &n| {
        sum.checked_add(n).ok_or(AbiError::Overflow)
    })
}

pub(super) fn check(
    program: &SpatialProgram,
    prefix: &str,
) -> Result<(Layout, CostReport), AbiError> {
    if !valid_prefix(prefix) {
        return Err(AbiError::Prefix);
    }
    let costs = checked_costs(program).map_err(AbiError::Program)?;
    let regions: BTreeMap<_, _> = program
        .topology
        .regions
        .iter()
        .map(|r| (r.id, r.local_words))
        .collect();
    let register_counts: Vec<_> = program.regions.iter().map(|r| regions[&r.region]).collect();
    let register_count = total(&register_counts)?;
    let mut channels: Vec<_> = program.topology.channels.iter().collect();
    channels.sort_by_key(|c| c.id);
    let channel_capacities: Vec<_> = channels.iter().map(|c| c.capacity).collect();
    let queue_capacity = total(&channel_capacities)?;
    let receipt_count = program
        .regions
        .iter()
        .flat_map(|r| &r.ops)
        .filter(|op| matches!(op, ChannelOp::Commit { .. }))
        .count();
    let storage_words = total(&[
        register_count,
        queue_capacity,
        costs.total_words,
        receipt_count,
    ])?;
    if storage_words > isize::MAX as usize / size_of::<u32>()
        || costs.total_conversions > u64::MAX.into()
        || costs.total_latency_ps > u64::MAX.into()
    {
        return Err(AbiError::Overflow);
    }
    for (link, &cap) in costs.links.iter().zip(&channel_capacities) {
        if link.words > (usize::MAX - cap) / 2 {
            return Err(AbiError::Overflow);
        }
    }
    Ok((
        Layout {
            region_ids: program.regions.iter().map(|r| r.region.0).collect(),
            register_counts,
            register_count,
            channel_ids: channels.iter().map(|c| c.id.0).collect(),
            channel_capacities,
            word_bits: channels.iter().map(|c| c.word_bits).collect(),
            queue_capacity,
            receipt_count,
            storage_words,
        },
        costs,
    ))
}
