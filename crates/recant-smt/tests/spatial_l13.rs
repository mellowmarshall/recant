//! Fast non-Z3 configuration validation tests for Edition 2028 Law L13 bounded
//! SPSC FIFO certificates.

use recant_smt::spatial_l13_cert::{self as l13, FifoConfig, MAX_CAPACITY, mutants};

#[test]
fn law_l13_config_validation_fails_closed() {
    for bad in [
        FifoConfig::new(0),
        FifoConfig::new(MAX_CAPACITY + 1),
        FifoConfig::with_word_bits(2, 0),
        FifoConfig::with_word_bits(2, 65),
    ] {
        assert!(l13::send_unsend_involution(bad).is_err(), "{bad:?}");
        assert!(l13::recv_unrecv_involution(bad).is_err(), "{bad:?}");
        assert!(l13::disjoint_regions_commute(bad).is_err(), "{bad:?}");
        assert!(l13::spatial_isolation(bad).is_err(), "{bad:?}");
        assert!(l13::commit_horizon_irreversible(bad).is_err(), "{bad:?}");
        assert!(mutants::commit_injectivity_claim(bad).is_err(), "{bad:?}");
    }
    assert!(l13::kahn_send_recv_commute(FifoConfig::new(1)).is_err());
    assert!(mutants::corrupted_unsend_pointer(FifoConfig::new(1)).is_err());
    assert!(mutants::kahn_missing_nonfull_guard(FifoConfig::new(1)).is_err());
}
