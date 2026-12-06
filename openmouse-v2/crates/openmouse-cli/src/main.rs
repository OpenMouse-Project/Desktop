use openmouse_core::engine::StatusSnapshot;
use openmouse_core::rpc::{DeviceSummary, RpcEvent, RpcRequest};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::time::Duration;

#[cfg(unix)]
fn daemon_sock_path() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_RUNTIME_DIR") {
        if !x.is_empty() {
            return PathBuf::from(x).join("openmouse/openmouse-daemon.sock");
        }
    }
    std::env::temp_dir().join("openmouse/openmouse-daemon.sock")
}

#[cfg(not(unix))]
fn daemon_sock_path() -> PathBuf {
    PathBuf::from("openmouse-daemon.sock")
}

fn connect_daemon() -> Option<interprocess::local_socket::Stream> {
    #[cfg(unix)]
    {
        use interprocess::local_socket::{GenericFilePath, ToFsName, prelude::*};
        let path = daemon_sock_path();
        let name = path
            .to_string_lossy()
            .into_owned()
            .as_str()
            .to_fs_name::<GenericFilePath>()
            .ok()?
            .into_owned();
        interprocess::local_socket::Stream::connect(name).ok()
    }
    #[cfg(windows)]
    {
        use interprocess::local_socket::{GenericNamespaced, ToNsName, prelude::*};
        let name = "openmouse-daemon".to_ns_name::<GenericNamespaced>().ok()?.into_owned();
        interprocess::local_socket::Stream::connect(name).ok()
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

fn send_request(req: &RpcRequest) -> Option<String> {
    let mut stream = connect_daemon()?;
    let line = serde_json::to_string(req).ok()?;
    stream.write_all(line.as_bytes()).ok()?;
    stream.write_all(b"\n").ok()?;
    stream.flush().ok()?;
    let mut reader = BufReader::new(stream);
    let mut out = String::new();
    reader.read_line(&mut out).ok()?;
    Some(out.trim_end().to_string())
}

fn send_request_multi(req: &RpcRequest, lines: usize) -> Vec<String> {
    let mut out = Vec::new();
    let Some(mut stream) = connect_daemon() else { return out };
    let Ok(line) = serde_json::to_string(req) else { return out };
    if stream.write_all(line.as_bytes()).is_err() {
        return out;
    }
    let _ = stream.write_all(b"\n");
    let _ = stream.flush();
    let mut reader = BufReader::new(stream);
    for _ in 0..lines {
        let mut l = String::new();
        match reader.read_line(&mut l) {
            Ok(0) | Err(_) => break,
            Ok(_) => out.push(l.trim_end().to_string()),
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
    if let Some(line) = send_request(&RpcRequest::GetState) {
        if let Ok(RpcEvent::State { snapshot }) = serde_json::from_str::<RpcEvent>(&line) {
            return Some(snapshot);
        }
        if let Ok(snap) = serde_json::from_str::<StatusSnapshot>(&line) {
            return Some(snap);
        }
    }
    let json = openmouse_platform::single_instance::query_status(Duration::from_millis(500))?;
    serde_json::from_str::<StatusSnapshot>(&json).ok()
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
        other => Err(format!("unknown command: {other}")),
    }
}

#[derive(Debug, PartialEq)]
pub enum CliCmd {
    Help,
    List,
    Status { waybar: bool, json: bool, watch: bool },
    Set { device: Option<String>, control_id: String, value: serde_json::Value, confirmed: bool },
    ProfileApply(String),
    ProfileRelease,
    Sniff { device: Option<String>, emit_toml: bool },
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

fn run_watch() -> ! {
    let mut printed_offline = false;
    let mut backoff_ms: u64 = 500;
    loop {
        if let Some(mut stream) = connect_daemon() {
            if stream.write_all(b"{\"op\":\"subscribe\"}\n").is_ok() {
                printed_offline = false;
                backoff_ms = 500;
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            print!("{line}");
                            if !line.ends_with('\n') {
                                println!();
                            }
                            let _ = std::io::stdout().flush();
                        }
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
    println!("  profile apply <game>                  activate profile for running game name");
    println!("  profile release                       release active profile override");
    println!("  sniff [--device <k>] [--emit-toml]    stream packet diffs / emit a TOML spec template");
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
                Some(line) => {
                    // Synchronous decision from the daemon (older daemons reply {"op":"ok"}).
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) {
                        match v.get("op").and_then(|o| o.as_str()) {
                            Some("write_result") => {
                                match v.get("status").and_then(|s| s.as_str()) {
                                    Some("warning_required") => {
                                        let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("write requires confirmation");
                                        eprintln!("omctl: warning: {msg}");
                                        eprintln!("Re-run with --confirmed to apply");
                                        std::process::exit(3);
                                    }
                                    Some("written") => {}
                                    _ => {
                                        eprintln!("omctl: unexpected daemon reply: {line}");
                                        std::process::exit(1);
                                    }
                                }
                            }
                            Some("error") => {
                                let msg = v.get("message").and_then(|m| m.as_str()).unwrap_or("daemon error");
                                eprintln!("omctl: {msg}");
                                std::process::exit(1);
                            }
                            _ => {}
                        }
                    }
                }
                None => {
                    eprintln!("omctl: daemon unreachable");
                    std::process::exit(1);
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
            let device_key = match send_request(&RpcRequest::ListDevices) {
                Some(line) => serde_json::from_str::<RpcEvent>(&line).ok().and_then(|ev| match ev {
                    RpcEvent::Devices { devices } => devices.first().map(|d| d.key.clone()),
                    _ => None,
                }),
                None => None,
            };
            let Some(device_key) = device_key else {
                eprintln!("omctl: no device available (daemon offline?)");
                std::process::exit(1);
            };
            match send_request(&RpcRequest::SetOverride { device_key, game: None }) {
                Some(_) => {}
                None => {
                    eprintln!("omctl: daemon unreachable");
                    std::process::exit(1);
                }
            }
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
