//! Wire protocol between the Rust server (which owns the secret and the attack) and the
//! browser (which only renders events and sends control messages).
//!
//! Everything is small, typed JSON on a single WebSocket. See AGENTS.md §7.

use serde::{Deserialize, Serialize};

/// Server → client events. `type` is the discriminant on the wire.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerMsg {
    /// Sent once when a browser connects, and again after any config change.
    /// Deliberately contains NO plaintext secret — only a masked display string.
    Config {
        secret_source: String, // "prompt" | "default"
        masked: String,
        length: usize,
        charset: String,
        average_n: usize,
        mode: String, // "naive" | "constant"
        speed: f64,
        amplified: bool,
        amplification: u64,
        max_passes: usize,
    },

    /// One candidate comparison. Re-emitted once with `correct_pos` set when the attack
    /// confirms that this candidate revealed a new character (same `n`, so the client
    /// updates the existing point rather than adding a duplicate).
    Attempt {
        n: u64,
        candidate: String,
        matched: usize,
        time_ns: u64,
        avg_time_ns: f64,
        correct_pos: Option<usize>,
    },

    /// Progress / terminal status. `secret` is present only when `solved` is true.
    Status {
        solved: bool,
        elapsed_ms: u64,
        attempts: u64,
        search_space_naive: f64,
        search_space_timing: f64,
        known: String,
        position: usize,
        total_length: usize,
        pass: usize, // 1-based pass at this position, up to max_passes
        #[serde(skip_serializing_if = "Option::is_none")]
        secret: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },

    /// Invalid configuration; the client prints it in the terminal panel.
    Error { message: String },
}

/// Client → server control message. Optional fields mean "keep the current server value";
/// in particular `secret: null` or an omitted `secret` keeps the secret entered at startup.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMsg {
    Control {
        action: String, // play | pause | reset | step
        speed: Option<f64>,
        mode: Option<String>,
        charset: Option<String>,
        length: Option<usize>,
        secret: Option<String>,
        average_n: Option<usize>,
    },
}
