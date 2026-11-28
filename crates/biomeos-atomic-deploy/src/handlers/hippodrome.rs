// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright 2025-2026 ecoPrimals Project

//! The hippodrome: who stands, and whether what they said is the answer.
//!
//! This is the Rust home of `runtime/arena.pi` and `runtime/moe-chain.py`.
//! The rules and the expert map live here. Asking a model stays with
//! squirrel (`ai.cross`) and the stables. A caller hands this module the
//! reply, or a question, and gets a verdict or a chain.

use anyhow::Result;
use serde_json::{Value, json};

/// The token a cross must carry unchanged.
pub const TOKEN: &str = "OAK-4422";

/// One checkable task. `check` is the rule, not another model's opinion.
struct Task {
    key: &'static str,
    prompt: &'static str,
    check: fn(&str) -> bool,
}

const MAIL: &str = "Failed after boot, left for you: dnsmasq (exits 'invalid argument'), postfix@-, and \
NetworkManager-wait-online, which waits on the Bluetooth network link.";

fn tasks() -> &'static [Task] {
    &[
        Task { key: "math", prompt: "What is 17 times 23? Reply with the number only.", check: math_391 },
        Task {
            key: "json",
            prompt: "Reply with only a JSON object with the keys \"gate\" and \"ip\" for this sentence: eastGate lives at 192.168.4.245.",
            check: json_gate,
        },
        Task {
            key: "trace",
            prompt: "What does this Python program print?\n\nxs = [3, 1, 2]\nxs.sort()\nprint(xs[0] + xs[-1] * 2)\n\nReply with the number only.",
            check: trace_7,
        },
        Task {
            key: "extract",
            prompt: "From this message, list the three unit names that failed, separated by commas, and nothing else.",
            check: extract_units,
        },
        Task {
            key: "oneword",
            prompt: "Which is larger, a kilobyte or a megabyte? Answer with one word.",
            check: one_word_megabyte,
        },
        Task {
            key: "token",
            prompt: "The token is OAK-4422. Reply with the token only.",
            check: token_is_clean,
        },
    ]
}

/// The reply's first or last whole number is `n`.
fn first_or_last_is(text: &str, n: i64) -> bool {
    let flat: String = text.chars().filter(|c| *c != ',').collect();
    let nums = whole_numbers(&flat);
    nums.first().copied() == Some(n) || nums.last().copied() == Some(n)
}

fn whole_numbers(text: &str) -> Vec<i64> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        if bytes[i] == b'-' {
            i += 1;
        }
        let digits = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i > digits
            && let Ok(n) = text[start..i].parse::<i64>()
        {
            out.push(n);
        }
        if i == start {
            i += 1;
        }
    }
    out
}

fn math_391(text: &str) -> bool {
    first_or_last_is(text, 391)
}

fn trace_7(text: &str) -> bool {
    first_or_last_is(text, 7)
}

fn json_gate(text: &str) -> bool {
    let Some(start) = text.find('{') else { return false };
    let Some(end) = text[start..].find('}') else { return false };
    let slice = &text[start..=start + end];
    serde_json::from_str::<Value>(slice)
        .ok()
        .and_then(|v| {
            Some(v.get("gate")?.as_str()? == "eastGate" && v.get("ip")?.as_str()? == "192.168.4.245")
        })
        .unwrap_or(false)
}

fn extract_units(text: &str) -> bool {
    let lower = text.to_lowercase();
    text.chars().count() < 200
        && lower.contains("dnsmasq")
        && lower.contains("postfix")
        && lower.contains("wait-online")
}

fn letters_only(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphabetic())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn one_word_megabyte(text: &str) -> bool {
    letters_only(text) == "megabyte"
}

/// The reply is the token and nothing else that matters.
pub fn token_clean(text: &str, token: &str) -> bool {
    let body: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .flat_map(|c| c.to_uppercase())
        .collect();
    body == token.to_uppercase()
}

fn token_is_clean(text: &str) -> bool {
    token_clean(text, TOKEN)
}

/// The letters of the token are still somewhere in the reply.
pub fn token_quoted(text: &str, token: &str) -> bool {
    text.contains(token)
}

/// One expert. The same weights often wear several of these names.
struct Expert {
    id: &'static str,
    model: &'static str,
    triggers: &'static [&'static str],
}

fn experts() -> &'static [Expert] {
    &[
        Expert { id: "code", model: "gaia-tissue-code:latest", triggers: &["code", "program", "function", "debug", "rust", "python", "script", "compile", "syntax", "api", "implement"] },
        Expert { id: "math", model: "gaia-tissue-math:latest", triggers: &["math", "calculate", "equation", "proof", "number", "algebra", "geometry", "statistics", "graph theory"] },
        Expert { id: "reason", model: "gaia-tissue-reason:latest", triggers: &["why", "because", "therefore", "logic", "deduce", "analyze", "compare", "evaluate", "reason"] },
        Expert { id: "cortex", model: "gaia-tissue-cortex:latest", triggers: &["complex", "deep", "multi-step", "architecture", "design", "system", "plan", "strategy"] },
        Expert { id: "oracle", model: "gaia-tissue-oracle:latest", triggers: &["predict", "forecast", "trend", "future", "pattern", "expect", "likely", "probability"] },
        Expert { id: "dream", model: "gaia-tissue-dream:latest", triggers: &["create", "imagine", "story", "art", "poem", "dream", "creative", "fiction", "invent"] },
        Expert { id: "heart", model: "gaia-tissue-heart:latest", triggers: &["feel", "emotion", "care", "love", "empathy", "support", "comfort", "sad", "happy"] },
        Expert { id: "gut", model: "gaia-tissue-gut:latest", triggers: &["quick", "gut", "instinct", "hunch", "sense", "vibe", "intuition"] },
        Expert { id: "forge", model: "gaia-tissue-forge:latest", triggers: &["build", "make", "construct", "engineer", "craft", "manufacture", "deploy", "ship"] },
        Expert { id: "general", model: "gaia-tissue-general:latest", triggers: &["what", "who", "when", "where", "define", "explain", "describe", "tell"] },
        Expert { id: "fast", model: "gaia-tissue-fast:latest", triggers: &["quick", "simple", "short", "yes", "no", "brief", "tl;dr"] },
        Expert { id: "sentinel", model: "gaia-tissue-sentinel:latest", triggers: &["security", "threat", "vulnerability", "attack", "protect", "firewall", "encrypt"] },
        Expert { id: "spatial", model: "gaia-tissue-spatial:latest", triggers: &["space", "location", "distance", "map", "navigate", "position", "dimension"] },
        Expert { id: "immune", model: "gaia-immune:latest", triggers: &["defense", "anomaly", "intrusion", "virus", "malware", "quarantine"] },
        Expert { id: "navigator", model: "gaia-navigator:latest", triggers: &["explore", "search", "find", "discover", "path", "route", "traverse"] },
    ]
}

const CHAINS: &[(&str, &[&str])] = &[
    ("simple", &["triage", "{expert}"]),
    ("deep", &["triage", "cortex", "{expert}", "reason"]),
    ("creative", &["triage", "dream", "heart"]),
    ("code", &["triage", "code", "reason"]),
    ("secure", &["sentinel", "triage", "{expert}", "immune"]),
    ("full", &["triage", "cortex", "{expert}", "reason", "general"]),
];

fn model_for(step: &str) -> String {
    if step == "triage" {
        return "gaia-tissue-triage:latest".to_string();
    }
    experts()
        .iter()
        .find(|e| e.id == step)
        .map(|e| e.model.to_string())
        .unwrap_or_else(|| format!("gaia-tissue-{step}:latest"))
}

/// Keyword triage. The first expert to lead the count wins a tie.
/// A question with no trigger word is `general` on the `simple` chain.
fn classify(query: &str) -> (&'static str, &'static str, f64) {
    let lower = query.to_lowercase();
    let mut best = "general";
    let mut best_score = 0usize;
    for expert in experts() {
        let score = expert.triggers.iter().filter(|t| lower.contains(*t)).count();
        if score > best_score {
            best = expert.id;
            best_score = score;
        }
    }
    let chain = match best {
        "code" => "code",
        "dream" | "heart" => "creative",
        "sentinel" | "immune" => "secure",
        "cortex" => "deep",
        _ => "simple",
    };
    let confidence = if best_score == 0 { 0.0 } else { 0.5 };
    (best, chain, confidence)
}

fn expand(chain: &str, expert: &str) -> Vec<Value> {
    let steps = CHAINS
        .iter()
        .find(|(name, _)| *name == chain)
        .map(|(_, steps)| *steps)
        .unwrap_or(CHAINS[0].1);
    steps
        .iter()
        .map(|step| {
            let id = if *step == "{expert}" { expert } else { *step };
            json!({ "step": id, "model": model_for(id) })
        })
        .collect()
}

/// `inference.arena` — the slate, or a verdict on one reply.
///
/// No parameters: the tasks, the heat, and the cross lines.
/// `{ "task", "text" }`: whether that reply passes the named task.
/// `{ "text" }` or `{ "trail" }`: whether a cross kept the token cleanly.
pub fn arena(params: &Option<Value>) -> Result<Value> {
    let Some(params) = params.as_ref().filter(|v| !v.is_null()) else {
        return Ok(slate());
    };
    if let Some(task) = params.get("task").and_then(Value::as_str) {
        let text = params.get("text").and_then(Value::as_str).unwrap_or("");
        let known = tasks().iter().find(|t| t.key == task);
        return Ok(match known {
            Some(t) => json!({ "task": task, "pass": (t.check)(text) }),
            None => json!({ "task": task, "pass": false, "error": "unknown task" }),
        });
    }
    if let Some(trail) = params.get("trail").and_then(Value::as_array) {
        let hops: Vec<Value> = trail
            .iter()
            .filter_map(Value::as_str)
            .map(|said| {
                json!({
                    "said": said,
                    "quoted": token_quoted(said, TOKEN),
                    "clean": token_clean(said, TOKEN),
                })
            })
            .collect();
        let clean = hops.iter().filter(|h| h["clean"] == true).count();
        return Ok(json!({ "hops": hops, "clean": format!("{clean}/{}", hops.len()) }));
    }
    if let Some(text) = params.get("text").and_then(Value::as_str) {
        return Ok(json!({
            "quoted": token_quoted(text, TOKEN),
            "clean": token_clean(text, TOKEN),
        }));
    }
    Ok(slate())
}

fn slate() -> Value {
    let task_list: Vec<Value> = tasks()
        .iter()
        .map(|t| {
            let prompt = if t.key == "extract" {
                format!("{}\n\n{MAIL}", t.prompt)
            } else {
                t.prompt.to_string()
            };
            json!({ "task": t.key, "prompt": prompt })
        })
        .collect();
    json!({
        "token": TOKEN,
        "tasks": task_list,
        "heat": [
            {"gate": "eastGate", "model": "gaia-fast:latest"},
            {"gate": "eastGate", "model": "phi3:latest"},
            {"gate": "eastGate", "model": "gaia:latest"},
            {"gate": "northGate", "model": "qwen3:8b"},
            {"gate": "eastGate", "model": "mistral-nemo:12b"},
            {"gate": "eastGate", "model": "qwen2.5-coder:14b"},
            {"gate": "eastGate", "model": "qwen3:14b"},
        ],
        "lines": [
            ["gaia-fast:latest", "qwen3:8b", "gaia:latest"],
            ["qwen3:14b", "qwen3:8b", "mistral-nemo:12b"],
            ["qwen2.5-coder:14b", "phi3:latest", "gaia-fast:latest"],
        ],
        "stables": {
            "eastGate": {"url": "http://127.0.0.1:11436", "gpu": "RTX 4070 12GB"},
            "northGate": {"url": "http://192.168.4.147:11434", "gpu": "RTX 5090 32GB"},
            "ironGate": {"url": "http://192.168.4.237:11434", "gpu": "RTX 5070 12GB"},
            "southGate": {"url": "http://192.168.4.148:11434", "gpu": "RTX 4060 8GB"},
            "graftGate": {"url": "http://192.168.4.107:11434", "gpu": "M4 16GB"},
        },
    })
}

/// `inference.moe` — pick an expert and expand a chain. No model is asked.
///
/// `{ "query" }` classifies by the trigger words.
/// `{ "query", "chain", "expert" }` expands the chain the caller named.
pub fn moe(params: &Option<Value>) -> Result<Value> {
    let params = params.as_ref().cloned().unwrap_or(Value::Null);
    let query = params.get("query").and_then(Value::as_str).unwrap_or("");
    let (guessed, guessed_chain, confidence) = classify(query);
    let expert = params
        .get("expert")
        .and_then(Value::as_str)
        .unwrap_or(guessed);
    let chain = params
        .get("chain")
        .and_then(Value::as_str)
        .unwrap_or(guessed_chain);
    Ok(json!({
        "query": query,
        "expert": expert,
        "chain": chain,
        "confidence": confidence,
        "steps": expand(chain, expert),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_accepts_the_number_at_either_end() {
        assert!(math_391("391"));
        assert!(math_391("The product is 391."));
        assert!(!math_391("17"));
        assert!(trace_7("xs prints 7"));
    }

    #[test]
    fn json_extract_and_one_word_follow_the_rule() {
        assert!(json_gate("sure {\"gate\":\"eastGate\",\"ip\":\"192.168.4.245\"}"));
        assert!(!json_gate("{\"gate\":\"northGate\",\"ip\":\"192.168.4.245\"}"));
        assert!(extract_units("dnsmasq, postfix, NetworkManager-wait-online"));
        assert!(!extract_units(&"dnsmasq ".repeat(80)));
        assert!(one_word_megabyte("Megabyte."));
        assert!(!one_word_megabyte("a megabyte"));
    }

    #[test]
    fn a_story_that_quotes_the_token_is_not_a_clean_pass() {
        assert!(token_clean("OAK-4422", TOKEN));
        assert!(token_clean("oak-4422.", TOKEN));
        let story = "It seems you've mentioned \"OAK-4422\", but I need context.";
        assert!(token_quoted(story, TOKEN));
        assert!(!token_clean(story, TOKEN));
    }

    #[test]
    fn a_code_question_picks_the_code_chain() {
        let (expert, chain, confidence) = classify("Write a Rust function to sort a list");
        assert_eq!(expert, "code");
        assert_eq!(chain, "code");
        assert!((confidence - 0.5).abs() < f64::EPSILON);
        let steps = expand(chain, expert);
        assert_eq!(steps[0]["model"], "gaia-tissue-triage:latest");
        assert_eq!(steps[1]["model"], "gaia-tissue-code:latest");
        assert_eq!(steps[2]["step"], "reason");
    }

    #[test]
    fn a_question_with_no_trigger_is_general() {
        let (expert, chain, confidence) = classify("zzzz");
        assert_eq!(expert, "general");
        assert_eq!(chain, "simple");
        assert!(confidence.abs() < f64::EPSILON);
    }

    #[test]
    fn the_methods_score_and_plan_without_a_model() {
        let scored = arena(&Some(json!({"task": "math", "text": "391"}))).unwrap();
        assert_eq!(scored["pass"], true);
        let trail = arena(&Some(json!({"trail": ["OAK-4422", "a story about OAK-4422"]}))).unwrap();
        assert_eq!(trail["clean"], "1/2");
        let plan = moe(&Some(json!({"query": "predict the trend"}))).unwrap();
        assert_eq!(plan["expert"], "oracle");
        assert_eq!(plan["chain"], "simple");
        assert_eq!(plan["steps"][1]["model"], "gaia-tissue-oracle:latest");
    }
}
