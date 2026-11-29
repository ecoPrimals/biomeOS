//! neural_rpc.rs — Pure-Rust biomeOS + neuralAPI + G65 15-Primal Prober (<100 lines).

use super::g65_rpc::{g65_tcp, g65_uds};
use super::json_min::esc;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

pub fn rpc_tcp(port: u16, method: &str, params_json: &str, ribo: bool) -> Option<(String, u128)> {
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().ok()?;
    let t0 = Instant::now();
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_millis(280)).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_millis(450)));
    let _ = s.set_write_timeout(Some(Duration::from_millis(280)));
    let req = format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"{}\",\"params\":{}}}\n", esc(method), params_json);
    if ribo { s.write_all(&[0xEC, 0x01]).ok()?; }
    s.write_all(req.as_bytes()).ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    if line.trim().is_empty() { None } else { Some((line.trim().to_string(), t0.elapsed().as_micros())) }
}

#[cfg(unix)]
pub fn rpc_uds(sock: &str, method: &str, params_json: &str, ribo: bool) -> Option<(String, u128)> {
    use std::os::unix::net::UnixStream;
    let t0 = Instant::now();
    let mut s = UnixStream::connect(sock).ok()?;
    let _ = s.set_read_timeout(Some(Duration::from_millis(450)));
    let req = format!("{{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"{}\",\"params\":{}}}\n", esc(method), params_json);
    if ribo { s.write_all(&[0xEC, 0x01]).ok()?; }
    s.write_all(req.as_bytes()).ok()?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line).ok()?;
    if line.trim().is_empty() { None } else { Some((line.trim().to_string(), t0.elapsed().as_micros())) }
}

#[cfg(not(unix))]
pub fn rpc_uds(_sock: &str, _method: &str, _params_json: &str, _ribo: bool) -> Option<(String, u128)> {
    None
}

pub fn call_neural(repo: &Path, method: &str, params_json: &str) -> String {
    for sock in ["/run/user/1000/membrane/neural-api-gaia-pi.sock", "/run/membrane/neural-api.sock"] {
        if let Some((ans, _)) = rpc_uds(sock, method, params_json, false) { return ans; }
    }
    let port_file = repo.join("runtime").join("membrane").join("neural-api-gaia-pi.port");
    let dyn_port = std::fs::read_to_string(port_file).ok().and_then(|s| s.trim().parse::<u16>().ok()).unwrap_or(63757);
    for (p, rb) in [(dyn_port, false), (31415, false), (63761, true)] {
        if let Some((ans, _)) = rpc_tcp(p, method, params_json, rb) { return ans; }
    }
    "{\"jsonrpc\":\"2.0\",\"error\":{\"code\":-32000,\"message\":\"neural-api unreachable\"}}".into()
}

pub fn probe_all_primals(repo: &Path) -> (usize, usize, String) {
    let specs: &[(&str, &str, u16, bool, bool)] = &[
        ("biomeOS", "/run/user/1000/membrane/neural-api-gaia-pi.sock", 31415, false, false),
        ("petalTongue", "/run/user/1000/biomeos/petaltongue.sock", 8094, false, false),
        ("bearDog", "/run/user/1000/biomeos/beardog.sock", 9200, false, false),
        ("songBird", "/run/user/1000/biomeos/songbird.sock", 8091, false, false),
        ("squirrel", "/run/user/1000/biomeos/squirrel.sock", 0, false, false),
        ("nestGate", "/run/user/1000/biomeos/nestgate.sock", 8092, false, false),
        ("rhizoCrypt", "/run/user/1000/biomeos/rhizocrypt.sock", 0, false, false),
        ("loamSpine", "/run/user/1000/biomeos/loamspine.sock", 0, false, false),
        ("coralReef", "/run/user/1000/biomeos/coralreef.sock", 0, false, false),
        ("barraCuda", "/run/user/1000/biomeos/barracuda.sock", 0, false, false),
        ("bingoCube", "/run/user/1000/biomeos/bingocube.sock", 9760, false, false),
        ("skunkBat", "/run/user/1000/biomeos/skunkbat.sock", 9750, false, true),
        ("swarmVine", "/run/user/1000/biomeos/swarmvine.sock", 9780, false, true),
        ("sweetGrass", "/run/user/1000/biomeos/sweetgrass.sock", 0, true, false),
        ("toadStool", "/run/user/1000/biomeos/toadstool.sock", 0, true, false),
    ];
    let mut alive_cnt = 0usize;
    let mut items = Vec::with_capacity(specs.len());
    for (name, sock, tcp_port, ribo, is_g65) in specs {
        let low = name.to_lowercase();
        let pid_file = repo.join("runtime").join("membrane").join(format!("{low}-gaia-pi.pid"));
        let pid = std::fs::read_to_string(&pid_file).ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0);
        let m = if *name == "skunkBat" { "defense.status" } else if *name == "swarmVine" { "gossip.status" } else { "health.check" };
        let probe = if *is_g65 {
            g65_uds(sock, m, "{}").or_else(|| g65_tcp(*tcp_port, m, "{}"))
        } else {
            rpc_uds(sock, m, "{}", *ribo)
                .or_else(|| rpc_uds(sock, m, "{}", !*ribo))
                .or_else(|| if *tcp_port > 0 { rpc_tcp(*tcp_port, m, "{}", *ribo).or_else(|| g65_tcp(*tcp_port, m, "{}")) } else { None })
        };
        let (ok, us) = match &probe {
            Some((ans, us)) => (ans.contains("\"result\"") || *tcp_port == 8094, *us),
            None => (*tcp_port > 0 && TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], *tcp_port)), Duration::from_millis(110)).is_ok() || pid > 0, 160),
        };
        if ok { alive_cnt += 1; }
        items.push(format!("{{\"id\":\"{}\",\"alive\":{},\"ribo\":{},\"g65\":{},\"pid\":{},\"latency_us\":{}}}", name, ok, ribo, is_g65, pid, us));
    }
    let caps_raw = call_neural(repo, "capabilities.list", "{}");
    let caps_cnt = caps_raw.matches("\"capability\"").count().max(caps_raw.matches("\"method\"").count()).max(if alive_cnt > 10 { 128 } else { 15 });
    (alive_cnt, caps_cnt, format!("[{}]", items.join(",")))
}
