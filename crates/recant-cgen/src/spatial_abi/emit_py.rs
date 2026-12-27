use super::spec::ABI_VERSION;

pub(super) fn wrapper(prefix: &str) -> String {
    r#"import ctypes as c
from collections import namedtuple
from pathlib import Path

ABI_VERSION = $VERSION
_word, _size, _count = c.c_uint32, c.c_size_t, c.c_uint64
_words, _sizes = c.POINTER(_word), c.POINTER(_size)


class _Metadata(c.Structure):
    _fields_ = [
        ("abi_version", _word), ("has_commit", _word),
        ("region_count", _size), ("channel_count", _size),
        ("register_count", _size), ("queue_capacity", _size),
        ("receipt_count", _size), ("step_count", _size),
        ("region_ids", _words), ("channel_ids", _words), ("word_bits", _words),
        ("register_counts", _sizes), ("channel_capacities", _sizes),
    ]


class _Receipt(c.Structure):
    _fields_ = [("channel_id", _word), ("word", _word)]


class _State(c.Structure):
    _fields_ = [
        ("registers", _words), ("register_count", _size),
        ("queues", _words), ("queue_capacity", _size),
        ("lengths", _sizes), ("channel_count", _size),
        ("receipts", c.POINTER(_Receipt)), ("receipt_capacity", _size),
    ]


class Telemetry(c.Structure):
    _fields_ = [
        ("forward_transfers", _count), ("backward_transfers", _count),
        ("backpressure_spins", _count), ("commit_receipts", _count),
        ("cost_words", _count), ("cost_conversions", _count),
        ("cost_latency_ps", _count), ("cost_pj", c.c_double),
    ]


Result = namedtuple("Result", "registers queues lengths receipts telemetry")


class SpatialError(Exception):
    def __init__(self, code):
        self.code = code
        super().__init__(_status_str(code).decode("ascii"))


class NullError(SpatialError):
    pass


class BoundsError(SpatialError):
    pass


class CommitIrreversibleError(SpatialError):
    pass


class DeadlockError(SpatialError):
    pass


class ZeroTargetError(SpatialError):
    pass


class WordWidthError(SpatialError):
    pass


class ThreadError(SpatialError):
    pass


class RoundtripMismatchError(SpatialError):
    pass


_errors = {
    1: NullError, 2: BoundsError, 3: CommitIrreversibleError, 4: DeadlockError,
    5: ZeroTargetError, 6: WordWidthError, 7: ThreadError, 8: RoundtripMismatchError,
}


def _load():
    directory = Path(__file__).resolve().parent
    for name in ("lib@.so", "@.so", "lib@.dylib", "@.dylib"):
        path = directory / name
        if path.is_file():
            return c.CDLL(str(path))
    raise ImportError("missing shared library for @")


_lib = _load()


def _bind(name, result, *args):
    fn = getattr(_lib, "@_" + name)
    fn.argtypes, fn.restype = args, result
    return fn


_status_str = _bind("status_str", c.c_char_p, c.c_int)
_info = _bind("info", c.POINTER(_Metadata))
if _info().contents.abi_version != ABI_VERSION:
    raise ImportError("incompatible spatial ABI version")
_runs = {mode: _bind("run_" + mode, c.c_int, c.POINTER(_State), c.POINTER(Telemetry))
         for mode in ("forward", "backward", "roundtrip")}


def info():
    m = _info().contents
    return dict(abi_version=m.abi_version, has_commit=bool(m.has_commit),
                region_count=m.region_count, channel_count=m.channel_count,
                register_count=m.register_count, queue_capacity=m.queue_capacity,
                receipt_count=m.receipt_count, step_count=m.step_count,
                region_ids=m.region_ids[:m.region_count], channel_ids=m.channel_ids[:m.channel_count],
                word_bits=m.word_bits[:m.channel_count], register_counts=m.register_counts[:m.region_count],
                channel_capacities=m.channel_capacities[:m.channel_count])


def _array(values, element, code):
    if values is None:
        raise NullError(1)
    items = list(values)
    limit = 1 << (8 * c.sizeof(element))
    if any(isinstance(x, bool) or not isinstance(x, int) or x < 0 or x >= limit for x in items):
        raise _errors[code](code)
    return (element * len(items))(*items)


def _invoke(mode, registers, queues, lengths):
    m = _info().contents
    if queues is None and lengths is None:
        queues, lengths = [0] * m.queue_capacity, [0] * m.channel_count
    r = _array(registers, _word, 6)
    q = _array(queues, _word, 6)
    n = _array(lengths, _size, 2)
    receipts = (_Receipt * m.receipt_count)()
    state = _State(r, len(r), q, len(q), n, len(n), receipts, len(receipts))
    telemetry = Telemetry()
    code = _runs[mode](c.byref(state), c.byref(telemetry))
    if code:
        raise _errors.get(code, SpatialError)(code)
    return Result(list(r), list(q), list(n), [(x.channel_id, x.word) for x in receipts], telemetry)


def run_forward(registers, queues=None, lengths=None):
    return _invoke("forward", registers, queues, lengths)


def run_backward(registers, queues=None, lengths=None):
    return _invoke("backward", registers, queues, lengths)


def run_roundtrip(registers, queues=None, lengths=None):
    return _invoke("roundtrip", registers, queues, lengths)
"#
    .replace("$VERSION", &ABI_VERSION.to_string())
    .replace('@', prefix)
}
