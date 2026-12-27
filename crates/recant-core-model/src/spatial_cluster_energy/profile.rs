use std::collections::BTreeMap;

use recant_spice::tank_schema::PHASES;

use super::{PhaseLoads, validate_phases};
use crate::front::READ_SE;
use crate::pipeline::CycleSnap;
use crate::spatial_cluster::{Execution, IslandRun, SpatialError};
use crate::tank::class_profile;
use crate::workload_suite::EnergyPoint;

#[doc = "Convert a finite nonnegative charge to the nearest whole aJ without saturation."]
pub fn attojoules(joules: f64) -> Result<u64, SpatialError> {
    let scaled = (joules * 1e18).round();
    if joules < 0.0 || !(0.0..u64::MAX as f64).contains(&scaled) {
        return Err("invalid energy in joules".to_owned().into());
    }
    Ok(scaled as u64)
}

#[doc = "A physical endpoint event on a drained island."]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    #[doc = "Channel in the topology."]
    pub channel: u32,
    #[doc = "True for a physical push, including an inverse receive."]
    pub launch: bool,
    #[doc = "Half the word cost at each endpoint [I], including conversions."]
    pub energy_aj: u64,
}

#[doc = "One observed clock, in local phase order before staggering."]
#[derive(Debug)]
pub struct CycleLoad<'a> {
    #[doc = "Live pipeline observation, including both lanes and EX subcycles."]
    pub sample: &'a CycleSnap,
    #[doc = "Event charges for IF, ID, EX, MEM and WB, in that order."]
    pub stages_aj: [u64; 5],
    #[doc = "Remaining clocked logic, held bits and data-bank hold."]
    pub floor_aj: u64,
    #[doc = "Transfer on this clock, absent on waits."]
    pub transfer: Option<Transfer>,
    #[doc = "All charges on the native eight ticks, in aJ."]
    pub ticks_aj: [u64; PHASES],
}

impl CycleLoad<'_> {
    #[doc = "Consecutive native ticks share one 2LAL phase. Each S2LAL tick is a phase."]
    pub fn phases(&self, count: usize) -> Result<impl Iterator<Item = u64> + '_, SpatialError> {
        validate_phases(count)?;
        if self
            .ticks_aj
            .iter()
            .try_fold(0_u64, |sum, &v| sum.checked_add(v))
            .is_none()
        {
            return Err("cycle energy overflow".to_owned().into());
        }
        Ok(self
            .ticks_aj
            .chunks_exact(PHASES / count)
            .map(|s| s.iter().sum()))
    }
}

#[doc = "One island across the full common interval, including stalls and alignment."]
#[derive(Debug)]
pub struct IslandProfile<'a> {
    #[doc = "Wall-clock order from the beginning of this direction."]
    pub cycles: Vec<CycleLoad<'a>>,
    #[doc = "Measured-front median-wire ledger, rounded once for this island."]
    pub compute_aj: u64,
}

#[doc = "A checked traversal priced at the first 10 MHz recovery point."]
#[derive(Debug)]
pub struct Profile<'a> {
    #[doc = "Local phase trains in declaration order."]
    pub islands: Vec<IslandProfile<'a>>,
    #[doc = "Total of the original ledger rows and link charges in aJ."]
    pub total_aj: u64,
}

fn share(total: u64, count: u64, i: u64) -> u64 {
    total / count + u64::from(i < total % count)
}

struct Rates {
    memory: u64,
    read: u64,
    write: u64,
    pass: u64,
}

impl Rates {
    fn committed() -> Result<Self, SpatialError> {
        let (p, fp) = Execution::energy_prices()?;
        let eta = p.etas()[0];
        let select = fp.ts_sel.0.price(eta, p.r.0) - fp.ts_unsel.0.price(eta, p.r.0);
        Ok(Self {
            memory: attojoules(p.memory_class().0)?,
            read: attojoules(select + READ_SE as f64 * fp.bl_read.0.price(eta, p.r.0))?,
            write: attojoules(select)?,
            pass: attojoules(p.pass_at(eta).0)?,
        })
    }

    fn island<'a>(
        &self,
        run: &'a IslandRun,
        point: &EnergyPoint,
        links: &BTreeMap<u32, u64>,
    ) -> Result<IslandProfile<'a>, SpatialError> {
        let e = run.events();
        let compute_aj = attojoules(point.measured.total_j.0)?;
        let variable = (e.fetches + e.mem_accesses) * self.memory
            + (e.id_reads + e.wb_uncomputes) * self.read
            + e.rf_writes * self.write;
        let clocked = compute_aj
            .checked_sub(variable)
            .ok_or_else(|| "event charges exceed ledger".to_owned())?;
        let f = &point.ledger.front;
        let decode = attojoules((f.id.0 + f.eq.0 + f.pc_add.0 + f.decoders.0) / e.cycles as f64)?;
        let mut cycles = Vec::with_capacity(run.samples().len());
        for (i, sample) in run.samples().iter().enumerate() {
            let budget = share(clocked, e.cycles, i as u64);
            let mut ticks = [0; PHASES];
            let fetch = self.memory * u64::from(sample.if_fetches);
            ticks[0] += fetch;
            let id_logic = if sample.id_decodes > 0 { decode } else { 0 };
            let id = id_logic + self.read * u64::from(sample.id_reads);
            ticks[PHASES / 2] += id;
            let ex = self.execute(sample, &mut ticks);
            let mem = if sample.mem_ticks == 0 {
                0
            } else {
                self.memory
            };
            for (t, tick) in ticks.iter_mut().take(sample.mem_ticks.into()).enumerate() {
                *tick += share(mem, sample.mem_ticks.into(), t as u64);
            }
            let wb = self.write * u64::from(sample.wb_writes)
                + self.read * u64::from(sample.wb_uncomputes);
            ticks[PHASES - 1] += wb;
            let floor_aj = budget
                .checked_sub(id_logic + ex)
                .ok_or_else(|| "clocked load exceeded".to_owned())?;
            for (t, tick) in ticks.iter_mut().enumerate() {
                *tick += share(floor_aj, PHASES as u64, ((i + t) % PHASES) as u64);
            }
            cycles.push(CycleLoad {
                sample,
                stages_aj: [fetch, id, ex, mem, wb],
                floor_aj,
                transfer: None,
                ticks_aj: ticks,
            });
        }
        for &(cycle, channel, launch) in &run.transfers {
            let row = &mut cycles[cycle as usize - 1];
            let energy_aj = links[&channel];
            row.transfer = Some(Transfer {
                channel,
                launch,
                energy_aj,
            });
            row.ticks_aj[if launch { PHASES - 1 } else { 0 }] += energy_aj;
        }
        Ok(IslandProfile { cycles, compute_aj })
    }

    fn execute(&self, sample: &CycleSnap, ticks: &mut [u64; PHASES]) -> u64 {
        let mut ex = 0;
        for (k, lanes) in sample.ex_ops.iter().enumerate() {
            for &class in lanes.iter().flatten() {
                let (_, duration) = class_profile(class);
                let start = k * PHASES;
                let width = (duration as usize).saturating_sub(start);
                for (t, tick) in ticks.iter_mut().take(width).enumerate() {
                    let charge = share(self.pass, duration.into(), (start + t) as u64);
                    *tick += charge;
                    ex += charge;
                }
            }
        }
        ex
    }
}

impl<'a> Profile<'a> {
    #[doc = "Use the checked execution's own clocked ledger. Move active ID and EX
charges out of that cycle's uniform floor. ID pulses once per occupied decode
clock, EX once per non-control operation across its class latency. IF and MEM
use the memory class. ID and WB use incremental selected-row and read prices.
A link pulses on the launch and delivery edges. All timing assignments are [I]."]
    pub fn capture(run: &'a Execution<'_>) -> Result<Self, SpatialError> {
        let energy = run.energy()?;
        let rates = Rates::committed()?;
        let mut total = energy.interconnect_fj * 1000;
        let mut links = BTreeMap::new();
        for link in energy.bridges {
            if link.words > 0 {
                links.insert(link.id, (link.total_fj() * 500 / link.words as u128) as u64);
            }
        }
        let mut islands = Vec::with_capacity(run.islands().len());
        for (island, point) in run.islands().iter().zip(&energy.islands) {
            let profile = rates.island(island, point, &links)?;
            total += u128::from(profile.compute_aj);
            islands.push(profile);
        }
        let total_aj = u64::try_from(total).map_err(|_| "cluster exceeds aJ range".to_owned())?;
        Ok(Self { islands, total_aj })
    }

    #[doc = "Sum phase loads across clocks and check against the independent ledger."]
    pub fn loads(&self, count: usize) -> Result<PhaseLoads, SpatialError> {
        validate_phases(count)?;
        let mut rows = Vec::with_capacity(self.islands.len());
        for island in &self.islands {
            let mut row = vec![0u64; count];
            for cycle in &island.cycles {
                for (slot, charge) in row.iter_mut().zip(cycle.phases(count)?) {
                    *slot = slot
                        .checked_add(charge)
                        .ok_or_else(|| "phase energy overflow".to_owned())?;
                }
            }
            rows.push(row);
        }
        PhaseLoads::checked(rows, self.total_aj)
    }
}
