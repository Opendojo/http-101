/* Timing Attack Lab — vanilla JS renderer.
 * One WebSocket handler feeds three panels: terminal, timing graph, deduction.
 * The server owns the attack; this file never decides what is correct. */
(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const term = $('terminal');
  const canvas = $('chart');
  const ctx = canvas.getContext('2d');

  let config = null;
  let points = [];           // { n, avg, correct, pos }
  let secretDirty = false;
  let scrollPaused = false;
  let finished = false;
  let drawQueued = false;
  let currentKnown = '';
  let currentTotal = 8;
  let maxPasses = 3;
  let trialChar = null;    // provisional character being compared — amber, not green
  let pendingFound = null; // timing just confirmed it; the next status makes it permanent
  let lastNote = '';

  const socket = new WebSocket(
    `${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}/ws`
  );

  function control(action, overrides = {}) {
    if (socket.readyState !== WebSocket.OPEN) return;
    const message = {
      type: 'control',
      action,
      speed: Number($('speed').value),
      mode: document.body.classList.contains('mode-constant') ? 'constant' : 'naive',
      charset: $('charset').value,
      length: Number($('length').value),
      average_n: Number($('average').value),
      secret: secretDirty ? $('secret').value : null,
      ...overrides,
    };
    socket.send(JSON.stringify(message));
  }

  function renderDeduction() {
    const box = $('known');
    box.textContent = '';
    for (let i = 0; i < currentTotal; i += 1) {
      const cell = document.createElement('span');
      if (i < currentKnown.length) {
        cell.className = 'found';
        cell.textContent = currentKnown[i];
      } else if (i === currentKnown.length && pendingFound !== null) {
        cell.className = 'found';
        cell.textContent = pendingFound;
      } else if (i === currentKnown.length && trialChar !== null) {
        cell.className = 'trying';
        cell.textContent = trialChar;
      } else {
        cell.className = 'unknown';
        cell.textContent = '?';
      }
      box.appendChild(cell);
    }

    const label = $('trying');
    if (trialChar !== null && pendingFound === null) {
      label.textContent = `trying “${trialChar}” at position ${currentKnown.length}`;
      label.classList.remove('hidden');
    } else {
      label.textContent = '';
      label.classList.add('hidden');
    }
  }

  function resetView() {
    term.textContent = '';
    points = [];
    finished = false;
    currentKnown = '';
    trialChar = null;
    pendingFound = null;
    lastNote = '';
    renderDeduction();
    $('pass').textContent = `pass 1 / ${maxPasses}`;
    $('pass').classList.remove('active');
    $('solve').classList.add('hidden');
    $('note').textContent = 'Ready. Press PLAY.';
    scheduleDraw();
  }

  function applyConfig(c) {
    config = c;
    currentTotal = c.length;
    maxPasses = c.max_passes || 3;
    $('speed').value = c.speed;
    $('speed-val').textContent = String(c.speed);
    $('length').value = c.length;
    $('charset').value = c.charset;
    $('average').value = c.average_n;
    $('secret').value = '';
    $('secret').placeholder = c.masked;
    $('secret-badge').textContent = c.secret_source === 'ui'
      ? 'ENTERED IN UI'
      : 'ENTERED AT STARTUP — server-side only';
    secretDirty = false;

    const constant = c.mode === 'constant';
    document.body.classList.toggle('mode-naive', !constant);
    document.body.classList.toggle('mode-constant', constant);
    $('mode-naive').classList.toggle('active', !constant);
    $('mode-constant').classList.toggle('active', constant);
    $('graph-mode').textContent = constant ? 'CONSTANT-TIME — FLAT' : 'NAIVE — LEAKING';
    $('disclosure').textContent = c.amplified
      ? `per-byte cost amplified ×${c.amplification} for visibility — the shape is real, the absolute numbers are illustrative.`
      : '';

    resetView();
  }

  function formatAttempt(a) {
    return `[#${a.n}] candidate="${a.candidate}"  matched=${a.matched}  ` +
      `time=${a.time_ns} ns  avg=${Math.round(a.avg_time_ns)} ns`;
  }

  function onAttempt(a) {
    if (a.correct_pos !== null && a.correct_pos !== undefined) {
      // Timing has confirmed this character. Show it green in the next slot right away;
      // the status message that follows makes it part of `known`.
      trialChar = null;
      pendingFound = a.candidate.slice(-1);
      renderDeduction();

      // Same attempt number as the original point: update it rather than duplicating it.
      const line = term.querySelector(`[data-n="${a.n}"]`);
      if (line) {
        line.className = 'line ok';
        line.textContent = `${formatAttempt(a)}  ← CHARACTER ${a.correct_pos}`;
      }
      const point = points.find((p) => p.n === a.n);
      if (point) {
        point.correct = true;
        point.pos = a.correct_pos;
      }
    } else {
      if (a.n === 1) {
        finished = false;
        $('solve').classList.add('hidden');
      }
      // Provisional: this is the character under test, not a discovery. It stays amber.
      trialChar = a.candidate.slice(-1);
      pendingFound = null;
      renderDeduction();

      const line = document.createElement('span');
      line.className = 'line miss';
      line.dataset.n = String(a.n);
      line.textContent = formatAttempt(a);
      term.appendChild(line);
      term.appendChild(document.createTextNode('\n'));
      points.push({ n: a.n, avg: a.avg_time_ns, correct: false, pos: null });
    }

    if (!scrollPaused) term.scrollTop = term.scrollHeight;
    scheduleDraw();
  }

  function fmtBig(value) {
    if (!Number.isFinite(value)) return '∞';
    if (value >= 1e15) return value.toExponential(2).replace('e+', 'e');
    return Math.round(value).toLocaleString('en-US');
  }

  function onStatus(s) {
    const grew = s.known.length > currentKnown.length;
    currentKnown = s.known;
    currentTotal = s.total_length;
    if (grew) {
      trialChar = null;
      pendingFound = null;
    }
    renderDeduction();

    $('pos').textContent = `position ${s.position} / ${s.total_length}`;
    const passTag = $('pass');
    passTag.textContent = `pass ${s.pass} / ${maxPasses}`;
    passTag.classList.toggle('active', s.pass > 1);
    $('bar').style.width = `${Math.min(100, (s.position / s.total_length) * 100)}%`;
    $('space-naive').textContent = fmtBig(s.search_space_naive);
    $('space-timing').textContent = fmtBig(s.search_space_timing);
    const noteText = s.note || '';
    $('note').textContent = noteText || 'Running — measuring each candidate.';
    if (noteText && noteText !== lastNote) {
      const line = document.createElement('span');
      line.className = 'line note';
      line.textContent = `[sys] ${noteText}\n`;
      term.appendChild(line);
      if (!scrollPaused) term.scrollTop = term.scrollHeight;
    }
    lastNote = noteText;

    if (s.attempts === 0) {
      finished = false;
      $('solve').classList.add('hidden');
    }

    if (s.solved) {
      finished = true;
      const box = $('solve');
      box.classList.remove('hidden');
      box.textContent = '';
      const headline = document.createElement('span');
      headline.className = 'big';
      headline.textContent = `BREACHED — ${s.secret}`;
      const detail = document.createElement('div');
      detail.textContent = `${s.attempts} comparisons · ${s.elapsed_ms} ms · timing only`;
      box.append(headline, detail);
    } else {
      if (/No timing signal|No clear signal/.test(s.note || '')) finished = true;
    }
  }

  function scheduleDraw() {
    if (drawQueued) return;
    drawQueued = true;
    requestAnimationFrame(draw);
  }

  function draw() {
    drawQueued = false;
    const width = canvas.clientWidth;
    const height = canvas.clientHeight;
    if (!width || !height) return;

    const dpr = window.devicePixelRatio || 1;
    const pixelWidth = Math.round(width * dpr);
    const pixelHeight = Math.round(height * dpr);
    if (canvas.width !== pixelWidth || canvas.height !== pixelHeight) {
      canvas.width = pixelWidth;
      canvas.height = pixelHeight;
    }
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, width, height);

    const style = getComputedStyle(document.body);
    const accent = style.getPropertyValue('--accent').trim() || '#f59e0b';
    const good = style.getPropertyValue('--good').trim() || '#34d399';
    const grid = 'rgba(140,160,185,0.12)';
    const muted = '#718399';
    const pad = { left: 64, right: 14, top: 16, bottom: 36 };
    const plotWidth = width - pad.left - pad.right;
    const plotHeight = height - pad.top - pad.bottom;
    if (plotWidth <= 0 || plotHeight <= 0) return;

    let low;
    let high;
    if (points.length) {
      low = Math.min(...points.map((p) => p.avg));
      high = Math.max(...points.map((p) => p.avg));
      const spread = high - low;
      if (spread < Math.max(1, high * 0.001)) {
        const padding = Math.max(1, high * 0.25);
        low = Math.max(0, low - padding);
        high += padding;
      } else {
        const padding = spread * 0.18;
        low = Math.max(0, low - padding);
        high += padding;
      }
    } else {
      low = 0;
      high = 1000;
    }

    const maxN = Math.max(40, ...points.map((p) => p.n));
    const X = (n) => pad.left + ((n - 1) / Math.max(1, maxN - 1)) * plotWidth;
    const Y = (v) => pad.top + (1 - (v - low) / (high - low)) * plotHeight;

    ctx.font = '10px ui-monospace, monospace';
    ctx.textAlign = 'right';
    ctx.textBaseline = 'middle';
    for (let i = 0; i <= 4; i += 1) {
      const value = low + ((high - low) * i) / 4;
      const y = Y(value);
      ctx.strokeStyle = grid;
      ctx.beginPath();
      ctx.moveTo(pad.left, y);
      ctx.lineTo(width - pad.right, y);
      ctx.stroke();
      ctx.fillStyle = muted;
      ctx.fillText(String(Math.round(value)), pad.left - 8, y);
    }

    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    for (const n of [1, Math.round(maxN / 2), maxN]) {
      ctx.fillStyle = muted;
      ctx.fillText(String(n), X(n), height - pad.bottom + 8);
    }
    ctx.save();
    ctx.translate(14, pad.top + plotHeight / 2);
    ctx.rotate(-Math.PI / 2);
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillStyle = muted;
    ctx.fillText('TIME (ns)', 0, 0);
    ctx.restore();
    ctx.textAlign = 'right';
    ctx.fillStyle = muted;
    ctx.fillText('ATTEMPT #', width - pad.right, height - 12);

    for (const point of points) {
      if (!point.correct) continue;
      const x = X(point.n);
      ctx.save();
      ctx.setLineDash([4, 4]);
      ctx.strokeStyle = good;
      ctx.globalAlpha = 0.65;
      ctx.beginPath();
      ctx.moveTo(x, pad.top);
      ctx.lineTo(x, pad.top + plotHeight);
      ctx.stroke();
      ctx.restore();
      ctx.fillStyle = good;
      ctx.textAlign = 'center';
      ctx.textBaseline = 'bottom';
      ctx.fillText(`P${point.pos}`, x, pad.top - 2);
    }

    ctx.save();
    ctx.strokeStyle = accent;
    ctx.lineWidth = 2;
    ctx.shadowColor = accent;
    ctx.shadowBlur = 9;
    ctx.beginPath();
    points.forEach((point, index) => {
      const x = X(point.n);
      const y = Y(point.avg);
      if (index === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    });
    ctx.stroke();
    ctx.restore();

    for (const point of points) {
      const x = X(point.n);
      const y = Y(point.avg);
      ctx.beginPath();
      ctx.arc(x, y, point.correct ? 4 : 2.2, 0, Math.PI * 2);
      ctx.fillStyle = point.correct ? good : accent;
      ctx.fill();
    }
  }

  socket.onmessage = (event) => {
    let message;
    try {
      message = JSON.parse(event.data);
    } catch (_) {
      return;
    }
    switch (message.type) {
      case 'config': applyConfig(message); break;
      case 'attempt': onAttempt(message); break;
      case 'status': onStatus(message); break;
      case 'error': {
        const errorLine = document.createElement('span');
        errorLine.className = 'line error';
        errorLine.textContent = `[ERROR] ${message.message}\n`;
        term.appendChild(errorLine);
        if (!scrollPaused) term.scrollTop = term.scrollHeight;
        break;
      }
      default: break;
    }
  };

  socket.onopen = () => {
    $('note').textContent = 'Connected. Press PLAY.';
  };
  socket.onclose = () => {
    $('note').textContent = 'Disconnected — reload the page.';
  };

  $('btn-play').onclick = () => {
    if (finished) control('reset');
    control('play');
  };
  $('btn-pause').onclick = () => control('pause');
  $('btn-step').onclick = () => {
    if (finished) control('reset');
    control('step');
  };
  $('btn-reset').onclick = () => {
    resetView();
    control('reset');
  };

  function setMode(constant) {
    document.body.classList.toggle('mode-naive', !constant);
    document.body.classList.toggle('mode-constant', constant);
    $('mode-naive').classList.toggle('active', !constant);
    $('mode-constant').classList.toggle('active', constant);
    $('graph-mode').textContent = constant ? 'CONSTANT-TIME — FLAT' : 'NAIVE — LEAKING';
    resetView();
    control('reset');
  }
  $('mode-naive').onclick = () => setMode(false);
  $('mode-constant').onclick = () => setMode(true);

  $('speed').oninput = (event) => {
    $('speed-val').textContent = event.target.value;
    control('config'); // applies the new speed without resetting the attack
  };

  $('secret').oninput = (event) => {
    secretDirty = true;
    $('secret-badge').textContent = 'ENTERED IN UI';
    $('length').value = new TextEncoder().encode(event.target.value).length || 1;
  };

  $('pause-scroll').onchange = (event) => {
    scrollPaused = event.target.checked;
  };

  window.addEventListener('resize', scheduleDraw);
  scheduleDraw();
})();
