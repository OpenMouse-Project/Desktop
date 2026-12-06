//! The overlay server answers OBS with the page and the latest mouse.

use openmouse_gpui::obs::{ObsServer, Snapshot, PORT};
use std::io::{Read, Write};

fn get(path: &str) -> String {
    String::from_utf8(get_bytes(path)).expect("text")
}

fn get_bytes(path: &str) -> Vec<u8> {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", PORT)).expect("connect");
    write!(stream, "GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    reply
}

#[test]
fn serves_the_page_and_the_published_mouse() {
    let mut server = ObsServer::default();
    // The port is taken while a real copy of the app is serving OBS.
    if server.start().is_err() {
        eprintln!("port {PORT} is in use; nothing to check");
        return;
    }
    server.publish(Snapshot { name: Some("Test mouse".into()), dpi: Some(800.0), ..Default::default() });
    assert!(get("/").contains("OpenMouse overlay"));
    let state = get("/state");
    assert!(state.contains("\"name\":\"Test mouse\"") && state.contains("800"));
    // Only OBS loads this: other web pages are not invited to read it.
    assert!(!state.contains("Access-Control-Allow-Origin"));
    assert!(get_bytes("/logo").starts_with(b"HTTP/1.1 200"));
    assert!(get("/nothing").starts_with("HTTP/1.1 404"));
    server.stop();
}
