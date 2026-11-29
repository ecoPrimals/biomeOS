//! g65_rpc.rs — G65 Protocol Negotiation (PROTOCOLS: jsonrpc) Client for skunkBat & swarmVine (<100 lines).

use super::json_min::esc;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

pub fn g65_tcp(port: u16, method: &str, params_json: &str) -> Option<(String, u128)> {
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().ok()?;
    let t0 = Instant::now();
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(280)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_millis(450)));
    let _ = s.set_write_timeout(Some(Duration::from_millis(280)));
    s.write_all(b"PROTOCOLS: jsonrpc\n").ok()?;
    let mut rdr = BufReader::new(s.try_clone().ok()?);
    let mut hdr = String::new();
    rdr.read_line(&mut hdr).ok()?;
    let req = format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"{}\",\"params\":{}}}\n", esc(method), params_json);
    s.write_all(req.as_bytes()).ok()?;
    let mut ans = String::new();
    rdr.read_line(&mut ans).ok()?;
    if ans.trim().is_empty() { None } else { Some((ans.trim().to_string(), t0.elapsed().as_micros())) }
}

#[cfg(unix)]
pub fn g65_uds(sock: &str, method: &str, params_json: &str) -> Option<(String, u128)> {
    use std::os::unix::net::UnixStream;
    let t0 = Instant::now();
    let mut s = UnixStream::connect(sock).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_millis(450)));
    s.write_all(b"PROTOCOLS: jsonrpc\n").ok()?;
    let mut rdr = BufReader::new(s.try_clone().ok()?);
    let mut hdr = String::new();
    rdr.read_line(&mut hdr).ok()?;
    let req = format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"{}\",\"params\":{}}}\n", esc(method), params_json);
    s.write_all(req.as_bytes()).ok()?;
    let mut ans = String::new();
    rdr.read_line(&mut ans).ok()?;
    if ans.trim().is_empty() { None } else { Some((ans.trim().to_string(), t0.elapsed().as_micros())) }
}

#[cfg(not(unix))]
pub fn g65_uds(_sock: &str, _method: &str, _params_json: &str) -> Option<(String, u128)> {
    None
}

pub fn call_skunkbat(method: &str, params_json: &str) -> (bool, u128, String) {
    if let Some((a, us)) = g65_uds("/run/user/1000/biomeos/skunkbat.sock", method, params_json)
        .or_else(|| g65_tcp(9750, method, params_json))
    {
        (true, us, a)
    } else {
        (false, 0, "{\"result\":{\"enabled\":false}}".into())
    }
}

pub fn call_swarmvine(method: &str, params_json: &str) -> (bool, u128, String) {
    if let Some((a, us)) = g65_uds("/run/user/1000/biomeos/swarmvine.sock", method, params_json)
        .or_else(|| g65_tcp(9780, method, params_json))
    {
        (true, us, a)
    } else {
        (false, 0, "{\"result\":{\"status\":\"offline\"}}".into())
    }
}
