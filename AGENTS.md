# AGENTS.md — strncmp Timing-Attack Showcase

> **Purpose of this file.** This is a build spec for an AI coding agent. Build exactly
> what is described here. Do not invent extra features, do not add authentication or
> real security, and do not ship anything that touches a real system. Everything runs
> locally and exists to teach one lesson: **timing is information.**

---

## 1. Mission

Build a browser-based, interactive showcase that teaches a development team:

1. **What is underneath `strncmp`** (and equivalent string comparisons) — the fact that
   a naive comparison *exits early on the first mismatched character*, so its running time
   is proportional to the length of the common prefix.
2. **Why timing during an attack matters** — that measurable reaction time is a *side
   channel*, and an attacker who can measure it recovers a secret password **one character
   at a time**, collapsing an exponential search into a linear one.

The audience is a team of professional developers. Treat them as intelligent but assume
they have never thought about constant-time comparison. The tone of the UI should be
"security lab," not "children's toy."

---

## 2. The single lesson (keep this in focus)

A naive / early-exit comparison costs time proportional to **how many leading characters
match**. That difference is tiny per character but real, and an attacker who measures it
can reconstruct a password left-to-right.

- **Naive mode (vulnerable, ON by default):** the graph shows the comparison time stepping
  **up** each time the attack discovers a correct leading character. The deduction panel
  fills in the password.
- **Constant-time mode (secure, toggleable):** the graph is **flat**. The same attack runs
  but learns nothing — it stalls. This contrast is the whole point. Make it dramatic.

The demo must make the naive-vs-constant-time difference **visible at a glance**.

---

## 3. Learning objectives (what the team should walk away understanding)

State these in the UI (e.g. a collapsible "Why this matters" panel) so the lesson lands:

- `strcmp`, hand-rolled byte loops, and many framework defaults compare strings with an
  **early exit**: they stop at the first mismatch. Time ≈ `f(matched_prefix_length)`.
- That timing difference is a **side channel**. It is not a bug in the algorithm — it is
  inherent to how the CPU executes the comparison.
- A timing-guided attacker reduces the search space from `|charset|^L` (exponential) to
  roughly `|charset| * L` (linear). Show these two numbers in the UI as the attack runs.
- **Constant-time comparison** (`subtle::ConstantTimeEq`, the `constant_time_eq` crate, or
  a carefully hand-rolled constant-time function) makes the running time independent of
  *where* the mismatch occurs. Toggle it and watch the leak disappear.
- Real timing attacks need **averaging and statistics** because of noise. The demo makes
  this tangible via the averaging control.

---

## 4. Hard constraints / non-goals

- **No real security anywhere.** No auth bypass, no network exploitation, no touching real
  systems. Everything is local: a local Rust server + a browser page.
- The vulnerable comparison is **intentionally insecure** and must be clearly labelled as
  such in the UI ("DELIBERATELY VULNERABLE — for teaching only").
- Keep dependencies minimal and well-known. Prefer the crates listed in §8.
- The app must run with a single command (e.g. `cargo run`) and open in a browser. No
  database, no build step beyond `cargo build`.
- Do not add user accounts, sessions, or persistence between runs. State is in-memory.

---

## 5. Architecture

```
┌─────────────────────────────┐        WebSocket (JSON)        ┌──────────────────────────┐
│  Rust server (Axum/tokio)  │ ──────────────────────────────▶ │  Browser (single page)   │
│                           │                                 │                          │
│  - holds the SECRET password │ ◀────────────────────────────── │  - Terminal panel         │
│  - naive compare (early exit)│        control messages          │  - Timing graph panel     │
│  - constant-time compare     │                                 │  - Deduction panel       │
│  - high-res timer per compare│                                 │  - Controls             │
│  - serves static frontend    │                                 │                          │
└─────────────────────────────┘                                 └──────────────────────────┘
```

- **Backend:** Rust, `axum` + `tokio`. Serves the static frontend and exposes a WebSocket
  that streams every attempt live. **Locked decision — do not move the attack loop or the
  timer into the browser.**
- **Frontend:** a single self-contained page (HTML + CSS + JS) served by the Rust server.
  **Locked decision: vanilla JS, no framework, no bundler, no CDN.** One WS handler feeds
  three renderers; a framework would hide the simple data flow that *is* the lesson.
- **Terminal:** **locked decision: a styled `<pre>` with CSS classes**, not xterm.js. Append
  lines, colour them, auto-scroll with a pause-scroll affordance.
- **Graph:** **locked decision: a hand-rolled `<canvas>`** — no charting library. Dots + step
  line + vertical markers + two axis labels, ~100 lines of readable JS. Nothing to vendor or
  fetch, so the page works offline.
- **Constant-time primitive:** **locked decision: `subtle::ConstantTimeEq` (`ct_eq`)**, because
  it is the idiom the audience will meet in real code and is named in the learning objectives.
  `constant_time_eq` is an acceptable simpler substitute if `subtle` proves awkward.
- **Transport:** WebSocket carrying small JSON messages (see §7). This keeps the live
  "terminal + graph update together" feel the user asked for.

### Where the timing is measured (important)

Measure the comparison **server-side** with a high-resolution timer (`std::time::Instant`)
wrapped *only* around the comparison function. This isolates the `strncmp` effect from
network/scheduling noise and is the honest signal for the lesson.

- Report the comparison time in **nanoseconds** (or microseconds) per attempt.
- Because a single character's cost is tiny, the demo must make the signal robust. Provide
  an **"averaging" control** (see §6): each candidate is compared `N` times and the
  **minimum** is reported. **Default `N` = 100** (documented in the README). Lowering `N`
  should visibly let noise hide the step.
- **Interleave the rounds.** Measure every candidate once per round, then repeat `N` rounds;
  do not measure one candidate `N` times back-to-back. A frequency change or scheduler hiccup
  would otherwise bias a single candidate's whole batch. The minimum across rounds is the
  standard robust estimator for a noisy benchmark (interruptions only push times upward).
- **The compiler will erase the signal.** A loop of comparisons whose result is discarded is
  optimized away, so both modes would read ~0 ns. Wrap the compared bytes and the result in
  `std::hint::black_box()` inside the timed loop. This is required for the demo to work at all.
- **Visibility amplification (labelled, honest):** a fixed `DEMO_SPIN = 512` cost is applied
  **per byte compared in both paths**. The naive path exits early, so its cost still grows with
  the matched prefix; the constant-time path always touches all `L+1` bytes, so it stays flat.
  This changes the scale, not the shape or the lesson. **Disclose it in the UI** ("per-byte
  cost amplified ×512 for visibility — the shape is real, the absolute numbers are
  illustrative") and never describe the amplifier as part of real security.
- **Startup secret prompt (classroom mode):** see §5.1. The secret is typed into a no-echo
  terminal prompt, held only in server memory, and is **never sent to the browser until solved**.
- Optionally (advanced, clearly labelled) also show the client-observed round-trip time as a
  second, noisier trace, to teach why real-world timing attacks need statistics. This is
  optional; do not let it obscure the main signal.

### 5.1 Startup secret prompt (classroom mode)

Let a **student** choose the password live, without it ever appearing on a projected terminal,
in `ps`, or in shell history. This is more theatrical and avoids modelling the bad practice
that `--secret <value>` on the command line would demonstrate.

`cargo run` first prints a prompt and waits:

```
Secret for this run [a-z, 0-9]  (Enter = labrat42):
```

- Read the answer with **echo disabled** using `rpassword::read_password()`. Nothing is
  displayed as the student types. Trim whitespace; **empty input uses the default `labrat42`**.
  If stdin is not a TTY (automated launch), read a plain line from stdin and fall back to the
  default on EOF.
- Print a masked confirmation before starting the HTTP server:
  `SECRET LOADED — N bytes — held in server memory; browser sees it only after solve.`
- Re-prompt on invalid input with a specific message ("use only a-z and 0-9", "length must be
  >= 1"). Validation: non-empty after trim, `length >= 1`, every secret byte present in the
  charset, and `--length` (if supplied) equal to the secret's byte length.
- Remaining CLI flags are optional: `--length <n>` (defaults to the typed secret's byte
  length), `--charset <s>` (defaults to `a-z` + `0-9`), `--average-n <n>` (default 100),
  `--port <n>` (default 3000). **There is no `--secret` flag.** Parse flags by hand from
  `std::env::args()`; do not add `clap`.
- The typed value **only seeds in-memory server state**. No persistence, no accounts, no real
  security. It remains editable from the UI (§10).
- On connect the server sends a `config` message containing `secret_source: "prompt"|"default"`, a masked
  display string, `length`, `charset`, `average_n`, `mode`, `speed`, and amplifier info —
  **but never the plaintext secret**. The plaintext is sent to the client **only** in the
  `status` message when `solved == true`, for the reveal.
- Control messages therefore treat `secret: null` (or an omitted `secret`) as "keep the
  current server secret"; only a non-null string replaces it. This is what lets a masked
  field round-trip without leaking the value back to the browser.
- "Prove it is real" script: run the lab twice and have a student type a different secret at
  the prompt each time; the deduction panel reconstructs each one from timings alone.

---

## 6. The comparison functions (the heart of the lesson)

Implement **two** comparison functions behind one trait/enum so the UI can switch:

### 6.1 Naive (vulnerable) — `NaiveCompare`
- Compare candidate vs secret **byte-by-byte with early exit**: stop at the first mismatch.
- Return the **number of characters compared** (this is the leak) *and* let the timer measure
  the wall time of the comparison.
- This is the "what is underneath `strncmp`" demonstration. Add inline comments in the Rust
  source explaining the early exit, and surface a short note in the UI.

### 6.2 Constant-time (secure) — `ConstantTimeCompare`
- Use `subtle::ConstantTimeEq` (`ct_eq`) from the `subtle` crate. Running time must be
  **independent of the mismatch position**.
- Compare **fixed-length buffers**: pad the candidate to the secret's length with a filler
  byte, then `ct_eq` the whole buffer. Every candidate then touches exactly `L` bytes, so the
  graph is genuinely flat rather than accidentally flat.
- When this mode is active, the timing graph must be flat and the attack must **not** be able
  to recover the password from timing alone (enforced by the confidence threshold in §9).
- If the visibility amplifier (§5) is enabled, apply `DEMO_SPIN * (L+1)` fixed work here too;
  it is independent of mismatch position, so the line stays flat. Chosen default: `DEMO_SPIN =
  512`, applied to both paths.

### 6.3 The switch
- A prominent toggle: **"Comparison: [ Naive (leaks) | Constant-time (safe) ]"**.
- Switching mid-run should be allowed and should visibly change the graph (steps → flat).
  Resetting the attack on toggle is acceptable; document whichever behaviour you choose.

---

## 7. Wire protocol (WebSocket messages)

Keep messages small and typed. Names are refined here; semantics match the brief.

- **Server → client, on connect (new):**
  `{ "type": "config", "secret_source": "prompt"|"default", "masked": "<string>", "length": <int>,
     "charset": "<string>", "average_n": <int>, "mode": "naive"|"constant", "speed": <float>,
     "amplified": <bool>, "amplification": <int> }`
  - Deliberately **no plaintext secret**. `masked` is a display string such as `••••••••`.
- **Server → client, per attempt:**
  `{ "type": "attempt", "n": <attempt#>, "candidate": "<string>", "matched": <int>,
     "time_ns": <int>, "avg_time_ns": <float>, "correct_pos": <int|null> }`
  - `matched` = number of leading characters that matched before exit (naive mode).
  - `correct_pos` = set only when this attempt revealed a brand-new correct character.
- **Client → server, control:**
  `{ "type": "control", "action": "play"|"pause"|"reset"|"step", "speed"?: <float>,
     "mode"?: "naive"|"constant", "charset"?: "<string>", "length"?: <int>,
     "secret"?: <string|null>, "average_n"?: <int> }`
  - **Omitted or `null` fields mean "keep current server state."** In particular a masked
    secret input is sent as `null`, so the browser never learns the launch secret.
- **Server → client, status:** `{ "type": "status", "solved": <bool>, "elapsed_ms": <int>,
     "attempts": <int>, "search_space_naive": <int>, "search_space_timing": <int>,
     "known": "<string>", "position": <int>, "secret"?: "<string>", "note"?: "<string>" }`
  - `secret` is present **only when `solved == true`** (the reveal). `note` carries stall
    messages such as "No timing signal — constant-time comparison is doing its job."
- **Server → client, config error (new):** `{ "type": "error", "message": "<string>" }`
  - Emitted for invalid length/charset/secret; the client shows it in the terminal panel.

The server owns the attack loop (see §9) and streams attempts; the client only renders and
sends control messages. This keeps the "play" button authoritative on the server.

---

## 8. Dependencies (locked, keep it lean)

- `axum` + `tokio` (with `features = ["full"]`) — server + WebSocket.
- `subtle` — the secure comparison (`ConstantTimeEq`).
- `serde` / `serde_json` — message serialization.
- `rpassword` — no-echo terminal input for the startup secret prompt (§5.1). This is the only
  new dependency; it is tiny and well-known. No `clap` — flags are parsed by hand.
- **Frontend: no dependencies at all.** The graph is hand-drawn on `<canvas>` and the terminal
  is a styled `<pre>`; no chart library, no `xterm.js`, no framework, no CDN link. This keeps
  the page fully offline (acceptance criterion 9) and the rendering code readable.

If one of these is a poor fit, note the deviation in the README — but keep the total dependency
count low and never reintroduce a frontend library for the graph.

---

## 9. The attack (timing-guided, character-by-character)

This is the algorithm the "play" button runs. It must use **timing only** as the oracle —
never read the secret directly.

1. Maintain `known = ""` (the discovered correct prefix) and `position = 0`.
2. While `len(known) < secret_length` and `attempts < max_attempts`:
   - For each candidate character `c` in the configured charset:
     - Build `candidate = known + c` for display, then pad it to **`L+1` bytes** with a filler
       byte that is not in the charset. Comparing only `known + c` gives the correct and wrong
       characters the *same* comparison count — no signal. With one extra byte, a wrong
       character exits after `p+1` bytes and the correct one after `p+2`, including at the
       final position.
     - The server measures the whole position with `N` interleaved rounds (§5) and returns the
       minimum time per candidate.
     - Track the candidate with the **maximum** comparison time. Rationale: the correct `c`
       makes the comparison run one character longer than any wrong `c`.
     - **Accept it only with a confidence threshold:** sort the position's times, find the
       largest gap between consecutive candidates, and accept the candidate just above that
       gap only if the gap exceeds `max(6 × MAD, 0.5% of median)` of the lower cluster. A fixed
       percentage of the total time fails on long passwords — the signal shrinks as `1/(p+2)` —
       whereas the gap stays one byte's cost. Gap-based selection also ignores a single noisy
       candidate that happened to run slow. If no candidate stands out, **append nothing** —
       emit the stall note and stop.
       Rationale: this is what makes constant-time mode honestly fail. A bare "pick max" would
       just grab the first charset character and appear to make progress while producing
       garbage, breaking acceptance criterion 3. It also makes the statistics lesson concrete
       rather than decorative.
   - Append the best `c` to `known`; emit a `correct_pos` event; update the deduction panel.
   - Increment `position`.
3. When `known == secret`, mark solved, stop, and reveal the secret.

**Notes / edge cases the agent must handle:**
- The attacker "knows" the password length in this demo (it is configurable). That is fine —
  determining the length is itself a timing lesson; mention it in the UI but do not overbuild.
- In **constant-time mode** the timing oracle is flat, so no candidate clears the confidence
  threshold. The attack must visibly stall at **position 0**, with `known` unchanged and the
  note *"No timing signal — constant-time comparison is doing its job."* Do **not** secretly
  fall back to reading the secret and do not fabricate progress. (The server still holds the
  secret — it simply is never used as an oracle.)
- **Ambiguous result → retry the position.** If a pass has no clear signal, measure the same
  position again (up to **3 passes**), keeping the best time per candidate across passes. Each
  retry is announced in the terminal ("No clear signal on pass 1 — re-measuring (pass 2 of 3)")
  and produces another sweep in the graph. Only after the final pass does the attack report a
  stall. This is the averaging/statistics lesson in action; constant-time mode still stalls,
  but only after the extra passes have failed to reveal anything.
- Guard against division/empty-charset errors. Validate `length >= 1` and a non-empty charset.
- Make the charset configurable (default: lowercase letters + digits). Let the user set the
  secret password and its length from the UI.

---

## 10. UI layout (three areas + controls) — the user's explicit request

A single page, dark "security lab" theme, monospace accents. Three primary panels plus a
control bar. The user asked for a **play** control that drives all three **simultaneously**.

### Panel A — Terminal (all attempts)
- A scrolling, terminal-style log of every attempt, one line per attempt:
  `[#n] candidate="…"  matched=k  time=NNN ns  avg=NNN ns`
- Colour-code: green when an attempt reveals a new correct character, dim/grey otherwise.
- Auto-scroll, with a "pause scroll" affordance. This is the "watch the brute force happen"
  view.

### Panel B — Timing graph (per `strncmp`)
- X axis = attempt number (or elapsed time); Y axis = comparison time (ns or µs).
- Plot each attempt's (averaged) comparison time.
- **Mark each newly discovered correct character** with a vertical marker / annotation so the
  team sees the *steps* in naive mode and the *flat line* in constant-time mode.
- Include a legend and axis labels. Keep it readable, not decorative.

### Panel C — Deduction (reconstructed password)
- Show the password being reconstructed left-to-right: discovered characters fill in, unknown
  positions shown as `?` (or `_`).
- Show the current position / progress (e.g. `position 4 / 8`) and a progress bar.
- Show the two search-space numbers live: `|charset|^L` (naive brute force) vs
  `|charset| * L` (timing-guided). This is the punchline — display it prominently.
- When solved, reveal the secret and show total attempts + elapsed time.

### Control bar
- **Play / Pause / Reset / Step** (step = run one position of the attack).
- **Speed** slider (attempts per second).
- **Comparison mode** toggle: `Naive (leaks)` ↔ `Constant-time (safe)` — the key demo switch.
- **Secret password** input + **length** + **charset** inputs. When a secret was typed at the
  startup prompt, the field starts masked/locked with a badge "ENTERED AT STARTUP — server-side
  only"; it stays editable so the class can try a different value.
- **Averaging (N)** control (§5).
- A short, always-visible banner: **"DELIBERATELY VULNERABLE — teaching demo."**

### 10.1 Presentation layer (theatrical, no extra dependencies)

- The mode toggle re-themes the whole page: naive = amber/green "LIVE LEAK" glow;
  constant-time = cold blue "SECURE". The contrast should be felt, not just read.
- Terminal: colour-coded lines, green flash when a correct character is revealed, dim grey
  misses, blinking cursor, auto-scroll with a pause-scroll affordance.
- Graph: animated draw, glowing step line in naive mode, dead-flat line in constant-time mode,
  vertical markers at each `correct_pos`.
- Deduction: `?` → character fill-in left-to-right; the candidate currently under test is
  shown **amber / blinking** in the next slot ("trying … at position N") and turns **green**
  only when the timing oracle confirms it; progress bar, big "BREACHED / ACCESS GRANTED"
  state on solve with attempts + elapsed time.
- If the visibility amplifier (§5) is on, show a small disclosure line: "per-byte cost
  amplified ×K for visibility — shape is real, absolute numbers are illustrative."

### Optional enhancement (only if it stays simple)
- A fourth small panel showing the **byte-by-byte comparison** of `candidate` vs `secret`,
  highlighting the early-exit point. This makes "what is underneath strncmp" visceral. Mark it
  optional; do not let it delay the three required panels. Flag it to the implementer as
  high-value but non-blocking.

---

## 11. Acceptance criteria (the build is DONE only when all are true)

1. `cargo run` prompts for a secret (Enter accepts the default), then starts the server and
   prints a URL; opening it shows the three panels.
2. Pressing **Play** in **Naive** mode: the terminal logs attempts, the graph shows the
   comparison time **stepping upward** as correct leading characters are found, and the
   deduction panel fills in the password **left-to-right** until it is fully recovered.
3. Switching to **Constant-time** mode and replaying: the graph is **flat** and the attack
   does **not** recover the password from timing. It stalls at position 0, `known` never
   advances, and the "no timing signal" note appears.
4. The two search-space numbers (`|charset|^L` vs `|charset| * L`) are displayed and update.
5. Controls (play/pause/reset/step, speed, mode, secret, length, charset, averaging) all work.
6. No real security, no persistence, no external network calls. Runs offline after `cargo build`.
7. The UI clearly labels the vulnerable mode and explains the lesson (a short "Why this
   matters" section is present).
8. `cargo run` prompts for a secret with echo disabled; a student-typed value is recovered
   from timings, and running twice with different typed values produces two different results.
   No plaintext secret appears in the browser before the solve, and no secret is in `argv`.
9. The page works with no network access after `cargo build` (no CDN, no chart library).

---

## 12. Suggested repo layout (agent may adjust)

```
timing-attack-lab/
  AGENTS.md            ← this file
  Cargo.toml
  src/
    main.rs            ← no-echo startup secret prompt, remaining CLI flags
                         (--length/--charset/--average-n/--port), axum server, WebSocket,
                         static file serving
    compare.rs         ← NaiveCompare + ConstantTimeCompare behind one trait
    attack.rs          ← the timing-guided attack loop (§9)
    protocol.rs        ← message types (§7)
  static/
    index.html
    app.js
    style.css
    (no chart library — the graph is hand-drawn on <canvas>, so nothing is fetched)
  README.md            ← how to run + the teaching notes
  tests/
    e2e.mjs            ← Node 22+ end-to-end test: spawns the server, drives the WS flow
    e2e.sh             ← nvm wrapper: sources nvm, selects Node 22, runs e2e.mjs
```

---

## 13. Definition of done for the agent

- All acceptance criteria in §11 pass and are **demonstrated** (run it, capture what you saw).
- The code is commented where the lesson lives (especially `compare.rs`: explain the early
  exit and why constant-time fixes it).
- A short `README.md` explains how to run it, the startup secret prompt and remaining CLI
  flags, and the takeaway for the team.
- Demonstrate the classroom flow with a student-typed secret and the constant-time stall, and
  record what you saw (terminal, graph, deduction panel).
- `bash tests/e2e.sh` passes every check (nvm-managed Node 22+), including a 26-character
  secret that must solve past position 21; keep it in sync when the wire protocol or controls
  change.
- Do not add features beyond this spec without flagging them. When in doubt, prefer clarity
  and the teaching value over extra polish.