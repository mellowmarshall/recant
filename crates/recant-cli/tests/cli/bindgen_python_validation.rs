use crate::bindgen_native::native;
use crate::support::{Temp, recant};
use recant_cli::exit::Exit;
use std::process::Command;

const SOURCE: &str = "edition \"2027\"
struct Inner { x: u32, on: bool }
struct Other { x: u32, on: bool }
struct Outer { a: Inner, n: i32 }
enum Mode { Idle, Add(u32) }
nested: Outer
other: Other
states: [Inner; 2]
deep: [Outer; 2]
modes: [Mode; 2]
on: bool
b8: u8
s8: i8
w16: u16
s16: i16
s32: i32
w32: u32
w64: u64
s64: i64
arr: [u32; 2]
grid: [[i32; 2]; 2]
bytes: [[u8; 2]; 2]
out: u32
fn main() { out += 1; w32 += nested.a.x; arr[1] += states[1].x; grid[1][0] -= 1; match modes[0] { Mode::Idle => {}, Mode::Add(v) => { out += v } } }
";

const BODY: &str = r#"
def fresh():
    s = KernelState(on=True, b8=255, s8=-128, w16=65535, s16=-32768, s32=-5, w32=7, w64=2**64 - 2, s64=-2**63 + 9)
    s.nested.a.x = 3
    s.nested.a.on = True
    s.states[1].x = 4
    s.deep[1].a.on = True
    s.modes[0].tag = 1
    s.modes[0].p0 = 2
    s.grid[0][1] = -8
    return s

def roundtrip():
    s = fresh()
    before = deepcopy(s)
    kernel_forward(s)
    assert s.out == 3 and s.w32 == 10 and s.arr[1] == 4 and s.grid[1][0] == -1 and s.s32 == -5
    kernel_backward(s)
    assert s == before and repr(s) == repr(before)

def expect(stop, mutate):
    roundtrip()
    for fn in (kernel_forward, kernel_backward):
        s = fresh()
        mutate(s)
        text = repr(s)
        try:
            fn(s)
            raise SystemExit(f'accepted {fn.__name__}')
        except RecantError as e:
            assert e.stop == stop, (fn.__name__, e.stop, text)
        assert repr(s) == text, (fn.__name__, text)
    roundtrip()

def setter(path, value):
    return lambda s: exec(f's.{path} = value', {}, {'s': s, 'value': value})

for fn in (kernel_forward, kernel_backward):
    for bad in (None, object(), {}, KernelOther()):
        try:
            fn(bad)
            raise SystemExit('accepted state')
        except RecantError as e:
            assert e.stop == RecantStop.SCheck

check = RecantStop.SCheck
mem = RecantStop.SMem
wrong = {
    'nested': (KernelInner(), KernelOther()),
    'nested.a': (KernelOuter(), KernelOther()),
    'other': (KernelInner(),),
    'states[0]': (KernelOther(), KernelOuter()),
    'states[1]': (KernelOther(), KernelMode()),
    'deep[0]': (KernelInner(),),
    'deep[1].a': (KernelOther(),),
    'modes[0]': (KernelInner(),),
    'modes[1]': (KernelOther(),),
}
for path, values in wrong.items():
    for value in (None, object(), {}) + values:
        expect(check, setter(path, value))
for path in ('states', 'deep', 'modes', 'arr', 'grid', 'recant_slots', 'recant_flags'):
    for value in (None, [], (0, 0), {}, 'ab'):
        expect(mem, setter(path, value))
expect(mem, lambda s: s.states.append(KernelInner()))
expect(mem, lambda s: s.deep.pop())
expect(mem, lambda s: s.modes.append(KernelMode()))
expect(mem, lambda s: s.arr.append(0))
expect(mem, lambda s: s.grid.pop())
expect(mem, lambda s: s.grid[1].append(0))
expect(mem, lambda s: s.grid[0].clear())
expect(mem, setter('grid[1]', None))
expect(mem, setter('grid[1]', (0, 0)))
expect(mem, lambda s: s.recant_slots.append(0))
expect(mem, lambda s: s.recant_flags.pop())
for path in ('on', 'nested.a.on', 'other.on', 'states[0].on', 'deep[1].a.on'):
    for value in (None, 0, 1, 'true', 1.5, []):
        expect(check, setter(path, value))
for path in ('b8', 's8', 'w16', 's16', 's32', 'w32', 'w64', 's64', 'out', 'nested.a.x', 'nested.n', 'states[1].x', 'deep[0].n', 'modes[0].tag', 'modes[1].p0', 'arr[0]', 'arr[1]', 'grid[0][1]', 'grid[1][0]', 'bytes[0][0]', 'recant_slots[0]'):
    for value in (None, True, False, '1', 1.5, []):
        expect(check, setter(path, value))
bounds = {
    'b8': (-1, 256, 300, 1 << 128),
    's8': (-129, 128, 200, -(1 << 64)),
    'w16': (-1, 65536, 1 << 32),
    's16': (-32769, 32768, -40000),
    'w32': (-1, 1 << 32, 1 << 128),
    's32': (-(1 << 31) - 1, 1 << 31, 1 << 64),
    'w64': (-1, 1 << 64, 1 << 128),
    's64': (-(1 << 63) - 1, 1 << 63, -(1 << 128)),
    'nested.a.x': (-1, 1 << 32),
    'nested.n': (-(1 << 31) - 1, 1 << 31),
    'states[1].x': (-1, 1 << 32),
    'modes[0].tag': (-1, 1 << 32),
    'arr[0]': (-1, 1 << 32),
    'grid[0][1]': (-(1 << 31) - 1, 1 << 31),
    'bytes[0][0]': (-1, 256),
    'recant_slots[0]': (-1, 1 << 32, 1 << 128),
}
for path, values in bounds.items():
    for value in values:
        expect(check, setter(path, value))
extremes = [
    ('b8', 0), ('b8', 255),
    ('s8', -128), ('s8', 127),
    ('w16', 0), ('w16', 65535),
    ('s16', -32768), ('s16', 32767),
    ('w32', 0), ('w32', 0xFFFFFFFF),
    ('s32', -(1 << 31)), ('s32', (1 << 31) - 1),
    ('w64', 0), ('w64', (1 << 64) - 1),
    ('s64', -(1 << 63)), ('s64', (1 << 63) - 1),
    ('bytes[0][0]', 0), ('bytes[0][0]', 255),
    ('recant_slots[0]', 0),
]
for path, value in extremes:
    s = fresh()
    setter(path, value)(s)
    before = deepcopy(s)
    kernel_forward(s)
    kernel_backward(s)
    assert repr(s) == repr(before), (path, value)
expect(RecantStop.SAssert, setter('recant_slots[0]', 0xFFFFFFFF))
for value in (True, False, None, 3, -1, '0', 1.0):
    expect(check, setter('recant_flags[0]', value))
for value in (False, True):
    s = fresh()
    s.on = value
    s.states[0].on = value
    before = deepcopy(s)
    kernel_forward(s)
    assert s.on is value and s.states[0].on is value
    kernel_backward(s)
    assert repr(s) == repr(before)
"#;

fn run(extra: &[&str]) {
    let file = Temp::with("validation.rc", SOURCE);
    let mut args = vec!["bindgen", file.path().to_str().unwrap()];
    args.extend(["--lang", "python", "--name", "kernel"]);
    args.extend(extra);
    let result = recant(&args);
    assert_eq!(result.code, Exit::Ok, "{result:?}");
    let script = Temp::with(
        "validation.py",
        &format!("{}\nfrom copy import deepcopy\n{BODY}", result.out),
    );
    native(
        Command::new("python3")
            .args(["-I", "-S", "-B"])
            .arg(script.path()),
    );
}

#[test]
fn bindgen_python_rejects_malformed_host_state_without_mutation() {
    run(&[]);
    run(&["--opt"]);
}
