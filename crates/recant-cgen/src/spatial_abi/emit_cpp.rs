pub(super) fn wrapper(prefix: &str) -> String {
    r#"#ifndef RECANT_@_ABI_HPP
#define RECANT_@_ABI_HPP
#include "@.h"
#include <span>
#include <string_view>
#include <vector>

namespace @_cpp {
inline const @_metadata& info() { return *@_info(); }

struct Result {
    @_status status = @_OK;
    @_telemetry telemetry{};
    std::vector<uint32_t> registers, queues;
    std::vector<size_t> lengths;
    std::vector<@_receipt> receipts;

    explicit operator bool() const { return status == @_OK; }
    std::string_view message() const { return @_status_str(status); }
};

namespace detail {
inline Result invoke(decltype(&@_run_forward) run, std::span<const uint32_t> registers,
                     std::span<const uint32_t> queues, std::span<const size_t> lengths) {
    Result result;
    const auto& m = info();
    const bool empty = queues.empty() && lengths.empty();
    if (m.abi_version != @_ABI_VERSION || registers.size() < m.register_count ||
        (!empty && (queues.size() < m.queue_capacity || lengths.size() < m.channel_count))) {
        result.status = @_ERR_BOUNDS;
        return result;
    }
    result.registers.assign(registers.begin(), registers.end());
    if (empty) {
        result.queues.resize(m.queue_capacity);
        result.lengths.resize(m.channel_count);
    } else {
        result.queues.assign(queues.begin(), queues.end());
        result.lengths.assign(lengths.begin(), lengths.end());
    }
    result.receipts.resize(m.receipt_count);
    const @_state state{
        result.registers.data(), result.registers.size(), result.queues.data(), result.queues.size(),
        result.lengths.data(), result.lengths.size(), result.receipts.data(), result.receipts.size()
    };
    result.status = run(&state, &result.telemetry);
    if (!result) result.receipts.clear();
    return result;
}
}

inline Result run_forward(std::span<const uint32_t> registers,
                          std::span<const uint32_t> queues = {}, std::span<const size_t> lengths = {}) {
    return detail::invoke(@_run_forward, registers, queues, lengths);
}

inline Result run_backward(std::span<const uint32_t> registers,
                           std::span<const uint32_t> queues = {}, std::span<const size_t> lengths = {}) {
    return detail::invoke(@_run_backward, registers, queues, lengths);
}

inline Result run_roundtrip(std::span<const uint32_t> registers,
                            std::span<const uint32_t> queues = {}, std::span<const size_t> lengths = {}) {
    return detail::invoke(@_run_roundtrip, registers, queues, lengths);
}
}
#endif
"#
    .replace('@', prefix)
}
