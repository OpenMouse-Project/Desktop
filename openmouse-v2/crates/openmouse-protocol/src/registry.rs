use crate::{DeviceDriver, drivers};

pub struct DriverRegistry { drivers: Vec<Box<dyn DeviceDriver>> }

impl DriverRegistry {
    pub fn new() -> Self { Self { drivers: Vec::new() } }
    pub fn register(&mut self, driver: Box<dyn DeviceDriver>) { self.drivers.push(driver); }
    pub fn len(&self) -> usize { self.drivers.len() }
    pub fn is_empty(&self) -> bool { self.drivers.is_empty() }

    pub fn matching(&self, vid: u16, pid: u16, product: &str) -> Vec<&dyn DeviceDriver> {
        let mut scored: Vec<(u32, &dyn DeviceDriver)> = self.drivers.iter()
            .filter_map(|d| d.score(vid, pid, product).map(|s| (s, d.as_ref())))
            .collect();
        scored.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
        scored.into_iter().map(|(_, d)| d).collect()
    }
    pub fn best_score(&self, vid: u16, pid: u16, product: &str) -> Option<u32> {
        self.drivers.iter().filter_map(|d| d.score(vid, pid, product)).max()
    }
}

impl Default for DriverRegistry {
    fn default() -> Self {
        let mut r = Self::new();
        r.register(Box::new(drivers::logitech::LogitechDriver::default()));
        r.register(Box::new(drivers::razer::RazerDriver::default()));
        r.register(Box::new(drivers::via::ViaKeyboardDriver));
        r.register(Box::new(drivers::keyboard::MchoseKeyboardDriver));
        r.register(Box::new(drivers::keyboard::WuqueKeyboardDriver));
        r.register(Box::new(crate::engines::compx::CompxEngine::default()));
        r.register(Box::new(drivers::generic::GenericMouseDriver));
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct FakeDriver(u32);
    impl crate::DeviceDriver for FakeDriver {
        fn name(&self) -> &str { "fake" }
        fn brand(&self) -> &str { "Fake" }
        fn score(&self, _v: u16, _p: u16, _prod: &str) -> Option<u32> { Some(self.0) }
        fn connect_and_read(&mut self, _t: &mut dyn crate::HidTransport, _i: &openmouse_hid::DeviceInfo) -> Result<crate::DeviceReadout, crate::ProtocolError> {
            Err(crate::ProtocolError::Unsupported("fake".into()))
        }
        fn write_control(&mut self, _t: &mut dyn crate::HidTransport, _c: &str, _v: &serde_json::Value) -> Result<(), crate::ProtocolError> { Ok(()) }
    }
    #[test]
    fn matching_sorted_by_score_desc() {
        let mut r = DriverRegistry::new();
        r.register(Box::new(FakeDriver(10)));
        r.register(Box::new(FakeDriver(90)));
        r.register(Box::new(FakeDriver(50)));
        assert_eq!(r.matching(1, 2, "x").len(), 3);
        assert_eq!(r.best_score(1, 2, "x"), Some(90));
    }
    #[test]
    fn default_registry_claims_generic_for_unknown() {
        let r = DriverRegistry::default();
        assert!(r.best_score(0x9999, 0x9999, "Whatever").is_some());
        assert!(r.best_score(0x1532, 0x0091, "Viper").unwrap() >= 80);
    }
}
