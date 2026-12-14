//! Battery of the AJAZZ AJ139 V2 MC while it is on Bluetooth (macOS).
//!
//! The mouse has no Battery Service and its HID reports carry no level, but its
//! firmware keeps the measured voltage in RAM. The FreqChip update service it
//! exposes can read RAM (command 0x08), so the voltage is read from there.
//!
//! That same service can erase and rewrite the chip. 0x08 is the only command
//! this file may ever send, and the RAM address only holds for one firmware
//! build, which is checked first on every read.

/// The mouse's Bluetooth HID key (`vvvv:pppp`).
pub const KEY: &str = "2717:32b0";

#[cfg(target_os = "macos")]
pub use mac::level;

#[cfg(not(target_os = "macos"))]
pub fn level() -> Option<f64> {
    None
}

#[cfg(any(target_os = "macos", test))]
mod codec {
    const READ_MEM: u8 = 0x08;
    pub const READ_LEN: u16 = 32;
    pub const BUILD_ADDRESS: u32 = 0x1001_E52C;
    pub const BUILD: &[u8] = b"20250903170105-3299-3311";
    /// Voltage in hundredths of a volt, little-endian, 4 bytes into the block.
    pub const BATTERY_ADDRESS: u32 = 0x1100_5544;

    pub fn request(address: u32) -> Vec<u8> {
        let mut packet = vec![READ_MEM, 6, 0];
        packet.extend(address.to_le_bytes());
        packet.extend(READ_LEN.to_le_bytes());
        packet
    }

    /// Whether `reply` acknowledges the read of `address`: result, command,
    /// length, then the address and size echoed back.
    pub fn acknowledges(reply: &[u8], address: u32) -> bool {
        reply.len() >= 10
            && reply[0] == 0
            && reply[1] == READ_MEM
            && reply[4..8] == address.to_le_bytes()
            && reply[8..10] == READ_LEN.to_le_bytes()
    }

    /// The firmware's own curve: 3.24 V is empty, 4.18 V is full.
    pub fn percent(block: &[u8]) -> Option<f64> {
        let volts = i32::from(u16::from_le_bytes([*block.get(4)?, *block.get(5)?]));
        (250..=450).contains(&volts).then(|| f64::from(((volts - 324) * 100 / 94).clamp(0, 100)))
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::codec::{acknowledges, percent, request, BATTERY_ADDRESS, BUILD, BUILD_ADDRESS, READ_LEN};
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{define_class, msg_send, MainThreadMarker, MainThreadOnly};
    use objc2_core_bluetooth::{
        CBCentralManager, CBCentralManagerDelegate, CBCharacteristic, CBCharacteristicWriteType, CBManagerState,
        CBPeripheral, CBPeripheralDelegate, CBService, CBUUID,
    };
    use objc2_foundation::{NSArray, NSData, NSError, NSObject, NSObjectProtocol, NSString};
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    const NAME: &str = "AJ139 V2 MC";
    const DEVICE_INFORMATION: &str = "180A";
    const SERVICE: &str = "02F00000-0000-0000-0000-00000000FE00";
    const DATA: &str = "02F00000-0000-0000-0000-00000000FF00";
    const COMMAND: &str = "02F00000-0000-0000-0000-00000000FF01";
    const REPLY: &str = "02F00000-0000-0000-0000-00000000FF02";

    const REFRESH: Duration = Duration::from_secs(15 * 60);
    const RETRY: Duration = Duration::from_secs(30);
    const TIMEOUT: Duration = Duration::from_secs(10);

    struct Read {
        peripheral: Retained<CBPeripheral>,
        started: Instant,
        command: Option<Retained<CBCharacteristic>>,
        data: Option<Retained<CBCharacteristic>>,
        address: u32,
    }

    #[derive(Default)]
    struct State {
        central: Option<Retained<CBCentralManager>>,
        reader: Option<Retained<Reader>>,
        read: Option<Read>,
        next: Option<Instant>,
        level: Option<f64>,
        /// Another firmware build: its RAM layout is unknown, so stop asking.
        unknown_build: bool,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    fn uuid(s: &str) -> Retained<CBUUID> {
        unsafe { CBUUID::UUIDWithString(&NSString::from_str(s)) }
    }

    fn id(ch: &CBCharacteristic) -> String {
        unsafe { ch.UUID().UUIDString() }.to_string()
    }

    impl State {
        fn finish(&mut self, wait: Duration) {
            if let (Some(read), Some(central)) = (self.read.take(), &self.central) {
                unsafe { central.cancelPeripheralConnection(&read.peripheral) };
            }
            self.next = Some(Instant::now() + wait);
        }

        fn fail(&mut self, why: &str) {
            crate::logging::log(&format!("[aj139] battery not read: {why}"));
            self.finish(RETRY);
        }

        fn ask(&mut self, address: u32) {
            let Some(read) = &mut self.read else { return };
            let Some(command) = &read.command else { return };
            read.address = address;
            let packet = NSData::with_bytes(&request(address));
            unsafe {
                read.peripheral.writeValue_forCharacteristic_type(&packet, command, CBCharacteristicWriteType::WithoutResponse)
            };
        }

        fn block(&mut self, block: &[u8]) {
            let Some(address) = self.read.as_ref().map(|r| r.address) else { return };
            if block.len() != usize::from(READ_LEN) {
                return self.fail("unexpected size");
            }
            if address == BUILD_ADDRESS {
                if block.starts_with(BUILD) {
                    return self.ask(BATTERY_ADDRESS);
                }
                self.unknown_build = true;
                return self.fail("unknown firmware build");
            }
            match percent(block) {
                Some(level) => {
                    if self.level != Some(level) {
                        crate::logging::log(&format!("[aj139] battery {level}%"));
                    }
                    self.level = Some(level);
                    self.finish(REFRESH);
                }
                None => self.fail("no measurement yet"),
            }
        }
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "OpenMouseAj139BatteryReader"]
        struct Reader;

        unsafe impl NSObjectProtocol for Reader {}

        unsafe impl CBCentralManagerDelegate for Reader {
            #[unsafe(method(centralManagerDidUpdateState:))]
            fn did_update_state(&self, _central: &CBCentralManager) {
                STATE.with_borrow_mut(|s| {
                    s.read = None;
                    s.next = None;
                });
            }

            #[unsafe(method(centralManager:didConnectPeripheral:))]
            fn did_connect(&self, _central: &CBCentralManager, peripheral: &CBPeripheral) {
                let services = NSArray::from_retained_slice(&[uuid(SERVICE)]);
                unsafe { peripheral.discoverServices(Some(&services)) };
            }

            #[unsafe(method(centralManager:didDisconnectPeripheral:error:))]
            fn did_disconnect(&self, _central: &CBCentralManager, _peripheral: &CBPeripheral, _error: Option<&NSError>) {
                STATE.with_borrow_mut(|s| {
                    if s.read.take().is_some() {
                        s.next = Some(Instant::now() + RETRY);
                    }
                });
            }
        }

        unsafe impl CBPeripheralDelegate for Reader {
            #[unsafe(method(peripheral:didDiscoverServices:))]
            fn did_discover_services(&self, peripheral: &CBPeripheral, _error: Option<&NSError>) {
                for service in unsafe { peripheral.services() }.unwrap_or_default().iter() {
                    if unsafe { service.UUID().UUIDString() }.to_string() == SERVICE {
                        unsafe { peripheral.discoverCharacteristics_forService(None, &service) };
                    }
                }
            }

            #[unsafe(method(peripheral:didDiscoverCharacteristicsForService:error:))]
            fn did_discover_characteristics(&self, peripheral: &CBPeripheral, service: &CBService, _error: Option<&NSError>) {
                STATE.with_borrow_mut(|s| {
                    let Some(read) = &mut s.read else { return };
                    let mut reply = None;
                    for ch in unsafe { service.characteristics() }.unwrap_or_default().iter() {
                        match id(&ch).as_str() {
                            COMMAND => read.command = Some(ch),
                            DATA => read.data = Some(ch),
                            REPLY => reply = Some(ch),
                            _ => {}
                        }
                    }
                    match reply {
                        Some(reply) if read.command.is_some() && read.data.is_some() => {
                            unsafe { peripheral.setNotifyValue_forCharacteristic(true, &reply) };
                        }
                        _ => s.fail("service incomplete"),
                    }
                });
            }

            #[unsafe(method(peripheral:didUpdateNotificationStateForCharacteristic:error:))]
            fn did_update_notify(&self, _peripheral: &CBPeripheral, ch: &CBCharacteristic, error: Option<&NSError>) {
                STATE.with_borrow_mut(|s| {
                    if error.is_some() {
                        s.fail("notifications refused");
                    } else if unsafe { ch.isNotifying() } {
                        s.ask(BUILD_ADDRESS);
                    }
                });
            }

            #[unsafe(method(peripheral:didUpdateValueForCharacteristic:error:))]
            fn did_update_value(&self, peripheral: &CBPeripheral, ch: &CBCharacteristic, error: Option<&NSError>) {
                let bytes = unsafe { ch.value() }.map(|d| d.to_vec()).unwrap_or_default();
                let channel = id(ch);
                STATE.with_borrow_mut(|s| {
                    let Some(read) = &s.read else { return };
                    if error.is_some() {
                        s.fail("read error");
                    } else if channel == DATA {
                        s.block(&bytes);
                    } else if !acknowledges(&bytes, read.address) {
                        s.fail("unexpected reply");
                    } else if bytes.len() > 10 {
                        s.block(&bytes[10..]);
                    } else if let Some(data) = &read.data {
                        unsafe { peripheral.readValueForCharacteristic(data) };
                    }
                });
            }
        }
    );

    /// The last level read, in percent. Asking starts Core Bluetooth, then keeps
    /// the level fresh; it arrives a moment after the first ask.
    pub fn level() -> Option<f64> {
        let mtm = MainThreadMarker::new()?;
        STATE.with_borrow_mut(|s| {
            if s.central.is_none() {
                let reader: Retained<Reader> = unsafe { msg_send![super(Reader::alloc(mtm).set_ivars(())), init] };
                let central = unsafe { CBCentralManager::new() };
                unsafe { central.setDelegate(Some(ProtocolObject::from_ref(&*reader))) };
                s.central = Some(central);
                s.reader = Some(reader);
            }
            if let Some(read) = &s.read {
                if read.started.elapsed() > TIMEOUT {
                    s.fail("no reply");
                }
                return s.level;
            }
            if s.unknown_build || s.next.is_some_and(|next| Instant::now() < next) {
                return s.level;
            }
            let (Some(central), Some(reader)) = (s.central.clone(), s.reader.clone()) else { return s.level };
            if unsafe { central.state() } != CBManagerState::PoweredOn {
                return s.level;
            }
            let wanted = NSArray::from_retained_slice(&[uuid(DEVICE_INFORMATION)]);
            let mouse = unsafe { central.retrieveConnectedPeripheralsWithServices(&wanted) }
                .iter()
                .find(|p| unsafe { p.name() }.is_some_and(|n| n.to_string() == NAME));
            let Some(peripheral) = mouse else {
                s.next = Some(Instant::now() + RETRY);
                return s.level;
            };
            unsafe {
                peripheral.setDelegate(Some(ProtocolObject::from_ref(&*reader)));
                central.connectPeripheral_options(&peripheral, None);
            }
            s.read = Some(Read { peripheral, started: Instant::now(), command: None, data: None, address: 0 });
            s.level
        })
    }
}

#[cfg(test)]
mod tests {
    use super::codec::*;

    #[test]
    fn only_ever_asks_to_read_memory() {
        assert_eq!(request(BATTERY_ADDRESS), [0x08, 6, 0, 0x44, 0x55, 0x00, 0x11, 32, 0]);
        assert_eq!(request(BUILD_ADDRESS)[0], 0x08);
    }

    #[test]
    fn accepts_only_the_reply_to_the_read_it_sent() {
        let reply = [0, 8, 6, 0, 0x44, 0x55, 0x00, 0x11, 32, 0];
        assert!(acknowledges(&reply, BATTERY_ADDRESS));
        assert!(!acknowledges(&reply, BUILD_ADDRESS));
        assert!(!acknowledges(&reply[..9], BATTERY_ADDRESS));
        assert!(!acknowledges(&[2, 8, 6, 0, 0x44, 0x55, 0x00, 0x11, 32, 0], BATTERY_ADDRESS));
    }

    #[test]
    fn turns_the_voltage_into_the_firmware_percentage() {
        let at = |volts: u16| percent(&[[0; 4].as_slice(), &volts.to_le_bytes(), &[80, 59]].concat());
        assert_eq!(at(375), Some(54.0)); // read from the mouse, whose own level said 54
        assert_eq!(at(418), Some(100.0));
        assert_eq!(at(430), Some(100.0));
        assert_eq!(at(300), Some(0.0));
        assert_eq!(at(0), None); // not measured yet
    }
}
