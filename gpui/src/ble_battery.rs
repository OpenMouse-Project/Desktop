//! Battery levels that some mice keep only in their Bluetooth LE Battery
//! Service: no HID report carries them and macOS does not publish them. They
//! are read here with Core Bluetooth, read and notify only: nothing is written.
//! Nothing starts until a driver says a device's battery is there
//! (`ui.bluetoothBattery`), so no one else is asked for Bluetooth access.

#[cfg(target_os = "macos")]
pub use mac::level;

/// The battery level of the Bluetooth device `key` (`vvvv:pppp`), once read.
#[cfg(not(target_os = "macos"))]
pub fn level(_key: &str) -> Option<f64> {
    None
}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{define_class, msg_send, DefinedClass, MainThreadMarker, MainThreadOnly};
    use objc2_core_bluetooth::{
        CBCentralManager, CBCentralManagerDelegate, CBCharacteristic, CBCharacteristicProperties, CBManagerState,
        CBPeripheral, CBPeripheralDelegate, CBService, CBUUID,
    };
    use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol, NSString};
    use std::cell::RefCell;
    use std::time::{Duration, Instant};

    const BATTERY_SERVICE: &str = "180F";
    const BATTERY_LEVEL: &str = "2A19";
    const DEVICE_INFORMATION: &str = "180A";
    /// Vendor and product id, to tell which HID device a peripheral is.
    const PNP_ID: &str = "2A50";
    /// How often connected peripherals are looked for again while asked.
    const RESCAN: Duration = Duration::from_secs(10);

    struct Peer {
        peripheral: Retained<CBPeripheral>,
        key: Option<String>,
        level: Option<f64>,
    }

    #[derive(Default)]
    struct State {
        central: Option<Retained<CBCentralManager>>,
        reader: Option<Retained<Reader>>,
        peers: Vec<Peer>,
        scanned: Option<Instant>,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::default();
    }

    fn uuid(s: &str) -> Retained<CBUUID> {
        unsafe { CBUUID::UUIDWithString(&NSString::from_str(s)) }
    }

    fn same(a: &CBPeripheral, b: &CBPeripheral) -> bool {
        std::ptr::eq(a, b)
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "OpenMouseBatteryReader"]
        struct Reader;

        unsafe impl NSObjectProtocol for Reader {}

        unsafe impl CBCentralManagerDelegate for Reader {
            #[unsafe(method(centralManagerDidUpdateState:))]
            fn did_update_state(&self, _central: &CBCentralManager) {
                scan(true);
            }

            #[unsafe(method(centralManager:didConnectPeripheral:))]
            fn did_connect(&self, _central: &CBCentralManager, peripheral: &CBPeripheral) {
                let services = NSArray::from_retained_slice(&[uuid(BATTERY_SERVICE), uuid(DEVICE_INFORMATION)]);
                unsafe { peripheral.discoverServices(Some(&services)) };
            }

            #[unsafe(method(centralManager:didDisconnectPeripheral:error:))]
            fn did_disconnect(&self, _central: &CBCentralManager, peripheral: &CBPeripheral, _error: Option<&NSError>) {
                STATE.with_borrow_mut(|s| s.peers.retain(|p| !same(&p.peripheral, peripheral)));
            }
        }

        unsafe impl CBPeripheralDelegate for Reader {
            #[unsafe(method(peripheral:didDiscoverServices:))]
            fn did_discover_services(&self, peripheral: &CBPeripheral, _error: Option<&NSError>) {
                for service in unsafe { peripheral.services() }.unwrap_or_default().iter() {
                    unsafe { peripheral.discoverCharacteristics_forService(None, &service) };
                }
            }

            #[unsafe(method(peripheral:didDiscoverCharacteristicsForService:error:))]
            fn did_discover_characteristics(&self, peripheral: &CBPeripheral, service: &CBService, _error: Option<&NSError>) {
                for ch in unsafe { service.characteristics() }.unwrap_or_default().iter() {
                    let id = unsafe { ch.UUID().UUIDString() }.to_string();
                    if id != BATTERY_LEVEL && id != PNP_ID {
                        continue;
                    }
                    unsafe { peripheral.readValueForCharacteristic(&ch) };
                    if id == BATTERY_LEVEL && unsafe { ch.properties() }.contains(CBCharacteristicProperties::Notify) {
                        unsafe { peripheral.setNotifyValue_forCharacteristic(true, &ch) };
                    }
                }
            }

            #[unsafe(method(peripheral:didUpdateValueForCharacteristic:error:))]
            fn did_update_value(&self, peripheral: &CBPeripheral, ch: &CBCharacteristic, _error: Option<&NSError>) {
                let id = unsafe { ch.UUID().UUIDString() }.to_string();
                let bytes = unsafe { ch.value() }.map(|d| d.to_vec()).unwrap_or_default();
                STATE.with_borrow_mut(|s| {
                    let Some(peer) = s.peers.iter_mut().find(|p| same(&p.peripheral, peripheral)) else { return };
                    match (id.as_str(), bytes.as_slice()) {
                        (BATTERY_LEVEL, [level, ..]) => peer.level = Some(f64::from(*level)),
                        // Source, vendor id, product id, version; ids little-endian.
                        (PNP_ID, [_, vl, vh, pl, ph, ..]) => {
                            peer.key = Some(format!("{:04x}:{:04x}", u16::from_le_bytes([*vl, *vh]), u16::from_le_bytes([*pl, *ph])));
                        }
                        _ => {}
                    }
                });
            }
        }
    );

    /// Connects to every connected peripheral with a Battery Service not seen yet.
    fn scan(force: bool) {
        STATE.with_borrow_mut(|s| {
            if !force && s.scanned.is_some_and(|t| t.elapsed() < RESCAN) {
                return;
            }
            s.scanned = Some(Instant::now());
            let (Some(central), Some(reader)) = (s.central.clone(), s.reader.clone()) else { return };
            if unsafe { central.state() } != CBManagerState::PoweredOn {
                return;
            }
            let wanted = NSArray::from_retained_slice(&[uuid(BATTERY_SERVICE)]);
            for peripheral in unsafe { central.retrieveConnectedPeripheralsWithServices(&wanted) }.iter() {
                if s.peers.iter().any(|p| same(&p.peripheral, &peripheral)) {
                    continue;
                }
                unsafe {
                    peripheral.setDelegate(Some(ProtocolObject::from_ref(&*reader)));
                    central.connectPeripheral_options(&peripheral, None);
                }
                s.peers.push(Peer { peripheral, key: None, level: None });
            }
        });
    }

    /// The battery level of the Bluetooth device `key` (`vvvv:pppp`), once read.
    /// The first ask starts Core Bluetooth; levels arrive a moment later.
    pub fn level(key: &str) -> Option<f64> {
        let mtm = MainThreadMarker::new()?;
        STATE.with_borrow_mut(|s| {
            if s.central.is_some() {
                return;
            }
            let reader: Retained<Reader> = unsafe { msg_send![super(Reader::alloc(mtm).set_ivars(())), init] };
            let central = unsafe { CBCentralManager::new() };
            unsafe { central.setDelegate(Some(ProtocolObject::from_ref(&*reader))) };
            s.central = Some(central);
            s.reader = Some(reader);
        });
        scan(false);
        STATE.with_borrow(|s| s.peers.iter().find(|p| p.key.as_deref() == Some(key)).and_then(|p| p.level))
    }
}
