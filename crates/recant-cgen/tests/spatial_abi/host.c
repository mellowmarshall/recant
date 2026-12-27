#include "net.h"
#include <assert.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#ifdef __cplusplus
#include "net.hpp"
#endif

static void guards(net_state s) {
    net_telemetry t;
    assert(net_run_forward(NULL, &t) == net_ERR_NULL);
    assert(net_run_backward(&s, NULL) == net_ERR_NULL);
    assert(net_run_roundtrip(NULL, NULL) == net_ERR_NULL);
    assert(!strcmp(net_status_str(-1), "UNKNOWN"));
    assert(!strcmp(net_status_str(7), "ERR_THREAD"));
    assert(!strcmp(net_status_str(8), "ERR_ROUNDTRIP_MISMATCH"));
    net_state bad = s;
    if (s.register_count) {
        bad.registers = NULL;
        assert(net_run_forward(&bad, &t) == net_ERR_NULL);
        bad = s;
        --bad.register_count;
        assert(net_run_forward(&bad, &t) == net_ERR_BOUNDS);
    }
    if (s.channel_count) {
        bad = s;
        bad.queues = NULL;
        assert(net_run_forward(&bad, &t) == net_ERR_NULL);
        bad = s;
        bad.lengths = NULL;
        assert(net_run_forward(&bad, &t) == net_ERR_NULL);
        bad = s;
        --bad.queue_capacity;
        assert(net_run_forward(&bad, &t) == net_ERR_BOUNDS);
        bad = s;
        --bad.channel_count;
        assert(net_run_forward(&bad, &t) == net_ERR_BOUNDS);
    }
    if (s.receipt_capacity) {
        bad = s;
        bad.receipts = NULL;
        assert(net_run_forward(&bad, &t) == net_ERR_NULL);
        bad = s;
        --bad.receipt_capacity;
        assert(net_run_forward(&bad, &t) == net_ERR_BOUNDS);
    }
}

int main(int argc, char **argv) {
    const net_metadata *m = net_info();
    assert(m->abi_version == net_ABI_VERSION && net_ABI_VERSION == 1);
    size_t nr = m->register_count, nq = m->queue_capacity, nc = m->channel_count;
    assert((size_t)argc == 2 + nr + nq + nc);
    assert(nr <= 256 && nq <= 256 && nc <= 256 && m->receipt_count <= 256);
    uint32_t regs[256], queue[256];
    size_t lens[256];
    net_receipt receipts[256];
    size_t k = 2;
    for (size_t i = 0; i < nr; ++i) regs[i] = (uint32_t)strtoul(argv[k++], NULL, 10);
    for (size_t i = 0; i < nq; ++i) queue[i] = (uint32_t)strtoul(argv[k++], NULL, 10);
    for (size_t i = 0; i < nc; ++i) lens[i] = strtoul(argv[k++], NULL, 10);
    net_state s = {regs, nr, queue, nq, lens, nc, receipts, m->receipt_count};
    guards(s);
    int mode = atoi(argv[1]);
    assert(mode >= 0 && mode <= 2);
#ifdef __cplusplus
    using namespace net_cpp;
    assert(&info() == m);
    if (nr) assert(run_forward({}).status == net_ERR_BOUNDS);
    if (nc) assert(run_forward({regs, nr}, {queue, nq - 1}, {lens, nc}).status == net_ERR_BOUNDS);
    const auto runs = {run_forward, run_backward, run_roundtrip};
    auto result = runs.begin()[mode]({regs, nr}, {queue, nq}, {lens, nc});
    net_status status = result.status;
    assert(result.message() == net_status_str(status));
    assert(bool(result) == (status == net_OK));
    assert(result.receipts.size() == (result ? m->receipt_count : 0));
    net_telemetry t = result.telemetry;
    s.registers = result.registers.data();
    s.queues = result.queues.data();
    s.receipts = result.receipts.data();
#else
    net_telemetry t;
    memset(&t, 0x5a, sizeof t);
    memset(receipts, 0x5a, sizeof receipts);
    net_status (*runs[])(const net_state *, net_telemetry *) = {
        net_run_forward, net_run_backward, net_run_roundtrip
    };
    net_status status = runs[mode](&s, &t);
    if (status != net_OK) {
        assert(t.forward_transfers == UINT64_C(0x5a5a5a5a5a5a5a5a));
        assert(receipts[0].word == UINT32_C(0x5a5a5a5a));
    }
#endif
    printf("%d %s", (int)status, net_status_str(status));
    for (size_t i = 0; i < nr; ++i) printf(" %" PRIu32, s.registers[i]);
    for (size_t i = 0; i < nq; ++i) printf(" %" PRIu32, s.queues[i]);
    if (status == net_OK) {
        for (size_t i = 0; i < m->receipt_count; ++i)
            printf(" %" PRIu32 " %" PRIu32, s.receipts[i].channel_id, s.receipts[i].word);
        printf(" %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 " %" PRIu64 " %.17g",
               t.forward_transfers, t.backward_transfers, t.commit_receipts, t.cost_words,
               t.cost_conversions, t.cost_latency_ps, t.cost_pj);
    }
    return 0;
}
