//! Lightweight OSCQuery HTTP/JSON discovery & schema server.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use serde_json::{Value, json};

/// Configuration for [`OscQueryServer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OscQueryConfig {
    pub service_name: String,
    pub osc_ip: String,
    pub osc_port: u16,
    pub http_port: u16,
}

impl Default for OscQueryConfig {
    fn default() -> Self {
        Self {
            service_name: "OpenLightingConsole".into(),
            osc_ip: "127.0.0.1".into(),
            osc_port: 8000,
            http_port: 8080,
        }
    }
}

/// Build the OSCQuery `/?HOST_INFO` JSON payload.
pub fn build_host_info_json(cfg: &OscQueryConfig) -> Value {
    json!({
        "NAME": cfg.service_name,
        "OSC_IP": cfg.osc_ip,
        "OSC_PORT": cfg.osc_port,
        "OSC_TRANSPORT": "UDP",
        "EXTENSIONS": {
            "ACCESS": true,
            "RANGE": true,
            "VALUE": true,
        }
    })
}

/// Build the root OSCQuery `/` node tree JSON payload for OLC routes.
pub fn build_root_tree_json(cfg: &OscQueryConfig) -> Value {
    json!({
        "FULL_PATH": "/",
        "DESCRIPTION": cfg.service_name,
        "CONTENTS": {
            "olc": {
                "FULL_PATH": "/olc",
                "CONTENTS": {
                    "grand_master": {
                        "FULL_PATH": "/olc/grand_master",
                        "TYPE": "f",
                        "ACCESS": 3,
                        "RANGE": [{ "MIN": 0.0, "MAX": 1.0 }],
                        "VALUE": [1.0]
                    },
                    "blackout": {
                        "FULL_PATH": "/olc/blackout",
                        "TYPE": "T",
                        "ACCESS": 3,
                        "VALUE": [false]
                    },
                    "cmd": {
                        "FULL_PATH": "/olc/cmd",
                        "TYPE": "s",
                        "ACCESS": 2
                    },
                    "clear": {
                        "FULL_PATH": "/olc/clear",
                        "TYPE": "T",
                        "ACCESS": 2
                    },
                    "key": {
                        "FULL_PATH": "/olc/key",
                        "CONTENTS": {
                            "go": { "FULL_PATH": "/olc/key/go", "TYPE": "T", "ACCESS": 2 },
                            "goback": { "FULL_PATH": "/olc/key/goback", "TYPE": "T", "ACCESS": 2 },
                            "pause": { "FULL_PATH": "/olc/key/pause", "TYPE": "T", "ACCESS": 2 }
                        }
                    }
                }
            }
        }
    })
}

/// Background HTTP/1.1 server exposing OSCQuery `/?HOST_INFO` and `/` tree endpoints.
pub struct OscQueryServer {
    bound_addr: SocketAddr,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl OscQueryServer {
    /// Bind on `127.0.0.1:<http_port>` (use `0` for OS-assigned ephemeral port) and start serving.
    pub fn start(cfg: OscQueryConfig) -> std::io::Result<Self> {
        let addr = format!("127.0.0.1:{}", cfg.http_port);
        let listener = TcpListener::bind(&addr)?;
        listener.set_nonblocking(true)?;
        let bound_addr = listener.local_addr()?;
        let stop_flag = Arc::new(AtomicBool::new(false));
        let stop_clone = Arc::clone(&stop_flag);

        let handle = thread::spawn(move || {
            while !stop_clone.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = handle_client(stream, &cfg);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            bound_addr,
            stop_flag,
            handle: Some(handle),
        })
    }

    /// Return the local socket address the HTTP server is listening on.
    pub fn bound_addr(&self) -> SocketAddr {
        self.bound_addr
    }

    /// Stop the server and join its background thread.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for OscQueryServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn handle_client(mut stream: TcpStream, cfg: &OscQueryConfig) -> std::io::Result<()> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let mut buf = [0u8; 2048];
    let n = stream.read(&mut buf)?;
    if n == 0 {
        return Ok(());
    }
    let req = String::from_utf8_lossy(&buf[..n]);
    let first_line = req.lines().next().unwrap_or("");
    let path = first_line.split_whitespace().nth(1).unwrap_or("/");

    let (status, body) = if path == "/?HOST_INFO" || path.ends_with("HOST_INFO") {
        ("200 OK", build_host_info_json(cfg).to_string())
    } else if path == "/" || path.starts_with("/?") {
        ("200 OK", build_root_tree_json(cfg).to_string())
    } else {
        ("404 Not Found", "{\"error\":\"not found\"}".to_string())
    };

    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(resp.as_bytes())?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn http_get(addr: SocketAddr, path: &str) -> String {
        let mut stream = TcpStream::connect(addr).expect("connect loopback");
        let req = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).expect("write request");
        let mut resp = String::new();
        stream.read_to_string(&mut resp).expect("read response");
        resp
    }

    #[test]
    fn serves_host_info_and_root_tree_over_loopback() {
        let cfg = OscQueryConfig {
            service_name: "OLC Test".into(),
            osc_ip: "127.0.0.1".into(),
            osc_port: 8123,
            http_port: 0,
        };
        let mut server = OscQueryServer::start(cfg).expect("start oscquery");
        let addr = server.bound_addr();

        let host_resp = http_get(addr, "/?HOST_INFO");
        assert!(host_resp.contains("200 OK"));
        assert!(host_resp.contains("\"OSC_PORT\":8123"));
        assert!(host_resp.contains("\"OSC_TRANSPORT\":\"UDP\""));

        let tree_resp = http_get(addr, "/");
        assert!(tree_resp.contains("200 OK"));
        assert!(tree_resp.contains("/olc/grand_master"));

        server.stop();
    }
}
