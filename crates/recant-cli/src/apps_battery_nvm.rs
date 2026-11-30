//! App 4's Tier-2 NVM write-endurance check (#54): each event commits its
//! log frame to a wear-leveled log region of Tier-2 NVM, one program of
//! every page the frame touches (no write buffering, so a frame survives
//! a brown-out) [I]. The same for Recant and Baseline A: the frame and the
//! rate set the wear, not the compute.
//!
//! Page programs per year = `f · year · ⌈frame / page⌉`; each page of the
//! region sees that over `region / page × wear-leveling` pages; the years
//! to wear-out are the rated endurance over a page's cycles per year.

use crate::apps_battery_power::YEAR_S;

/// The log region of Tier-2 NVM, bytes [I].
pub const LOG_REGION_BYTES: u64 = 64 * 1024;

/// The wear-leveling efficiency: the share of the region's pages that
/// share the wear evenly [I].
pub const WEAR_LEVELING: f64 = 0.8;

/// The mission lives every check is against, years [I].
pub const MISSION_YEARS: [f64; 2] = [5.0, 10.0];

/// The log frame header of every event: a 4-byte timestamp, a 2-byte
/// sequence number and a 2-byte app tag and flags [I].
pub const FRAME_HEADER_BYTES: u32 = 8;

/// A Tier-2 NVM technology class.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nvm {
    /// Its name.
    pub name: &'static str,
    /// Rated program/erase cycles per page [I].
    pub endurance: f64,
    /// The program unit, bytes [I].
    pub page_bytes: u32,
}

/// The NVM classes, least endurance first [I]: NOR Flash 1e5 cycles on
/// 256-byte pages; ReRAM 1e6 cycles on 32-byte lines; MRAM / FRAM 1e12
/// cycles on 4-byte words.
pub const NVMS: [Nvm; 3] = [
    Nvm {
        name: "NOR Flash",
        endurance: 1e5,
        page_bytes: 256,
    },
    Nvm {
        name: "ReRAM",
        endurance: 1e6,
        page_bytes: 32,
    },
    Nvm {
        name: "MRAM / FRAM",
        endurance: 1e12,
        page_bytes: 4,
    },
];

impl Nvm {
    /// The pages one frame of `frame_bytes` programs.
    pub fn pages_per_event(&self, frame_bytes: u32) -> u64 {
        u64::from(frame_bytes.div_ceil(self.page_bytes))
    }

    /// The pages of the log region that share the wear.
    pub fn leveled_pages(&self) -> f64 {
        (LOG_REGION_BYTES / u64::from(self.page_bytes)) as f64 * WEAR_LEVELING
    }

    /// Page programs per year at `hz`.
    pub fn writes_per_year(&self, frame_bytes: u32, hz: f64) -> f64 {
        hz * YEAR_S * self.pages_per_event(frame_bytes) as f64
    }

    /// The years until each leveled page reaches its rated endurance.
    pub fn years_to_wearout(&self, frame_bytes: u32, hz: f64) -> f64 {
        self.endurance * self.leveled_pages() / self.writes_per_year(frame_bytes, hz)
    }

    /// Whether the log outlives a mission of `years`.
    pub fn passes(&self, frame_bytes: u32, hz: f64, years: f64) -> bool {
        self.years_to_wearout(frame_bytes, hz) >= years
    }
}
