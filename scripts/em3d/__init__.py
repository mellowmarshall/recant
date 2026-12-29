from .coil_catalog import (
    CORES,
    LITZ_AWG_MM,
    MATERIALS,
    CoreSpec,
    FerriteSpec,
    copper_sigma_s_per_m,
)
from .coil_fem import CoilDesign, CoilResult, check_rm_window_fit
from .coil_validate import (
    solve_coil_fem,
    validate_coil_datasheets,
    verify_coil_mesh_convergence,
)
from .export_v1 import SCHEMA_VERSION, build_resonator_export, write_resonator_export
from .fasthenry import (
    FastHenryResult,
    run_fasthenry,
    solve_air_solenoid_peec,
    solve_spiral_peec,
    solve_spiral_peec_sweep,
)
from .host_guard import HostTelemetry, check_host_load, safe_worker_count
from .htree_3d_em import HtreeCaseResult, analyze_htree_shielding
from .interposer_em import (
    InterposerCoilDesign,
    InterposerCoilResult,
    compare_glass_vs_silicon,
    solve_interposer_coil,
    solve_interposer_coil_sweep,
    verify_rf_mesh_convergence,
)
from .pipeline import run_engine2_pipeline
from .surrogate import SurrogateMetrics, train_surrogate
from .surrogate_clf import (
    StabilityMetrics,
    ThermalStabilityClassifier,
    train_stability_classifier,
)
from .surrogate_model import EnsembleSurrogate, PhysicsResidualSurrogate
from .thermal_3d_fem import (
    StackThermalDesign,
    StackThermalResult,
    solve_stack_thermal_fem,
)
from .thermal_validate import (
    validate_thermal_vs_1d_lumped,
    verify_thermal_mesh_convergence,
)

__all__ = [
    "CORES",
    "LITZ_AWG_MM",
    "MATERIALS",
    "CoreSpec",
    "FerriteSpec",
    "copper_sigma_s_per_m",
    "CoilDesign",
    "CoilResult",
    "check_rm_window_fit",
    "solve_coil_fem",
    "validate_coil_datasheets",
    "verify_coil_mesh_convergence",
    "SCHEMA_VERSION",
    "build_resonator_export",
    "write_resonator_export",
    "FastHenryResult",
    "run_fasthenry",
    "solve_air_solenoid_peec",
    "solve_spiral_peec",
    "solve_spiral_peec_sweep",
    "HostTelemetry",
    "check_host_load",
    "safe_worker_count",
    "HtreeCaseResult",
    "analyze_htree_shielding",
    "InterposerCoilDesign",
    "InterposerCoilResult",
    "compare_glass_vs_silicon",
    "solve_interposer_coil",
    "solve_interposer_coil_sweep",
    "verify_rf_mesh_convergence",
    "run_engine2_pipeline",
    "EnsembleSurrogate",
    "PhysicsResidualSurrogate",
    "SurrogateMetrics",
    "train_surrogate",
    "StabilityMetrics",
    "ThermalStabilityClassifier",
    "train_stability_classifier",
    "StackThermalDesign",
    "StackThermalResult",
    "solve_stack_thermal_fem",
    "validate_thermal_vs_1d_lumped",
    "verify_thermal_mesh_convergence",
]
