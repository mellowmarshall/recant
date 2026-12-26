use super::trace_state::Observer;
use super::*;
use crate::eval::apply;

impl<'c, 'm> Act<'c, 'm> {
    /// Start `p` with fuel `fuel` (none: `SFuel` at once), entering its
    /// first block in direction `dir`.
    pub(super) fn start(
        p: &'m Proc,
        info: &'c ProcInfo,
        dir: Dir,
        fuel: u32,
        budget: u32,
        args: Vec<Cell>,
        reused: Option<Env>,
    ) -> Result<Self, Stop> {
        if fuel == 0 {
            return Err(Stop::Fuel);
        }
        let block = match dir {
            Dir::Forward => info.begin,
            Dir::Backward => info.end,
        };
        let hint = if info.block_touched.iter().all(Option::is_some) {
            32
        } else {
            args.len()
        };
        let env = reused
            .filter(Env::is_empty)
            .unwrap_or_else(|| Env::new(info.value_cap, hint));
        let mut a = Act {
            p,
            info,
            dir,
            fuel,
            budget,
            env,
            scratch: args,
            loops: Vec::new(),
            block,
            pc: 0,
            waiting: &NO_VALUES,
            waiting_slots: None,
            uncalled: false,
            proc: None,
        };
        a.enter(None)?;
        Ok(a)
    }

    /// The fuel of the code the run is at.
    fn here(&self) -> u32 {
        self.fuel.saturating_sub(self.loops.len() as u32)
    }

    /// Enter the current block at its head by label `via` (none for the
    /// procedure's start) with the words in `self.scratch`.
    fn enter(&mut self, via: Option<Label>) -> Result<(), Stop> {
        let (head, _) = invert::oriented(&self.p.blocks[self.block], self.dir);
        self.pc = 0;
        self.put_link(head.values())?;
        let Link::Fork(f) = head else {
            return Ok(());
        };
        let first = via == Some(f.labels[0]);
        if self.truth(&f.cond)? != first {
            return Err(Stop::Assert);
        }
        if f.region != Region::Loop {
            return Ok(());
        }
        if first {
            let budget = match self.loops.is_empty() {
                true => self.budget,
                false => self.here(),
            };
            self.loops.push(Frame {
                budget,
                left: budget,
                returns: 0,
            });
            if self.here() == 0 {
                return Err(Stop::Fuel);
            }
        } else if let Some(l) = self.loops.last_mut() {
            // Each return to the top spent one unit of the loop's budget, so
            // the returns can never pass it. Past it, budget accounting is
            // broken: fail at once, never loop without bound.
            l.returns += 1;
            assert!(
                l.returns <= l.budget,
                "loop return {} passes the loop's budget {}: budget accounting is broken",
                l.returns,
                l.budget
            );
        }
        Ok(())
    }

    /// Run on to the next call or to the end of the procedure; `steps`
    /// counts each instruction and each block end run, and `seen` is
    /// shown each.
    pub(super) fn step(
        &mut self,
        c: &'c Checked<'m>,
        effects: &mut Effects<'_>,
        pool: &mut [Option<Env>],
        steps: &mut (u64, u64),
        (snap, observer): (&mut Option<&mut Before>, &mut impl Observer),
        seen: &mut impl FnMut(Seen<'_>),
    ) -> Result<Step<'c, 'm>, (Stop, Site)> {
        loop {
            if steps.0 >= steps.1 {
                return Err((Stop::Fuel, bounded::next_site(self)));
            }
            steps.0 += 1;
            let block = &self.p.blocks[self.block];
            let k = self.pc;
            if k < block.body.len() {
                self.pc += 1;
                let k = match self.dir {
                    Dir::Forward => k,
                    Dir::Backward => block.body.len() - 1 - k,
                };
                let i = Oriented::of(&block.body[k], self.dir);
                if let Some(b) = snap.as_deref_mut() {
                    b.keep(self, &effects.mem, Some(i));
                }
                observer.before(self, Ran::Instr(i), Site::Instr(self.block, k), steps.0);
                seen(Seen {
                    ran: Ran::Instr(i),
                    uncalled: self.uncalled,
                    proc: self.proc,
                    depth: 0,
                    site: Site::Instr(self.block, k),
                });
                if let Some(callee) = self
                    .instr(c, effects, pool, i, observer)
                    .map_err(|e| (e, Site::Instr(self.block, k)))?
                {
                    return Ok(Step::Call(callee));
                }
                observer.after(self, effects);
                continue;
            }
            let (_, tail) = invert::oriented(block, self.dir);
            if let Some(b) = snap.as_deref_mut() {
                b.keep(self, &effects.mem, None);
            }
            let site = match self.dir {
                Dir::Forward => Site::Tail(self.block),
                Dir::Backward => Site::Head(self.block),
            };
            let at = |err| (err, site);
            observer.before(self, Ran::End(tail), site, steps.0);
            seen(Seen {
                ran: Ran::End(tail),
                uncalled: self.uncalled,
                proc: self.proc,
                depth: 0,
                site,
            });
            let label = match tail {
                Link::Ends(vs) => {
                    return self
                        .take_link(vs)
                        .map(|()| Step::Return(std::mem::take(&mut self.scratch)))
                        .map_err(at);
                }
                Link::Jump(l, _) => *l,
                Link::Fork(f) => {
                    let cond = self.truth(&f.cond).map_err(at)?;
                    if f.region == Region::Loop {
                        match (cond, self.loops.last_mut()) {
                            (true, _) => drop(self.loops.pop()),
                            (false, Some(Frame { left: 0, .. }) | None) => {
                                return Err(at(Stop::Fuel));
                            }
                            (false, Some(l)) => l.left -= 1,
                        }
                    }
                    f.labels[usize::from(!cond)]
                }
            };
            self.take_link(tail.values()).map_err(at)?;
            let next = match self.dir {
                Dir::Forward => self.info.heads.get(&label),
                Dir::Backward => self.info.tails.get(&label),
            };
            self.block = *next.ok_or_else(|| at(Stop::Check))?;
            let site = match self.dir {
                Dir::Forward => Site::Head(self.block),
                Dir::Backward => Site::Tail(self.block),
            };
            self.enter(Some(label)).map_err(|e| (e, site))?;
        }
    }

    pub(super) fn last_instr(&self) -> Site {
        let body_len = self.p.blocks[self.block].body.len();
        Site::Instr(
            self.block,
            match self.dir {
                Dir::Forward => self.pc - 1,
                Dir::Backward => body_len - self.pc,
            },
        )
    }

    /// Run an instruction; a call gives the callee's activation.
    fn instr(
        &mut self,
        c: &'c Checked<'m>,
        effects: &mut Effects<'_>,
        pool: &mut [Option<Env>],
        i: Oriented<'m>,
        observer: &mut impl Observer,
    ) -> Result<Option<Act<'c, 'm>>, Stop> {
        match i {
            Oriented::Update { op, dst, src, e } => {
                // a read of the source is `SCheck`, as a read of a value
                // that is not live; the source must be live (SCheck), then
                // unparked, as every value e reads (SParked)
                let k = self.word_of(e, src)?;
                let h = self.take(src)?;
                self.put(dst, Cell::live(apply(op, h.w, k)))?;
            }
            Oriented::Swap { dst, src } => {
                // core.bend's swap is x ^= y; y ^= x; x ^= y: its first
                // update stops with SParked if either is parked
                let (a, b) = (self.take(src.0)?, self.take(src.1)?);
                if a.park.is_some() || b.park.is_some() {
                    return Err(Stop::Parked);
                }
                self.put(dst.0, b)?;
                self.put(dst.1, a)?;
            }
            Oriented::Mem { op, dst, src, addr } => {
                let a = self.word_of(addr, src)?;
                let x = self.take(src)?;
                let cell = store::mem(op, x, a, &mut effects.mem)?;
                observer.memory(op, a);
                self.put(dst, cell)?;
            }
            Oriented::Flag { op, dst, src } => {
                let x = self.take(src)?;
                self.put(dst, store::flag(op, x, effects.streams)?)?;
            }
            Oriented::Call {
                dir,
                proc,
                args,
                results,
            } => {
                let (Some(p), Some(info)) = (c.module.procs.get(proc), c.procs.get(proc)) else {
                    return Err(Stop::Check);
                };
                let ws = self.prepare_call(&info.active_slots, args, results)?;
                let fuel = self.here().saturating_sub(1);
                let reused = pool.get_mut(proc).and_then(Option::take);
                return Act::start(p, info, dir, fuel, fuel, ws, reused).map(|mut a| {
                    a.proc = Some(proc);
                    Some(a)
                });
            }
        }
        Ok(None)
    }
}
