// The Fish play page: plays against the network (Play), answers uncertain spots (Quiz), shows and exports the data
// (Data). Everything goes through the JSON API under /api (server.py); nothing is fetched from anywhere else.
'use strict';
const $ = id => document.getElementById(id);
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({'&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;'}[c]));
const SIMS = [16, 32, 64, 128, 256, 512, 1024];
const KIND = {
  Priority: 'Priority', PlayDraw: 'Play or draw', Mulligan: 'Keep or mulligan', MulliganBottom: 'Put a card on the bottom',
  Target: 'Choose a target', PayMana: 'Pay mana', PayPool: 'Pay mana', ActivateMana: 'Mana abilities', DeclareAttackers: 'Declare attackers',
  DeclareBlockers: 'Declare blockers', YesNo: 'Yes or no', ChooseMode: 'Choose a mode', PutOnTop: 'Put on top', ChooseMana: 'Choose a mana color',
  PutOnBottom: 'Put on the bottom', ChooseHandCard: 'Choose a card in hand', ChoosePermanent: 'Choose a permanent', NameCard: 'Name a card',
  Discard: 'Discard', ChooseDiscard: 'Discard', BottomCards: 'Put cards on the bottom',
};
const STEP = {
  untap: 'Untap', upkeep: 'Upkeep', draw: 'Draw', main1: 'First main', begin_combat: 'Beginning of combat',
  declare_attackers: 'Declare attackers', declare_blockers: 'Declare blockers', combat_damage: 'Combat damage',
  first_strike_damage: 'First-strike damage', end_combat: 'End of combat', main2: 'Second main', end: 'End step',
  cleanup: 'Cleanup', setup: 'Before the game',
};

const S = {
  user: localStorage.getItem('fishUser') || '',
  token: localStorage.getItem('fishToken') || '',
  tab: 'play', status: null, cards: {}, gid: localStorage.getItem('fishGame') || null, view: null, poll: null,
  hint: null, spot: null, pick: null, cert: null, skipped: [], reveal: null,
};
{
  const t = new URLSearchParams(location.search).get('token');
  if (t) { S.token = t; localStorage.setItem('fishToken', t); }
}

async function api(path, body) {
  const opts = {headers: {}};
  if (S.token) opts.headers['X-Fish-Token'] = S.token;
  if (body !== undefined) { opts.method = 'POST'; opts.headers['Content-Type'] = 'application/json'; opts.body = JSON.stringify(body); }
  const r = await fetch(path, opts);
  let j = null;
  try { j = await r.json(); } catch (e) { /* not JSON */ }
  if (!r.ok) throw new Error((j && j.error) || `${r.status} ${r.statusText}`);
  return j;
}
const user = () => S.user || 'anonymous';
const pct = x => x == null ? '–' : `${Math.round(x * 100)}%`;

// ------------------------------------------------------------------------------------------------ text
function fixText(s, names) {
  return String(s)
    .replace(/ \(Activated\(\d+\)\)/g, '')
    .replace(/#\d+/g, '')
    .replace(/\bP([01])\b/g, (m, d) => names[+d])
    .replace(/ -> /g, ' → ')
    .replace(/winner Some\((\d)\)/, (m, d) => `${names[+d]} wins`);
}
function optText(t, names) {
  // option words name players as P1 / P2 (1-based) in targets: "Target P1"
  return fixText(String(t).replace(/\bP([12])\b/g, (m, d) => `P${+d - 1}`), names);
}
function kindOf(name) {
  return /Dand/.test(name) ? 'fish' : /Island|Isle|Sandbar|Depths|Boilerworks|Temple|Sanctuary|Lagoon/.test(name) ? 'land' : '';
}

// ------------------------------------------------------------------------------------------------ the board
function chip(name, cls, extra, attrs) {
  return `<button type="button" class="chip ${cls || ''}" data-card="${esc(name)}" ${attrs || ''}>${esc(name)}${extra || ''}</button>`;
}
function perm(c, me) {
  const isLand = (c.types || []).includes('land');
  let extra = '';
  if (c.pt) extra += `<span class="pt">${esc(c.pt[0])}/${esc(c.pt[1])}</span>`;
  const tags = [];
  if (c.sick) tags.push('sick');
  if (c.attacking) tags.push('attacking');
  if (c.blocking != null) tags.push('blocking');
  if (c.damage) tags.push(`${c.damage} dmg`);
  if (c.controller !== c.owner) tags.push(c.owner === me ? 'yours, stolen' : 'stolen');
  for (const k of c.kw || []) tags.push(k);
  if (tags.length) extra += `<span class="tg">${esc(tags.join(', '))}</span>`;
  return chip(c.name, (isLand ? 'land' : kindOf(c.name)) + (c.tapped ? ' tap' : ''), extra, `data-id="${esc(c.id)}"`);
}
function seatHtml(v, p, names, active) {
  const pl = v.players[p], me = p === v.me;
  const lands = pl.battlefield.filter(c => (c.types || []).includes('land'));
  const other = pl.battlefield.filter(c => !(c.types || []).includes('land'));
  let hand;
  if (me) {
    hand = pl.hand.map(c => chip(c.name, kindOf(c.name), '', `data-id="${esc(c.id)}"`)).join('') || '<span class="none">empty</span>';
    if ((pl.known_to_opponent || []).length) hand += `<span class="none">opponent knows: ${esc(pl.known_to_opponent.join(', '))}</span>`;
  } else {
    const known = pl.hand_known || [];
    hand = known.map(n => chip(n, kindOf(n), '<span class="tg">known</span>')).join('') +
      Array.from({length: Math.max(0, pl.hand_size - known.length)}, () => '<span class="chip back">?</span>').join('') ||
      '<span class="none">empty</span>';
  }
  return `<div class="seat${active ? ' act' : ''}">
    <div class="who"><b style="color:var(--${me ? 'me' : 'opp'})">${esc(names[p])}</b><span class="life">${esc(pl.life)}</span><span class="tag">life</span>
      <span class="tag">Player ${p + 1}${v.active === p ? ' · their turn' : ''}${pl.mulligans ? ` · ${pl.mulligans} mulligan${pl.mulligans > 1 ? 's' : ''}` : ''}${pl.pool ? ` · pool ${esc(pl.pool)}` : ''}</span></div>
    <div class="row"><span class="lbl">Hand (${pl.hand_size})</span>${hand}</div>
    <div class="row"><span class="lbl">Creatures</span>${other.map(c => perm(c, v.me)).join('') || '<span class="none">none</span>'}</div>
    <div class="row"><span class="lbl">Lands</span>${lands.map(c => perm(c, v.me)).join('') || '<span class="none">none</span>'}</div>
  </div>`;
}
function boardHtml(v, names) {
  const opp = 1 - v.me, dp = v.decision ? v.decision.player : null;
  const gy = v.graveyard.slice().reverse();
  const known = (v.library_known || []).slice().sort((a, b) => a.pos - b.pos)
    .map(k => `${k.pos === 0 ? 'top' : '#' + (k.pos + 1)}: ${esc(k.name)}`).join('<br>');
  const stack = v.stack.slice().reverse().map(x => chip(x.name, '', `<span class="pt">${esc(names[x.controller])}${x.spell ? '' : ' ability'}${x.targets.length ? ' → ' + esc(x.targets.map(t => fixText(t, names)).join(', ')) : ''}</span>`)).join('');
  return `${seatHtml(v, opp, names, dp === opp)}
    <div class="middle">
      <div><div class="pile" title="Shared library">${esc(v.library)}</div>${known ? `<div class="known">you know<br>${known}</div>` : '<p class="note" style="text-align:center">library</p>'}</div>
      <div class="zone"><h3>Shared graveyard (${v.graveyard.length})</h3><div class="row">${gy.map(c => chip(c.name, kindOf(c.name))).join('') || '<span class="none">empty</span>'}</div>
        ${v.exile.length ? `<h3 style="margin-top:8px">Exile (${v.exile.length})</h3><div class="row">${v.exile.map(c => chip(c.name, kindOf(c.name))).join('')}</div>` : ''}</div>
      <div class="zone stackzone"><h3>Stack</h3><div class="row">${stack || '<span class="none">empty</span>'}</div></div>
    </div>
    ${seatHtml(v, v.me, names, dp === v.me)}`;
}
function logHtml(lines, names) {
  return lines.map(l => {
    const m = /^T(\d+) (\S+) (.*)$/.exec(l);
    const body = m ? m[3] : l;
    const turn = /^turn \d+:/.test(body);
    return `<li${turn ? ' class="turn"' : ''}>${esc(fixText(body, names))}</li>`;
  }).join('') || '<li>(nothing yet)</li>';
}
function where(v) {
  return `Turn ${v.turn} · ${STEP[v.step] || v.step}`;
}

// ------------------------------------------------------------------------------------------------ play
const playNames = v => { const n = ['', '']; n[v.me] = 'You'; n[1 - v.me] = 'Bot'; return n; };

function fillSims(sel, val) {
  sel.innerHTML = SIMS.map(s => `<option value="${s}"${s === val ? ' selected' : ''}>${s}</option>`).join('');
}

async function newGame() {
  $('new').disabled = true;
  try {
    const v = await api('/api/game/new', {
      seat: $('seat').value, sims: +$('sims').value, user: user(),
      settings: {auto_pass: $('auto_pass').checked, auto_mana: $('auto_mana').checked},
    });
    setGame(v);
  } catch (e) { alert(e.message); } finally { $('new').disabled = false; }
}
function setGame(v) {
  S.gid = v.id; S.view = v; S.hint = null;
  localStorage.setItem('fishGame', v.id);
  drawGame();
  schedule();
}
async function refresh() {
  if (!S.gid) return;
  try {
    const v = await api(`/api/game/${S.gid}`);
    const changed = !S.view || v.n_actions !== S.view.n_actions || v.thinking !== S.view.thinking;
    S.view = v;
    if (changed) S.hint = null;
    drawGame();
  } catch (e) {
    if (/404|engine/.test(e.message)) { leaveGame(); return; }
  }
  schedule();
}
function schedule() {
  clearTimeout(S.poll);
  const v = S.view;
  if (v && !v.over && (v.thinking || !v.your_turn)) S.poll = setTimeout(refresh, 700);
}
function leaveGame() {
  clearTimeout(S.poll);
  S.gid = null; S.view = null;
  localStorage.removeItem('fishGame');
  $('game').hidden = true; $('setup').hidden = false;
  loadResume();
}
async function move(a) {
  for (const b of document.querySelectorAll('#dock button')) b.disabled = true;
  try { setGame(await api(`/api/game/${S.gid}/move`, {a})); } catch (e) { alert(e.message); refresh(); }
}
async function hint() {
  const b = $('hintbtn');
  b.disabled = true; b.textContent = 'The network is thinking…';
  try { S.hint = await api(`/api/game/${S.gid}/hint`, {}); } catch (e) { S.hint = {error: e.message}; }
  drawGame();
}
function groupsHtml(groups, names, net, mine) {
  return groups.map(g => `<div class="opt${g.t === net ? ' net' : ''}${g.t === mine ? ' mine' : ''}">
    <span class="t">${esc(optText(g.t, names))}</span><span class="v">${pct(g.share)} of search · wins ${pct(g.q)} · prior ${pct(g.prior)}</span>
    <span class="bar"><i style="width:${(g.share * 100).toFixed(1)}%"></i></span></div>`).join('');
}
function drawGame() {
  const v = S.view;
  if (!v) return;
  $('setup').hidden = true; $('game').hidden = false;
  const names = playNames(v);
  $('board').innerHTML = boardHtml(v, names);
  const log = $('log'), atEnd = log.scrollTop + log.clientHeight >= log.scrollHeight - 30;
  log.innerHTML = logHtml(v.log, names);
  if (atEnd || !log.dataset.seen) { log.scrollTop = log.scrollHeight; log.dataset.seen = 1; }
  fillSims($('gsims'), v.sims);
  $('gstatus').textContent = `${where(v)} · you are Player ${v.me + 1} · bot: ${v.ckpt}`;
  const d = v.decision || {};
  let h = '';
  if (v.error) h += `<p class="err">${esc(v.error)}</p>`;
  if (v.over) {
    const r = v.result || [];
    const mine = r[v.me], theirs = r[1 - v.me];
    const res = mine > theirs ? 'You win!' : mine < theirs ? 'The bot wins.' : 'A draw.';
    h += `<p class="result">${res}</p><p class="ctx">${esc(v.spots)} of the bot's decisions in this game were uncertain spots; they are in the quiz now.</p>
      <div class="btns"><button class="primary" id="again">New game</button></div>`;
  } else if (v.thinking) {
    h += `<div class="thinking"><span class="dot"></span><span>${d.player === v.me ? 'Paying your mana…' : `The bot is thinking (${v.sims} simulations)…`}</span></div>`;
  } else if (v.your_turn) {
    const opts = d.options || [];
    h += `<p class="ctx"><b>${esc(KIND[d.kind] || d.kind)}</b> · ${where(v)}${v.stack.length ? ` · ${v.stack.length} on the stack` : ''}</p>
      <div class="opts">${opts.map(o => `<button data-a="${o.a}" ${o.c != null ? `data-c="${o.c}"` : ''} class="${/^Pass/.test(o.t) ? 'pass' : ''}">${esc(optText(o.t, names))}</button>`).join('')}
        ${S.hint ? '' : '<button id="hintbtn" class="ghost hintbtn" title="The network searches your decision from your seat">Ask the network</button>'}</div>
      ${S.hint ? `<div class="hint">${S.hint.error ? `<p class="err">${esc(S.hint.error)}</p>` :
        `<p class="ctx">The network from your seat (${S.hint.sims} simulations; it knows only what you know):</p>${groupsHtml(S.hint.groups, names, S.hint.groups[0] && S.hint.groups[0].t)}`}</div>` : ''}`;
  } else {
    h += '<div class="thinking"><span class="dot"></span><span>Waiting…</span></div>';
  }
  $('dock').innerHTML = h;
  for (const b of document.querySelectorAll('#dock .opts button[data-a]')) {
    b.onclick = () => move(+b.dataset.a);
    if (b.dataset.c) {
      const hl = on => { const c = document.querySelector(`#board [data-id="${b.dataset.c}"]`); if (c) c.classList.toggle('hl', on); };
      b.onmouseenter = () => hl(true); b.onmouseleave = () => hl(false);
      b.onfocus = () => hl(true); b.onblur = () => hl(false);
    }
  }
  if ($('hintbtn')) $('hintbtn').onclick = hint;
  if ($('again')) $('again').onclick = leaveGame;
}
async function loadResume() {
  try {
    const rows = (await api(`/api/games?user=${encodeURIComponent(user())}`)).filter(r => !r.over && r.resumable);
    $('resume').innerHTML = rows.length ? `<h2 style="margin-top:14px">Unfinished games</h2><div class="btns">${rows.slice(0, 6).map(r =>
      `<button data-g="${esc(r.id)}" class="ghost">Resume · ${new Date(r.updated * 1000).toLocaleString()} · ${r.n_actions} moves</button>`).join('')}</div>` : '';
    for (const b of $('resume').querySelectorAll('button')) b.onclick = async () => setGame(await api(`/api/game/${b.dataset.g}`));
  } catch (e) { /* none */ }
}

// ------------------------------------------------------------------------------------------------ quiz
const quizNames = v => { const n = ['', '']; n[v.me] = 'Network (you)'; n[1 - v.me] = 'Opponent'; return n; };

async function loadSpot() {
  S.pick = null; S.cert = null; S.reveal = null;
  $('quiz').innerHTML = '<p class="note">Loading a spot…</p>';
  try {
    const r = await api(`/api/quiz/next?user=${encodeURIComponent(user())}&exclude=${S.skipped.join(',')}`);
    S.spot = r.spot;
    drawCounts(r.counts);
    drawQuiz();
  } catch (e) { $('quiz').innerHTML = `<p class="err">${esc(e.message)}</p>`; }
}
function drawCounts(c) {
  if (!c) return;
  const m = c.mine || {answers: 0, agree: 0};
  $('qcounts').textContent = `${c.spots} spots stored · you answered ${m.answers}${m.answers ? `, agreeing with the network on ${m.agree}` : ''}.`;
}
function drawQuiz() {
  const s = S.spot;
  if (!s) {
    const can = S.status && S.status.allow_collect;
    $('quiz').innerHTML = `<div class="panel"><h2>No spots left for you</h2><p class="note">Every stored spot has your answer${S.skipped.length ? ' (or you skipped it)' : ''}.
      ${can ? 'Play some bot games on the Data tab to find more.' : 'Come back later for more.'}</p>
      <div class="btns">${S.skipped.length ? '<button id="unskip">Show the skipped ones again</button>' : ''}${can ? '<button id="gocollect">Find more spots</button>' : ''}</div></div>`;
    if ($('unskip')) $('unskip').onclick = () => { S.skipped = []; loadSpot(); };
    if ($('gocollect')) $('gocollect').onclick = () => showTab('data');
    return;
  }
  const v = s.view, names = quizNames(v), d = v.decision || {};
  const answered = !!S.reveal;
  let h = `<div class="layout"><section class="table" aria-label="Position">${boardHtml(v, names)}</section>
    <aside class="side"><div class="panel"><h2>What led here</h2><ul class="log" id="qlog">${logHtml(v.log, names)}</ul></div></aside></div>
    <div class="panel" style="margin-top:14px">
    <h2>${esc(KIND[s.kind] || s.kind)} · ${where(v)}</h2>
    <p class="note">You are the network's seat (Player ${v.me + 1}).${v.stack.length ? ` ${v.stack.length} on the stack.` : ''} Spot ${esc(s.id)} from a ${s.source === 'bot-game' ? 'network-vs-network game' : 'game against a person'}, network ${esc(s.ckpt)}.</p>`;
  if (!answered) {
    h += `<div class="choices" role="radiogroup" aria-label="Your move">${s.choices.map(c => `<label class="choice"><input type="radio" name="pick" value="${c.a}"${S.pick === c.a ? ' checked' : ''}> <span>${esc(optText(c.t, names))}</span></label>`).join('')}</div>
      <p class="note">How sure are you?</p>
      <div class="cert" role="group" aria-label="Certainty">${(S.status ? S.status.certainties : [50, 70, 90, 100]).map(c => `<button data-cert="${c}" aria-pressed="${S.cert === c}">${c}%</button>`).join('')}</div>
      <label class="note" for="comment">Why (optional)</label><textarea id="comment" maxlength="500"></textarea>
      <div class="btns" style="margin-top:10px"><button class="primary" id="submit" ${S.pick == null || S.cert == null ? 'disabled' : ''}>Answer</button><button class="ghost" id="skip">Skip</button></div>`;
  } else {
    const r = S.reveal;
    const others = Object.entries(r.answers).map(([t, o]) => `${esc(optText(t, names))}: ${o.n} (avg ${o.certainty}% sure)`).join(' · ');
    h += `<p class="verdict ${r.agrees ? 'yes' : 'no'}">${r.agrees ? 'Same as the network.' : 'The network picked something else.'}</p>
      <p class="note">Network: <b>${esc(optText(r.network, names))}</b> · you: <b>${esc(optText(r.yours, names))}</b> · ${r.sims} simulations · its win chance here ${pct(r.win ? r.win[r.seat] : null)}</p>
      ${groupsHtml(r.groups, names, r.network, r.yours)}
      <p class="note">Everyone's answers: ${others}</p>
      <div class="btns" style="margin-top:10px"><button class="primary" id="nextspot">Next spot</button></div>`;
  }
  h += '</div>';
  $('quiz').innerHTML = h;
  const ql = $('qlog'); if (ql) ql.scrollTop = ql.scrollHeight;
  for (const i of document.querySelectorAll('input[name=pick]')) i.onchange = () => { S.pick = +i.value; $('submit').disabled = S.cert == null; };
  for (const b of document.querySelectorAll('[data-cert]')) b.onclick = () => {
    S.cert = +b.dataset.cert;
    for (const x of document.querySelectorAll('[data-cert]')) x.setAttribute('aria-pressed', String(x === b));
    $('submit').disabled = S.pick == null;
  };
  if ($('submit')) $('submit').onclick = submitAnswer;
  if ($('skip')) $('skip').onclick = () => { S.skipped.push(s.id); loadSpot(); };
  if ($('nextspot')) $('nextspot').onclick = loadSpot;
}
async function submitAnswer() {
  $('submit').disabled = true;
  try {
    S.reveal = await api('/api/quiz/answer', {spot_id: S.spot.id, user: user(), a: S.pick, certainty: S.cert, comment: $('comment').value});
    drawCounts(S.reveal.counts);
    drawQuiz();
    window.scrollTo({top: document.querySelector('.verdict').offsetTop - 80});
  } catch (e) { alert(e.message); $('submit').disabled = false; }
}

// ------------------------------------------------------------------------------------------------ data
async function loadStatus() {
  S.status = await api(`/api/status?user=${encodeURIComponent(user())}`);
  const st = S.status;
  $('netline').textContent = `Network ${st.ckpt} · engine ${st.engine} · ${st.device}`;
  const games = Object.fromEntries((st.counts.games || []).map(g => [g.kind, g.n]));
  $('facts').innerHTML = `<dt>Network</dt><dd>${esc(st.ckpt)} (iteration ${esc(st.iter)})</dd><dt>Engine</dt><dd>${esc(st.engine)}</dd>
    <dt>Search</dt><dd>${esc(st.device)} · bot default ${esc(st.default_sims)} simulations</dd>
    <dt>Spots</dt><dd>${st.counts.spots} (a spot: no choice with ${pct(st.spot_rule.top_share)} of the search's visits, or the top two with ${pct(st.spot_rule.second_share)} each and win chances within ${Math.round(st.spot_rule.q12 * 100)} points)</dd>
    <dt>Answers</dt><dd>${st.counts.answers} from everyone${st.counts.mine ? `, ${st.counts.mine.answers} yours` : ''}</dd>
    <dt>Games</dt><dd>${games.human || 0} against people, ${games.bot || 0} network vs network</dd>`;
  $('reloadbox').innerHTML = st.can_reload ? '<button id="reload">Load the run\'s newest network</button>' : '';
  if ($('reload')) $('reload').onclick = async () => {
    $('reload').disabled = true;
    try { const r = await api('/api/admin/reload', {}); alert(`Network now ${r.ckpt}`); } catch (e) { alert(e.message); }
    loadStatus();
  };
  $('collectbox').hidden = !st.allow_collect;
  $('pane-play').querySelector('#setup').classList.toggle('off', !st.allow_play);
  if (!st.allow_play) $('setup').innerHTML = '<h2>Playing is off on this server</h2><p class="note">The quiz is open.</p>';
  const j = st.job;
  if (j) {
    $('cstatus').textContent = j.running ? `Playing: ${j.done}/${j.games} games done, ${j.spots} uncertain spots so far…` :
      j.error ? `Stopped: ${j.error}` : `Done: ${j.games} games, ${(j.result || {}).new ?? j.spots} new spots in ${(j.result || {}).seconds ?? '?'} s.`;
    $('collect').disabled = !!j.running;
    if (j.running) setTimeout(loadStatus, 3000);
  }
  for (const w of ['answers', 'spots', 'games']) $('x-' + w).href = `/api/export/${w}.jsonl${S.token ? '?token=' + encodeURIComponent(S.token) : ''}`;
  return st;
}
async function loadHistory() {
  const rows = await api(`/api/quiz/history?user=${encodeURIComponent(user())}`);
  $('hist').innerHTML = rows.slice().reverse().map(r => `<li>${new Date(r.created * 1000).toLocaleString()} · ${esc(r.action_text)} (${r.certainty}% sure) ·
    network: ${esc(r.net_text)} ${r.agrees ? '✓' : '✗'}</li>`).join('') || '<li>No answers yet.</li>';
}
async function collect() {
  $('collect').disabled = true;
  try { await api('/api/collect', {games: +$('cgames').value, sims: +$('csims').value}); } catch (e) { alert(e.message); }
  loadStatus();
}

// ------------------------------------------------------------------------------------------------ shell
function showTab(t) {
  S.tab = t;
  for (const b of document.querySelectorAll('.tabs button')) b.setAttribute('aria-selected', String(b.dataset.tab === t));
  for (const p of ['play', 'quiz', 'data']) $('pane-' + p).hidden = p !== t;
  if (t === 'quiz' && !S.spot && !S.reveal) loadSpot();
  if (t === 'data') { loadStatus(); loadHistory(); }
  history.replaceState(null, '', '#' + t);
}
function showCard(name) {
  const c = S.cards[name];
  const box = $('card');
  box.innerHTML = `<button aria-label="Close">✕</button><h3><span>${esc(name)}</span><span>${esc(c ? c.cost : '')}</span></h3>
    <p class="ty">${esc(c ? c.type : '')}${c && c.pt ? ' · ' + esc(c.pt) : ''}</p><p>${esc(c ? c.text : 'No card text here.')}</p>`;
  box.hidden = false;
  box.querySelector('button').onclick = () => { box.hidden = true; };
}

document.addEventListener('click', e => {
  const c = e.target.closest('.chip[data-card]');
  if (c) { showCard(c.dataset.card); return; }
  if (!e.target.closest('#card')) $('card').hidden = true;
});
document.addEventListener('keydown', e => { if (e.key === 'Escape') $('card').hidden = true; });
for (const b of document.querySelectorAll('.tabs button')) b.onclick = () => showTab(b.dataset.tab);
window.addEventListener('hashchange', () => { const t = location.hash.slice(1); if (['play', 'quiz', 'data'].includes(t) && t !== S.tab) showTab(t); });
$('user').value = S.user;
$('user').onchange = () => {
  S.user = $('user').value.trim().slice(0, 40);
  localStorage.setItem('fishUser', S.user);
  S.spot = null; S.reveal = null; S.skipped = [];
  if (S.tab === 'quiz') loadSpot();
  if (S.tab === 'data') { loadStatus(); loadHistory(); }
  loadResume();
};
$('new').onclick = newGame;
$('quit').onclick = () => { if (S.view && (S.view.over || confirm('Leave this game? You can resume it later.'))) leaveGame(); };
$('gsims').onchange = async () => { try { S.view = await api(`/api/game/${S.gid}/settings`, {sims: +$('gsims').value}); drawGame(); } catch (e) { alert(e.message); } };
$('collect').onclick = collect;

(async function init() {
  fillSims($('sims'), 256);
  try {
    const st = await loadStatus();
    fillSims($('sims'), SIMS.includes(st.default_sims) ? st.default_sims : 256);
    S.cards = await api('/api/cards');
  } catch (e) {
    $('netline').innerHTML = `<span class="err">${esc(e.message)}</span>`;
  }
  const t = (location.hash || '#play').slice(1);
  showTab(['play', 'quiz', 'data'].includes(t) ? t : 'play');
  if (S.gid) refresh(); else loadResume();
})();
