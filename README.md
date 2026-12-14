# Timing Attack Lab

A local, browser-based teaching demo showing why string comparisons that **exit on the first
mismatch** leak information through timing — and why constant-time comparison makes that leak
vanish.

> **DELIBERATELY VULNERABLE — teaching demo only.** Nothing here touches a real system. All
> state lives in memory and is discarded when the server stops.

## The one lesson

`strncmp`-style comparisons stop at the first differing byte, so their runtime is proportional
to the length of the matching prefix. That tiny difference is a **side channel**: an attacker
who measures it can recover a secret one character at a time, collapsing an exponential search
(`|charset|^L`) into a linear one (`|charset| * L`).

Two modes, one toggle:

| Mode | Graph | What the attacker learns |
|---|---|---|
| **Naive (leaks)** — default | Steps upward each time a correct leading character is found | The password, left to right |
| **Constant-time (safe)** | Dead flat | Nothing — the attack stalls at position 0 |

## Run it

Requires a recent Rust toolchain (1.70+). No database, no external services, nothing to fetch
at runtime.

```bash
cargo run
```

The server first asks for a secret. **Nothing is echoed while it is typed**, and a plain Enter
accepts the default `labrat42`:

```
Secret for this run [a-z, 0-9]  (Enter = labrat42):
SECRET LOADED — 8 bytes — held in server memory; browser sees it only after solve.
Timing Attack Lab → http://127.0.0.1:3000
```

Open the printed URL in a browser and press **Play**.

### Let a student choose the password

Ask a student to type any short password at the prompt. It stays invisible on the projector,
never enters shell history or `ps`, and is shown to the browser only after the attack solves.
That is the whole trick: the class sees a value nobody hard-coded get reconstructed from
timings.

Remaining flags are optional:

```bash
cargo run -- --length 8 --charset "abcdefghijklmnopqrstuvwxyz0123456789" \
  --average-n 200 --port 3001
```

| Flag | Default | Meaning |
|---|---|---|
| `--length <n>` | byte length of the typed secret | How many characters the attack reconstructs. |
| `--charset <s>` | `a-z` + `0-9` | Candidate characters. The secret must consist of these. |
| `--average-n <n>` | `100` | Interleaved rounds per position; the minimum time per candidate is reported. Higher = less noise. |
| `--port <n>` | `3000` | Local HTTP/WebSocket port. |

There is deliberately **no `--secret` flag** — putting a secret in `argv` would be visible in
`ps` and shell history, and the demo shouldn't teach that habit. If the typed secret contains a
character outside the charset, or `--length` doesn't match its byte length, the server re-prompts
with a specific message. For classroom use, keep passwords to `a-z` and `0-9`, or pass `--charset`.

The input box in the browser shows a masked badge ("ENTERED AT STARTUP — server-side only")
instead of the plaintext.

**To prove it isn't a canned answer:** run the lab twice with two different students typing two
different passwords, and watch the deduction panel reconstruct each one from timings alone.

## Running the class

1. Ask a student to type a password at the startup prompt. Point out that nobody told the
   attacker the password — only its length and the character set.
2. Leave **Naive (leaks)** selected and press **Play**. Watch three things together: the
   terminal streaming candidates, the graph stepping upward at every green reveal, and the
   deduction panel filling in left-to-right. The next slot shows the character currently being
   compared in **amber** ("trying … at position N"); it only turns **green** once timing has
   confirmed it.
3. Pause on the two search-space numbers: `|charset|^L` versus `|charset| * L`. That gap is
   the punchline.
4. **Reset**, switch to **Constant-time (safe)**, and **Play** again. The graph is flat, the
   deduction panel stays at `????????`, and the **pass X / 3** badge shows the retries. A note
   in the terminal explains that there is no timing signal.
5. Lower **Averaging (N)** and replay to show how noise hides the step; raise it back to
   recover the signal. This is why real timing attacks need statistics.

## Controls

- **Play / Pause / Reset / Step** — `Step` runs one full position (a sweep of the whole charset).
- **Speed** — attempts per second; one attempt is one candidate comparison.
- **Comparison** — `Naive (leaks)` ↔ `Constant-time (safe)`. Toggling resets the attack so the
  two traces can be compared from a clean start.
- **Secret / Length / Charset** — editable; changing them resets the attack.
- **Averaging (N)** — interleaved measurement rounds per position; the minimum per candidate is reported.

## What is actually measured

The Rust server times **only the comparison** with `std::time::Instant`. Network and scheduling
jitter are deliberately excluded so the graph shows the honest `strncmp` effect in nanoseconds.
`std::hint::black_box()` prevents the optimizer from deleting the loop (it would otherwise
erase the signal entirely).

- The naive path compares bytes with an early exit and reports how many characters matched.
- The secure path uses `subtle::ConstantTimeEq` over fixed-length buffers, so every comparison
  touches the same number of bytes no matter where a difference occurs.
- The attacker pads its candidate to `L+1` bytes. Comparing only `known + c` would give the
  correct and wrong characters the *same* cost; the extra byte is what produces a one-byte
  signal at every position, including the last.
- Each position is measured in **interleaved rounds** (all candidates once per round, repeated
  `N` times), and the **minimum** time per candidate is kept. This avoids a CPU frequency change
  biasing one candidate's whole batch — the lesson about statistics made concrete.
- If a position has no clear signal, the server **re-measures it up to three times**, keeping the
  fastest time per candidate. The terminal announces each retry ("re-measuring (pass 2 of 3)")
  and the graph shows another sweep. Constant-time mode still stalls — but only after the extra
  passes have failed to reveal anything.

A fixed per-byte demo cost (`DEMO_SPIN = 512`) is applied to **both** comparison paths so the
step is clearly visible on localhost. It changes the scale, not the shape: naive still climbs,
constant-time still stays flat. The UI discloses the factor so nobody mistakes the absolute
numbers for a measurement of a real system.

The attacker uses timing **only** as its oracle. It never reads the server's secret; the
plaintext is revealed only after the attack has reconstructed it.

## Project layout

```
src/main.rs       no-echo startup secret prompt, CLI flags, axum server, WebSocket, static files
src/compare.rs    NaiveCompare (early exit) + ConstantTimeCompare (subtle::ct_eq)
src/attack.rs     timing-guided loop with confidence threshold for stall detection
src/protocol.rs   typed JSON messages
static/           index.html, app.js (hand-drawn canvas graph), style.css
AGENTS.md         the build specification
```

## Takeaways for the team

- Early exit isn't a bug — it's how the CPU executes the loop, and it is a side channel.
- A timing-guided search is linear, not exponential.
- Constant-time comparison removes the signal; averaging and statistics are what make real
  timing attacks possible (or prevent them from working).
- Determining the password length is itself a timing lesson. This demo gives the length to
  the attacker to keep the focus on the single idea.

## End-to-end test

Node is managed with **nvm** here, so use the wrapper (no `npm install` needed):

```bash
bash tests/e2e.sh
```

It sources nvm, selects Node 22 (override with `NODE_VERSION=24 bash tests/e2e.sh`) and calls
that installation's binary directly, so other version managers on `PATH` cannot interfere. It
prints the Node version it is using. If Node 22+ is already on your `PATH`,
`node tests/e2e.mjs` works too.

The test starts `cargo run` on a random local port, types `labrat42` at the hidden prompt, then
drives the real WebSocket through the full classroom flow:

- static files are served;
- config arrives with no plaintext secret;
- naive mode solves the secret, with 288 comparisons, 8 revealed characters, correct search
  spaces and a rising timing trace;
- constant-time mode stalls at position 0 with a flat trace and the "no timing signal" note;
- step, pause, speed, averaging, UI-typed secrets, a **26-character secret** (regression for
  long prefixes), custom charset/length and invalid-config errors all behave correctly.

It prints `ok` for each check and exits non-zero on the first failure. The server process is
cleaned up automatically.

## Limitations

No real security, no accounts, no persistence, no external network calls. The attacker knows
the length, never reads the secret as an oracle, and the server holds everything in memory for
the lifetime of the process.
