#![doc = "Deterministic executable Recant law cases. Each kernel groups stores for
one compilation. Expected stores come from host arithmetic and include every
temporary slot and memory word, in R-MIR flat-store order."]

#[doc = "Defined stop expected from a deliberately invalid input or uncomputation."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    #[doc = "An address outside raw memory (SMem)."]
    Memory,
    #[doc = "An index outside a named array, even if adjacent storage exists (SAssert)."]
    Array,
    #[doc = "A recursive call would exceed the hidden frame stack (SAssert)."]
    Frame,
    #[doc = "A scoped temporary is dirty on entry or exit (SAssert)."]
    Ancilla,
}

#[doc = "A forward run. Successful runs must also invert to the complete input."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Case {
    #[doc = "Initial variables, temporary slots, then data memory."]
    pub start: Vec<u32>,
    #[doc = "Exact result or required stop."]
    pub expected: Result<Vec<u32>, Stop>,
}

#[doc = "A generated Recant program with its compilation extent and test cases."]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kernel {
    #[doc = "Complete Recant source."]
    pub source: String,
    #[doc = "Addressable data words, excluding the backend's spill and call stack."]
    pub memory_words: u32,
    #[doc = "Cases in stable order."]
    pub cases: Vec<Case>,
}

fn wide(subtract: bool) -> Kernel {
    let edges = [
        0,
        1,
        0xffff_ffff,
        1 << 32,
        1 << 63,
        0xaaaa_aaaa_5555_5555,
        u64::MAX,
    ];
    let words = |x: u64, y: u64| vec![x as u32, (x >> 32) as u32, y as u32, (y >> 32) as u32];
    let mut cases = Vec::new();
    for x in edges {
        for y in edges {
            let result = if subtract {
                x.wrapping_sub(y)
            } else {
                x.wrapping_add(y)
            };
            cases.push(Case {
                start: words(x, y),
                expected: Ok(words(result, y)),
            });
        }
    }
    let op = if subtract { "-=" } else { "+=" };
    Kernel {
        source: format!("u64 x u64 y\nprocedure main\n  x {op} y\n"),
        memory_words: 0,
        cases,
    }
}

fn memory(len: u32, named: bool, exchange: bool) -> Kernel {
    let (decl, region, base, memory_words, stop) = if named {
        (
            format!("array left[1]\narray data[{len}]\narray right[1]\n"),
            "data",
            1,
            len + 2,
            Stop::Array,
        )
    } else {
        (String::new(), "m", 0, len, Stop::Memory)
    };
    let op = if exchange { "<=>" } else { "^=" };
    let source = format!("idx value\n{decl}procedure main\n  value {op} {region}[idx]\n");
    let mut cases = Vec::new();
    for idx in [0, len - 1, len, len + 1, u32::MAX] {
        let mut start = vec![idx, 0x1234_5678];
        start.extend((0..memory_words).map(|i| 0x8000_0001 + i));
        let expected = if idx < len {
            let mut end = start.clone();
            let at = 2 + (base + idx) as usize;
            if exchange {
                end.swap(1, at);
            } else {
                end[1] ^= start[at];
            }
            Ok(end)
        } else {
            Err(stop)
        };
        cases.push(Case { start, expected });
    }
    Kernel {
        source,
        memory_words,
        cases,
    }
}

fn ancilla(dirty_exit: bool) -> Kernel {
    let extra = if dirty_exit { ";\n    tmp ^= 1" } else { "" };
    let source = format!(
        "x y out
procedure main
  local tmp = x + y do
    with let product = tmp * y do out ^= product end{extra}
  delocal tmp = x + y
"
    );
    let mut cases = Vec::new();
    for (x, y, out) in [(0u32, 1, 0), (3, 5, 7), (u32::MAX, 2, 0x8000_0000)] {
        let expected = if dirty_exit {
            Err(Stop::Ancilla)
        } else {
            let value = out ^ x.wrapping_add(y).wrapping_mul(y);
            Ok(vec![x, y, value, 0, 0])
        };
        cases.push(Case {
            start: vec![x, y, out, 0, 0],
            expected,
        });
    }
    if !dirty_exit {
        for slots in [[1, 0], [0, 1]] {
            cases.push(Case {
                start: vec![3, 5, 7, slots[0], slots[1]],
                expected: Err(Stop::Ancilla),
            });
        }
    }
    Kernel {
        source,
        memory_words: 0,
        cases,
    }
}

fn frames() -> Kernel {
    const WORDS: u32 = 64;
    let source = "n acc
procedure sum
  if n == 0 then skip else
    local saved = n do
      n -= 1;
      call sum;
      n += 1;
      acc += saved
    delocal saved = n
  fi n == 0
procedure main
  call sum
";
    let mut cases = Vec::new();
    for n in [0, 1, WORDS - 1, WORDS, WORDS + 1] {
        let mut start = vec![n, 7, 0, 0];
        start.resize(start.len() + WORDS as usize, 0);
        let expected = if n > WORDS {
            Err(Stop::Frame)
        } else {
            let mut end = start.clone();
            end[1] += n * (n + 1) / 2;
            Ok(end)
        };
        cases.push(Case { start, expected });
    }
    Kernel {
        source: source.into(),
        memory_words: WORDS,
        cases,
    }
}

#[doc = "Two-word carry and borrow, raw and named memory edges (L3), recursive
frame limits (L10), and zero-erasure temporary cleanup (L5–L7, L9)."]
pub fn generate() -> Vec<Kernel> {
    let mut kernels = vec![
        wide(false),
        wide(true),
        ancilla(false),
        ancilla(true),
        frames(),
    ];
    for len in [3, 4] {
        for named in [false, true] {
            for exchange in [false, true] {
                kernels.push(memory(len, named, exchange));
            }
        }
    }
    kernels
}
