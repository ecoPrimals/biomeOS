// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! Lower Willis.
//!
//! The HUD is the mesh WAN IDE. This program is the LAN mirror: one binary,
//! launched on a gate, talking to the Nucleus that is already running on
//! that same gate. Each face attenuates toward the other.
//!
//! The composition is `nucleus_complete`: tower (bearDog, songBird), node
//! (toadStool), nest (nestGate), and squirrel registered on top. A socket
//! in the biomeOS runtime directory means that primal is here. Nothing in
//! this report is fetched from Willis.

use serde_json::{Value, json};

/// This face.
pub const SEAT: &str = "lower-willis";
/// The upper face this one inverts.
pub const MIRROR: &str = "hud";
/// The deployment graph this roster follows.
pub const COMPOSITION: &str = "nucleus_complete";

/// One seat in the full Nucleus.
struct Seat {
    layer: &'static str,
    primal: &'static str,
    socket: &'static str,
}

/// The seventeen. Tower, node, nest, and the agent are the composition.
/// The ring is the rest of the body. A name here is what the window matches.
const NUCLEUS: &[Seat] = &[
    Seat { layer: "tower", primal: "bearDog", socket: "beardog" },
    Seat { layer: "tower", primal: "songBird", socket: "songbird" },
    Seat { layer: "node", primal: "toadStool", socket: "toadstool" },
    Seat { layer: "nest", primal: "nestGate", socket: "nestgate" },
    Seat { layer: "agent", primal: "squirrel", socket: "squirrel" },
    Seat { layer: "ring", primal: "barracuda", socket: "barracuda" },
    Seat { layer: "ring", primal: "coralreef", socket: "coralreef" },
    Seat { layer: "ring", primal: "rhizocrypt", socket: "rhizocrypt" },
    Seat { layer: "ring", primal: "loamspine", socket: "loamspine" },
    Seat { layer: "ring", primal: "sweetgrass", socket: "sweetgrass" },
    Seat { layer: "ring", primal: "skunkbat", socket: "skunkbat" },
    Seat { layer: "ring", primal: "biomeos", socket: "biomeos" },
    Seat { layer: "ring", primal: "petaltongue", socket: "petaltongue" },
    Seat { layer: "ring", primal: "sourdough", socket: "sourdough" },
    Seat { layer: "ring", primal: "swarmvine", socket: "swarmvine" },
    Seat { layer: "ring", primal: "bingocube", socket: "bingocube" },
    Seat { layer: "ring", primal: "dromedary", socket: "dromedary" },
];

const LAYERS: [&str; 5] = ["tower", "node", "nest", "agent", "ring"];

/// Gates this binary is built to be installed on. The address of a gate is
/// not stored here; each copy discovers only the primals on its own device.
const INSTALL: [&str; 3] = ["northgate", "eastgate", "biomegate"];

/// What of the Nucleus is on this device.
pub fn report(present: &[String]) -> Value {
    let here: Vec<String> = present.iter().map(|name| name.to_ascii_lowercase()).collect();
    let primals: Vec<Value> = NUCLEUS
        .iter()
        .map(|seat| {
            json!({
                "layer": seat.layer,
                "primal": seat.primal,
                "socket": seat.socket,
                "here": here.iter().any(|name| name == seat.socket),
            })
        })
        .collect();
    let layers: Vec<Value> = LAYERS
        .into_iter()
        .map(|layer| {
            let of = NUCLEUS.iter().filter(|seat| seat.layer == layer).count();
            let got = NUCLEUS
                .iter()
                .filter(|seat| seat.layer == layer && here.iter().any(|name| name == seat.socket))
                .count();
            json!({ "layer": layer, "here": got, "of": of })
        })
        .collect();
    let also: Vec<&String> = present
        .iter()
        .filter(|name| {
            !NUCLEUS.iter().any(|seat| seat.socket == name.to_ascii_lowercase())
        })
        .collect();
    json!({
        "seat": SEAT,
        "mirror": MIRROR,
        "composition": COMPOSITION,
        "install": INSTALL,
        "law": "The HUD is the mesh WAN IDE. This program is the LAN mirror. Each face attenuates toward the other.",
        "layers": layers,
        "primals": primals,
        "also": also,
    })
}

#[cfg(test)]
mod tests {
    use super::report;

    #[test]
    fn a_full_tower_is_two_sockets() {
        let found = report(&["bearDog".into(), "songbird".into(), "sweetgrass".into()]);
        let layers = found["layers"].as_array().expect("layers");
        let tower = layers
            .iter()
            .find(|layer| layer["layer"] == "tower")
            .expect("tower");
        assert_eq!(tower["here"], 2);
        assert_eq!(tower["of"], 2);
        let node = layers
            .iter()
            .find(|layer| layer["layer"] == "node")
            .expect("node");
        assert_eq!(node["here"], 0);
        assert!(found["law"]
            .as_str()
            .expect("law")
            .contains("LAN mirror"));
        let sweet = found["primals"]
            .as_array()
            .expect("primals")
            .iter()
            .find(|seat| seat["socket"] == "sweetgrass")
            .expect("sweetgrass");
        assert_eq!(sweet["here"], true);
        assert!(found["also"].as_array().expect("also").is_empty());
    }
}
