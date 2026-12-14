#!/usr/bin/env node
// End-to-end test for Timing Attack Lab.
//
// Runs the whole classroom flow exactly as a human would: starts `cargo run`, types a secret
// at the hidden prompt, opens a WebSocket, plays in naive mode, switches to constant-time,
// then exercises step / pause / reset / speed / averaging / UI secret / custom charset and
// invalid config. Also checks that the three static files are served offline.
//
// Requires Node 22+ (global WebSocket) and a Rust toolchain. No npm install needed.
//   node tests/e2e.mjs

import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const PORT = 31000 + Math.floor(Math.random() * 20000);
const URL_ = `http://127.0.0.1:${PORT}`;
const SECRET = 'labrat42';
const CHARSET = 'abcdefghijklmnopqrstuvwxyz0123456789';
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let server;
let serverOutput = '';
let socket;

async function check(name, fn) {
  await fn();
  console.log(`  ok  ${name}`);
}

async function waitUntil(predicate, timeoutMs, label) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (predicate()) return;
    await sleep(50);
  }
  throw new Error(`timed out waiting for ${label}`);
}

async function startServer() {
  server = spawn('cargo', ['run', '--', '--port', String(PORT)], {
    cwd: ROOT,
    stdio: ['pipe', 'pipe', 'pipe'],
  });
  server.stdout.on('data', (chunk) => {
    serverOutput += chunk.toString();
  });
  server.stderr.on('data', (chunk) => {
    serverOutput += chunk.toString();
  });

  // This is what a student types at the hidden prompt.
  server.stdin.write(`${SECRET}\n`);

  await waitUntil(
    () => serverOutput.includes(`Timing Attack Lab → ${URL_}`),
    180_000,
    `server URL (server output:\n${serverOutput})`
  );
  assert.match(serverOutput, new RegExp(`SECRET LOADED — ${SECRET.length} bytes`));
}

const events = [];

async function connect() {
  socket = new WebSocket(`ws://127.0.0.1:${PORT}/ws`);
  socket.onmessage = (event) => events.push(JSON.parse(event.data));
  await new Promise((resolve, reject) => {
    socket.onopen = resolve;
    socket.onerror = () => reject(new Error('WebSocket failed to connect'));
  });
}

const status = () => [...events].reverse().find((e) => e.type === 'status');
const attempts = () => events.filter((e) => e.type === 'attempt');
const marks = () => attempts().filter((a) => a.correct_pos !== null);
const notes = () => events.filter((e) => e.type === 'status' && e.note).map((e) => e.note);
const errors = () => events.filter((e) => e.type === 'error').map((e) => e.message);

function control(action, extra = {}) {
  socket.send(JSON.stringify({
    type: 'control',
    action,
    speed: 200,
    mode: 'naive',
    charset: CHARSET,
    length: SECRET.length,
    average_n: 100,
    secret: null,
    ...extra,
  }));
}

async function waitForSolved(timeoutMs = 30_000) {
  await waitUntil(() => status()?.solved === true, timeoutMs, 'solved status');
}

async function main() {
  console.log('Timing Attack Lab — end-to-end test');
  await startServer();

  await check('static files are served', async () => {
    for (const [file, type] of [
      ['/', 'text/html'],
      ['/app.js', 'text/javascript'],
      ['/style.css', 'text/css'],
    ]) {
      const response = await fetch(`${URL_}${file}`);
      assert.equal(response.status, 200, `${file} status`);
      assert.match(response.headers.get('content-type'), new RegExp(type));
    }
  });

  await connect();
  await sleep(200);

  await check('config arrives with no plaintext secret', async () => {
    const config = events.find((e) => e.type === 'config');
    assert.ok(config, 'config message');
    assert.equal(config.secret_source, 'prompt');
    assert.equal(config.masked, '•'.repeat(SECRET.length));
    assert.equal(config.length, SECRET.length);
    assert.equal(config.charset, CHARSET);
    assert.equal(config.average_n, 100);
    assert.equal(config.mode, 'naive');
    assert.equal(config.amplified, true);
    assert.ok(config.amplification > 0);
    assert.equal(config.max_passes, 3);
    assert.ok(!JSON.stringify(config).includes(SECRET));
  });

  console.log('  phase: naive (vulnerable)');
  await check('play solves the secret from timings', async () => {
    events.length = 0;
    control('play');
    await waitForSolved();
  });

  await check('deduction, reveal, markers and search space are correct', () => {
    const s = status();
    assert.equal(s.known, SECRET);
    assert.equal(s.secret, SECRET);
    assert.equal(s.attempts, SECRET.length * CHARSET.length);
    assert.equal(marks().length, SECRET.length);
    assert.equal(s.search_space_timing, SECRET.length * CHARSET.length);
    assert.ok(s.search_space_naive > 1e12);
    assert.deepEqual(errors(), []);
    assert.ok(Math.max(...attempts().map((a) => a.avg_time_ns)) >
              2 * Math.min(...attempts().map((a) => a.avg_time_ns)));
  });

  console.log('  phase: constant-time (secure)');
  await check('play stalls at position 0 with a flat trace', async () => {
    events.length = 0;
    control('reset', { mode: 'constant' });
    await sleep(150);
    events.length = 0;
    control('play', { mode: 'constant' });
    await sleep(6000);
    const s = status();
    assert.equal(s.solved, false);
    assert.equal(s.known, '');
    assert.equal(s.position, 0);
    assert.equal(s.secret, undefined);
    assert.ok(notes().some((n) => n.includes('No timing signal')));
    const times = attempts().map((a) => a.avg_time_ns);
    assert.ok(times.length >= 3 * CHARSET.length, 'three passes were measured before stalling');
    assert.ok(notes().some((n) => n.includes('re-measuring')), 'retry passes were announced');
    assert.ok(Math.max(...times) / Math.min(...times) < 1.1, 'flat timing trace');
    assert.deepEqual(errors(), []);
  });

  console.log('  phase: remaining controls');
  await check('step runs exactly one position', async () => {
    events.length = 0;
    control('reset');
    await sleep(120);
    events.length = 0;
    control('step');
    await waitUntil(() => status()?.position === 1, 10_000, 'step position');
    assert.equal(status().known.length, 1);
    assert.equal(attempts().length, CHARSET.length + 1); // one re-emitted reveal
  });

  await check('pause stops the stream', async () => {
    events.length = 0;
    control('reset');
    await sleep(100);
    control('play');
    await sleep(300);
    control('pause');
    await sleep(100);
    const before = attempts().length;
    await sleep(400);
    assert.equal(attempts().length, before);
  });

  await check('speed and averaging changes are accepted', async () => {
    events.length = 0;
    control('reset');
    await sleep(100);
    events.length = 0;
    control('play', { speed: 100, average_n: 25 });
    await sleep(800);
    assert.ok(attempts().length > 0);
    assert.deepEqual(errors(), []);
    control('pause');
  });

  await check('a secret typed in the UI is recovered', async () => {
    const typed = 'student1';
    events.length = 0;
    control('reset', { secret: typed, length: typed.length });
    await sleep(120);
    events.length = 0;
    control('play', { secret: typed, length: typed.length });
    await waitForSolved();
    assert.equal(status().known, typed);
    assert.equal(status().secret, typed);
  });

  await check('a 26-character secret still solves past position 21', async () => {
    const typed = 'abcdefghijklmnopqrstu9abcd';
    events.length = 0;
    control('reset', { secret: typed, length: typed.length });
    await sleep(120);
    events.length = 0;
    control('play', { secret: typed, length: typed.length });
    await waitForSolved(60_000);
    assert.equal(status().known, typed);
    assert.equal(status().position, typed.length);
    assert.equal(marks().length, typed.length);
  });

  await check('custom charset and length work', async () => {
    events.length = 0;
    control('reset', { charset: 'abcd', length: 4, secret: 'abcd' });
    await sleep(120);
    events.length = 0;
    control('play', { charset: 'abcd', length: 4, secret: 'abcd' });
    await waitForSolved(10_000);
    assert.equal(status().known, 'abcd');
    assert.equal(status().search_space_naive, 256);
    assert.equal(status().search_space_timing, 16);
  });

  await check('invalid config is rejected with a clear error', async () => {
    events.length = 0;
    control('play', { charset: 'ab', length: 8, secret: 'zz' });
    await sleep(200);
    assert.ok(errors().some((e) => e.includes('does not match')));
  });

  console.log('\nAll end-to-end checks passed.');
}

try {
  await main();
} catch (error) {
  console.error(`\nFAIL: ${error.message}`);
  if (serverOutput) console.error(`\nServer output:\n${serverOutput}`);
  process.exitCode = 1;
} finally {
  if (socket && socket.readyState === WebSocket.OPEN) socket.close();
  if (server && server.exitCode === null) server.kill('SIGTERM');
}
