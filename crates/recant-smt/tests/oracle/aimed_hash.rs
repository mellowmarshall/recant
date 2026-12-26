//! Zero-allocation streaming scrubbing hash for #577's kept aimed-edit
//! oracle (`oracle/aimed.rs`).

use super::super::harness;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Digest(usize, u64, u64);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ReadHash {
    Panic,
    Refused,
    Ok(Digest),
}

impl ReadHash {
    pub(super) fn is_ok(self) -> bool {
        matches!(self, Self::Ok(_))
    }
    pub(super) fn is_panic(self) -> bool {
        matches!(self, Self::Panic)
    }
}

struct Hasher {
    len: usize,
    h1: u64,
    h2: u64,
}

impl Hasher {
    fn new() -> Self {
        Self {
            len: 0,
            h1: 0xcbf29ce484222325,
            h2: 0x9e3779b97f4a7c15,
        }
    }
    fn push(&mut self, bytes: &[u8]) {
        self.len += bytes.len();
        for &b in bytes {
            self.h1 = (self.h1 ^ b as u64).wrapping_mul(0x100000001b3);
            self.h2 = (self.h2 ^ b as u64)
                .wrapping_mul(0x9e3779b97f4a7c15)
                .rotate_left(13);
        }
    }
    fn finish(self) -> Digest {
        Digest(self.len, self.h1, self.h2)
    }
}

pub(super) fn hash_opt(s: Option<String>) -> Option<Digest> {
    s.as_deref().map(|t| {
        let mut h = Hasher::new();
        h.push(t.as_bytes());
        h.finish()
    })
}

struct ScrubHash {
    h: Hasher,
    buf: String,
    mode: u8,
}

impl ScrubHash {
    fn new() -> Self {
        Self {
            h: Hasher::new(),
            buf: String::new(),
            mode: 0,
        }
    }
    fn pump(&mut self) {
        loop {
            match self.mode {
                1 => {
                    if let Some(i) = self.buf.find(" }") {
                        self.buf.drain(..i + 2);
                        self.h.push(b"Span");
                        self.mode = 0;
                    } else {
                        let space = self.buf.ends_with(' ');
                        self.buf.clear();
                        if space {
                            self.buf.push(' ');
                        }
                        break;
                    }
                }
                2 => {
                    let digits = self.buf.bytes().take_while(u8::is_ascii_digit).count();
                    self.buf.drain(..digits);
                    if self.buf.is_empty() {
                        break;
                    }
                    self.mode = 0;
                }
                _ => {
                    let Some(at) = self.buf.find(['S', 'm']) else {
                        self.h.push(self.buf.as_bytes());
                        self.buf.clear();
                        break;
                    };
                    if at > 0 {
                        self.h.push(&self.buf.as_bytes()[..at]);
                        self.buf.drain(..at);
                    }
                    if self.buf.starts_with("Span { start: ") {
                        self.buf.drain(..14);
                        self.mode = 1;
                    } else if "Span { start: ".starts_with(&self.buf) {
                        break;
                    } else if self.buf.starts_with("memcpy.") || self.buf.starts_with("memcpy_") {
                        self.buf.drain(..7);
                        self.h.push(b"memcpy.#");
                        self.mode = 2;
                    } else if "memcpy.".starts_with(&self.buf) || "memcpy_".starts_with(&self.buf) {
                        break;
                    } else {
                        self.h.push(&self.buf.as_bytes()[..1]);
                        self.buf.drain(..1);
                    }
                }
            }
        }
    }
    fn finish(mut self) -> Digest {
        if self.mode == 0 {
            self.h.push(self.buf.as_bytes());
        } else if self.mode == 1 {
            self.h.push(b"Span");
        }
        self.h.finish()
    }
}

impl std::fmt::Write for ScrubHash {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.buf.push_str(s);
        self.pump();
        Ok(())
    }
}

pub(super) fn read_hashed(text: &str, sym: &str, caps: &[(&str, u32)]) -> (ReadHash, ReadHash) {
    use std::fmt::Write;
    fn cvt<E>(r: std::thread::Result<Result<Digest, E>>) -> ReadHash {
        match r {
            Err(_) => ReadHash::Panic,
            Ok(Err(_)) => ReadHash::Refused,
            Ok(Ok(d)) => ReadHash::Ok(d),
        }
    }
    let lift = harness::catch_quiet(|| {
        recant_lift::lift_with(text, sym, caps).map(|l| {
            let mut h = ScrubHash::new();
            let _ = write!(
                h,
                "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
                l.program, l.module, l.memory, l.inputs, l.outputs, l.panics
            );
            h.finish()
        })
    });
    let check = harness::catch_quiet(|| {
        recant_smt::llvm_ir::read_with(text, sym, caps).map(|f| {
            let mut h = ScrubHash::new();
            let _ = write!(h, "{f:?}");
            h.finish()
        })
    });
    (cvt(lift), cvt(check))
}
