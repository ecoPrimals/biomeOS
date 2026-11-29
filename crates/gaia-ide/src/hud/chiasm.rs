//! chiasm.rs — Trinocular 3-Eye Optic Chiasm & 90° Same-Eye Cross-Pole State (<100 lines).

use super::json_min::{bool_field, esc, f64_field, str_field};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Default)]
pub struct EyeSnap {
    pub device: String,
    pub gx: f64,
    pub gy: f64,
    pub beta: f64,
    pub gamma: f64,
    pub view: String,
    pub organ: String,
    pub klein: bool,
    pub blink: bool,
    pub vantage: String,
    pub ts: f64,
}

#[derive(Clone, Default)]
pub struct ChiasmRoom {
    pub left: Option<EyeSnap>,
    pub right: Option<EyeSnap>,
    pub hook: String,
    pub organ: String,
    pub hook_by: String,
    pub hook_seq: u64,
    pub klein: bool,
    pub vantage: String,
}

pub fn now_secs() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64())
}

pub fn apply_post(rooms: &mut HashMap<String, ChiasmRoom>, body: &str) -> String {
    let rid = str_field(body, "chiasm").unwrap_or_else(|| "house".into());
    let rm = rooms.entry(rid.clone()).or_default();
    let eye = str_field(body, "eye").unwrap_or_default().to_lowercase();
    if let Some(v) = str_field(body, "vantage") {
        rm.vantage = v;
    }
    if bool_field(body, "close").unwrap_or(false) {
        if eye == "left" { rm.left = None; } else if eye == "right" { rm.right = None; }
        return render_room(&rid, rm);
    }
    let snap = EyeSnap {
        device: str_field(body, "device").unwrap_or_else(|| eye.clone()),
        gx: f64_field(body, "gx").unwrap_or(0.5).clamp(0.0, 1.0),
        gy: f64_field(body, "gy").unwrap_or(0.5).clamp(0.0, 1.0),
        beta: f64_field(body, "beta").unwrap_or(45.0).clamp(-180.0, 180.0),
        gamma: f64_field(body, "gamma").unwrap_or(0.0).clamp(-90.0, 90.0),
        view: str_field(body, "view").unwrap_or_else(|| "centre".into()),
        organ: str_field(body, "organ").unwrap_or_else(|| "chipmunk".into()),
        klein: bool_field(body, "klein").unwrap_or(rm.klein),
        blink: bool_field(body, "blink").unwrap_or(false),
        vantage: str_field(body, "vantage").unwrap_or_else(|| if rm.vantage.is_empty() { "local".into() } else { rm.vantage.clone() }),
        ts: now_secs(),
    };
    rm.klein = snap.klein;
    if eye == "left" { rm.left = Some(snap); } else if eye == "right" { rm.right = Some(snap); }
    if let Some(bl) = bool_field(body, "blink_left") { if let Some(l) = &mut rm.left { l.blink = bl; } }
    if let Some(br) = bool_field(body, "blink_right") { if let Some(r) = &mut rm.right { r.blink = br; } }
    if let Some(hk) = str_field(body, "hook") {
        rm.hook = hk;
        rm.organ = str_field(body, "organ").unwrap_or_else(|| "chipmunk".into());
        rm.hook_by = eye;
        rm.hook_seq += 1;
    }
    render_room(&rid, rm)
}

pub fn render_room(rid: &str, rm: &ChiasmRoom) -> String {
    let now = now_secs();
    let l = rm.left.as_ref().filter(|x| now - x.ts < 30.0);
    let r = rm.right.as_ref().filter(|x| now - x.ts < 30.0);
    let (lp, rp) = (l.is_some(), r.is_some());
    let (bl, br) = (l.is_some_and(|x| x.blink), r.is_some_and(|x| x.blink));
    let (lo, ro) = (lp && !bl, rp && !br);
    let (lx, ly) = l.map_or((0.35, 0.55), |x| (x.gx, x.gy));
    let (rx, ry) = r.map_or((0.65, 0.45), |x| (x.gx, x.gy));
    let disp = ((lx - rx).powi(2) + (ly - ry).powi(2)).sqrt();
    let verg = if lp && rp { ((1.0 - (disp / 0.85).min(1.0)) * 100.0).max(0.0) } else { 61.8 };
    let (fx, fy) = match (lo, ro) {
        (true, true) => ((lx + rx + 0.5) / 3.0, (ly + ry + 0.5) / 3.0),
        (true, false) => (lx * 0.58 + 0.21, ly * 0.58 + 0.21),
        (false, true) => (rx * 0.58 + 0.21, ry * 0.58 + 0.21),
        (false, false) => (0.5, 0.5),
    };
    let vant = if rm.vantage.is_empty() { "local" } else { rm.vantage.as_str() };
    let eye_json = |e: Option<&EyeSnap>| match e {
        Some(s) => format!("{{\"device\":\"{}\",\"gx\":{:.4},\"gy\":{:.4},\"beta\":{:.1},\"gamma\":{:.1},\"view\":\"{}\",\"organ\":\"{}\",\"klein\":{},\"blink\":{},\"vantage\":\"{}\",\"ts\":{:.3}}}", esc(&s.device), s.gx, s.gy, s.beta, s.gamma, esc(&s.view), esc(&s.organ), s.klein, s.blink, esc(&s.vantage), s.ts),
        None => "null".into(),
    };
    format!("{{\"ok\":true,\"engine\":\"gaia-hud-rs\",\"chiasm\":\"{}\",\"ts\":{:.3},\"locked\":true,\"same_eye_90deg\":true,\"trinocular\":{},\"third_eye_open\":true,\"eyes_open\":{},\"eyes_total\":3,\"left_paired\":{},\"right_paired\":{},\"left_open\":{},\"right_open\":{},\"blink_left\":{},\"blink_right\":{},\"disparity\":{:.4},\"vergence\":{:.1},\"left\":{},\"right\":{},\"focus\":{{\"x\":{:.4},\"y\":{:.4},\"organ\":\"{}\",\"klein\":{},\"vantage\":\"{}\",\"hook\":\"{}\",\"hook_by\":\"{}\",\"hook_seq\":{}}},\"pi_lan\":{{\"self_ip\":\"192.168.4.147\",\"self_gate\":\"northGate\",\"northGate\":\"192.168.4.147\",\"eastGate\":\"192.168.4.248\",\"grapheneGate\":\"192.168.9.217\",\"gate_port\":8443}}}}", esc(rid), now, lo && ro, 1 + usize::from(lo) + usize::from(ro), lp, rp, lo, ro, bl, br, disp, verg, eye_json(l), eye_json(r), fx, fy, esc(if rm.organ.is_empty() { "chipmunk" } else { &rm.organ }), rm.klein, esc(vant), esc(&rm.hook), esc(&rm.hook_by), rm.hook_seq)
}
