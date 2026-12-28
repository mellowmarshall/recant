#![doc = "Canonical dual-node R4LAL-v2 and matched static CMOS reference presets for GF180MCU and ASAP7 7 nm."]

use super::cmos_cells::CmosRefSpec;
use super::spec::{AluCell, ClockArchitecture, Corner, ProcessNode, V2Spec};

impl V2Spec {
    #[doc = "GF180MCU autonomous 1.0 MHz Q=80 R4LAL-Q2 signoff preset (M=128)."]
    pub fn gf180_q2_auto_q80() -> Self {
        Self {
            label: "gf180_q2_1mhz_q80".into(),
            node: ProcessNode::Gf180mcu,
            cell: AluCell::Q2Fredkin,
            corner: Corner::Typical,
            clock: ClockArchitecture::AutonomousStar {
                tank_q: 80.0,
                srf_hz: Some(25.0e6),
                pilot_copies: 128,
                pilot_pmos_scale: 3,
                assist_units: 0,
                inductor_mismatch: [0.0; 4],
                boot_frac: 0.173,
                toff_frac: 0.207,
            },
            vdd_v: 1.9,
            freq_hz: 1.0e6,
            copies: 128,
            init_word: 5,
            c_wire_ff: 5.0,
            total_cycles: 44,
            measure_start_cycle: 30,
            measure_end_cycle: 39,
            steps_per_cycle: 230,
        }
    }

    #[doc = "GF180MCU autonomous 2.0 MHz Q=250 native R4LAL-XOR2 preset (M=512)."]
    pub fn gf180_xor2_auto_q250() -> Self {
        Self {
            label: "gf180_xor2_2mhz_q250".into(),
            node: ProcessNode::Gf180mcu,
            cell: AluCell::Xor2Cnot,
            corner: Corner::Typical,
            clock: ClockArchitecture::AutonomousStar {
                tank_q: 250.0,
                srf_hz: Some(25.0e6),
                pilot_copies: 512,
                pilot_pmos_scale: 3,
                assist_units: 0,
                inductor_mismatch: [0.0; 4],
                boot_frac: 0.173,
                toff_frac: 0.207,
            },
            vdd_v: 1.9,
            freq_hz: 2.0e6,
            copies: 512,
            init_word: 2,
            c_wire_ff: 5.0,
            total_cycles: 44,
            measure_start_cycle: 30,
            measure_end_cycle: 39,
            steps_per_cycle: 230,
        }
    }

    #[doc = "GF180MCU autonomous 2.0 MHz Q=250 2-TG-depth joint-symbol Cuccaro MAJ preset (M=512)."]
    pub fn gf180_maj_auto_q250() -> Self {
        Self {
            label: "gf180_maj_2mhz_q250".into(),
            node: ProcessNode::Gf180mcu,
            cell: AluCell::CuccaroMaj,
            corner: Corner::Typical,
            clock: ClockArchitecture::AutonomousStar {
                tank_q: 250.0,
                srf_hz: Some(25.0e6),
                pilot_copies: 512,
                pilot_pmos_scale: 3,
                assist_units: 0,
                inductor_mismatch: [0.0; 4],
                boot_frac: 0.173,
                toff_frac: 0.207,
            },
            vdd_v: 1.9,
            freq_hz: 2.0e6,
            copies: 512,
            init_word: 6,
            c_wire_ff: 5.0,
            total_cycles: 44,
            measure_start_cycle: 28,
            measure_end_cycle: 40,
            steps_per_cycle: 230,
        }
    }

    #[doc = "ASAP7 7 nm 1.0 GHz Q=60 autonomous R4LAL-Q2 preset (M=1024, unassisted free)."]
    pub fn asap7_q2_1ghz_q60() -> Self {
        Self {
            label: "asap7_q2_1ghz_q60".into(),
            node: ProcessNode::Asap7,
            cell: AluCell::Q2Fredkin,
            corner: Corner::Typical,
            clock: ClockArchitecture::AutonomousStar {
                tank_q: 60.0,
                srf_hz: None,
                pilot_copies: 512,
                pilot_pmos_scale: 2,
                assist_units: 0,
                inductor_mismatch: [0.0; 4],
                boot_frac: 0.173,
                toff_frac: 0.210,
            },
            vdd_v: 0.70,
            freq_hz: 1.0e9,
            copies: 1024,
            init_word: 5,
            c_wire_ff: 0.5,
            total_cycles: 30,
            measure_start_cycle: 14,
            measure_end_cycle: 23,
            steps_per_cycle: 160,
        }
    }

    #[doc = "ASAP7 7 nm 1.0 GHz Q=60 autonomous native R4LAL-XOR2 preset (M=1024, unassisted free)."]
    pub fn asap7_xor2_1ghz_q60() -> Self {
        Self {
            label: "asap7_xor2_1ghz_q60".into(),
            node: ProcessNode::Asap7,
            cell: AluCell::Xor2Cnot,
            corner: Corner::Typical,
            clock: ClockArchitecture::AutonomousStar {
                tank_q: 60.0,
                srf_hz: None,
                pilot_copies: 512,
                pilot_pmos_scale: 2,
                assist_units: 0,
                inductor_mismatch: [0.0; 4],
                boot_frac: 0.173,
                toff_frac: 0.210,
            },
            vdd_v: 0.70,
            freq_hz: 1.0e9,
            copies: 1024,
            init_word: 2,
            c_wire_ff: 0.5,
            total_cycles: 30,
            measure_start_cycle: 14,
            measure_end_cycle: 23,
            steps_per_cycle: 160,
        }
    }

    #[doc = "ASAP7 7 nm 2.0 GHz Q=60 autonomous native R4LAL-XOR2 preset (M=1024, assisted)."]
    pub fn asap7_xor2_2ghz_q60() -> Self {
        Self {
            label: "asap7_xor2_2ghz_q60".into(),
            node: ProcessNode::Asap7,
            cell: AluCell::Xor2Cnot,
            corner: Corner::Typical,
            clock: ClockArchitecture::AutonomousStar {
                tank_q: 60.0,
                srf_hz: None,
                pilot_copies: 512,
                pilot_pmos_scale: 2,
                assist_units: 120,
                inductor_mismatch: [0.0; 4],
                boot_frac: 0.173,
                toff_frac: 0.210,
            },
            vdd_v: 0.70,
            freq_hz: 2.0e9,
            copies: 1024,
            init_word: 2,
            c_wire_ff: 0.5,
            total_cycles: 30,
            measure_start_cycle: 14,
            measure_end_cycle: 23,
            steps_per_cycle: 160,
        }
    }
}

impl CmosRefSpec {
    #[doc = "Matched 1.20 V 1.0 MHz GF180MCU static CMOS reference for the given primitive."]
    pub fn gf180_1p2v(cell: AluCell) -> Self {
        Self {
            label: format!("gf180_{}_cmos_1p2v_1mhz", cell.slug()),
            node: ProcessNode::Gf180mcu,
            cell,
            corner: Corner::Typical,
            vdd_v: 1.2,
            freq_hz: 1.0e6,
            c_wire_ff: 5.0,
        }
    }

    #[doc = "Matched 1.20 V 2.0 MHz GF180MCU static CMOS reference for the given primitive."]
    pub fn gf180_1p2v_2mhz(cell: AluCell) -> Self {
        Self {
            label: format!("gf180_{}_cmos_1p2v_2mhz", cell.slug()),
            node: ProcessNode::Gf180mcu,
            cell,
            corner: Corner::Typical,
            vdd_v: 1.2,
            freq_hz: 2.0e6,
            c_wire_ff: 5.0,
        }
    }

    #[doc = "Matched 0.70 V 1.0 GHz ASAP7 LVT static CMOS reference for the given primitive."]
    pub fn asap7_1ghz(cell: AluCell) -> Self {
        Self {
            label: format!("asap7_{}_cmos_1ghz", cell.slug()),
            node: ProcessNode::Asap7,
            cell,
            corner: Corner::Typical,
            vdd_v: 0.70,
            freq_hz: 1.0e9,
            c_wire_ff: 0.5,
        }
    }

    #[doc = "Matched 0.70 V 2.0 GHz ASAP7 LVT static CMOS reference for the given primitive."]
    pub fn asap7_2ghz(cell: AluCell) -> Self {
        Self {
            label: format!("asap7_{}_cmos_2ghz", cell.slug()),
            node: ProcessNode::Asap7,
            cell,
            corner: Corner::Typical,
            vdd_v: 0.70,
            freq_hz: 2.0e9,
            c_wire_ff: 0.5,
        }
    }
}
