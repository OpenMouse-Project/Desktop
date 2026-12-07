use openmouse_core::engine::StatusSnapshot;
use openmouse_core::rpc::{DeviceSummary, RpcEvent, RpcRequest};
use openmouse_protocol::{ControlKind, DeviceReadout};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::time::Duration;

mod cmd_doctor;
mod cmd_update;

#[cfg(unix)]
fn daemon_sock_path() -> PathBuf {
    openmouse_platform::single_instance::default_dir().join("openmouse-daemon.sock")
}

#[cfg(not(unix))]
fn daemon_sock_path() -> PathBuf {
    PathBuf::from("openmouse-daemon.sock")
}

pub const MAX_LINE_BYTES: usize = 65_536;

fn read_line_capped<R: BufRead>(reader: &mut R, cap: usize) -> Option<String> {
    let mut buf = Vec::new();
    loop {
        let available = match reader.fill_buf() {
            Ok([]) => break,
            Ok(n) => n,
            Err(_) => return None,
        };
        if let Some(i) = available.iter().position(|&b| b == b'\n') {
            buf.extend_from_slice(&available[..=i]);
            reader.consume(i + 1);
            break;
        } else {
            buf.extend_from_slice(available);
            let len = available.len();
            reader.consume(len);
            if buf.len() > cap {
                return None;
            }
        }
    }
    if buf.ends_with(b"\n") {
        buf.pop();
        if buf.ends_with(b"\r") {
            buf.pop();
        }
    }
    String::from_utf8(buf).ok()
}

#[cfg(unix)]
fn connect_daemon_with_timeout(read_timeout: Option<Duration>) -> Option<std::os::unix::net::UnixStream> {
    let path = daemon_sock_path();
    let stream = std::os::unix::net::UnixStream::connect(path).ok()?;
    let _ = stream.set_read_timeout(read_timeout);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    Some(stream)
}

#[cfg(not(unix))]
fn connect_daemon_with_timeout(read_timeout: Option<Duration>) -> Option<interprocess::local_socket::Stream> {
    let _ = read_timeout;
    connect_daemon()
}



fn send_request_timeout(req: &RpcRequest, read_timeout: Option<Duration>) -> Option<String> {
    let mut stream = connect_daemon_with_timeout(read_timeout)?;
    let line = serde_json::to_string(req).ok()?;
    stream.write_all(line.as_bytes()).ok()?;
    stream.write_all(b"\n").ok()?;
    stream.flush().ok()?;
    let mut reader = BufReader::new(stream);
    read_line_capped(&mut reader, MAX_LINE_BYTES)
}

fn send_request(req: &RpcRequest) -> Option<String> {
    let timeout = match req {
        RpcRequest::Write { .. } | RpcRequest::WriteBatch { .. } => Some(Duration::from_secs(35)),
        RpcRequest::ListDevices
        | RpcRequest::GetState
        | RpcRequest::ApplyProfile { .. }
        | RpcRequest::ReleaseProfile
        | RpcRequest::Ping => Some(Duration::from_secs(5)),
        _ => Some(Duration::from_secs(5)),
    };
    send_request_timeout(req, timeout)
}

fn send_request_multi(req: &RpcRequest, lines: usize) -> Vec<String> {
    let mut out = Vec::new();
    let Some(mut stream) = connect_daemon_with_timeout(Some(Duration::from_secs(5))) else { return out };
    let Ok(line) = serde_json::to_string(req) else { return out };
    if stream.write_all(line.as_bytes()).is_err() {
        return out;
    }
    let _ = stream.write_all(b"\n");
    let _ = stream.flush();
    let mut reader = BufReader::new(stream);
    for _ in 0..lines {
        if let Some(l) = read_line_capped(&mut reader, MAX_LINE_BYTES) {
            out.push(l);
        } else {
            break;
        }
    }
    out
}

pub fn waybar_format(snapshot: &StatusSnapshot) -> String {
    if !snapshot.connected {
        return "{\"text\":\"\",\"class\":\"offline\"}".to_string();
    }
    let mut obj = serde_json::Map::new();
    let class = match snapshot.battery_pct {
        Some(pct) => {
            obj.insert("text".into(), serde_json::json!(format!("\u{100F9D} {pct}%")));
            obj.insert("percentage".into(), serde_json::json!(pct));
            if pct <= snapshot.low_battery_threshold { "warning" } else { "connected" }
        }
        None => {
            obj.insert("text".into(), serde_json::json!("\u{100F9D} Wired"));
            "connected"
        }
    };
    obj.insert("class".into(), serde_json::json!(class));
    let mut tooltip_lines: Vec<String> = vec![
        snapshot.device_name.clone().unwrap_or_else(|| "OpenMouse device".to_string()),
    ];
    let mut telemetry: Vec<String> = Vec::new();
    if let Some(dpi) = snapshot.dpi {
        telemetry.push(format!("{dpi} DPI"));
    }
    if let Some(hz) = snapshot.polling_hz {
        telemetry.push(format!("{hz} Hz"));
    }
    if !telemetry.is_empty() {
        tooltip_lines.push(telemetry.join(" \u{00B7} "));
    }
    if let Some(game) = &snapshot.active_game {
        tooltip_lines.push(format!("Profile: {game}"));
    }
    obj.insert("tooltip".into(), serde_json::json!(tooltip_lines.join("\n")));
    serde_json::Value::Object(obj).to_string()
}

fn fetch_snapshot() -> Option<StatusSnapshot> {
    let line = send_request(&RpcRequest::GetState)?;
    if let Ok(RpcEvent::State { snapshot }) = serde_json::from_str::<RpcEvent>(&line) {
        return Some(snapshot);
    }
    serde_json::from_str::<StatusSnapshot>(&line).ok()
}

fn parse_value(s: &str) -> serde_json::Value {
    if let Ok(i) = s.parse::<i64>() {
        return serde_json::json!(i);
    }
    if let Ok(f) = s.parse::<f64>() {
        return serde_json::json!(f);
    }
    if s == "true" {
        return serde_json::json!(true);
    }
    if s == "false" {
        return serde_json::json!(false);
    }
    serde_json::json!(s)
}

pub fn parse_args(args: &[String]) -> Result<CliCmd, String> {
    let mut it = args.iter().skip(1).peekable();
    let Some(first) = it.next() else {
        return Ok(CliCmd::Status { waybar: false, json: true, watch: false });
    };
    match first.as_str() {
        "-h" | "--help" | "help" => Ok(CliCmd::Help),
        "list" => Ok(CliCmd::List),
        "status" => {
            let rest: Vec<&String> = it.collect();
            Ok(CliCmd::Status {
                waybar: rest.iter().any(|a| *a == "--waybar"),
                json: rest.iter().any(|a| *a == "--json"),
                watch: rest.iter().any(|a| *a == "--watch"),
            })
        }
        "set" => {
            let control = it.next().ok_or("usage: omctl set <control> <value> [--device <key>] [--confirmed]")?.clone();
            let value = it.next().ok_or("usage: omctl set <control> <value> [--device <key>] [--confirmed]")?.clone();
            let mut device = None;
            let mut confirmed = false;
            while let Some(a) = it.next() {
                if a == "--device" {
                    device = it.next().cloned();
                } else if a == "--confirmed" {
                    confirmed = true;
                }
            }
            let control_id = match control.as_str() {
                "polling" => "polling_rate".to_string(),
                other => other.to_string(),
            };
            Ok(CliCmd::Set { device, control_id, value: parse_value(&value), confirmed })
        }
        "profile" => {
            let sub = it.next().ok_or("usage: omctl profile apply <game> | release")?;
            match sub.as_str() {
                "apply" => {
                    let game = it.next().cloned().ok_or("usage: omctl profile apply <game>")?;
                    Ok(CliCmd::ProfileApply(game))
                }
                "release" => Ok(CliCmd::ProfileRelease),
                other => Err(format!("unknown profile subcommand: {other}")),
            }
        }
        "dpi" => {
            let mut device = None;
            let mut sub_tokens = Vec::new();
            let mut peekable_it = it;
            while let Some(a) = peekable_it.next() {
                if a == "--device" {
                    device = peekable_it.next().cloned();
                } else {
                    sub_tokens.push(a.clone());
                }
            }
            let action = if sub_tokens.is_empty() {
                DpiAction::Show
            } else {
                match sub_tokens[0].as_str() {
                    "next" => DpiAction::Next,
                    "prev" => DpiAction::Prev,
                    "stage" => {
                        let stage_str = sub_tokens.get(1).ok_or("usage: omctl dpi stage <1..=N> [--device <key>]")?;
                        let n: usize = stage_str.parse().map_err(|_| format!("invalid stage number: {stage_str}"))?;
                        DpiAction::Stage(n)
                    }
                    other => {
                        let v: u32 = other.parse().map_err(|_| format!("unknown dpi command or value: {other}"))?;
                        DpiAction::SetValue(v)
                    }
                }
            };
            Ok(CliCmd::Dpi { device, action })
        }
        "sniff" => {
            let mut device = None;
            let mut emit_toml = false;
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--device" => device = it.next().cloned(),
                    "--emit-toml" => emit_toml = true,
                    _ => {}
                }
            }
            Ok(CliCmd::Sniff { device, emit_toml })
        }
        "version" => {
            let rest: Vec<&String> = it.collect();
            let mut json = false;
            for a in &rest {
                match a.as_str() {
                    "--json" => json = true,
                    other => return Err(format!("unknown version flag: {other}")),
                }
            }
            Ok(CliCmd::Version { json })
        }
        "doctor" => {
            let rest: Vec<&String> = it.collect();
            let mut json = false;
            let mut fix_udev = false;
            for a in &rest {
                match a.as_str() {
                    "--json" => json = true,
                    "--fix-udev" => fix_udev = true,
                    other => return Err(format!("unknown doctor flag: {other}")),
                }
            }
            Ok(CliCmd::Doctor { json, fix_udev })
        }
        "update" => {
            let rest: Vec<String> = it.cloned().collect();
            let mut check = false;
            let mut json = false;
            let mut force = false;
            let mut rollback = false;
            let mut version: Option<String> = None;
            let mut i = 0;
            while i < rest.len() {
                match rest[i].as_str() {
                    "--check" => check = true,
                    "--json" => json = true,
                    "--force" => force = true,
                    "--rollback" => rollback = true,
                    "--version" => {
                        i += 1;
                        let tag = rest.get(i).ok_or("usage: omctl update --version <tag>")?;
                        if tag.is_empty() || tag.contains('/') || tag.contains("..") {
                            return Err(format!("invalid version tag: {tag}"));
                        }
                        version = Some(tag.clone());
                    }
                    other => return Err(format!("unknown update flag: {other}")),
                }
                i += 1;
            }
            Ok(CliCmd::Update { check, json, force, rollback, version })
        }
        other => Err(format!("unknown command: {other}")),
    }
}

#[derive(Debug, PartialEq)]
pub enum DpiAction {
    Show,
    Next,
    Prev,
    Stage(usize),
    SetValue(u32),
}

#[derive(Debug, PartialEq)]
pub enum CliCmd {
    Help,
    List,
    Status { waybar: bool, json: bool, watch: bool },
    Set { device: Option<String>, control_id: String, value: serde_json::Value, confirmed: bool },
    Dpi { device: Option<String>, action: DpiAction },
    ProfileApply(String),
    ProfileRelease,
    Sniff { device: Option<String>, emit_toml: bool },
    Version { json: bool },
    Doctor { json: bool, fix_udev: bool },
    Update { check: bool, json: bool, force: bool, rollback: bool, version: Option<String> },
}

fn print_devices(devices: &[DeviceSummary]) {
    if devices.is_empty() {
        println!("no devices (daemon offline or none connected)");
        return;
    }
    for d in devices {
        let mut parts = vec![d.key.clone(), d.name.clone()];
        if let Some(b) = d.battery_pct {
            parts.push(format!("{b}%"));
        }
        if let Some(dpi) = d.dpi {
            parts.push(format!("{dpi} DPI"));
        }
        if let Some(hz) = d.polling_hz {
            parts.push(format!("{hz} Hz"));
        }
        println!("{}", parts.join("\t"));
    }
}

pub fn normalize_watch_line(line: &str) -> Option<String> {
    if let Ok(ev) = serde_json::from_str::<RpcEvent>(line) {
        if let RpcEvent::State { snapshot } = ev {
            return serde_json::to_string(&snapshot).ok();
        }
        return None;
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(line) {
        if val.get("connected").is_some() && serde_json::from_value::<StatusSnapshot>(val).is_ok() {
            return Some(line.to_string());
        }
    }
    None
}

fn run_watch() -> ! {
    let mut printed_offline = false;
    let mut backoff_ms: u64 = 500;
    loop {
        if let Some(mut stream) = connect_daemon_with_timeout(None) {
            let req_str = serde_json::to_string(&RpcRequest::SubscribeStatus)
                .unwrap_or_else(|_| "{\"op\":\"subscribe_status\"}".to_string());
            if stream.write_all(req_str.as_bytes()).is_ok() && stream.write_all(b"\n").is_ok() && stream.flush().is_ok() {
                printed_offline = false;
                backoff_ms = 500;
                let mut reader = BufReader::new(stream);
                while let Some(line) = read_line_capped(&mut reader, MAX_LINE_BYTES) {
                    if let Some(normalized) = normalize_watch_line(&line) {
                        println!("{normalized}");
                        let _ = std::io::stdout().flush();
                    }
                }
            }
        }
        if !printed_offline {
            println!("{{\"connected\":false}}");
            let _ = std::io::stdout().flush();
            printed_offline = true;
        }
        std::thread::sleep(Duration::from_millis(backoff_ms));
        backoff_ms = (backoff_ms * 2).min(2000);
    }
}

fn handle_write_reply(line: &str) {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
        match v.get("op").and_then(|o| o.as_str()) {
            Some("write_result") => {
                match v.get("status").and_then(|s| s.as_str()) {
                    Some("warning_required") => {
                        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("write requires confirmation");
                        eprintln!("omctl: warning: {msg}");
                        eprintln!("Re-run with --confirmed to apply");
                        std::process::exit(3);
                    }
                    Some("written") | Some("rerouted") | Some("queued_for_wake") => {
                        std::process::exit(0);
                    }
                    Some("failed") | Some("rejected") | Some("error") => {
                        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or(line);
                        eprintln!("omctl: {msg}");
                        std::process::exit(1);
                    }
                    _ => {
                        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or(line);
                        eprintln!("omctl: {msg}");
                        std::process::exit(1);
                    }
                }
            }
            Some("error") => {
                let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("daemon error");
                eprintln!("omctl: {msg}");
                std::process::exit(1);
            }
            _ => {
                eprintln!("omctl: unexpected daemon reply: {line}");
                std::process::exit(1);
            }
        }
    } else {
        eprintln!("omctl: unexpected daemon reply: {line}");
        std::process::exit(1);
    }
}

fn handle_write_reply_with_dpi_success(line: &str, stages: &[openmouse_protocol::DpiStage], active_idx: usize) {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
        match v.get("op").and_then(|o| o.as_str()) {
            Some("write_result") => {
                match v.get("status").and_then(|s| s.as_str()) {
                    Some("written") | Some("rerouted") | Some("queued_for_wake") => {
                        println!(
                            "Stage {}/{}: {} DPI",
                            active_idx + 1,
                            stages.len(),
                            stages[active_idx].dpi
                        );
                        std::process::exit(0);
                    }
                    _ => {
                        handle_write_reply(line);
                    }
                }
            }
            _ => {
                handle_write_reply(line);
            }
        }
    } else {
        handle_write_reply(line);
    }
}

fn handle_write_reply_with_value_success(line: &str, value: u32) {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
        match v.get("op").and_then(|o| o.as_str()) {
            Some("write_result") => {
                match v.get("status").and_then(|s| s.as_str()) {
                    Some("written") | Some("rerouted") | Some("queued_for_wake") => {
                        println!("{value} DPI");
                        std::process::exit(0);
                    }
                    _ => {
                        handle_write_reply(line);
                    }
                }
            }
            _ => {
                handle_write_reply(line);
            }
        }
    } else {
        handle_write_reply(line);
    }
}

fn find_target_dpi_tile(
    tiles: &[(String, openmouse_core::engine::TileState)],
    device_filter: Option<&str>,
    selected_key: Option<&str>,
) -> Option<(String, DeviceReadout)> {
    if let Some(key) = device_filter {
        for (k, state) in tiles {
            if k == key || k.ends_with(key) {
                if let Some(ro) = state.last_readout() {
                    if ro.control("dpi").is_some() {
                        return Some((k.clone(), ro.clone()));
                    }
                }
            }
        }
    }
    if let Some(sel) = selected_key {
        for (k, state) in tiles {
            if k == sel {
                if let Some(ro) = state.last_readout() {
                    if ro.control("dpi").is_some() {
                        return Some((k.clone(), ro.clone()));
                    }
                }
            }
        }
    }
    for (k, state) in tiles {
        if matches!(state, openmouse_core::engine::TileState::Connected(_)) {
            if let Some(ro) = state.last_readout() {
                if ro.control("dpi").is_some() {
                    return Some((k.clone(), ro.clone()));
                }
            }
        }
    }
    for (k, state) in tiles {
        if matches!(state, openmouse_core::engine::TileState::Asleep { last: Some(_), .. }) {
            if let Some(ro) = state.last_readout() {
                if ro.control("dpi").is_some() {
                    return Some((k.clone(), ro.clone()));
                }
            }
        }
    }
    None
}


fn sniff_toml_template(device_key: &str, devices: &[DeviceSummary]) -> String {
    let (vid, pid) = device_key
        .split_once(':')
        .and_then(|(a, b)| {
            Some((
                u16::from_str_radix(a, 16).ok()?,
                u16::from_str_radix(b, 16).ok()?,
            ))
        })
        .unwrap_or((0, 0));
    let found = devices.iter().find(|d| d.key == device_key);
    let name = found.map(|d| d.name.clone()).unwrap_or_else(|| "Unknown device".into());
    let brand = found.map(|d| d.brand.clone()).unwrap_or_else(|| "Unknown".into());
    format!(
        "name = \"{name}\"\nbrand = \"{brand}\"\nvid = {vid}\npids = [{pid}]\nfamily = \"compx\"\ndpi_min = 50\ndpi_max = 22000\ndpi_step = 50\nmax_stages = 6\npolling_rates = [125, 250, 500, 1000]\nhas_battery = true\nquirks = []\n"
    )
}

fn print_usage() {
    println!("omctl — OpenMouse daemon CLI");
    println!();
    println!("Usage: omctl <command> [options]");
    println!();
    println!("Commands:");
    println!("  list                                  list connected devices");
    println!("  status [--json|--waybar] [--watch]    print device status (JSON by default)");
    println!("  set <control> <value> [--device <k>] [--confirmed]");
    println!("                                      write a control; dangerous writes need --confirmed");
    println!("  dpi [next|prev|stage <N>|<value>] [--device <k>]");
    println!("                                      inspect or cycle/set mouse DPI stages and active DPI");
    println!("  profile apply <game>                  activate profile for running game name");
    println!("  profile release                       release active profile override");
    println!("  sniff [--device <k>] [--emit-toml]    stream packet diffs / emit a TOML spec template");
    println!("  version [--json]                      print omctl version, install type, daemon reachability");
    println!("  doctor [--json] [--fix-udev]          diagnose install, daemon, udev and HID permissions");
    println!("  update [--check] [--json] [--force] [--rollback] [--version <tag>]");
    println!("                                      check for or apply a self-update (user installs only)");
    println!("  help                                  show this help");
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cmd = match parse_args(&args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("omctl: {e}");
            std::process::exit(2);
        }
    };
    match cmd {
        CliCmd::Help => {
            print_usage();
        }
        CliCmd::List => {
            match send_request(&RpcRequest::ListDevices) {
                Some(line) => {
                    if let Ok(RpcEvent::Devices { devices }) =
                        serde_json::from_str::<RpcEvent>(&line)
                    {
                        print_devices(&devices);
                    } else {
                        println!("no devices (daemon offline or none connected)");
                    }
                }
                None => println!("no devices (daemon offline or none connected)"),
            }
        }
        CliCmd::Status { waybar, watch, .. } => {
            if watch {
                run_watch();
            } else if waybar {
                match fetch_snapshot() {
                    Some(snap) => println!("{}", waybar_format(&snap)),
                    None => println!("{{\"text\":\"\",\"class\":\"offline\"}}"),
                }
            } else {
                match fetch_snapshot() {
                    Some(snap) => {
                        println!("{}", serde_json::to_string(&snap).unwrap_or_default())
                    }
                    None => println!("{{\"connected\":false}}"),
                }
            }
        }
        CliCmd::Set { device, control_id, value, confirmed } => {
            let device_key = match device {
                Some(k) => Some(k),
                None => match send_request(&RpcRequest::ListDevices) {
                    Some(line) => serde_json::from_str::<RpcEvent>(&line).ok().and_then(|ev| match ev {
                        RpcEvent::Devices { devices } => {
                            devices.first().map(|d| d.key.clone())
                        }
                        _ => None,
                    }),
                    None => None,
                },
            };
            let Some(device_key) = device_key else {
                eprintln!("omctl: no device available (daemon offline?)");
                std::process::exit(1);
            };
            match send_request(&RpcRequest::Write { device_key, control_id, value, confirmed }) {
                Some(line) => handle_write_reply(&line),
                None => {
                    eprintln!("omctl: daemon unreachable");
                    std::process::exit(1);
                }
            }
        }
        CliCmd::Dpi { device, action } => {
            // Daemon Subscribe sends [State, Snapshot, ProfilesChanged] in order.
            let lines = send_request_multi(&RpcRequest::Subscribe, 3);
            if lines.is_empty() {
                eprintln!("omctl: daemon unreachable");
                std::process::exit(2);
            }
            let tiles = lines.iter().find_map(|line| {
                match serde_json::from_str::<RpcEvent>(line).ok()? {
                    RpcEvent::Snapshot { tiles, selected } => {
                        find_target_dpi_tile(&tiles, device.as_deref(), selected.as_deref())
                    }
                    _ => None,
                }
            });
            let Some((device_key, readout)) = tiles else {
                eprintln!("omctl: no matching connected device with DPI control found");
                std::process::exit(1);
            };

            let dpi_control = readout.control("dpi");
            let stages_info = match dpi_control.map(|c| &c.kind) {
                Some(ControlKind::DpiStages { stages, active, .. }) => Some((stages.clone(), *active)),
                _ => None,
            };

            match action {
                DpiAction::Show => {
                    if let Some((stages, active)) = stages_info {
                        let stage_descs: Vec<String> = stages
                            .iter()
                            .enumerate()
                            .map(|(i, s)| {
                                if i == active {
                                    format!("*{} DPI", s.dpi)
                                } else {
                                    format!("{} DPI", s.dpi)
                                }
                            })
                            .collect();
                        println!(
                            "Stage {}/{}: {} DPI [{}]",
                            active + 1,
                            stages.len(),
                            stages[active].dpi,
                            stage_descs.join(", ")
                        );
                    } else if let Some(cur) = readout.value("dpi").and_then(|v| v.as_f64()).map(|f| f as u32) {
                        println!("DPI: {cur}");
                    } else {
                        println!("DPI control not available for device {device_key}");
                    }
                }
                DpiAction::Next | DpiAction::Prev | DpiAction::Stage(_) => {
                    let Some((stages, active)) = stages_info else {
                        eprintln!("omctl: device does not support DPI stages");
                        std::process::exit(1);
                    };
                    let len = stages.len();
                    if len == 0 {
                        eprintln!("omctl: device has no DPI stages configured");
                        std::process::exit(1);
                    }
                    let next_idx = match action {
                        DpiAction::Next => (active + 1) % len,
                        DpiAction::Prev => (active + len - 1) % len,
                        DpiAction::Stage(n) => {
                            if n == 0 || n > len {
                                eprintln!("omctl: stage {n} out of range (1..={len})");
                                std::process::exit(1);
                            }
                            n - 1
                        }
                        _ => unreachable!(),
                    };
                    let req = RpcRequest::Write {
                        device_key: device_key.clone(),
                        control_id: "dpi_active".to_string(),
                        value: serde_json::json!(next_idx),
                        confirmed: false,
                    };
                    match send_request(&req) {
                        Some(reply_line) => {
                            handle_write_reply_with_dpi_success(&reply_line, &stages, next_idx);
                        }
                        None => {
                            eprintln!("omctl: daemon unreachable");
                            std::process::exit(1);
                        }
                    }
                }
                DpiAction::SetValue(v) => {
                    let req = RpcRequest::Write {
                        device_key: device_key.clone(),
                        control_id: "dpi".to_string(),
                        value: serde_json::json!(v),
                        confirmed: false,
                    };
                    match send_request(&req) {
                        Some(reply_line) => {
                            handle_write_reply_with_value_success(&reply_line, v);
                        }
                        None => {
                            eprintln!("omctl: daemon unreachable");
                            std::process::exit(1);
                        }
                    }
                }
            }
        }
        CliCmd::ProfileApply(game) => {
            match send_request(&RpcRequest::ApplyProfile { game }) {
                Some(_) => {}
                None => {
                    eprintln!("omctl: daemon unreachable");
                    std::process::exit(1);
                }
            }
        }
        CliCmd::ProfileRelease => {
            match send_request(&RpcRequest::ReleaseProfile) {
                Some(line) => {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                        if v.get("op").and_then(|o| o.as_str()) == Some("error") {
                            let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("daemon error");
                            eprintln!("omctl: {msg}");
                            std::process::exit(1);
                        }
                    }
                }
                None => {
                    eprintln!("omctl: daemon unreachable");
                    std::process::exit(1);
                }
            }
        }
        CliCmd::Version { json } => {
            std::process::exit(cmd_doctor::run_version(json));
        }
        CliCmd::Doctor { json, fix_udev } => {
            std::process::exit(cmd_doctor::run(json, fix_udev));
        }
        CliCmd::Update { check, json, force, rollback, version } => {
            std::process::exit(cmd_update::run(check, json, force, rollback, version));
        }
        CliCmd::Sniff { device, emit_toml } => {
            let device_key = device.unwrap_or_else(|| "046d:c547".to_string());
            if emit_toml {
                let devices: Vec<DeviceSummary> = match send_request(&RpcRequest::ListDevices) {
                    Some(line) => match serde_json::from_str::<RpcEvent>(&line) {
                        Ok(RpcEvent::Devices { devices }) => devices,
                        _ => Vec::new(),
                    },
                    None => Vec::new(),
                };
                print!("{}", sniff_toml_template(&device_key, &devices));
                return;
            }
            let lines = send_request_multi(&RpcRequest::Sniff { device_key }, 8);
            if lines.is_empty() {
                println!("no packet diffs captured (daemon offline?)");
            } else {
                for l in lines {
                    println!("{l}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_parse_dpi_commands() {
        let cmd = parse_args(&["omctl".into(), "dpi".into()]).unwrap();
        assert_eq!(cmd, CliCmd::Dpi { device: None, action: DpiAction::Show });

        let cmd = parse_args(&["omctl".into(), "dpi".into(), "next".into()]).unwrap();
        assert_eq!(cmd, CliCmd::Dpi { device: None, action: DpiAction::Next });

        let cmd = parse_args(&["omctl".into(), "dpi".into(), "prev".into(), "--device".into(), "046d:c547".into()]).unwrap();
        assert_eq!(cmd, CliCmd::Dpi { device: Some("046d:c547".into()), action: DpiAction::Prev });

        let cmd = parse_args(&["omctl".into(), "dpi".into(), "stage".into(), "3".into()]).unwrap();
        assert_eq!(cmd, CliCmd::Dpi { device: None, action: DpiAction::Stage(3) });

        let cmd = parse_args(&["omctl".into(), "dpi".into(), "1600".into(), "--device".into(), "1d57:fa60".into()]).unwrap();
        assert_eq!(cmd, CliCmd::Dpi { device: Some("1d57:fa60".into()), action: DpiAction::SetValue(1600) });
    }

    #[test]
    fn cli_parse_commands() {
        let cmd = parse_args(&["omctl".into(), "set".into(), "dpi".into(), "1600".into()]).unwrap();
        assert_eq!(
            cmd,
            CliCmd::Set { device: None, control_id: "dpi".into(), value: serde_json::json!(1600), confirmed: false }
        );
        let cmd = parse_args(&["omctl".into(), "set".into(), "polling".into(), "4000".into(), "--device".into(), "1d57:fa60".into()]).unwrap();
        assert_eq!(
            cmd,
            CliCmd::Set {
                device: Some("1d57:fa60".into()),
                control_id: "polling_rate".into(),
                value: serde_json::json!(4000),
                confirmed: false,
            }
        );
        assert!(matches!(
            parse_args(&["omctl".into(), "status".into(), "--waybar".into()]).unwrap(),
            CliCmd::Status { waybar: true, .. }
        ));
        assert!(parse_args(&["omctl".into(), "bogus".into()]).is_err());
        assert_eq!(parse_value("true"), serde_json::json!(true));
        assert_eq!(parse_value("1.5"), serde_json::json!(1.5));
        assert_eq!(parse_value("abc"), serde_json::json!("abc"));
    }

    #[test]
    fn cli_parse_version_doctor_update() {
        assert_eq!(parse_args(&["omctl".into(), "version".into()]).unwrap(), CliCmd::Version { json: false });
        assert_eq!(parse_args(&["omctl".into(), "version".into(), "--json".into()]).unwrap(), CliCmd::Version { json: true });
        assert!(parse_args(&["omctl".into(), "version".into(), "--bogus".into()]).is_err());
        assert_eq!(parse_args(&["omctl".into(), "doctor".into(), "--json".into(), "--fix-udev".into()]).unwrap(), CliCmd::Doctor { json: true, fix_udev: true });
        assert!(parse_args(&["omctl".into(), "doctor".into(), "--bogus".into()]).is_err());
        assert_eq!(
            parse_args(&["omctl".into(), "update".into(), "--check".into(), "--json".into()]).unwrap(),
            CliCmd::Update { check: true, json: true, force: false, rollback: false, version: None }
        );
        assert_eq!(
            parse_args(&["omctl".into(), "update".into(), "--rollback".into()]).unwrap(),
            CliCmd::Update { check: false, json: false, force: false, rollback: true, version: None }
        );
        assert_eq!(
            parse_args(&["omctl".into(), "update".into(), "--version".into(), "v2.1.0".into(), "--force".into()]).unwrap(),
            CliCmd::Update { check: false, json: false, force: true, rollback: false, version: Some("v2.1.0".into()) }
        );
        assert!(parse_args(&["omctl".into(), "update".into(), "--version".into()]).is_err());
        assert!(parse_args(&["omctl".into(), "update".into(), "--version".into(), "../evil".into()]).is_err());
        assert!(parse_args(&["omctl".into(), "update".into(), "--bogus".into()]).is_err());
    }

    #[test]
    fn normalize_watch_line_unwraps_state_and_passes_flat_snapshot() {
        let snap = StatusSnapshot {
            connected: true,
            device_name: Some("Superlight".into()),
            ..Default::default()
        };
        let ev = RpcEvent::State { snapshot: snap.clone() };
        let ev_json = serde_json::to_string(&ev).unwrap();
        let norm = normalize_watch_line(&ev_json).unwrap();
        let parsed_snap: StatusSnapshot = serde_json::from_str(&norm).unwrap();
        assert_eq!(parsed_snap.device_name.as_deref(), Some("Superlight"));

        let flat_json = serde_json::to_string(&snap).unwrap();
        assert_eq!(normalize_watch_line(&flat_json).unwrap(), flat_json);

        let offline_json = serde_json::to_string(&StatusSnapshot::default()).unwrap();
        assert_eq!(normalize_watch_line(&offline_json).unwrap(), offline_json);

        let other_ev = RpcEvent::Ok;
        let other_json = serde_json::to_string(&other_ev).unwrap();
        assert!(normalize_watch_line(&other_json).is_none());
    }

    #[test]
    fn read_line_capped_enforces_limit() {
        let data = b"hello\nthis line is way too long and exceeds limit\nworld\n";
        let mut cursor = std::io::Cursor::new(data);
        assert_eq!(read_line_capped(&mut cursor, 5), Some("hello".into()));
        assert_eq!(read_line_capped(&mut cursor, 10), Some("this line is way too long and exceeds limit".into()));
    }

    #[test]
    fn waybar_format_states() {
        let snap = StatusSnapshot {
            connected: true,
            device_name: Some("Superlight 2".into()),
            battery_pct: Some(84),
            dpi: Some(1600),
            polling_hz: Some(1000),
            active_game: Some("VALORANT".into()),
            low_battery_threshold: 20,
            ..Default::default()
        };
        let out: serde_json::Value =
            serde_json::from_str(&waybar_format(&snap)).expect("waybar json");
        assert_eq!(out["class"], "connected");
        assert_eq!(out["percentage"], 84);
        let wired = StatusSnapshot { battery_pct: None, ..snap.clone() };
        let out: serde_json::Value =
            serde_json::from_str(&waybar_format(&wired)).expect("wired json");
        assert!(out.get("percentage").is_none());
        let off = waybar_format(&StatusSnapshot::default());
        assert!(off.contains("\"offline\""), "{off}");
    }
}
