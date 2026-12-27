use recant_spice::tank_schema::PHASES;

use super::SpatialError;

#[doc = "A rotation of the local tank waveforms. All loads are integer aJ."]
#[derive(Clone, Debug, PartialEq)]
pub struct Alignment {
    #[doc = "One phase index per island. Island zero is pinned."]
    pub offsets: Vec<usize>,
    #[doc = "Cluster load in each phase across the entire traversal."]
    pub phase_aj: Vec<u64>,
    #[doc = "Peak phase charge divided by mean phase charge."]
    pub papr: f64,
    #[doc = "Population standard deviation divided by the mean."]
    pub cv: f64,
}

#[doc = "Phase charges of each island before staggering."]
#[derive(Debug)]
pub struct PhaseLoads {
    rows: Vec<Vec<u64>>,
    total: u64,
}

fn rank(loads: &[u64]) -> (u64, u128) {
    let peak = *loads.iter().max().unwrap();
    let squares = loads.iter().map(|&x| u128::from(x).pow(2)).sum();
    (peak, squares)
}

fn add(loads: &mut [u64], row: &[u64], offset: usize) {
    let n = loads.len();
    for (i, &load) in row.iter().enumerate() {
        loads[(i + offset) % n] += load;
    }
}

impl PhaseLoads {
    pub(super) fn checked(rows: Vec<Vec<u64>>, total: u64) -> Result<Self, SpatialError> {
        if rows.is_empty() {
            return Err(SpatialError::EmptyTopology);
        }
        if total == 0
            || rows.iter().flatten().map(|&x| u128::from(x)).sum::<u128>() != u128::from(total)
        {
            return Err("invalid phase energy balance".to_owned().into());
        }
        Ok(Self { rows, total })
    }

    fn aggregate(&self, offsets: &[usize]) -> [u64; PHASES] {
        let mut loads = [0; PHASES];
        for (row, &offset) in self.rows.iter().zip(offsets) {
            add(&mut loads[..row.len()], row, offset);
        }
        loads
    }

    #[doc = "Compare a caller-supplied assignment under the same pinned origin."]
    pub fn evaluate(&self, offsets: &[usize]) -> Result<Alignment, SpatialError> {
        let n = self.rows[0].len();
        if offsets.len() != self.rows.len() || offsets[0] != 0 || offsets.iter().any(|&x| x >= n) {
            return Err("invalid island phase offsets".to_owned().into());
        }
        let phase_aj = self.aggregate(offsets)[..n].to_vec();
        if phase_aj.iter().sum::<u64>() != self.total {
            return Err("stagger changed cluster energy".to_owned().into());
        }
        let mean = self.total as f64 / n as f64;
        let variance = phase_aj
            .iter()
            .map(|&x| (x as f64 - mean).powi(2))
            .sum::<f64>()
            / n as f64;
        Ok(Alignment {
            offsets: offsets.to_vec(),
            papr: rank(&phase_aj).0 as f64 / mean,
            cv: variance.sqrt() / mean,
            phase_aj,
        })
    }

    #[doc = "Every tank starts in phase."]
    pub fn synchronous(&self) -> Result<Alignment, SpatialError> {
        self.evaluate(&vec![0; self.rows.len()])
    }

    #[doc = "Minimize peak, then sum of squares, then the offset vector. The
total is fixed, so integer comparison orders both ratios exactly. Search
all assignments through five islands. Above five, start at zero and keep
the best single-coordinate move in each of at most 16 sweeps."]
    pub fn optimize(&self) -> Result<Alignment, SpatialError> {
        let mut best = vec![0; self.rows.len()];
        if best.len() <= 5 {
            let n = self.rows[0].len();
            let mut score = rank(&self.aggregate(&best));
            let mut candidate = best.clone();
            for code in 1..n.pow(best.len() as u32 - 1) {
                let mut digits = code;
                for digit in candidate[1..].iter_mut().rev() {
                    *digit = digits % n;
                    digits /= n;
                }
                let trial = rank(&self.aggregate(&candidate));
                if trial < score {
                    best.copy_from_slice(&candidate);
                    score = trial;
                }
            }
        } else {
            self.descend(&mut best);
        }
        self.evaluate(&best)
    }

    fn descend(&self, offsets: &mut [usize]) {
        let n = self.rows[0].len();
        let loads = &mut self.aggregate(offsets)[..n];
        for _ in 0..16 {
            let mut changed = false;
            for (row, offset) in self.rows.iter().zip(&mut *offsets).skip(1) {
                for (i, &load) in row.iter().enumerate() {
                    loads[(i + *offset) % n] -= load;
                }
                let next = (0..n)
                    .min_by_key(|&trial| {
                        let mut candidate = [0; PHASES];
                        candidate[..n].copy_from_slice(loads);
                        add(&mut candidate[..n], row, trial);
                        rank(&candidate[..n])
                    })
                    .unwrap();
                add(loads, row, next);
                changed |= next != *offset;
                *offset = next;
            }
            if !changed {
                break;
            }
        }
    }
}
