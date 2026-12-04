//! Read-only diagnostic for the Pulsefire Haste 2 Wireless USB interfaces.

use hidapi::{HidApi, HidDevice, MAX_REPORT_DESCRIPTOR_SIZE};
use openmouse_hid::{parse_report_descriptor, CollectionInfo};
use std::io;
use std::thread;
use std::time::{Duration, Instant};

const VID: u16 = 0x03f0;
const PRODUCTS: [u16; 2] = [0x0f98, 0x0d97];
const REPORT_BYTES: usize = 64;

fn hex(frame: &[u8]) -> String {
    frame.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(" ")
}

fn log_collection(collection: &CollectionInfo) {
    println!("  Collection {:04x}:{:04x}", collection.usage_page, collection.usage);
    for (name, reports) in [
        ("input", &collection.input_reports),
        ("output", &collection.output_reports),
        ("feature", &collection.feature_reports),
    ] {
        let summaries = reports.iter().map(|report| {
            let bits: u32 = report.items.iter().map(|item| item.report_size * item.report_count).sum();
            format!("{:02x}={}B", report.report_id, bits.div_ceil(8))
        }).collect::<Vec<_>>();
        if !summaries.is_empty() {
            println!("    {name} (payload bytes): {}", summaries.join(", "));
        }
    }
    for child in &collection.children {
        log_collection(child);
    }
}

fn query(device: &HidDevice, id: u8, sub: u8, args: &[u8]) -> Result<[u8; REPORT_BYTES], Box<dyn std::error::Error>> {
    let mut tx = [0; REPORT_BYTES];
    tx[0] = id;
    tx[1] = sub;
    tx[2..2 + args.len()].copy_from_slice(args);
    thread::sleep(Duration::from_millis(10));
    let started = Instant::now();
    println!("  TX {}", hex(&tx));
    let sent = device.write(&tx)?;
    if sent != tx.len() {
        return Err(io::Error::other(format!("short output report: {sent} bytes")).into());
    }

    while let Some(left) = Duration::from_secs(1).checked_sub(started.elapsed()) {
        let mut rx = [0; REPORT_BYTES];
        let size = device.read_timeout(&mut rx, left.as_millis().max(1) as i32)?;
        if size == 0 { continue; }
        let mut display = rx;
        if matches!(rx[0], 0x11 | 0xff) {
            display[2..14].fill(0);
        }
        println!("  RX {:>5.1} ms {}", started.elapsed().as_secs_f64() * 1000.0, hex(&display[..size]));
        if size == REPORT_BYTES && rx[..2] == [id + 1, sub] {
            return Ok(rx);
        }
        if size == REPORT_BYTES && rx[..2] == [0xff, 0x01] && rx[14..16] == [id, sub] && rx[16] != 0 {
            return Err(io::Error::other(format!("device returned status {}", rx[16])).into());
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "no matching input report within 1 s").into())
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if !args.is_empty() && args != ["--list"] {
        return Err(io::Error::other("usage: hyperx_haste2_probe [--list]").into());
    }
    println!("HyperX Haste 2 Wireless read-only HID diagnostic. Device IDs in RX are zeroed.");
    let api = HidApi::new()?;
    let mut found = false;
    let mut replies = false;
    for info in api.device_list().filter(|info| info.vendor_id() == VID && PRODUCTS.contains(&info.product_id())) {
        found = true;
        println!("{:04x}:{:04x} interface {} usage {:04x}:{:04x}",
            info.vendor_id(), info.product_id(), info.interface_number(), info.usage_page(), info.usage());
        let device = match info.open_device(&api) {
            Ok(device) => device,
            Err(error) => {
                println!("  Open failed: {error}");
                continue;
            }
        };
        println!("  Opened");
        let mut descriptor = [0; MAX_REPORT_DESCRIPTOR_SIZE];
        let collections = device.get_report_descriptor(&mut descriptor)
            .map_err(|error| error.to_string())
            .and_then(|len| parse_report_descriptor(&descriptor[..len]).map(|(collections, _)| collections));
        let collections = match collections {
            Ok(collections) => collections,
            Err(error) => {
                println!("  Descriptor unavailable: {error}");
                continue;
            }
        };
        for collection in &collections {
            log_collection(collection);
        }
        let supported = collections.iter().any(|collection| {
            let numbered = |report: &openmouse_hid::ReportInfo, id| {
                report.report_id == id &&
                    report.items.iter().map(|item| item.report_size * item.report_count).sum::<u32>() == 504
            };
            collection.usage_page == 0xff00 && collection.usage == 1 &&
                collection.output_reports.iter().any(|report| numbered(report, 0x10)) &&
                collection.input_reports.iter().any(|report| numbered(report, 0x11))
        });
        if !supported || !args.is_empty() { continue; }
        match query(&device, 0x10, 0x01, &[]) {
            Ok(reply) if (reply[31] == 2 || reply[33..35] == [2, 0]) &&
                reply[35..37] == VID.to_le_bytes() &&
                [41, 45].iter().any(|offset| reply[*offset..*offset + 2] == info.product_id().to_le_bytes()) => replies = true,
            Ok(_) => {
                println!("  Unexpected device information");
                continue;
            }
            Err(error) => {
                println!("  Device information: {error}");
                continue;
            }
        }
        if info.product_id() == 0x0f98 {
            match query(&device, 0x52, 0x01, &[]) {
                Ok(reply) if reply[2] == 1 => {}
                _ => {
                    println!("  Receiver link unavailable. Move the mouse and retry.");
                    continue;
                }
            }
        }
        for (id, sub, args) in [
            (0x50, 2, &[][..]), (0x32, 2, &[0]), (0x36, 2, &[0]), (0x40, 2, &[0]),
            (0x42, 3, &[0]), (0x20, 3, &[0, 1]), (0x32, 2, &[1]), (0x36, 2, &[1]),
            (0x40, 2, &[1]), (0x42, 3, &[1]), (0x20, 3, &[1, 1]),
        ] {
            match query(&device, id, sub, args) {
                Ok(reply) if id == 0x20 && reply[2] == 1 => {
                    if let Err(error) = query(&device, 0x20, 4, &[args[0], 0]) {
                        println!("  Button page: {error}");
                    }
                }
                Ok(_) => {}
                Err(error) => println!("  Query {id:02x} {sub:02x}: {error}"),
            }
        }
    }
    if !found { return Err(io::Error::other("no matching USB interfaces found").into()); }
    if args.is_empty() && !replies { return Err(io::Error::other("no verified device information received").into()); }
    Ok(())
}

fn main() -> std::process::ExitCode {
    if let Err(error) = run() {
        eprintln!("{error}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
