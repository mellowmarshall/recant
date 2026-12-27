#![doc = "Finite chains of frame kernels. Only one word moves per successful endpoint step."]
#![doc = "An invertible kernel consumes its input. Other kernels accumulate into a clear"]
#![doc = "register by XOR, keeping the input for uncomputation. The sink copies out"]
#![doc = "the result before rollback. Once published it cannot be rolled back."]

use crate::spatial_pipelines::stream::{BoundedStream, run_kahn};
use crate::spatial_pipelines::{Schedule, SpatialPipelineError as Fault, Stats};
use alloc::vec::Vec;
use core::{mem, ops::BitXorAssign};

#[doc = "A rejected application or an attempt to undo a committed output."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    #[doc = "Invalid parameters, blocked programs, dirty storage or incorrect results."]
    Pipeline(Fault),
    #[doc = "The sink has published an irreversible result."]
    CommitHorizon,
}

impl From<Fault> for Error {
    fn from(value: Fault) -> Self {
        Self::Pipeline(value)
    }
}

#[doc = "Transport of a single SPSC channel. Counters measure logical transfers."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    #[doc = "On-die wire."]
    Wire,
    #[doc = "2.5D interposer carrying signed 16-bit components."]
    Interposer25D,
    #[doc = "3D hybrid bond carrying signed 32-bit coefficients."]
    HybridBond3D,
    #[doc = "Wavelength-division multiplexed photonic link carrying signed bytes."]
    WdmPhotonic,
}

impl Link {
    fn accepts(self, word: i64) -> bool {
        match self {
            Self::Wire => true,
            Self::Interposer25D => i16::try_from(word).is_ok(),
            Self::HybridBond3D => i32::try_from(word).is_ok(),
            Self::WdmPhotonic => i8::try_from(word).is_ok(),
        }
    }
}

#[doc = "An external frame or an unseeded return link from the last island."]
pub enum Ingress<'a, T> {
    #[doc = "The producer owns these initial words."]
    Source(&'a [T]),
    #[doc = "All islands would wait for input on an empty directed cycle."]
    Feedback,
}

#[doc = "A checked result and measured forward traffic, in producer order."]
#[derive(Debug, PartialEq, Eq)]
pub struct Run<O> {
    #[doc = "The published value."]
    pub output: O,
    #[doc = "Forward operations and channel counters."]
    pub stats: Stats,
    #[doc = "Physical media in channel order."]
    pub links: Vec<Link>,
    #[doc = "Operations performed to restore all registers and rings before publication."]
    pub backward_steps: usize,
}

type Kernel<'a, T> = &'a dyn Fn(&[T]) -> Vec<T>;

#[doc = "An island with one outgoing channel. The last channel feeds the commit sink."]
pub struct Stage<'a, T> {
    #[doc = "Number of input words required by this island."]
    pub reads: usize,
    #[doc = "Number of words produced by this island."]
    pub writes: usize,
    #[doc = "Transport to the next island."]
    pub link: Link,
    #[doc = "Compute the outgoing words from the incoming frame."]
    pub compute: Kernel<'a, T>,
    #[doc = "In-place bijections supply their inverse. Other kernels keep their input."]
    pub inverse: Option<Kernel<'a, T>>,
}

struct Registers<T> {
    input: Vec<T>,
    output: Vec<T>,
}

impl<T: Copy + Default + Eq + BitXorAssign + Into<i64>> Registers<T> {
    fn apply(&mut self, stage: &Stage<T>, backward: bool) -> Result<(), Fault> {
        if let Some(inverse) = stage.inverse {
            let (src, dst, transform) = if backward {
                (&mut self.output, &mut self.input, inverse)
            } else {
                (&mut self.input, &mut self.output, stage.compute)
            };
            if dst.iter().any(|&v| v != T::default()) {
                return Err(Fault::NonZeroTarget);
            }
            let result = transform(src);
            if result.len() != dst.len() {
                return Err(Fault::Residual);
            }
            *dst = result;
            src.fill(T::default());
        } else {
            let result = (stage.compute)(&self.input);
            if result.len() != self.output.len() {
                return Err(Fault::Residual);
            }
            for (dst, value) in self.output.iter_mut().zip(result) {
                *dst ^= value;
            }
        }
        Ok(())
    }
}

#[doc = "A live frame. The inverse uses the same physical rings and the actual forward words."]
pub struct Frame<'a, T, O> {
    source: &'a [T],
    stages: &'a [Stage<'a, T>],
    schedule: Schedule,
    registers: Vec<Registers<T>>,
    rings: Vec<BoundedStream<T>>,
    lengths: Vec<usize>,
    forward: Stats,
    phase: Phase<O>,
}

type Sink<'a, T, O> = &'a dyn Fn(&[T]) -> O;

enum Phase<O> {
    Empty,
    Pending(O),
    Committed,
}

fn cleared<T: Copy + Default>(words: usize) -> Result<Vec<T>, Fault> {
    let mut values = Vec::new();
    values.try_reserve_exact(words).map_err(|_| Fault::Size)?;
    values.resize(words, T::default());
    Ok(values)
}

impl<'a, T: Copy + Default + Eq + BitXorAssign + Into<i64>, O> Frame<'a, T, O> {
    #[doc = "Validate token counts and reject unseeded cycles before allocation. The sink runs"]
    #[doc = "once on the scheduled consumer and must return its result without publishing it."]
    pub fn forward(
        ingress: Ingress<'a, T>,
        stages: &'a [Stage<'a, T>],
        sink_words: usize,
        schedule: Schedule,
        sink: impl Fn(&[T]) -> O,
    ) -> Result<Self, Error> {
        let Ingress::Source(source) = ingress else {
            return Err(Fault::Deadlock.into());
        };
        if stages.is_empty() || source.is_empty() || sink_words == 0 {
            return Err(Fault::InvalidInput.into());
        }
        let mut lengths = Vec::new();
        let mut words = source.len();
        for (i, stage) in stages.iter().enumerate() {
            if words != stage.reads || stage.writes == 0 {
                return Err(Fault::Residual.into());
            }
            let reads = if i == 0 { 0 } else { words };
            lengths.push(
                reads
                    .checked_add(1)
                    .and_then(|n| n.checked_add(stage.writes))
                    .ok_or(Fault::Size)?,
            );
            words = stage.writes;
        }
        if words != sink_words {
            return Err(Fault::Residual.into());
        }
        lengths.push(sink_words.checked_add(1).ok_or(Fault::Size)?);
        lengths
            .iter()
            .try_fold(0usize, |s, n| s.checked_add(*n))
            .ok_or(Fault::Size)?;
        let rings = stages
            .iter()
            .map(|_| BoundedStream::new(schedule.capacity))
            .collect::<Result<Vec<_>, _>>()?;
        let mut registers = Vec::new();
        for stage in stages {
            registers.push(Registers {
                input: cleared(stage.reads)?,
                output: cleared(stage.writes)?,
            });
        }
        registers[0].input.copy_from_slice(source);
        registers.push(Registers {
            input: cleared(words)?,
            output: Vec::new(),
        });
        let mut frame = Self {
            source,
            stages,
            schedule,
            registers,
            rings,
            lengths,
            forward: Stats {
                island_steps: 0,
                channels: Vec::new(),
            },
            phase: Phase::Empty,
        };
        frame.forward.island_steps = frame.drive(Some(&sink))?;
        for (ring, stage) in frame.rings.iter().zip(stages) {
            ring.verify_zero()?;
            if ring.stats().transfers != stage.writes {
                return Err(Fault::Residual.into());
            }
            frame.forward.channels.push(ring.stats());
        }
        Ok(frame)
    }

    fn drive(&mut self, sink: Option<Sink<T, O>>) -> Result<usize, Fault> {
        let backward = sink.is_none();
        let last = self.stages.len();
        if backward {
            self.lengths.reverse();
        }
        run_kahn(self.schedule.policy, &self.lengths, |rank, pc| {
            let i = if backward { last - rank } else { rank };
            let op = if backward {
                self.lengths[rank] - 1 - pc
            } else {
                pc
            };
            let reg = &mut self.registers[i];
            let reads = if i == 0 { 0 } else { self.stages[i - 1].writes };
            if op < reads {
                let src = &mut reg.input[op];
                if backward {
                    self.rings[i - 1].unrecv(src)
                } else {
                    self.rings[i - 1].recv(src)
                }
            } else if op == reads {
                if i == last {
                    mem::swap(&mut reg.input, &mut reg.output);
                    if let Some(compute) = sink {
                        self.phase = Phase::Pending(compute(&reg.output));
                    }
                } else {
                    reg.apply(&self.stages[i], backward)?;
                }
                Ok(())
            } else {
                let dst = &mut reg.output[op - reads - 1];
                if backward {
                    self.rings[i].unsend(dst)
                } else {
                    if !self.stages[i].link.accepts((*dst).into()) {
                        return Err(Fault::InvalidInput);
                    }
                    self.rings[i].send(dst)
                }
            }
        })
    }

    fn restore(&mut self) -> Result<(O, usize), Error> {
        if matches!(self.phase, Phase::Committed) {
            return Err(Error::CommitHorizon);
        }
        let Phase::Pending(output) = mem::replace(&mut self.phase, Phase::Empty) else {
            return Err(Fault::Residual.into());
        };
        let steps = self.drive(None)?;
        for (ring, stage) in self.rings.iter().zip(self.stages) {
            ring.verify_zero()?;
            if !ring.at_origin() || ring.stats().transfers != 2 * stage.writes {
                return Err(Fault::Residual.into());
            }
        }
        for (i, reg) in self.registers.iter().enumerate() {
            let correct = if i == 0 {
                reg.input == self.source
            } else {
                reg.input.iter().all(|&x| x == T::default())
            };
            if !correct || reg.output.iter().any(|&x| x != T::default()) {
                return Err(Fault::Restoration("application frame").into());
            }
        }
        Ok((output, steps))
    }

    #[doc = "Cancel publication and undo every endpoint operation and reversible kernel."]
    pub fn backward(&mut self) -> Result<usize, Error> {
        self.restore().map(|(_, steps)| steps)
    }

    #[doc = "Publish the sink result only after checking source restoration and zero scratch."]
    pub fn commit(&mut self) -> Result<Run<O>, Error> {
        let (output, backward_steps) = self.restore()?;
        self.phase = Phase::Committed;
        Ok(Run {
            output,
            stats: self.forward.clone(),
            links: self.stages.iter().map(|s| s.link).collect(),
            backward_steps,
        })
    }
}

pub(super) fn execute<T: Copy + Default + Eq + BitXorAssign + Into<i64>, O>(
    source: &[T],
    stages: &[Stage<T>],
    sink_words: usize,
    schedule: Schedule,
    sink: impl Fn(&[T]) -> O,
) -> Result<Run<O>, Error> {
    let mut frame = Frame::forward(Ingress::Source(source), stages, sink_words, schedule, sink)?;
    let result = frame.commit()?;
    if frame.backward() != Err(Error::CommitHorizon) {
        return Err(Fault::Restoration("commit horizon").into());
    }
    Ok(result)
}
