from __future__ import annotations

import math
from dataclasses import dataclass

CU_SIGMA_20C = 5.80e7
ALPHA_CU_PER_K = 0.00393


def copper_sigma_s_per_m(temp_c: float) -> float:
    return CU_SIGMA_20C / (1.0 + ALPHA_CU_PER_K * (temp_c - 20.0))


@dataclass(frozen=True)
class FerriteSpec:
    name: str
    vendor: str
    family: str
    availability: str
    mu_i: float
    tan_delta_over_mui_1mhz: float
    tan_delta_over_mui_1mhz_worst: float
    tan_delta_over_mui_3mhz: float
    tan_delta_over_mui_10mhz: float
    b_sat_t: float
    rho_ohm_m: float
    cm_steinmetz: float
    alpha_f: float
    beta_b: float
    temp_opt_c: float
    temp_quad_coeff: float
    mu_tempco_per_k: float

    def tan_delta_over_mui(self, freq_hz: float, worst_case: bool = False) -> float:
        f_mhz = max(0.1, freq_hz * 1.0e-6)
        base_1m = (
            self.tan_delta_over_mui_1mhz_worst
            if worst_case
            else self.tan_delta_over_mui_1mhz
        )
        if f_mhz <= 1.0:
            return base_1m * (f_mhz**0.45)
        if f_mhz <= 3.0:
            t = math.log(f_mhz) / math.log(3.0)
            return base_1m * (
                (self.tan_delta_over_mui_3mhz / max(base_1m, 1.0e-12)) ** t
            )
        t = math.log(f_mhz / 3.0) / math.log(10.0 / 3.0)
        return self.tan_delta_over_mui_3mhz * (
            (self.tan_delta_over_mui_10mhz / max(self.tan_delta_over_mui_3mhz, 1.0e-12))
            ** t
        )

    def mu_at_temp(self, temp_c: float) -> float:
        return max(1.0, self.mu_i * (1.0 + self.mu_tempco_per_k * (temp_c - 25.0)))

    def temp_loss_factor(self, temp_c: float) -> float:
        dt = temp_c - self.temp_opt_c
        return max(0.45, 1.0 + self.temp_quad_coeff * dt * dt)


@dataclass(frozen=True)
class CoreSpec:
    name: str
    kind: str
    r_post_mm: float
    r_win_out_mm: float
    r_outer_mm: float
    h_win_mm: float
    h_total_mm: float
    bobbin_wall_mm: float
    ve_mm3: float
    le_mm: float
    ae_mm2: float
    footprint_mm2: float
    r_th_core_k_per_w: float
    outer_leg_fill: float = 1.0
    max_gap_mm: float = 2.0
    published_al_3f4_nh: float = 0.0
    mating_gap_mm: float = 0.008

    @property
    def bobbin_r_in_mm(self) -> float:
        return self.r_post_mm + self.bobbin_wall_mm

    @property
    def bobbin_r_out_mm(self) -> float:
        return self.r_win_out_mm - 0.35

    @property
    def bobbin_h_mm(self) -> float:
        return self.h_win_mm - 2.0 * self.bobbin_wall_mm

    def usable_bobbin_h_mm(self, sections: int) -> float:
        flange_mm = 0.80 * max(0, sections - 1)
        return max(1.0, self.bobbin_h_mm - flange_mm)


MATERIALS: dict[str, FerriteSpec] = {
    "fair_rite_67": FerriteSpec(
        name="fair_rite_67",
        vendor="Fair-Rite",
        family="NiZn",
        availability="custom_rm_or_toroid_grade",
        mu_i=40.0,
        tan_delta_over_mui_1mhz=180.0e-6,
        tan_delta_over_mui_1mhz_worst=180.0e-6,
        tan_delta_over_mui_3mhz=95.0e-6,
        tan_delta_over_mui_10mhz=50.0e-6,
        b_sat_t=0.23,
        rho_ohm_m=1.0e6,
        cm_steinmetz=2.4e-5,
        alpha_f=1.65,
        beta_b=2.45,
        temp_opt_c=40.0,
        temp_quad_coeff=1.2e-5,
        mu_tempco_per_k=8.0e-4,
    ),
    "ferroxcube_4c65": FerriteSpec(
        name="ferroxcube_4c65",
        vendor="Ferroxcube",
        family="NiZn",
        availability="custom_rm_or_toroid_grade",
        mu_i=125.0,
        tan_delta_over_mui_1mhz=65.0e-6,
        tan_delta_over_mui_1mhz_worst=80.0e-6,
        tan_delta_over_mui_3mhz=80.0e-6,
        tan_delta_over_mui_10mhz=130.0e-6,
        b_sat_t=0.38,
        rho_ohm_m=1.0e5,
        cm_steinmetz=1.5e-5,
        alpha_f=1.70,
        beta_b=2.50,
        temp_opt_c=50.0,
        temp_quad_coeff=1.5e-5,
        mu_tempco_per_k=6.0e-4,
    ),
    "ferroxcube_3f4": FerriteSpec(
        name="ferroxcube_3f4",
        vendor="Ferroxcube",
        family="MnZn",
        availability="standard_rm_stock",
        mu_i=900.0,
        tan_delta_over_mui_1mhz=45.0e-6,
        tan_delta_over_mui_1mhz_worst=60.0e-6,
        tan_delta_over_mui_3mhz=140.0e-6,
        tan_delta_over_mui_10mhz=420.0e-6,
        b_sat_t=0.41,
        rho_ohm_m=10.0,
        cm_steinmetz=3.08e-9,
        alpha_f=2.88,
        beta_b=2.40,
        temp_opt_c=95.0,
        temp_quad_coeff=1.6e-4,
        mu_tempco_per_k=2.0e-3,
    ),
    "air": FerriteSpec(
        name="air",
        vendor="Air",
        family="Air",
        availability="standard_air_former",
        mu_i=1.0,
        tan_delta_over_mui_1mhz=0.0,
        tan_delta_over_mui_1mhz_worst=0.0,
        tan_delta_over_mui_3mhz=0.0,
        tan_delta_over_mui_10mhz=0.0,
        b_sat_t=10.0,
        rho_ohm_m=1.0e18,
        cm_steinmetz=0.0,
        alpha_f=1.0,
        beta_b=2.0,
        temp_opt_c=25.0,
        temp_quad_coeff=0.0,
        mu_tempco_per_k=0.0,
    ),
}


CORES: dict[str, CoreSpec] = {
    "RM6I": CoreSpec(
        name="RM6I",
        kind="rm_ferrite",
        r_post_mm=3.20,
        r_win_out_mm=6.20,
        r_outer_mm=7.45,
        h_win_mm=8.00,
        h_total_mm=12.40,
        bobbin_wall_mm=0.80,
        ve_mm3=1090.0,
        le_mm=29.2,
        ae_mm2=37.0,
        footprint_mm2=14.7 * 14.7,
        r_th_core_k_per_w=46.0,
        outer_leg_fill=0.575,
        max_gap_mm=1.60,
        published_al_3f4_nh=1250.0,
        mating_gap_mm=0.004,
    ),
    "RM8I": CoreSpec(
        name="RM8I",
        kind="rm_ferrite",
        r_post_mm=4.275,
        r_win_out_mm=8.50,
        r_outer_mm=10.10,
        h_win_mm=10.80,
        h_total_mm=16.40,
        bobbin_wall_mm=0.95,
        ve_mm3=2440.0,
        le_mm=38.4,
        ae_mm2=63.0,
        footprint_mm2=19.7 * 19.7,
        r_th_core_k_per_w=31.0,
        outer_leg_fill=0.590,
        max_gap_mm=2.20,
        published_al_3f4_nh=1700.0,
        mating_gap_mm=0.004,
    ),
    "RM10I": CoreSpec(
        name="RM10I",
        kind="rm_ferrite",
        r_post_mm=5.45,
        r_win_out_mm=10.60,
        r_outer_mm=12.45,
        h_win_mm=12.40,
        h_total_mm=18.60,
        bobbin_wall_mm=1.05,
        ve_mm3=4310.0,
        le_mm=44.6,
        ae_mm2=96.6,
        footprint_mm2=24.7 * 24.7,
        r_th_core_k_per_w=24.0,
        outer_leg_fill=0.560,
        max_gap_mm=2.80,
        published_al_3f4_nh=2150.0,
        mating_gap_mm=0.004,
    ),
    "AIR_SOLENOID": CoreSpec(
        name="AIR_SOLENOID",
        kind="air_solenoid",
        r_post_mm=6.0,
        r_win_out_mm=14.0,
        r_outer_mm=14.0,
        h_win_mm=14.0,
        h_total_mm=14.0,
        bobbin_wall_mm=0.5,
        ve_mm3=0.0,
        le_mm=14.0,
        ae_mm2=math.pi * 36.0,
        footprint_mm2=256.0,
        r_th_core_k_per_w=38.0,
        max_gap_mm=0.0,
    ),
}


LITZ_AWG_MM: dict[int, float] = {
    30: 0.2546,
    34: 0.1601,
    38: 0.1007,
    40: 0.0799,
    42: 0.0633,
    44: 0.0502,
    46: 0.0398,
    48: 0.0315,
}
