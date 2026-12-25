use super::PyBatch;
use crate::bindgen_vectors::{Dir, Golden, Lane, bindgen_ok, eval_golden, file_layout, word_index};
use crate::support::{Temp, examples_dir};
use recant_ast::runs::{Outcome, runs};
use std::path::{Path, PathBuf};

const TAGGED_OTHER: &str = "edition \"2027\"\n\
enum Mode { Idle, Add(u32), Pair { x: u32, y: u32 } }\n\
struct Point { x: u32, def: u32 }\n";

pub(super) const TAGGED_MAIN: &str = r#"edition "2027"
import "other.rc" as other
enum Mode { Idle, Active(u32), Pair { a: u32, b: u32 } }
enum Big { Off, Wide(u64), Neg { v: i64, k: u32 } }
struct Holder { md: Mode, b: Big, class: u32, mo: other::Mode, pt: other::Point }
const LIMIT: u32 = 7
const ADD: u32 = other::Mode::Add
h: Holder
om: other::Mode
p: other::Point
states: [Mode; 2]
modes: [other::Mode; 2]
i: u32
fn main() {
  match h.md {
    Mode::Idle => { h.class += LIMIT },
    Mode::Active(x) => { x += 1 },
    Mode::Pair { a, b } => { a += b },
  }
  match h.b {
    Big::Off => { h.pt.def += 1 },
    Big::Wide(x) => { x += 1 },
    Big::Neg { v, k } => { v -= 1; k += 2 },
  }
  match om {
    other::Mode::Idle => { p.x += 2 },
    other::Mode::Add(a) => { a += ADD },
    other::Mode::Pair { x, y } => { x += y },
  }
  retag states[i]: Mode::Idle -> Mode::Active
  retag modes[i]: other::Mode::Idle -> other::Mode::Add
}
"#;

const VALIDATION_SRC: &str = "edition \"2027\"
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

const VALIDATION_BODY: &str = r#"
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
    ('b8', 0), ('b8', 255), ('s8', -128), ('s8', 127),
    ('w16', 0), ('w16', 65535), ('s16', -32768), ('s16', 32767),
    ('w32', 0), ('w32', 0xFFFFFFFF), ('s32', -(1 << 31)), ('s32', (1 << 31) - 1),
    ('w64', 0), ('w64', (1 << 64) - 1), ('s64', -(1 << 63)), ('s64', (1 << 63) - 1),
    ('bytes[0][0]', 0), ('bytes[0][0]', 255), ('recant_slots[0]', 0),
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

pub(super) fn tagged_fixture(dir: &Dir, main: &str) -> PathBuf {
    dir.write("other.rc", TAGGED_OTHER);
    dir.write("main.rc", main)
}

fn host_path(path: &str) -> String {
    const RESERVED: [&str; 4] = ["class", "def", "is", "lambda"];
    path.split('.')
        .map(|part| {
            let end = part.find('[').unwrap_or(part.len());
            let (name, rest) = part.split_at(end);
            if RESERVED.contains(&name) {
                format!("_recant_{name}{rest}")
            } else {
                part.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

fn assign_tagged(paths: &[Option<Lane>], words: &[u32]) -> String {
    assert_eq!(paths.len(), words.len());
    let mut body = "s = KernelState()\n".to_string();
    for (i, lane) in paths.iter().enumerate() {
        let Some(lane) = lane.as_ref().filter(|l| !l.low) else {
            continue;
        };
        let value = match lane.high {
            None => words[i].to_string(),
            Some(signed) => {
                let v = words[i - 1] as u64 | ((words[i] as u64) << 32);
                if signed {
                    (v as i64).to_string()
                } else {
                    v.to_string()
                }
            }
        };
        body += &format!("s.{} = {value}\n", host_path(&lane.path));
    }
    body + "before = deepcopy(s)\n"
}

fn compare_tagged(paths: &[Option<Lane>], words: &[u32]) -> String {
    let mut body = String::new();
    for (lane, want) in paths.iter().zip(words) {
        let Some(lane) = lane else {
            assert_eq!(*want, 0);
            continue;
        };
        let shift = if lane.high.is_some() { 32 } else { 0 };
        body += &format!(
            "assert ((int(s.{}) >> {shift}) & 0xFFFFFFFF) == {want}\n",
            host_path(&lane.path)
        );
    }
    body
}

fn push_tagged_file(
    batch: &mut PyBatch,
    file: &Path,
    goldens: &[Golden],
    extra: &[&str],
    tail: &str,
) -> String {
    let (_, paths) = file_layout(file);
    let mut body = String::new();
    let mut reached = (false, false);
    for g in goldens {
        body += &assign_tagged(&paths, &g.start);
        let ok = match &g.forward {
            Outcome::Ok(end) => {
                body += "kernel_forward(s)\n";
                body += &compare_tagged(&paths, end);
                body += "kernel_backward(s)\n";
                body += &compare_tagged(&paths, &g.start);
                body += "assert s == before\n";
                true
            }
            Outcome::Stop(s) => {
                body += &format!(
                    "try:\n    kernel_forward(s)\n    assert False\n\
                     except RecantError as e:\n    assert e.stop == RecantStop.{s}\n\
                     assert s == before\n"
                );
                if let Some(s) = &g.backward_stop {
                    body += &format!(
                        "try:\n    kernel_backward(s)\n    assert False\n\
                         except RecantError as e:\n    assert e.stop == RecantStop.{s}\n\
                         assert s == before\n"
                    );
                }
                false
            }
        };
        reached = (reached.0 || ok, reached.1 || !ok);
    }
    assert_eq!(reached, (true, true), "{file:?} needs Ok and stop vectors");
    let py = bindgen_ok(file, "python", "kernel", extra);
    assert_eq!(py, bindgen_ok(file, "py", "kernel", extra));
    batch.add(&py, &(body + tail));
    py
}

pub(super) fn push_validation_and_tagged(batch: &mut PyBatch) {
    let val = Temp::with("py-validation.rc", VALIDATION_SRC);
    for extra in [&[][..], &["--opt"]] {
        batch.add(
            &bindgen_ok(val.path(), "python", "kernel", extra),
            VALIDATION_BODY,
        );
    }

    let retag = examples_dir().join("../ed2027/retag_fsm.rc");
    let retag_src = std::fs::read_to_string(&retag).unwrap();
    let starts = runs(&retag_src).unwrap();
    let inputs: Vec<(Vec<u32>, u32, u32)> = starts
        .iter()
        .map(|r| (r.start.clone(), r.fuel, r.budget))
        .collect();
    let retag_g = eval_golden(&retag, &inputs);
    for (run, g) in starts.iter().zip(&retag_g) {
        assert_eq!(g.forward, run.want, "retag_fsm");
    }
    push_tagged_file(batch, &retag, &retag_g, &[], "");
    push_tagged_file(batch, &retag, &retag_g, &["--opt"], "");

    let dir = Dir::new("bindgen-tagged-python");
    let file = tagged_fixture(&dir, TAGGED_MAIN);
    let (_, paths) = file_layout(&file);
    let zero = vec![0; paths.len()];
    let set = |pairs: &[(&str, u32)]| {
        let mut start = zero.clone();
        for (path, value) in pairs {
            start[word_index(&paths, path)] = *value;
        }
        (start, 4096, 4096)
    };
    let starts = [
        set(&[]),
        set(&[("h.md.tag", 1), ("h.md.p0", 5), ("om.tag", 1), ("i", 1)]),
        set(&[("h.md.tag", 2), ("h.md.p0", 3), ("h.md.p1", 4)]),
        set(&[("h.b.tag", 1), ("h.b.p0", u32::MAX), ("h.b.p1", u32::MAX)]),
        set(&[("h.b.tag", 2), ("h.b.p1", 0x8000_0000), ("om.tag", 2)]),
        set(&[("om.tag", 2), ("om.p0", 4), ("om.p1", 9), ("p.def", 3)]),
        set(&[("h.md.tag", 3)]),
        set(&[("states[1].tag", 1), ("i", 1)]),
        set(&[("modes[0].tag", 2)]),
        set(&[("i", 2)]),
        set(&[("om.tag", 7)]),
    ];
    let goldens = eval_golden(&file, &starts);
    let names = "assert type(s.om).__name__ == 'Kernelother_Mode'\n\
                 assert type(s.p).__name__ == 'Kernelother_Point'\n\
                 assert type(s.h.md).__name__ == 'KernelMode'\n\
                 assert [type(m).__name__ for m in s.modes] == ['Kernelother_Mode'] * 2\n";
    let text = push_tagged_file(batch, &file, &goldens, &[], names);
    push_tagged_file(
        batch,
        &file,
        &goldens,
        &["--consts"],
        "assert (LIMIT, ADD) == (7, 1)\n",
    );
    push_tagged_file(
        batch,
        &file,
        &goldens,
        &["--opt", "--consts"],
        "assert ADD == 1\n",
    );
    for class in [
        "class Kernelother_Mode:",
        "class Kernelother_Point:",
        "    _recant_def: int = 0",
        "    _recant_class: int = 0",
        "    states: list[KernelMode]",
        "    modes: list[Kernelother_Mode]",
    ] {
        assert_eq!(text.matches(class).count(), 1, "{class}\n{text}");
    }
}
