use openmouse_protocol::engines::compx::{
    CompxEngine, build_query_request, decode_dpi_report, parse_receiver_battery,
};
use openmouse_protocol::{DeviceDriver, GroupTransport, HidTransport};
use serde_json::json;

fn print_readout(d: &mut CompxEngine, t: &mut GroupTransport, info: &openmouse_hid::DeviceInfo, label: &str) -> bool {
    match d.connect_and_read(t, info) {
        Ok(r) => {
            println!("[{label}] name={} battery={:?} model={:02x?}", r.name, r.battery_pct, d.receiver_model());
            for c in &r.controls {
                println!("[{label}] {} = {:?} ({:?})", c.id, c.current, c.kind);
            }
            true
        }
        Err(e) => {
            println!("[{label}] READ FAILED: {e}");
            false
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let infos: Vec<_> = openmouse_hid::enumerate_devices()
        .into_iter()
        .filter(|d| d.vid == 0x1D57 && d.pid == 0xFA60)
        .collect();
    let info = infos.first().cloned().expect("1d57:fa60 device present");
    println!("device: {} via {}", info.product.clone().unwrap_or_default(), info.path);
    let tapped = std::sync::Arc::new(std::sync::Mutex::new(Vec::<Vec<u8>>::new()));
    {
        let tapped2 = tapped.clone();
        openmouse_hid::register_wire_tap(std::sync::Arc::new(move |pkt| {
            if pkt.direction == openmouse_hid::WireDirection::In {
                tapped2.lock().expect("tap lock").push(pkt.bytes.clone());
            }
        }));
    }
    let group = openmouse_hid::hid_open(0x1D57, 0xFA60).expect("open device group");
    println!("splits: {:?}", group.split_infos());
    let mut t = GroupTransport(group);
    t.set_pacing_policy(openmouse_protocol::PacingPolicy::compx_wireless());
    if args.iter().any(|a| a == "--debug") {
        for attempt in 1..=12 {
            let req = build_query_request(0x04, 0x01).expect("query req");
            let _ = t.set_feature(&req);
            std::thread::sleep(std::time::Duration::from_millis(520));
            match t.get_feature(0xA0, 16) {
                Ok(r) if r.get(1) == Some(&0x01) => {
                    println!("attempt {attempt}: ready {r:02x?}");
                    match t.get_feature(0x04, 64) {
                        Ok(d) => {
                            println!("GET 0x04 ({} bytes) {:02x?}", d.len(), &d[..d.len().min(64)]);
                            println!("decode: {:?}", decode_dpi_report(&d));
                        }
                        Err(e) => println!("GET 0x04 ERR {e}"),
                    }
                    break;
                }
                Ok(r) => println!("attempt {attempt}: not ready {r:02x?} (wiggle the mouse!)"),
                Err(e) => println!("attempt {attempt}: GET 0xa0 ERR {e}"),
            }
            std::thread::sleep(std::time::Duration::from_millis(400));
        }
        return;
    }
    let mut d = CompxEngine::default();
    for attempt in 1..=6 {
        if print_readout(&mut d, &mut t, &info, "before") {
            break;
        }
        println!("connect attempt {attempt} failed (wiggle the mouse!)");
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    println!("-- listening 4s for receiver packets (move/click the mouse) --");
    for _ in 0..20 {
        match t.input(200) {
            Ok(Some(pkt)) if !pkt.is_empty() && pkt[0] == 0x03 => {
                println!("receiver pkt {:02x?} -> {:?}", pkt, parse_receiver_battery(&pkt));
            }
            Ok(_) => {}
            Err(e) => {
                println!("input error {e} (retrying)");
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    }
    {
        let pkts = tapped.lock().expect("tap lock");
        for p in pkts.iter().filter(|p| p.len() >= 7 && (p[0] != 0 || p[4] != 0 || p[5] != 0 || p[6] != 0)).take(80) {
            println!("tapped in {:02x?} -> receiver={:?}", p, parse_receiver_battery(p));
        }
    }
    if args.iter().any(|a| a == "--write-test") {
        let step = |d: &mut CompxEngine, t: &mut GroupTransport, label: &str, cid: &str, v: serde_json::Value| {
            match d.write_control(t, cid, &v) {
                Ok(()) => println!("[{label}] wrote {cid}={v}"),
                Err(e) => println!("[{label}] WRITE FAILED {cid}: {e}"),
            }
            for attempt in 1..=5 {
                if print_readout(d, t, &info, label) {
                    break;
                }
                println!("[{label}] read-back attempt {attempt} failed; retrying");
                std::thread::sleep(std::time::Duration::from_millis(400));
            }
        };
        step(&mut d, &mut t, "polling500", "polling_rate", json!(500));
        step(&mut d, &mut t, "dpi1700", "dpi_stage.1", json!(1700));
        step(&mut d, &mut t, "dpi1600", "dpi_stage.1", json!(1600));
        step(&mut d, &mut t, "polling1000", "polling_rate", json!(1000));
    } else     if args.len() >= 3 && args[1] == "--write-polling" {
        let hz: u32 = args[2].parse().expect("hz number");
        match d.write_control(&mut t, "polling_rate", &json!(hz)) {
            Ok(()) => println!("wrote polling {hz} Hz"),
            Err(e) => println!("WRITE FAILED: {e}"),
        }
        print_readout(&mut d, &mut t, &info, "after");
    } else if args.len() >= 4 && args[1] == "--write-dpi-stage" {
        let stage: usize = args[2].parse().expect("stage number");
        let dpi: u32 = args[3].parse().expect("dpi number");
        match d.write_control(&mut t, &format!("dpi_stage.{stage}"), &json!(dpi)) {
            Ok(()) => println!("wrote dpi_stage.{stage} = {dpi}"),
            Err(e) => println!("WRITE FAILED: {e}"),
        }
        print_readout(&mut d, &mut t, &info, "after");
    } else {
        println!("read-only run complete (pass --write-polling HZ or --write-dpi-stage N DPI to test writes)");
    }
}
