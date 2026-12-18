//! A local freshness receipt, not authentication of the LAN device.
use std::{
    hash::{BuildHasher, RandomState},
    sync::LazyLock,
};

static KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);

pub fn receipt(ip: &str, name: &str, sources: &[u64], epoch: u64) -> String {
    format!("{:016x}", KEY.hash_one((epoch, ip, name, sources)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_is_bound_to_power_epoch_address_and_observation() {
        let original = receipt("192.168.2.20", "REDMI G Pro 27U", &[29, 23, 24], 1);
        assert_eq!(original, receipt("192.168.2.20", "REDMI G Pro 27U", &[29, 23, 24], 1));
        assert_ne!(original, receipt("192.168.2.20", "REDMI G Pro 27U", &[29, 23, 24], 2));
        assert_ne!(original, receipt("192.168.2.21", "REDMI G Pro 27U", &[29, 23, 24], 1));
        assert_ne!(original, receipt("192.168.2.20", "REDMI G Pro 27U 2", &[29, 23, 24], 1));
        assert_ne!(original, receipt("192.168.2.20", "REDMI G Pro 27U", &[29, 23], 1));
    }
}
