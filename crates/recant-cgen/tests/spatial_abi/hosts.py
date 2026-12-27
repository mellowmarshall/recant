import ctypes
import faulthandler
import json
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from subprocess import check_output

import net


faulthandler.dump_traceback_later(30, exit=True)
expected = json.loads(Path("witness.json").read_text())
meta = expected["metadata"]
assert net.info() == meta, (net.info(), meta)
names = ["OK", "ERR_NULL", "ERR_BOUNDS", "ERR_COMMIT_IRREVERSIBLE",
         "ERR_DEADLOCK", "ERR_ZERO_TARGET", "ERR_WORD_WIDTH"]
errors = [None, net.NullError, net.BoundsError, net.CommitIrreversibleError,
          net.DeadlockError, net.ZeroTargetError, net.WordWidthError]
runs = [net.run_forward, net.run_backward, net.run_roundtrip]


def rejection(run, status, *args):
    try:
        run(*args)
    except errors[status] as exc:
        assert exc.code == status and str(exc) == names[status]
    else:
        raise AssertionError((run, status))


rejection(net.run_forward, 1, None)
rejection(net.run_forward, 6, [1 << 32])
rejection(net.run_forward, 6, [-1])
assert net._runs["forward"](None, ctypes.byref(net.Telemetry())) == 1
registers = [0] * meta["register_count"]
if registers:
    rejection(net.run_forward, 2, [])
    for value in (True, False):
        rejection(net.run_forward, 6, [value, *registers[1:]])
if meta["channel_count"]:
    queues = [0] * meta["queue_capacity"]
    lengths = [0] * meta["channel_count"]
    rejection(net.run_forward, 2, registers, [], lengths)
    rejection(net.run_forward, 2, registers, queues, [])
    rejection(net.run_forward, 2, registers, queues, [-1])
    for value in (True, False):
        rejection(net.run_forward, 2, registers, queues, [value, *lengths[1:]])
        rejection(net.run_forward, 6, registers, [value, *queues[1:]], [1, *lengths[1:]])


def verify(case):
    mode, code, regs, queue, lengths, out, resident, receipts, totals = case
    args = [str(x) for x in [mode, *regs, *queue, *lengths]]
    for host in ["./c_host", "./cpp_host"]:
        if not Path(host).exists():
            assert host == "./cpp_host"
            continue
        words = check_output([host, *args], timeout=10, text=True).split()
        assert words[:2] == [str(code), names[code]], (host, case, words)
        data = [*out, *resident, *receipts, *totals]
        if not code:
            assert float(words.pop()) == data.pop()
        assert list(map(int, words[2:])) == data, (host, case, words)
    if code:
        rejection(runs[mode], code, regs, queue, lengths)
        return
    result = runs[mode](regs, queue, lengths)
    assert (result.registers, result.queues, result.lengths) == (out, resident, lengths)
    assert [x for pair in result.receipts for x in pair] == receipts
    t = result.telemetry
    assert [t.forward_transfers, t.backward_transfers, t.commit_receipts, t.cost_words,
            t.cost_conversions, t.cost_latency_ps, t.cost_pj] == totals


for sample in expected["cases"]:
    verify(sample)


def concurrent(seed):
    count = meta["register_counts"][0]
    values = [seed + i for i in range(count)]
    regs = values + [0] * count
    result = net.run_forward(regs)
    assert result.registers == [0] * count + values
    assert net.run_backward(result.registers).registers == regs
    assert net.run_roundtrip(regs).registers == regs


if expected["concurrent"]:
    with ThreadPoolExecutor(max_workers=8) as pool:
        list(pool.map(concurrent, range(64)))
