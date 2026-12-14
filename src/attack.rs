//! The timing-guided attack loop (AGENTS.md §9).
//!
//! The attacker knows only: the password length, the charset, and the (averaged) time the
//! server took to compare a candidate. It NEVER uses the secret as an oracle. Each position
//! is a sweep of the whole charset; the character whose comparison takes measurably longer
//! is the correct one.

use std::collections::VecDeque;
use std::hint::black_box;
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

use crate::compare::{Comparator, Mode};
use crate::protocol::{ControlMsg, ServerMsg};

/// If a position gives no clear signal, re-measure it this many times before concluding that
/// there is genuinely no leak. A real attacker does exactly this: average more to beat noise.
/// Constant-time mode still ends in a stall — the extra passes just make the point honestly.
const MAX_PASSES: usize = 3;

/// Server-side configuration. Each browser connection gets its own engine and its own copy.
#[derive(Debug, Clone)]
pub struct Config {
    pub secret: Vec<u8>,
    pub length: usize,
    pub charset: Vec<u8>,
    pub average_n: usize,
    pub mode: Mode,
    pub speed: f64,
    pub secret_source: String, // "prompt" | "default" | "ui"
}

impl Config {
    pub fn validate(&self) -> Result<(), String> {
        if self.secret.is_empty() {
            return Err("the secret must not be empty".into());
        }
        if self.length < 1 {
            return Err("length must be at least 1".into());
        }
        if self.charset.is_empty() {
            return Err("the charset must not be empty".into());
        }
        if self.average_n < 1 || self.average_n > 10_000 {
            return Err("averaging (N) must be between 1 and 10000".into());
        }
        if self.length != self.secret.len() {
            return Err(format!(
                "length ({}) does not match the secret's byte length ({})",
                self.length,
                self.secret.len()
            ));
        }
        if !self
            .secret
            .iter()
            .all(|b| self.charset.contains(b))
        {
            return Err("the secret contains a character outside the charset".into());
        }
        Ok(())
    }

    pub fn same(&self, other: &Config) -> bool {
        self.secret == other.secret
            && self.length == other.length
            && self.charset == other.charset
            && self.average_n == other.average_n
            && self.mode == other.mode
            && self.secret_source == other.secret_source
        // Speed is deliberately excluded: changing speed must not reset the attack.
    }

    pub fn to_msg(&self) -> ServerMsg {
        ServerMsg::Config {
            secret_source: self.secret_source.clone(),
            masked: "•".repeat(self.length),
            length: self.length,
            charset: String::from_utf8_lossy(&self.charset).into_owned(),
            average_n: self.average_n,
            mode: self.mode.as_str().to_string(),
            speed: self.speed,
            amplified: true,
            amplification: crate::compare::DEMO_SPIN,
            max_passes: MAX_PASSES,
        }
    }
}

fn dedupe(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &b in bytes {
        if !out.contains(&b) {
            out.push(b);
        }
    }
    out
}

fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}

/// Find the candidate that sits above the largest gap in the sorted timings.
///
/// In naive mode the correct character is one byte slower than every wrong one, so it forms a
/// single-member cluster separated by a clear gap. Taking the largest gap (rather than the
/// single maximum) means one noisy candidate that happened to run slow does not get mistaken
/// for the answer. Returns (index in the original list, winning time).
fn pick_winner(times: &[f64]) -> Option<(usize, f64)> {
    if times.len() < 3 {
        return None;
    }
    let mut order: Vec<usize> = (0..times.len()).collect();
    order.sort_by(|&a, &b| times[a].partial_cmp(&times[b]).unwrap_or(std::cmp::Ordering::Equal));

    let mut largest_gap = -1.0;
    let mut split = 0usize;
    for i in 1..order.len() {
        let gap = times[order[i]] - times[order[i - 1]];
        if gap > largest_gap {
            largest_gap = gap;
            split = i;
        }
    }

    let winner_index = order[split];
    Some((winner_index, times[winner_index]))
}

/// One buffered result for a charset candidate. The position's measurements are made with
/// interleaved rounds, then emitted one per tick so the terminal/graph still stream live.
#[derive(Debug, Clone)]
struct PendingAttempt {
    candidate: String,
    matched: usize,
    avg: f64,
    is_best: bool,
}

#[derive(Debug, Clone)]
struct BestRecord {
    n: u64,
    candidate: String,
    matched: usize,
    time_ns: u64,
    avg_time_ns: f64,
}

#[derive(Debug)]
struct AttackState {
    known: Vec<u8>,
    position: usize,
    pending: VecDeque<PendingAttempt>,
    needs_finalize: bool,
    pass: usize, // 1-based measurement pass at the current position
    times: Vec<f64>,
    best_time: f64,
    best_char: Option<u8>,
    best_record: Option<BestRecord>,
    attempts: u64,
    started_at: Option<Instant>,
    running: bool,
    solved: bool,
    stalled: bool,
    stop_after: Option<usize>, // `step` runs one position and pauses here
}

impl AttackState {
    fn new() -> Self {
        Self {
            known: Vec::new(),
            position: 0,
            pending: VecDeque::new(),
            needs_finalize: false,
            pass: 1,
            times: Vec::new(),
            best_time: 0.0,
            best_char: None,
            best_record: None,
            attempts: 0,
            started_at: None,
            running: false,
            solved: false,
            stalled: false,
            stop_after: None,
        }
    }

    fn reset(&mut self) {
        *self = Self::new();
    }

    fn start(&mut self) {
        if self.started_at.is_none() {
            self.started_at = Some(Instant::now());
        }
    }

    fn status(&self, cfg: &Config, note: Option<String>) -> ServerMsg {
        let charset_size = cfg.charset.len() as f64;
        ServerMsg::Status {
            solved: self.solved,
            elapsed_ms: self
                .started_at
                .map(|t| t.elapsed().as_millis() as u64)
                .unwrap_or(0),
            attempts: self.attempts,
            search_space_naive: charset_size.powf(cfg.length as f64),
            search_space_timing: charset_size * cfg.length as f64,
            known: String::from_utf8_lossy(&self.known).into_owned(),
            position: self.position,
            total_length: cfg.length,
            pass: self.pass,
            secret: if self.solved {
                Some(String::from_utf8_lossy(&cfg.secret).into_owned())
            } else {
                None
            },
            note,
        }
    }
}

async fn emit(tx: &mpsc::Sender<ServerMsg>, msg: ServerMsg) {
    // A closed socket simply ends the engine; nothing else can fail here.
    let _ = tx.send(msg).await;
}

/// Measure one whole position: every candidate, `average_n` interleaved rounds.
///
/// Interleaving matters. Timing a candidate N times back-to-back lets a frequency change or a
/// scheduling hiccup bias that one candidate for its entire batch. Rotating through all
/// candidates each round means any such drift affects them all equally. For each candidate
/// we keep the MINIMUM observed time — the standard robust estimator for a noisy benchmark,
/// since interruptions only ever push a measurement upward.
fn measure_position(cfg: &Config, st: &mut AttackState) {
    let size = cfg.charset.len();
    let mut best_times = vec![f64::INFINITY; size];
    let mut matched_per_candidate = vec![0usize; size];

    for _ in 0..cfg.average_n {
        for (index, &ch) in cfg.charset.iter().enumerate() {
            let mut candidate = st.known.clone();
            candidate.push(ch);
            // L+1 bytes: a wrong char exits at p+1, the correct one at p+2, even at the last
            // position. 0 is never in the default charset.
            candidate.resize(cfg.length + 1, 0);

            let started = Instant::now();
            let outcome = cfg.mode.compare(black_box(candidate.as_slice()), black_box(&cfg.secret));
            let elapsed = started.elapsed().as_nanos() as f64;

            if elapsed < best_times[index] {
                best_times[index] = elapsed;
                matched_per_candidate[index] = outcome.matched;
            }
        }
    }

    // A retry pass keeps the fastest time seen so far for each candidate: more data, less
    // noise, exactly what an attacker does when a result is ambiguous.
    let best_times = if st.times.is_empty() {
        best_times
    } else {
        best_times
            .into_iter()
            .zip(st.times.iter().copied())
            .map(|(fresh, previous)| fresh.min(previous))
            .collect()
    };

    let (winner, winner_time) = pick_winner(&best_times).unwrap_or((0, best_times[0]));

    for (index, &ch) in cfg.charset.iter().enumerate() {
        let mut shown = st.known.clone();
        shown.push(ch);
        st.pending.push_back(PendingAttempt {
            candidate: String::from_utf8_lossy(&shown).into_owned(),
            matched: matched_per_candidate[index],
            avg: best_times[index],
            is_best: index == winner,
        });
    }

    st.best_time = winner_time;
    st.times = best_times;
    st.best_char = Some(cfg.charset[winner]);
    st.needs_finalize = true;
}

/// One tick: emit one buffered attempt, measure a new position, or commit the current one.
async fn step_attempt(cfg: &Config, st: &mut AttackState, tx: &mpsc::Sender<ServerMsg>) {
    if st.solved || st.stalled {
        st.running = false;
        return;
    }

    if let Some(result) = st.pending.pop_front() {
        st.attempts += 1;
        let n = st.attempts;
        emit(
            tx,
            ServerMsg::Attempt {
                n,
                candidate: result.candidate.clone(),
                matched: result.matched,
                time_ns: result.avg as u64,
                avg_time_ns: result.avg,
                correct_pos: None,
            },
        )
        .await;
        if result.is_best {
            st.best_record = Some(BestRecord {
                n,
                candidate: result.candidate,
                matched: result.matched,
                time_ns: result.avg as u64,
                avg_time_ns: result.avg,
            });
        }
        emit(tx, st.status(cfg, None)).await;
        return;
    }

    if st.needs_finalize {
        finish_position(cfg, st, tx).await;
        return;
    }

    measure_position(cfg, st);
    emit(tx, st.status(cfg, None)).await;
}

/// Decide whether this position produced a usable timing signal, and if so commit it.
async fn finish_position(cfg: &Config, st: &mut AttackState, tx: &mpsc::Sender<ServerMsg>) {
    if st.times.is_empty() {
        st.stalled = true;
        st.running = false;
        emit(
            tx,
            st.status(cfg, Some("No candidates to compare.".into())),
        )
        .await;
        return;
    }

    // Confidence threshold. In naive mode the correct character sits one byte above every
    // wrong one, forming its own cluster separated by a clear gap. Pick the candidate above
    // the largest gap, then require that gap to exceed the noise inside the lower cluster.
    // A fixed percentage of the total time would fail on long passwords (the signal shrinks
    // as 1/(p+2)); looking at the gap does not.
    let Some((winner_index, winner_time)) = pick_winner(&st.times) else {
        st.stalled = true;
        st.running = false;
        emit(
            tx,
            st.status(cfg, Some("Not enough candidates to find a timing signal.".into())),
        )
        .await;
        return;
    };
    st.best_char = Some(cfg.charset[winner_index]);

    let lower: Vec<f64> = st.times
        .iter()
        .copied()
        .filter(|time| *time < winner_time)
        .collect();
    // With a perfectly flat trace every time is equal, so the lower cluster is empty. That is
    // no signal at all — go through the same retry/stall path as any other ambiguous result.
    let has_signal = if lower.len() < 2 {
        false
    } else {
        let med = median(&mut lower.clone());
        let mut deviations: Vec<f64> = lower.iter().map(|t| (t - med).abs()).collect();
        let mad = median(&mut deviations);
        let runner_up = lower.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let gap = winner_time - runner_up;
        let required = (6.0 * mad).max(0.005 * med).max(2.0);
        gap > 0.0 && gap >= required && winner_time > med
    };

    if !has_signal {
        if st.pass < MAX_PASSES {
            // Ambiguous, not proven empty: re-measure the same position with the accumulated
            // data and show the extra pass in the terminal/graph.
            let completed = st.pass;
            st.pass += 1;
            st.needs_finalize = false;
            st.best_record = None;
            emit(
                tx,
                st.status(
                    cfg,
                    Some(format!(
                        "No clear signal on pass {} — re-measuring (pass {} of {})",
                        completed, st.pass, MAX_PASSES
                    )),
                ),
            )
            .await;
        } else {
            st.stalled = true;
            st.running = false;
            emit(
                tx,
                st.status(
                    cfg,
                    Some("No timing signal — constant-time comparison is doing its job.".into()),
                ),
            )
            .await;
        }
        return;
    }

    if let Some(ch) = st.best_char {
        st.known.push(ch);
    }

    // Re-emit the winning attempt with `correct_pos` set. It reuses the same attempt number
    // so the client updates that line/point instead of adding a duplicate.
    let position = st.position;
    if let Some(best) = st.best_record.take() {
        emit(
            tx,
            ServerMsg::Attempt {
                n: best.n,
                candidate: best.candidate,
                matched: best.matched,
                time_ns: best.time_ns,
                avg_time_ns: best.avg_time_ns,
                correct_pos: Some(position),
            },
        )
        .await;
    }

    st.position += 1;
    st.pass = 1;
    st.needs_finalize = false;
    st.times.clear();
    st.best_time = 0.0;
    st.best_char = None;

    if st.position >= cfg.length {
        st.running = false;
        if st.known == cfg.secret {
            st.solved = true;
            emit(
                tx,
                st.status(cfg, Some("Password recovered from timing alone.".into())),
            )
            .await;
        } else {
            st.stalled = true;
            emit(
                tx,
                st.status(
                    cfg,
                    Some("No clear signal — increase Averaging (N) and try again.".into()),
                ),
            )
            .await;
        }
    } else {
        emit(tx, st.status(cfg, None)).await;
    }

    if st.stop_after == Some(st.position) {
        st.running = false;
        st.stop_after = None;
    }
}

/// One engine per browser connection. Controls come in on `control_rx`, events go out on
/// `event_tx`, and the WS handler owns the actual socket.
pub async fn run(
    mut config: Config,
    mut control_rx: mpsc::Receiver<ControlMsg>,
    event_tx: mpsc::Sender<ServerMsg>,
) {
    let mut st = AttackState::new();

    loop {
        tokio::select! {
            incoming = control_rx.recv() => {
                match incoming {
                    Some(control) => handle_control(&mut config, &mut st, control, &event_tx).await,
                    None => break,
                }
            }

            // One attempt per tick, paced by the speed control. Re-evaluated each loop so a
            // speed change takes effect immediately.
            _ = tokio::time::sleep(Duration::from_secs_f64(1.0 / config.speed.max(1.0))),
                if st.running => {
                step_attempt(&config, &mut st, &event_tx).await;
            }
        }
    }
}

async fn handle_control(
    config: &mut Config,
    st: &mut AttackState,
    control: ControlMsg,
    tx: &mpsc::Sender<ServerMsg>,
) {
    let ControlMsg::Control {
        action,
        speed,
        mode,
        charset,
        length,
        secret,
        average_n,
    } = control;

    let mut next = config.clone();
    let mut problem: Option<String> = None;

    if let Some(v) = speed {
        if v.is_finite() && v > 0.0 {
            next.speed = v.clamp(1.0, 500.0);
        } else {
            problem = Some("speed must be a positive number".into());
        }
    }
    if let Some(m) = mode {
        match Mode::parse(&m) {
            Some(parsed) => next.mode = parsed,
            None => problem = Some(format!("unknown comparison mode: {m}")),
        }
    }
    if let Some(c) = charset {
        if c.is_empty() {
            problem = Some("the charset must not be empty".into());
        } else {
            next.charset = dedupe(c.as_bytes());
        }
    }
    if let Some(l) = length {
        if l >= 1 {
            next.length = l;
        } else {
            problem = Some("length must be at least 1".into());
        }
    }
    if let Some(s) = secret {
        if s.is_empty() {
            problem = Some("the secret must not be empty".into());
        } else {
            next.secret = s.into_bytes();
            next.secret_source = "ui".into();
            // If the user changed the secret but did not send a new length, follow the secret.
            if length.is_none() {
                next.length = next.secret.len();
            }
        }
    }
    if let Some(n) = average_n {
        if (1..=10_000).contains(&n) {
            next.average_n = n;
        } else {
            problem = Some("averaging (N) must be between 1 and 10000".into());
        }
    }

    if problem.is_none() {
        if let Err(e) = next.validate() {
            problem = Some(e);
        }
    }

    if let Some(message) = problem {
        emit(tx, ServerMsg::Error { message }).await;
        return;
    }

    let changed = !next.same(config);
    *config = next;
    if changed {
        st.reset();
        emit(tx, config.to_msg()).await;
    }

    match action.as_str() {
        "play" => {
            st.running = true;
            st.stop_after = None;
            st.start();
        }
        "pause" => st.running = false,
        // Applies changed fields without touching the run state (used by the speed slider).
        "config" => {}
        "reset" => st.reset(),
        "step" => {
            if !st.solved && !st.stalled {
                st.running = true;
                st.stop_after = Some(st.position + 1);
                st.start();
            }
        }
        other => {
            emit(
                tx,
                ServerMsg::Error {
                    message: format!("unknown action: {other}"),
                },
            )
            .await;
        }
    }

    emit(tx, st.status(config, None)).await;
}
