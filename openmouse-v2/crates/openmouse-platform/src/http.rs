use serde::de::DeserializeOwned;
use std::time::Duration;

pub const DEFAULT_MAX_BYTES: usize = 32 * 1024 * 1024;

pub fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_global(Some(Duration::from_secs(120)))
        .build();
    ureq::Agent::new_with_config(config)
}

pub fn get_bytes_capped(agent: &ureq::Agent, url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut resp = agent.get(url).call().map_err(|e| e.to_string())?;
    resp.body_mut()
        .with_config()
        .limit(max_bytes as u64)
        .read_to_vec()
        .map_err(|e| e.to_string())
}

pub fn get_text_capped(agent: &ureq::Agent, url: &str, max_bytes: usize) -> Result<String, String> {
    let bytes = get_bytes_capped(agent, url, max_bytes)?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

pub fn get_json_capped<T: DeserializeOwned>(agent: &ureq::Agent, url: &str, max_bytes: usize) -> Result<T, String> {
    let text = get_text_capped(agent, url, max_bytes)?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    pub fn serve_once(status: &str, body: &[u8]) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let status = status.to_string();
        let body = body.to_vec();
        thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
                let _ = stream.flush();
            }
        });
        format!("http://127.0.0.1:{port}/x")
    }

    #[test]
    fn http_caps_body() {
        let url = serve_once("200 OK", b"hello");
        let out = get_bytes_capped(&agent(), &url, 1024).expect("get");
        assert_eq!(out, b"hello");
    }
    #[test]
    fn http_limit_enforced() {
        let url = serve_once("200 OK", b"0123456789abcdef");
        let r = get_bytes_capped(&agent(), &url, 4);
        assert!(r.is_err(), "{r:?}");
    }
    #[test]
    fn http_404_is_error() {
        let url = serve_once("404 Not Found", b"nope");
        assert!(get_bytes_capped(&agent(), &url, 1024).is_err());
    }
}
