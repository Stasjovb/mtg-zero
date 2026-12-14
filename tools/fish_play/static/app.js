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
  open: {}, userOpen: {}, amap: null, qmap: null, nameQ: {key: null, q: ''},
  who: null, whoPick: null, whoCert: null, whoReveal: null, whoSkip: [],
  qgame: '', qgames: [],                       // the quiz's game ('' = all games mixed, least sure first)
  zones: JSON.parse(localStorage.getItem('fishZones') || '{}'),
  keys: JSON.parse(localStorage.getItem('fishKeys') || '{}'),   // a game of two people: its id -> my seat's key
};
{
  const q = new URLSearchParams(location.search), t = q.get('token');
  if (t) { S.token = t; localStorage.setItem('fishToken', t); }
  // a seat link (?game=ID&key=KEY): the game, in that seat; the address loses it so a reload stays in the game
  if (q.get('game') && q.get('key')) {
    S.gid = q.get('game'); S.keys[S.gid] = q.get('key');
    localStorage.setItem('fishGame', S.gid); localStorage.setItem('fishKeys', JSON.stringify(S.keys));
    history.replaceState(null, '', location.pathname);
  }
}

async function api(path, body) {
  const opts = {headers: {}};
  // a game of two people: every call names my seat by its key (and my name, which the other seat sees)
  const g = path.match(/^\/api\/game\/([0-9a-f]+)(\/|$)/);
  if (g && S.keys[g[1]]) {
    path += `${path.includes('?') ? '&' : '?'}key=${encodeURIComponent(S.keys[g[1]])}`;
    if (body === undefined) path += `&user=${encodeURIComponent(user())}`;
  }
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
const IRREG = {passes: 'pass', does: 'do', has: 'have', is: 'are', mulligans: 'mulligan', loses: 'lose', chooses: 'choose'};
function fixText(s, names) {
  return String(s)
    .replace(/ \(Activated\(\d+\)\)/g, '')
    .replace(/#\d+/g, '')
    .replace(/\bP([01])\b/g, (m, d) => names[+d])
    .replace(/ -> /g, ' → ')
    .replace(/winner Some\((\d)\)/, (m, d) => `${names[+d]} wins`)
    // "You draws" -> "You draw"
    .replace(/\b(You|Network \(you\)) ([a-z]+s)\b/g, (m, w, v) => `${w} ${IRREG[v] || v.replace(/s$/, '')}`);
}
const OPT_WORDS = {'Activate mana abilities': 'Float mana (tap lands now)', 'Done activating mana abilities': 'Done floating mana'};
function optText(t, names) {
  // option words name players as P1 / P2 (1-based) in targets: "Target P1"
  return fixText(OPT_WORDS[t] || String(t).replace(/\bP([12])\b/g, (m, d) => `P${+d - 1}`), names);
}
// Options the engine words as numbers. A modal spell's modes ("Mode 2") are the bullets of its rules text; a land type
// question as a spell resolves (Vision Charm, Crystal Spray, Mind Bend) lists the engine's land types by number, its
// "No more modes" is Crystal Spray's other word (a colour word: no change), and its colour question asks for a basic
// land type (W U B R G: Plains, Island, Swamp, Mountain, Forest; docs/ENGINE.md, Crystal Spray).
const LAND_TYPES = ['Cave', 'Cloud', 'Desert', 'Forest', 'Gate', 'Island', 'Lair', 'Locus', 'Mine', 'Mountain', 'Plains',
  'Planet', 'Power-Plant', 'Sphere', 'Swamp', 'Tower', 'Town', "Urza's"];  // engine/src/eoe_w2.rs LAND_TYPES
const BASIC_OF = {white: 'Plains', blue: 'Island', black: 'Swamp', red: 'Mountain', green: 'Forest'};
function decisionCard(v, d) {
  if (d.source) return d.source;
  // while a spell is cast (its modes chosen): the stack's top (d.for is the stack entry's id, not the card's)
  const top = d.for != null && v.stack[v.stack.length - 1];
  return top ? top.name : '';
}
const landQuestion = (v, d) => !!d.source && /land type/i.test((S.cards[decisionCard(v, d)] || {}).text || '');
function nameOption(t, d, v) {
  const text = (S.cards[decisionCard(v, d)] || {}).text || '', land = landQuestion(v, d), m = /^Mode (\d+)$/.exec(t);
  if (d.kind === 'ChooseMode' && m) {
    if (land) return LAND_TYPES[+m[1] - 1] || t;
    if (/draws? up to/i.test(text)) return `Draw ${+m[1] - 1}`;  // Diminishing Returns' "draws up to seven"
    const modes = text.split('\n').filter(l => /^\s*•/.test(l)).map(l => l.replace(/^\s*•\s*/, ''));
    return modes[+m[1] - 1] || t;
  }
  if (land && d.kind === 'ChooseMode' && t === 'No more modes') return /color word/i.test(text) ? 'A colour word (changes nothing)' : 'Another land type';
  if (land && d.kind === 'ChooseColor' && BASIC_OF[t]) return BASIC_OF[t];
  // naming a card: "pass" names a card no card of the game has (engine: Game::nameable_defs)
  if (d.kind === 'NameCard' && t === 'pass') return 'Name a card not in this game';
  return t;
}
function kindLabel(v, d) {
  if (landQuestion(v, d) && d.kind === 'ChooseMode') return /replacing/i.test((S.cards[decisionCard(v, d)] || {}).text || '')
    ? `${decisionCard(v, d)}: the land type word to change` : `${decisionCard(v, d)}: choose a land type`;
  if (landQuestion(v, d) && d.kind === 'ChooseColor') return `${decisionCard(v, d)}: choose the new basic land type`;
  if (d.kind === 'ChooseMode' && /draws? up to/i.test((S.cards[decisionCard(v, d)] || {}).text || '')) return `${decisionCard(v, d)}: how many cards to draw`;
  if (d.kind === 'ChooseMode' && decisionCard(v, d)) return `${decisionCard(v, d)}: choose a mode`;
  return KIND[d.kind] || d.kind;
}
function kindOf(name) {
  return /Dand/.test(name) ? 'fish' : /Island|Isle|Sandbar|Depths|Boilerworks|Temple|Sanctuary|Lagoon/.test(name) ? 'land' : '';
}

// ------------------------------------------------------------------------------------------------ the board
// An MTGO-style table: each seat's hand at its edge, then its lands, then its creatures; the shared library,
// graveyard, exile and the stack between. Cards are pictures (/card_img; a text card when there is none). A card,
// land or player the current decision can act on glows: click it (a menu when it has more than one move, and always
// on touch screens). Hover a card for a large view; tap one on a phone.
const HOVER = matchMedia('(hover: hover) and (pointer: fine)').matches;
const PHASES = [['untap', 'Untap'], ['upkeep', 'Upkeep'], ['draw', 'Draw'], ['main1', 'Main 1'], ['begin_combat', 'Begin'],
  ['declare_attackers', 'Attackers'], ['declare_blockers', 'Blockers'], ['combat_damage', 'Damage'], ['end_combat', 'End'],
  ['main2', 'Main 2'], ['end', 'End step'], ['cleanup', 'Cleanup']];
const isLand = c => (c.types || []).includes('land') || /Land/.test((S.cards[c.name] || {}).type || '');
const imgUrl = (name, size) => `/card_img/${size || 'small'}/${encodeURIComponent(name)}`;
const costText = c => String(c || '').replace(/\{(\w)\}/g, '$1');

function colorClass(name) {
  const c = S.cards[name];
  if (!c) return 'cl';
  if (/Land/.test(c.type)) return 'land';
  const cs = c.colors || [];
  return cs.length > 1 ? 'gold' : cs[0] === 'U' ? 'blue' : cs[0] === 'R' ? 'red' : 'cl';
}
function faceHtml(name, big) {
  // big: a card drawn large (your hand, the stack) takes the large picture when there is one
  const c = S.cards[name];
  if (c && c.img) return `<img src="${imgUrl(name, big && c.big ? 'normal' : 'small')}" alt="" draggable="false">`;
  return `<span class="tface ${colorClass(name)}"><span class="tn"><b>${esc(name)}</b><i>${esc(costText(c && c.cost))}</i></span>
    <span class="tt">${esc(c ? c.type : '')}</span><span class="tx">${esc(c ? c.text : '')}</span>${c && c.pt ? `<span class="tp">${esc(c.pt)}</span>` : ''}</span>`;
}
function cardHtml(o) {
  // o: {name, id, cls, pt, ptmod, badges, known, label, big}
  const badges = (o.badges || []).map(b => `<i class="b-${esc(b.split(' ')[0])}">${esc(b)}</i>`).join('');
  return `<span class="card ${o.cls || ''}" data-name="${esc(o.name)}"${o.id != null ? ` data-id="${esc(o.id)}"` : ''} tabindex="0" role="button"
    aria-label="${esc(o.label || o.name)}">${faceHtml(o.name, o.big)}${o.pt ? `<span class="ptb${o.ptmod ? ' mod' : ''}">${esc(o.pt)}</span>` : ''}${badges ? `<span class="bdg">${badges}</span>` : ''}${o.known ? '<span class="seen" title="The opponent knows this card">seen</span>' : ''}<span class="mark"></span></span>`;
}
function permHtml(c, me) {
  const badges = [];
  const land = isLand(c);
  if (c.sick && !land) badges.push('sick');
  if (c.attacking) badges.push('attacking');
  if (c.blocking != null) badges.push('blocking');
  if (c.damage) badges.push(`${c.damage} damage`);
  if (c.controller !== c.owner) badges.push(c.owner === me ? 'yours' : 'stolen');
  for (const k of c.kw || []) badges.push(k);
  if (c.counters) for (const [k, n] of Array.isArray(c.counters) ? c.counters.map((x, i) => [x, '']) : Object.entries(c.counters)) badges.push(`${n} ${k}`.trim());
  if (c.token) badges.push('token');
  const base = S.cards[c.name], pt = c.pt ? `${c.pt[0]}/${c.pt[1]}` : null;
  const label = `${c.name}${c.tapped ? ', tapped' : ''}${pt ? ', ' + pt : ''}${badges.length ? ', ' + badges.join(', ') : ''}`;
  return `<span class="slot${c.tapped ? ' tapped' : ''}${c.attacking ? ' attacking' : ''}">${cardHtml({name: c.name, id: c.id, pt,
    ptmod: base && base.pt && pt && base.pt !== pt, badges, label})}</span>`;
}
function landsHtml(lands, me) {
  // identical lands (name, tapped, owner, controller) overlap in one pile, as on MTGO
  const groups = [];
  for (const c of lands) {
    const k = [c.name, !!c.tapped, c.owner, c.controller].join('|');
    const g = groups.find(x => x.k === k);
    if (g) g.cs.push(c); else groups.push({k, cs: [c]});
  }
  return groups.map(g => `<span class="lgroup${g.cs.length > 1 ? ' many' : ''}">${g.cs.map(c => permHtml(c, me)).join('')}${g.cs.length > 1 ? `<span class="cnt">×${g.cs.length}</span>` : ''}</span>`).join('');
}
function avatarHtml(v, p, names, thinking) {
  const pl = v.players[p], me = p === v.me;
  const extra = [];
  if (pl.pool) extra.push(`pool ${esc(costText(pl.pool))}`);
  if (pl.mulligans) extra.push(`${pl.mulligans} mulligan${pl.mulligans > 1 ? 's' : ''}`);
  return `<div class="avatar ${me ? 'me' : 'opp'}${v.active === p ? ' active' : ''}" data-player="${p}" tabindex="-1" aria-label="${esc(names[p])}, ${esc(pl.life)} life">
    <span class="nm">${esc(names[p])}${thinking ? ' <span class="dot" title="thinking"></span>' : ''}</span>
    <span class="lf">${esc(pl.life)}</span>
    <span class="sm">hand ${pl.hand_size}${v.active === p ? (v.both ? ' · active' : me ? ' · your turn' : ' · their turn') : ''}${extra.length ? ' · ' + extra.join(' · ') : ''}</span>
    <span class="mark"></span></div>`;
}
function handHtml(v, p) {
  const pl = v.players[p];
  if (p === v.me || (v.both && pl.hand)) {   // (a Who's winning? position shows both hands)
    return pl.hand.map(c => cardHtml({name: c.name, id: c.id, known: c.known, big: p === v.me,
      label: c.name + (c.known ? ', the opponent knows it' : '')})).join('') ||
      '<span class="none">no cards in hand</span>';
  }
  const known = pl.hand_known || [];
  // the cards of their hand you know are face up, outlined in their colour
  return known.map(n => cardHtml({name: n, cls: 'small kn', label: `${n}, known card in their hand`})).join('') +
    Array.from({length: Math.max(0, pl.hand_size - known.length)}, () => '<span class="card back small" aria-label="a card"></span>').join('');
}
function bfHtml(v, p) {
  const bf = v.players[p].battlefield;
  const lands = bf.filter(isLand), other = bf.filter(c => !isLand(c));
  const cre = `<div class="bfrow creatures">${other.map(c => permHtml(c, v.me)).join('')}</div>`;
  const lan = `<div class="bfrow lands">${landsHtml(lands, v.me)}</div>`;
  // lands in the row nearest their player (yours at the bottom, the bot's at the top), creatures toward the middle
  return `<div class="bf ${p === v.me ? 'me' : 'opp'}">${p === v.me ? cre + lan : lan + cre}</div>`;
}
function pileHtml(cards, zone, title, open) {
  const top = cards[cards.length - 1];
  return `<button type="button" class="pile zone-${zone}${open ? ' open' : ''}" data-zone="${zone}" aria-expanded="${!!open}" title="${esc(title)}">
    ${top ? `<span class="card small">${faceHtml(top.name)}</span>` : '<span class="card small empty"></span>'}
    <span class="pl">${esc(title)} <b>${cards.length}</b></span></button>`;
}
function middleHtml(v, names) {
  const known = (v.library_known || []).slice().sort((a, b) => a.pos - b.pos)
    .map(k => `<li>${k.pos === 0 ? 'top' : '#' + (k.pos + 1)}: ${esc(k.name)}</li>`).join('');
  return `<div class="mid">
    <div class="libbox"><span class="card back small"></span><span class="pl">Library <b>${esc(v.library)}</b></span>${known ? `<ul class="known" aria-label="Library cards you know">${known}</ul>` : ''}</div>
    ${pileHtml(v.graveyard, 'graveyard', 'Graveyard', S.open.graveyard)}
    ${pileHtml(v.exile, 'exile', 'Exile', S.open.exile)}
  </div>
  ${['graveyard', 'exile'].filter(z => S.open[z]).map(z => `<div class="drawer" aria-label="${z}"><span class="dl">${z === 'graveyard' ? 'Shared graveyard' : 'Exile'} (oldest first)</span>
    ${v[z].map(c => cardHtml({name: c.name, id: c.id, cls: 'small'})).join('') || '<span class="none">empty</span>'}</div>`).join('')}`;
}
// Zone sizes: drag a zone's bottom edge (the side column's left edge) to resize it; its cards follow. Kept in the
// browser (localStorage 'fishZones'); a double click puts a zone back.
const ZONES = {oppbf: [36, 220, 0.5, '.bf.opp', '--ch'], mid: [40, 300, 1, '.mid', '--stk'], mebf: [36, 220, 0.5, '.bf.me', '--ch'],
  hand: [50, 260, 1, '.handrow.me', '--hh'], side: [240, 720, -1, '#dock', 'width']};
const rz = k => `<div class="rz" data-z="${k}" title="Drag to resize; double-click to reset" aria-hidden="true"></div>`;
function applyZones() {
  const r = document.documentElement.style;
  for (const k of Object.keys(ZONES)) S.zones[k] ? r.setProperty('--z-' + k, S.zones[k] + 'px') : r.removeProperty('--z-' + k);
}
function zoneNow(k) {
  const [, , , sel, prop] = ZONES[k], el = document.querySelector(sel);
  if (!el) return ZONES[k][0];
  return prop === 'width' ? el.offsetWidth : parseFloat(getComputedStyle(el).getPropertyValue(prop)) || ZONES[k][0];
}
function startResize(e) {
  const h = e.target.closest && e.target.closest('.rz');
  if (!h || e.button > 0) return;
  e.preventDefault();
  const k = h.dataset.z, [lo, hi, per] = ZONES[k], x0 = e.clientX, y0 = e.clientY, v0 = zoneNow(k);
  document.body.classList.add('resizing');
  const mv = ev => {
    S.zones[k] = Math.round(Math.max(lo, Math.min(hi, v0 + per * (k === 'side' ? ev.clientX - x0 : ev.clientY - y0))));
    applyZones();
  };
  const up = () => {
    document.removeEventListener('pointermove', mv); document.removeEventListener('pointerup', up);
    document.removeEventListener('pointercancel', up); document.body.classList.remove('resizing');
    localStorage.setItem('fishZones', JSON.stringify(S.zones));
  };
  document.addEventListener('pointermove', mv); document.addEventListener('pointerup', up); document.addEventListener('pointercancel', up);
}
function resetZone(e) {
  const h = e.target.closest && e.target.closest('.rz');
  if (!h) return;
  delete S.zones[h.dataset.z]; applyZones(); localStorage.setItem('fishZones', JSON.stringify(S.zones));
}
// Yielding (play.py PlayGame._yields): until a spell is put onto the stack, for the rest of this turn, and to stops,
// a step of your or the bot's turn where you pass unless a spell is on the stack.
const stopKey = (v, step) => `${v.active === v.me ? 'my' : 'their'}:${step}`;
const yielded = (v, step) => ((v.settings || {}).stops || []).includes(stopKey(v, step));
async function setSettings(s) {
  try { S.view = await api(`/api/game/${S.gid}/settings`, {settings: s}); drawGame(); schedule(); } catch (e) { alert(e.message); }
}
function toggleStop(step) {
  const v = S.view, st = new Set((v.settings || {}).stops || []), k = stopKey(v, step);
  st.has(k) ? st.delete(k) : st.add(k);
  setSettings({stops: [...st]});
}
// The stack (the user, 2026-12-14: "a floating box on the battlefield that is moving and show the cards stacked
// indicating which will resolve first"): a box over the table while the stack holds something; drag it by its title
// (where it goes stays in the browser, 'fishStackPos'; a double click puts it back). Its cards are piled oldest at the
// back, newest in front: the stack is last in, first out, so the front card (1) resolves first.
S.stackPos = JSON.parse(localStorage.getItem('fishStackPos') || 'null');
function stackBoxHtml(v, names) {
  const n = v.stack.length;
  if (!n) return '';
  const tgt = x => x.targets.length ? ` → ${x.targets.map(t => fixText(t, names)).join(', ')}` : '';
  const cards = v.stack.map((x, i) => `<div class="spi${i === n - 1 ? ' first' : ''}" style="--i:${i}"><span class="sord">${n - i}</span>
    ${cardHtml({name: x.name, id: x.id, big: true, badges: x.spell ? [] : [x.ability === 'trigger' ? 'trigger' : 'ability'],
      label: `${x.name}, ${names[x.controller]}'s ${x.spell ? 'spell' : 'ability'}, resolves ${n - i === 1 ? 'first' : `number ${n - i}`}`})}</div>`).join('');
  const list = v.stack.slice().reverse().map((x, i) => `<li${i === 0 ? ' class="first"' : ''}><b class="${x.controller === v.me ? 'me' : 'opp'}">${esc(names[x.controller])}</b>
    ${esc(x.name)}${x.spell ? '' : ' (ability)'}${esc(tgt(x))}${i === 0 ? ' <i>resolves first</i>' : ''}</li>`).join('');
  const pos = S.stackPos ? ` style="left:${(S.stackPos.x * 100).toFixed(2)}%;top:${(S.stackPos.y * 100).toFixed(2)}%;right:auto"` : '';
  return `<div class="stackbox" aria-label="The stack"${pos}><div class="sh" title="Drag to move it; double-click to put it back">Stack · ${n} · last in, first out</div>
    <div class="spile" style="--n:${n}">${cards}</div><ol class="slist">${list}</ol></div>`;
}
function startStackDrag(e) {
  const h = e.target.closest && e.target.closest('.stackbox .sh');
  if (!h || e.button > 0) return;
  e.preventDefault();
  const box = h.closest('.stackbox'), br = box.offsetParent.getBoundingClientRect(), r = box.getBoundingClientRect();
  const dx = e.clientX - r.left, dy = e.clientY - r.top;
  document.body.classList.add('resizing');
  const mv = ev => {
    const x = Math.max(0, Math.min(br.width - r.width, ev.clientX - br.left - dx)), y = Math.max(0, Math.min(br.height - 40, ev.clientY - br.top - dy));
    S.stackPos = {x: x / br.width, y: y / br.height};
    const b = document.querySelector('.stackbox');   // (the table may have been drawn again meanwhile)
    if (b) { b.style.left = `${S.stackPos.x * 100}%`; b.style.top = `${S.stackPos.y * 100}%`; b.style.right = 'auto'; }
  };
  const up = () => {
    document.removeEventListener('pointermove', mv); document.removeEventListener('pointerup', up);
    document.removeEventListener('pointercancel', up); document.body.classList.remove('resizing');
    localStorage.setItem('fishStackPos', JSON.stringify(S.stackPos));
  };
  document.addEventListener('pointermove', mv); document.addEventListener('pointerup', up); document.addEventListener('pointercancel', up);
}
function resetStackBox(e) {
  if (!(e.target.closest && e.target.closest('.stackbox .sh'))) return;
  S.stackPos = null; localStorage.removeItem('fishStackPos');
  for (const b of document.querySelectorAll('.stackbox')) b.removeAttribute('style');
}
function boardHtml(v, names, thinking) {
  const opp = 1 - v.me;
  return `<div class="handrow opp">${avatarHtml(v, opp, names, thinking === opp)}<div class="hand">${handHtml(v, opp)}</div></div>
    ${bfHtml(v, opp)}${rz('oppbf')}
    ${middleHtml(v, names)}${rz('mid')}
    ${bfHtml(v, v.me)}${rz('mebf')}
    ${stackBoxHtml(v, names)}
    <div class="handrow me">${avatarHtml(v, v.me, names, thinking === v.me)}<div class="hand" style="--n:${(v.players[v.me].hand || []).length || 1}">${handHtml(v, v.me)}</div></div>${rz('hand')}`;
}
// The strip of the turn's steps: whose turn (in their colour), then the steps in their phases (combat's labelled), the
// current one filled. A step you always pass at is struck out; click a step to switch that (play only).
const PHASE_GROUPS = [['', ['untap', 'upkeep', 'draw']], ['', ['main1']],
  ['Combat', ['begin_combat', 'declare_attackers', 'declare_blockers', 'combat_damage', 'end_combat']], ['', ['main2']], ['', ['end', 'cleanup']]];
const turnOf = name => name === 'You' ? 'Your turn' : name ? `${name}'s turn` : name;
function phaseHtml(v, names) {
  const i = PHASES.findIndex(p => p[0] === v.step);
  const pill = st => {
    const j = PHASES.findIndex(p => p[0] === st), y = yielded(v, st);
    return `<li data-step="${st}" class="${j === i ? 'now' : j < i ? 'past' : ''}${y ? ' yielded' : ''}"${j === i ? ' aria-current="step"' : ''} title="${y ? 'You always pass at this step (unless a spell is on the stack); click to stop here again' : 'Click to always pass at this step unless a spell is on the stack'}">${PHASES[j][1]}</li>`;
  };
  return `<div class="phases ${v.active === v.me ? 'mine' : 'theirs'}" aria-label="Turn ${roundOf(v.turn)} - ${esc(names[v.active] || '')}, ${esc(STEP[v.step] || v.step)}">
    <span class="who">Turn ${roundOf(v.turn)} · ${esc(turnOf(names[v.active] || ''))}</span>
    <ol class="steps">${PHASE_GROUPS.map(([g, sts]) => `<li class="grp">${g ? `<span class="gl">${g}</span>` : ''}<ol>${sts.map(pill).join('')}</ol></li>`).join('')}</ol></div>`;
}
function centerStep(root) {
  // a narrow strip scrolls: keep the current step in view
  const now = root && root.querySelector('.steps li.now'), sc = now && now.closest('.steps');
  if (sc && sc.scrollWidth > sc.clientWidth) sc.scrollLeft = now.offsetLeft - sc.clientWidth / 2 + now.offsetWidth / 2;
}
function visibleIds(v) {
  const ids = new Set();
  for (const p of v.players) for (const c of p.battlefield) ids.add(c.id);
  for (const c of v.players[v.me].hand || []) ids.add(c.id);
  for (const z of ['graveyard', 'exile', 'stack']) for (const c of v[z]) ids.add(c.id);
  return ids;
}
// the decision's options by what they act on: a card (by id), a player ("Target P1" is player 0), or neither
function actionMap(v, opts) {
  const ids = visibleIds(v), byId = new Map(), byPlayer = new Map(), rest = [];
  for (const o of opts || []) {
    const m = /^Target P([12])$/.exec(o.t);
    if (o.c != null && ids.has(o.c)) { if (!byId.has(o.c)) byId.set(o.c, []); byId.get(o.c).push(o); }
    else if (m) { const p = +m[1] - 1; if (!byPlayer.has(p)) byPlayer.set(p, []); byPlayer.get(p).push(o); }
    else rest.push(o);
  }
  return {byId, byPlayer, rest};
}
function zonesOf(v, ids) {
  const z = new Set();
  for (const k of ['graveyard', 'exile']) if (v[k].some(c => ids.has(c.id))) z.add(k);
  return z;
}
function markBoard(root, map, cls) {
  // cls: 'act' (a move) or 'pick' (a quiz choice); map: id -> anything, players -> anything
  for (const el of root.querySelectorAll('.card[data-id]')) if (map.byId.has(+el.dataset.id)) el.classList.add(cls);
  for (const el of root.querySelectorAll('.avatar[data-player]')) if (map.byPlayer.has(+el.dataset.player)) { el.classList.add(cls); el.tabIndex = 0; }
}
function cardTarget(e, map) {
  // the clicked card or player, and its options; a click on a pile of identical lands takes the pile's first one
  const av = e.target.closest('.avatar[data-player]');
  if (av && map && map.byPlayer.has(+av.dataset.player)) return {el: av, opts: map.byPlayer.get(+av.dataset.player), title: av.querySelector('.nm').textContent};
  const el = e.target.closest('.card');
  if (!el) return null;
  let id = el.dataset.id != null ? +el.dataset.id : null;
  if (map && (id == null || !map.byId.has(id))) {
    const g = el.closest('.lgroup');
    const alt = g && g.querySelector(`.card.${map.cls}`);
    if (alt) { id = +alt.dataset.id; return {el: alt, opts: map.byId.get(id), title: alt.dataset.name}; }
  }
  return {el, opts: map && id != null ? map.byId.get(id) : null, title: el.dataset.name};
}

// ---- the large view of a card: hover (mouse) or tap (touch)
function previewHtml(name) {
  const c = S.cards[name];
  return `${c && (c.big || c.img) ? `<img src="${imgUrl(name, c.big ? 'normal' : 'small')}" alt="">` : ''}
    <div class="pt-body"><h3><span>${esc(name)}</span><span>${esc(costText(c && c.cost))}</span></h3>
    <p class="ty">${esc(c ? c.type : '')}${c && c.pt ? ' · ' + esc(c.pt) : ''}</p><p>${esc(c ? c.text : 'No card text here.')}</p></div>`;
}
function hoverPreview(e) {
  const el = e.target.closest('.card[data-name],.cn[data-name]');
  const box = $('preview');
  if (!el || el.classList.contains('back')) { box.hidden = true; return; }
  box.innerHTML = previewHtml(el.dataset.name);
  box.hidden = false;
  const r = el.getBoundingClientRect(), w = box.offsetWidth, h = box.offsetHeight;
  let x = r.right + 12;
  if (x + w > innerWidth - 8) x = r.left - w - 12;
  if (x < 8) x = 8;
  const y = Math.max(8, Math.min(innerHeight - h - 8, r.top + r.height / 2 - h / 2));
  box.style.left = `${x}px`; box.style.top = `${y}px`;
}
function showCard(name) {
  const box = $('card');
  box.innerHTML = `<button class="x" aria-label="Close">✕</button>${previewHtml(name)}`;
  box.hidden = false;
  box.querySelector('.x').onclick = () => { box.hidden = true; };
}

// ---- the menu of a card's moves
function openMenu(anchor, title, opts, names, onPick) {
  const m = $('menu');
  const name = anchor.dataset && anchor.dataset.name;
  m.innerHTML = `<p class="mh">${esc(title)}</p>${opts.map(o => `<button data-a="${o.a}">${esc(optText(o.t, names))}</button>`).join('')}
    ${name ? '<button class="ghost" data-show="1">Card text</button>' : ''}<button class="ghost" data-close="1">Cancel</button>`;
  m.hidden = false;
  const r = anchor.getBoundingClientRect(), w = m.offsetWidth, h = m.offsetHeight;
  m.style.left = `${Math.max(8, Math.min(innerWidth - w - 8, r.left + r.width / 2 - w / 2))}px`;
  m.style.top = `${r.top - h - 8 > 8 ? r.top - h - 8 : Math.min(innerHeight - h - 8, r.bottom + 8)}px`;
  for (const b of m.querySelectorAll('button')) b.onclick = ev => {
    ev.stopPropagation();
    m.hidden = true;
    if (b.dataset.a != null) onPick(+b.dataset.a);
    else if (b.dataset.show) showCard(name);
  };
  const first = m.querySelector('button'); if (first) first.focus();
}

// The log (names.js logRows): a turn's heading in its player's colour, each row marked with the colour of the seat it
// is about, the step named where it changes, card names you can hover (or tap) for the card.
let CARD_RE = null;
function withCards(text) {
  if (!CARD_RE) {
    const ns = Object.keys(S.cards).sort((a, b) => b.length - a.length).map(reLit);
    if (!ns.length) return esc(text);
    CARD_RE = new RegExp(`(?<![A-Za-z])(?:${ns.join('|')})(?![A-Za-z])`, 'g');
  }
  let out = '', k = 0;
  for (const m of text.matchAll(CARD_RE)) {
    out += `${esc(text.slice(k, m.index))}<span class="cn" data-name="${esc(m[0])}">${esc(m[0])}</span>`;
    k = m.index + m[0].length;
  }
  return out + esc(text.slice(k));
}
function logHtml(lines, names, me) {
  let step = null;
  return logRows(lines).map(r => {
    const side = r.who == null ? 'sys' : r.who === me ? 'me' : 'opp';
    if (r.turn) { step = null; return `<li class="turn ${side}">${esc(turnLine(r.text, names))}</li>`; }
    let text = fixText(r.text, names);
    if (/^You /.test(text)) text = text.replace(/ their hand\b/, ' your hand');
    const tag = r.step && r.step !== step ? `<span class="lst">${esc(stepWord(r.step))}</span>` : '';
    step = r.step;
    return `<li class="${side}">${tag}${withCards(text)}</li>`;
  }).join('') || '<li>(nothing yet)</li>';
}
function where(v, names) {
  return `Turn ${roundOf(v.turn)}${names && names[v.active] ? ` - ${names[v.active]}` : ''} · ${STEP[v.step] || v.step}`;
}

// ------------------------------------------------------------------------------------------------ play
const vsPerson = v => v.vs === 'person';
const oppName = v => vsPerson(v) ? ((v.opponent || {}).user || 'Opponent') : 'Bot';
const waitFor = v => vsPerson(v) && !(v.opponent || {}).joined ? 'Waiting for your friend to open the link…' : `Waiting for ${oppName(v)}…`;
const playNames = v => { const n = ['', '']; n[v.me] = 'You'; n[1 - v.me] = oppName(v); return n; };
// the link a game of two people sends the other seat (the server's address as this page sees it)
const seatLink = v => `${location.origin}${location.pathname}?game=${v.id}&key=${encodeURIComponent(v.invite)}${S.token ? `&token=${encodeURIComponent(S.token)}` : ''}`;

function fillSims(sel, val) {
  sel.innerHTML = SIMS.map(s => `<option value="${s}"${s === val ? ' selected' : ''}>${s}</option>`).join('');
}

async function newGame() {
  $('new').disabled = true;
  try {
    const v = await api('/api/game/new', {
      seat: $('seat').value, sims: +$('sims').value, user: user(), opponent: $('vs').value,
      settings: {auto_pass: $('auto_pass').checked, auto_mana: $('auto_mana').checked},
    });
    if (v.key) { S.keys[v.id] = v.key; localStorage.setItem('fishKeys', JSON.stringify(S.keys)); }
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
  // (and while a friend has not opened their seat link: the page shows when they do)
  if (v && !v.over && (v.thinking || !v.your_turn || v.invite)) S.poll = setTimeout(refresh, 700);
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
// Ordering by drag. A pile put back on top is asked one card per decision (PutOnTop: the last chosen ends on top), so the
// person arranges the cards in one row (left = the top of the library) and the moves are played bottom card first.
// The one-at-a-time buttons stay below as the fallback.
const orderOpts = (d, opts) => d.kind === 'PutOnTop' && opts.length > 1 ? opts.filter(o => cardNameIn(o.t)) : [];
function orderHtml(os) {
  return `<div class="orderbox"><p class="how">Drag the cards into the order you want. Left is the top of your library.</p>
    <div class="orderrow" id="orderrow">${os.map(o => `<div class="oitem" draggable="true" data-n="${esc(cardNameIn(o.t))}" tabindex="0"
      title="Drag to reorder; arrow keys move it">${cardHtml({name: cardNameIn(o.t), id: 'o' + o.a})}<span class="onum"></span></div>`).join('')}</div>
    <div class="btns"><button class="primary" id="orderok">Put them in this order</button></div></div>`;
}
function orderNums() {
  [...document.querySelectorAll('#orderrow .oitem .onum')].forEach((s, i) => { s.textContent = i === 0 ? 'top' : i + 1; });
}
function wireOrder() {
  const row = $('orderrow');
  if (!row) return;
  let drag = null;
  for (const it of row.children) {
    it.ondragstart = e => { drag = it; e.dataTransfer.effectAllowed = 'move'; it.classList.add('dragging'); };
    it.ondragend = () => { it.classList.remove('dragging'); drag = null; orderNums(); };
    it.ondragover = e => {
      e.preventDefault();
      if (!drag || drag === it) return;
      const r = it.getBoundingClientRect();
      row.insertBefore(drag, e.clientX < r.left + r.width / 2 ? it : it.nextSibling);
      orderNums();
    };
    it.onkeydown = e => {
      const k = e.key === 'ArrowLeft' ? it.previousElementSibling : e.key === 'ArrowRight' ? it.nextElementSibling : null;
      if (!k) return;
      e.preventDefault();
      row.insertBefore(it, e.key === 'ArrowLeft' ? k : k.nextSibling);
      orderNums(); it.focus();
    };
  }
  orderNums();
  $('orderok').onclick = async () => {
    const want = [...row.children].map(c => c.dataset.n).reverse();  // bottom card first
    for (const b of document.querySelectorAll('#dock button')) b.disabled = true;
    try {
      for (const n of want) {
        const v = S.view, d = v.decision || {};
        if (d.kind !== 'PutOnTop' || !v.your_turn) break;
        const o = (d.options || []).find(x => cardNameIn(x.t) === n);
        if (!o) break;
        S.view = await api(`/api/game/${S.gid}/move`, {a: o.a});
      }
    } catch (e) { alert(e.message); }
    setGame(S.view);
  };
}
// Naming a card (Predict, ...): a search box over the named options. Typing filters them, the name starting with the
// text first, then a word of it, then anywhere (names.js: case and accents ignored, so "d" shows Dandan); Enter takes
// the first match. The text stays across redraws of the same decision (key). id: the play dock's box or the quiz's.
const nameSearchHtml = id => `<label class="namesearch"><span>Search</span><input id="${id}" type="search" autocomplete="off"
  spellcheck="false" placeholder="Type a card name…" aria-describedby="${id}hits"></label><p class="how namehits" id="${id}hits" aria-live="polite"></p>`;
function wireNameSearch(id, box, items, key, onEnter) {
  const input = $(id), hits = $(id + 'hits');
  if (!input || !box) return;
  const named = items.filter(el => el.dataset.n);
  const tail = items.find(el => !el.dataset.n);  // "Name a card not in this game" stays last, never filtered
  const apply = () => {
    const q = input.value;
    S.nameQ = {key, q};
    const shown = filterNames(q, named, el => el.dataset.n);
    for (const el of named) { el.hidden = !shown.includes(el); el.classList.remove('first'); }
    for (const el of shown) box.insertBefore(el, tail && tail.parentNode === box ? tail : null);
    if (q.trim() && shown[0]) shown[0].classList.add('first');
    hits.textContent = !q.trim() ? '' : shown.length ? `${shown.length} match${shown.length > 1 ? 'es' : ''}; Enter takes ${shown[0].dataset.n}.`
      : 'No card name has that in it.';
  };
  input.oninput = apply;
  input.onkeydown = e => {
    if (e.key === 'Enter') { e.preventDefault(); const f = named.find(el => !el.hidden && el.classList.contains('first')); if (f) onEnter(f); }
    else if (e.key === 'Escape' && input.value) { e.preventDefault(); input.value = ''; apply(); }
  };
  const again = S.nameQ.key === key;
  if (again) input.value = S.nameQ.q;
  apply();
  if (HOVER || again) input.focus({preventScroll: true});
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
function cardNameIn(t) {
  // the longest card name in an option's words ("Island on top", "Name Memory Lapse") -> its picture on the button
  let best = '';
  for (const n of Object.keys(S.cards)) if (n.length > best.length && t.includes(n)) best = n;
  return best;
}
function optButton(o, names, cls) {
  const n = cardNameIn(o.t), c = n && S.cards[n];
  return `<button data-a="${o.a}"${n ? ` data-n="${esc(n)}"` : ''} class="${cls || ''}${n ? ' withcard' : ''}">${n && c && c.img ? `<img src="${imgUrl(n)}" alt="">` : ''}<span>${esc(optText(o.t, names))}</span></button>`;
}
function hintMarks(root, map, hint) {
  // the network's share of the search on each card / player it would act on
  if (!hint || !hint.groups) return;
  const byA = new Map();
  for (const g of hint.groups) for (const a of g.acts || [g.a]) byA.set(a, g);
  const put = (el, g) => {
    const m = el.querySelector('.mark');
    if (m && (!m.dataset.share || +m.dataset.share < g.share)) { m.dataset.share = g.share; m.textContent = pct(g.share); m.classList.add('on'); }
  };
  for (const [id, opts] of map.byId) for (const o of opts) {
    const g = byA.get(o.a);
    if (g) for (const el of root.querySelectorAll(`.card[data-id="${id}"]`)) put(el, g);
  }
  for (const [p, opts] of map.byPlayer) for (const o of opts) {
    const g = byA.get(o.a), el = root.querySelector(`.avatar[data-player="${p}"]`);
    if (g && el) put(el, g);
  }
}
// ---- the prompt box: where the game is and what is asked (one line each), then the answers: the cards to click on the
// board glow, the main pass-like answer comes first and stands out, the other answers next to it; floating mana and
// the two yields below a line, then "Ask the network" and every option.
const PASS_RE = /^(Pass priority|Done|No \(more\) attackers|No more modes|Done activating mana abilities|Activate mana abilities|pass)$/;
const isPassOpt = o => PASS_RE.test(o.t) || / doesn't block$/.test(o.t);
// the step a pass goes on to, where the turn always goes there next (combat steps may be skipped: not named)
const NEXT = {untap: 'upkeep', upkeep: 'draw', draw: 'main1', main1: 'begin_combat', begin_combat: 'declare_attackers', main2: 'end', end: 'cleanup'};
function situation(v, names) {
  if (v.step === 'setup') return STEP.setup;
  const who = v.active === v.me ? 'Your' : `${names[v.active]}'s`;
  const st = STEP[v.step] || v.step;
  return `${who} ${st.charAt(0).toLowerCase()}${st.slice(1)}`;
}
function passSub(v, names) {
  // the small words under the main pass button: what passing does
  const top = v.stack[v.stack.length - 1];
  if (top) return `${top.name} resolves`;
  if (NEXT[v.step]) return `to the ${(STEP[NEXT[v.step]] || '').toLowerCase()}${/main|step|combat/i.test(STEP[NEXT[v.step]]) ? '' : ' step'}`;
  return '';
}
function answers(map) {
  // the options not on the board: pass-like ones (the main answer first; floating mana a side door when there is
  // another way to pass) and the rest
  const pass = map.rest.filter(isPassOpt), other = map.rest.filter(o => !isPassOpt(o));
  const extra = pass.length > 1 ? pass.filter(o => o.t === 'Activate mana abilities') : [];
  return {pass, other, extra, main: pass.filter(o => !extra.includes(o))};
}
// The next-step button beside your hand (the user, 2026-12-14: "mix arena and modo"): the prompt's main answer once more,
// big, where your eyes are; the bot thinking or nothing to pass: a quiet label. Not on a phone (the prompt is there).
function nextStepHtml(v, d, map, names) {
  if (v.over) return '';
  if (!v.your_turn) return `<div class="nextstep"><span class="wait">${vsPerson(v) ? esc(waitFor(v))
    : v.thinking && d.player !== v.me ? 'Bot is thinking…' : 'Waiting…'}</span></div>`;
  const o = answers(map).main[0];
  if (!o) return `<div class="nextstep"><span class="wait">${esc(KIND[d.kind] || 'Your choice')}</span></div>`;
  const sub = d.kind === 'Priority' && o.t === 'Pass priority' ? passSub(v, names) : '';
  return `<div class="nextstep"><button data-next="${o.a}" class="primary"><span>${esc(optText(o.t, names))}</span>${sub ? `<small>${esc(sub)}</small>` : ''}</button></div>`;
}
function promptHtml(v, d, opts, map, names) {
  const onBoard = map.byId.size + map.byPlayer.size;
  const {pass, other, extra, main} = answers(map);
  const naming = d.kind === 'NameCard' && other.filter(o => cardNameIn(o.t)).length > 1;
  const top = v.stack[v.stack.length - 1];
  const glow = onBoard ? `click a glowing ${map.byPlayer.size && !map.byId.size ? 'player' : 'card'}` : '';
  let q;
  if (d.kind === 'Priority') {
    q = top ? `${top.name} (${names[top.controller] === 'You' ? 'your' : `${names[top.controller]}'s`} ${top.spell ? 'spell' : 'ability'}) is on the stack. Respond${glow ? ` (${glow})` : ''}, or pass to let it resolve.`
      : `You have priority. ${glow ? `${glow.charAt(0).toUpperCase()}${glow.slice(1)} to play it, or pass.` : 'Pass, or pick an option.'}`;
  } else {
    q = `${kindLabel(v, d)}${glow ? `: ${glow}${other.length || pass.length ? ', or pick below' : ''}` : ''}.`;
  }
  const mainBtn = (o, k) => {
    const sub = d.kind === 'Priority' && o.t === 'Pass priority' ? passSub(v, names) : '';
    return `<button data-a="${o.a}" class="${k === 0 ? 'primary ' : ''}pass"><span>${esc(optText(o.t, names))}</span>${sub ? `<small>${esc(sub)}</small>` : ''}</button>`;
  };
  const stops = (v.settings || {}).stops || [];
  return `<p class="sit">${esc(situation(v, names))}${v.stack.length ? ` <span class="onstack">· ${v.stack.length} on the stack</span>` : ''}</p>
    <p class="q">${esc(q)}</p>
    ${orderOpts(d, other).length > 1 ? orderHtml(orderOpts(d, other)) : ''}
    ${naming ? nameSearchHtml('gname') : ''}
    <div class="opts mainopts" id="dockopts">${main.map(mainBtn).join('')}${other.map(o => optButton(o, names)).join('')}</div>
    ${extra.length || d.kind === 'Priority' ? `<div class="more"><div class="opts">${extra.map(o => optButton(o, names, 'ghost small')).join('')}</div>
      ${d.kind === 'Priority' ? `<button id="yieldspell" class="ghost small" title="Pass now and keep passing for the rest of this turn, until a spell is put onto the stack">Pass until a spell is cast</button>
      <button id="yieldstop" class="ghost small" title="Pass here now, and at this step of ${v.active === v.me ? 'your' : `${esc(oppName(v))}'s`} turn from now on, unless a spell is on the stack (click the step in the strip to stop here again)">Always pass at ${v.active === v.me ? 'your' : "the bot's"} ${esc((STEP[v.step] || v.step).toLowerCase())}</button>` : ''}</div>` : ''}
    ${stops.length ? `<p class="ctx">You always pass at ${stops.length} step${stops.length > 1 ? 's' : ''} (struck out in the strip). <button id="unstops" class="ghost small">Stop at every step again</button></p>` : ''}
    <div class="tail">${S.hint ? '' : '<button id="hintbtn" class="ghost hintbtn small" title="The network searches your decision from your seat">Ask the network</button>'}
      <details class="all"><summary>All ${opts.length} options</summary><div class="opts">${opts.map(o => optButton(o, names, 'plain')).join('')}</div></details></div>
    ${S.hint ? `<div class="hint">${S.hint.error ? `<p class="err">${esc(S.hint.error)}</p>` :
      `<p class="ctx">The network from your seat (${S.hint.sims} simulations; it knows only what you know). Its share of the search is marked on the cards.</p>${groupsHtml(S.hint.groups, names, S.hint.groups[0] && S.hint.groups[0].t)}`}</div>` : ''}`;
}
function drawGame() {
  const v = S.view;
  if (!v) return;
  $('setup').hidden = true; $('game').hidden = false;
  $('menu').hidden = true; $('preview').hidden = true;
  const names = playNames(v);
  const d = v.decision || {};
  const opts = (v.your_turn ? (d.options || []) : []).map(o => ({...o, t: nameOption(o.t, d, v)}));
  const map = actionMap(v, opts);
  map.cls = 'act';
  S.amap = map;
  const need = zonesOf(v, new Set(map.byId.keys()));
  S.open = {graveyard: S.userOpen.graveyard || need.has('graveyard'), exile: S.userOpen.exile || need.has('exile')};
  const thinking = v.thinking && !v.over ? (d.player != null ? d.player : 1 - v.me) : null;
  const board = $('board');
  board.innerHTML = boardHtml(v, names, thinking);
  board.classList.toggle('yours', !!v.your_turn);
  // how many battlefield rows the cards share the window's height with (a battlefield's creature row once it has one)
  board.style.setProperty('--bfrows', [...board.querySelectorAll('.bf')]
    .reduce((n, bf) => n + Math.max(1, [...bf.querySelectorAll('.bfrow')].filter(r => r.children.length).length), 0) || 2);
  // choosing a target or a permanent glows in another colour than a card to play
  board.classList.toggle('targeting', !!v.your_turn && /^(Target|ChoosePermanent|DeclareAttackers|DeclareBlockers)$/.test(d.kind || ''));
  const hr = board.querySelector('.handrow.me');
  if (hr) hr.insertAdjacentHTML('beforeend', nextStepHtml(v, d, map, names));
  const nb = board.querySelector('.nextstep button[data-next]');
  if (nb) nb.onclick = ev => { ev.stopPropagation(); nb.disabled = true; move(+nb.dataset.next); };
  markBoard(board, map, 'act');
  hintMarks(board, map, S.hint);
  $('phases').innerHTML = phaseHtml(v, names);
  centerStep($('phases'));
  const log = $('log'), atEnd = log.scrollTop + log.clientHeight >= log.scrollHeight - 30;
  log.innerHTML = logHtml(v.log, names, v.me);
  if (atEnd || !log.dataset.seen) { log.scrollTop = log.scrollHeight; log.dataset.seen = 1; }
  fillSims($('gsims'), v.sims);
  $('g_auto_pass').checked = !!(v.settings || {}).auto_pass;
  $('g_auto_mana').checked = !!(v.settings || {}).auto_mana;
  $('gstatus').textContent = vsPerson(v) ? `You are Player ${v.me + 1} · playing ${oppName(v)}` : `You are Player ${v.me + 1} · bot ${v.ckpt}`;
  $('gsims').closest('label').hidden = vsPerson(v);         // (no bot to set)
  let h = '';
  if (v.error) h += `<p class="err">${esc(v.error)}</p>`;
  if (v.invite) {
    h += `<div class="invite"><p class="sit">Send your friend this link</p>
      <p class="ctx">It opens the game in Player ${2 - v.me}'s seat. Whoever has it plays that seat, so send it only to them.</p>
      <div class="linkrow"><input id="invlink" readonly value="${esc(seatLink(v))}"><button id="copylink" class="small">Copy</button></div>
      <p class="ctx">${v.opponent && v.opponent.joined ? '' : 'Not opened yet.'}</p></div>`;
  }
  if (v.over) {
    const r = v.result || [];
    const mine = r[v.me], theirs = r[1 - v.me];
    const res = mine > theirs ? 'You win!' : mine < theirs ? `${vsPerson(v) ? esc(oppName(v)) : 'The bot'} wins.` : 'A draw.';
    h += `<p class="result">${res}</p>${vsPerson(v) ? '' : `<p class="ctx">${esc(v.spots)} of the bot's decisions in this game were uncertain spots; they are in the quiz now.</p>`}
      <div class="btns"><button class="primary" id="again">New game</button></div>`;
  } else if (v.thinking && (v.settings || {}).yield) {
    h += `<div class="thinking"><span class="dot"></span><span>Yielding until a spell is cast…</span></div>
      <div class="btns"><button id="unyield" class="ghost">Stop yielding</button></div>`;
  } else if (v.thinking) {
    h += `<div class="thinking"><span class="dot"></span><span>${d.player === v.me ? 'Paying your mana…'
      : vsPerson(v) ? 'Playing on…' : `The bot is thinking (${v.sims} simulations)…`}</span></div>`;
  } else if (v.your_turn) {
    h += promptHtml(v, d, opts, map, names);
  } else {
    h += `<div class="thinking"><span class="dot"></span><span>${vsPerson(v) ? esc(waitFor(v)) : 'Waiting…'}</span></div>`;
  }
  $('dock').innerHTML = h;
  const cl = $('copylink');
  if (cl) cl.onclick = async () => {
    $('invlink').select();
    try { await navigator.clipboard.writeText($('invlink').value); cl.textContent = 'Copied'; } catch (e) { document.execCommand('copy'); }
  };
  for (const b of document.querySelectorAll('#dock .opts button[data-a]')) {
    b.onclick = () => move(+b.dataset.a);
    const o = opts.find(x => x.a === +b.dataset.a);
    if (o && o.c != null) {
      const hl = on => { for (const c of document.querySelectorAll(`#board [data-id="${o.c}"]`)) c.classList.toggle('hl', on); };
      b.onmouseenter = () => hl(true); b.onmouseleave = () => hl(false);
      b.onfocus = () => hl(true); b.onblur = () => hl(false);
    }
  }
  wireOrder();
  if ($('gname')) wireNameSearch('gname', $('dockopts'), [...$('dockopts').children], `game ${S.gid} ${v.n_actions}`, b => b.click());
  if ($('hintbtn')) $('hintbtn').onclick = hint;
  if ($('yieldspell')) $('yieldspell').onclick = () => setSettings({yield: true});
  if ($('yieldstop')) $('yieldstop').onclick = () => toggleStop(v.step);
  if ($('unyield')) $('unyield').onclick = () => setSettings({yield: false});
  if ($('unstops')) $('unstops').onclick = () => setSettings({stops: []});
  if ($('again')) $('again').onclick = leaveGame;
}
function boardClick(e) {
  const cn = e.target.closest('.cn[data-name]');   // a card's name in the log: its card (hover shows it already)
  if (cn) { if (!HOVER) showCard(cn.dataset.name); return; }
  const pile = e.target.closest('.pile[data-zone]');
  if (pile) { const z = pile.dataset.zone; S.userOpen[z] = !S.open[z]; S.tab === 'quiz' ? drawQuiz() : S.tab === 'who' ? drawWho() : drawGame(); return; }
  const quiz = S.tab === 'quiz';
  const map = quiz ? S.qmap : S.tab === 'who' ? null : S.amap;   // (a Who's winning? position is only looked at)
  const t = cardTarget(e, map);
  if (!t) return;
  if (t.opts && t.opts.length) {
    if (quiz) { pickChoice(t.opts[0].a); return; }
    const names = playNames(S.view);
    if (t.opts.length === 1 && HOVER) move(t.opts[0].a);
    else { openMenu(t.el, t.title, t.opts, names, a => move(a)); e.menuOpened = true; }
    return;
  }
  if (t.el.dataset.name && !t.el.classList.contains('back') && (!HOVER || e.type === 'keydown')) showCard(t.el.dataset.name);
}
function boardKey(e) {
  if ((e.key === 'Enter' || e.key === ' ') && e.target.matches('.card,.avatar')) { e.preventDefault(); boardClick(e); }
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

// ------------------------------------------------------------------------------------------------ who's winning?
// A position from the network's games against itself with both hands shown (who.py): the person names who is
// winning and how sure, then sees the network's value head, its full-information search and how the game ended.
const WHO_NAMES = ['Player 1', 'Player 2'];
async function loadWho() {
  $('who').innerHTML = '<div class="panel"><p class="note">Finding a position…</p></div>';
  try {
    S.who = await api(`/api/who/next?user=${encodeURIComponent(user())}${S.whoSkip.length ? '&skip=' + S.whoSkip.map(encodeURIComponent).join(',') : ''}`);
  } catch (e) { $('who').innerHTML = `<div class="panel"><p class="err">${esc(e.message)}</p></div>`; return; }
  S.whoPick = null; S.whoCert = null; S.whoReveal = null;
  drawWho();
}
function whoScoreText(sc) {
  if (!sc || !sc.n) return 'No positions answered yet.';
  const r = sc.right, b = sc.brier, f = x => x.toFixed(3);
  return `${sc.n} answered. Named the winner: you ${r.person}, the network's value head ${r.value}, its search ${r.search}. ` +
    `Brier score (the mean squared miss; lower is better, always 50% scores 0.250): you ${f(b.person)}, value head ${f(b.value)}, search ${f(b.search)}.`;
}
function drawWho() {
  const w = S.who, r = S.whoReveal;
  $('whoscore').textContent = whoScoreText(r ? r.score : w && w.score);
  if (!w || !w.position) {
    const can = S.status && S.status.allow_collect;
    $('who').innerHTML = `<div class="panel"><h2>No positions left for you</h2><p class="note">${w && w.games ? `You have answered every position of the ${w.games} finished, decided bot game${w.games > 1 ? 's' : ''}.` : 'There is no finished, decided bot game on this engine yet.'}
      ${can ? 'Play some bot games on the Data tab ("Find more quiz spots") to make more.' : ''}</p>
      ${S.whoSkip.length ? '<div class="btns"><button id="whounskip">Show the skipped ones again</button></div>' : ''}</div>`;
    if ($('whounskip')) $('whounskip').onclick = () => { S.whoSkip = []; loadWho(); };
    return;
  }
  const p = w.position, v = p.view, names = WHO_NAMES, mover = (v.decision || {}).player;
  S.open = {graveyard: !!S.userOpen.graveyard, exile: !!S.userOpen.exile};
  let h = `<div class="layout"><section class="table" aria-label="Position"><div class="phasebar">${phaseHtml(v, names)}</div><div id="wboard" class="board">${boardHtml(v, names)}</div></section></div>
    <div class="panel" style="margin-top:14px"><h2>Who is winning? · ${where(v, names)}</h2>
    <p class="note">Move ${p.n} of ${p.moves} of a network-vs-network game (${esc(p.ckpt || '')}). Both hands are shown${v.library_known.length ? ', and the library cards either player knows' : ''}.${mover != null ? ` ${names[mover]} decides next${v.stack.length ? `, with ${v.stack.length} on the stack` : ''}.` : ''}</p>`;
  if (!r) {
    h += `<div class="cert" role="group" aria-label="Who is winning">${[0, 1].map(s => `<button data-who="${s}" aria-pressed="${S.whoPick === s}">${names[s]}</button>`).join('')}</div>
      <p class="note">How sure are you?</p>
      <div class="cert" role="group" aria-label="Certainty">${(S.status ? S.status.certainties : [50, 70, 90, 100]).map(c => `<button data-wcert="${c}" aria-pressed="${S.whoCert === c}">${c}%</button>`).join('')}</div>
      <div class="btns" style="margin-top:10px"><button class="primary" id="whosubmit" ${S.whoPick == null || S.whoCert == null ? 'disabled' : ''}>Answer</button><button class="ghost" id="whoskip">Skip</button></div>`;
  } else {
    const n = r.network, won = r.winner, side = x => `${names[0]} ${pct(x[0])} · ${names[1]} ${pct(x[1])}`;
    h += `<p class="verdict ${r.pick === won ? 'yes' : 'no'}">${names[won]} won the game${r.pick === won ? ': you named the winner.' : '.'}</p>
      <div class="whonums">
        <div><b>You</b><span>${names[r.pick]}, ${r.certainty}% sure</span></div>
        <div><b>The network's value head</b><span>${side(n.value)}</span><small>from ${names[n.mover]}'s seat, which does not see the other hand</small></div>
        <div><b>Its search, both hands known</b><span>${side(n.search)}</span><small>${n.sims} simulations; nothing hidden is dealt again</small></div>
      </div>
      <p class="note">Network ${esc(r.ckpt)}; the game ended at move ${r.moves}.</p>
      <div class="btns" style="margin-top:10px"><button class="primary" id="whonext">Next position</button></div>`;
  }
  h += '</div>';
  $('who').innerHTML = h;
  $('preview').hidden = true;
  const ready = () => { if ($('whosubmit')) $('whosubmit').disabled = S.whoPick == null || S.whoCert == null; };
  for (const b of document.querySelectorAll('[data-who]')) b.onclick = () => {
    S.whoPick = +b.dataset.who;
    for (const x of document.querySelectorAll('[data-who]')) x.setAttribute('aria-pressed', String(x === b));
    ready();
  };
  for (const b of document.querySelectorAll('[data-wcert]')) b.onclick = () => {
    S.whoCert = +b.dataset.wcert;
    for (const x of document.querySelectorAll('[data-wcert]')) x.setAttribute('aria-pressed', String(x === b));
    ready();
  };
  if ($('whosubmit')) $('whosubmit').onclick = whoAnswer;
  if ($('whoskip')) $('whoskip').onclick = () => { S.whoSkip.push(p.id); loadWho(); };
  if ($('whonext')) $('whonext').onclick = loadWho;
}
async function whoAnswer() {
  const b = $('whosubmit');
  b.disabled = true; b.textContent = 'The network is thinking…';
  try {
    S.whoReveal = await api('/api/who/answer', {id: S.who.position.id, user: user(), pick: S.whoPick, certainty: S.whoCert});
  } catch (e) { alert(e.message); }
  drawWho();
}
async function loadSpot() {
  S.pick = null; S.cert = null; S.reveal = null;
  $('quiz').innerHTML = '<p class="note">Loading a spot…</p>';
  loadQuizGames();
  try {
    const r = await api(`/api/quiz/next?user=${encodeURIComponent(user())}&exclude=${S.skipped.join(',')}${S.qgame ? '&game=' + encodeURIComponent(S.qgame) : ''}`);
    S.spot = r.spot;
    drawCounts(r.counts);
    drawQuiz();
  } catch (e) { $('quiz').innerHTML = `<p class="err">${esc(e.message)}</p>`; }
}
// "This game, in order": the games with spots (yours first), to answer one game's spots by move number
async function loadQuizGames() {
  try { S.qgames = await api(`/api/quiz/games?user=${encodeURIComponent(user())}`); } catch (e) { return; }
  const sel = $('qgame'), when = t => new Date(t * 1000).toLocaleString([], {month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit'});
  sel.innerHTML = '<option value="">All games mixed (least sure first)</option>' + S.qgames.map(g =>
    `<option value="${esc(g.id)}"${g.id === S.qgame ? ' selected' : ''}>${g.kind === 'human' ? `${esc(g.player || 'someone')} vs the bot` : 'Bot vs bot'} · ${when(g.created)} · ${g.answered}/${g.spots} answered</option>`).join('');
  if (S.qgame && !S.qgames.some(g => g.id === S.qgame)) sel.value = S.qgame = '';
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
    if (S.qgame) {
      $('quiz').innerHTML = `<div class="panel"><h2>That's this game's last spot</h2><p class="note">You have answered every spot of this game${S.skipped.length ? ' (or skipped it)' : ''}.</p>
        <div class="btns"><button id="allgames">Back to all games</button>${S.skipped.length ? '<button id="unskip">Show the skipped ones again</button>' : ''}</div></div>`;
      $('allgames').onclick = () => { S.qgame = ''; $('qgame').value = ''; loadSpot(); };
      if ($('unskip')) $('unskip').onclick = () => { S.skipped = []; loadSpot(); };
      return;
    }
    $('quiz').innerHTML = `<div class="panel"><h2>No spots left for you</h2><p class="note">Every stored spot has your answer${S.skipped.length ? ' (or you skipped it)' : ''}.
      ${can ? 'Play some bot games on the Data tab to find more.' : 'Come back later for more.'}</p>
      <div class="btns">${S.skipped.length ? '<button id="unskip">Show the skipped ones again</button>' : ''}${can ? '<button id="gocollect">Find more spots</button>' : ''}</div></div>`;
    if ($('unskip')) $('unskip').onclick = () => { S.skipped = []; loadSpot(); };
    if ($('gocollect')) $('gocollect').onclick = () => showTab('data');
    return;
  }
  const v = s.view, names = quizNames(v), d = v.decision || {};
  const answered = !!S.reveal;
  // the choices on the board: a card or player a choice acts on glows, and a click on it picks that choice
  const byA = new Map((d.options || []).map(o => [o.a, o]));
  // a choice merges the options with its words (two Islands: one "Discard Island"): every one of their cards picks it
  const byT = new Map(s.choices.map(c => [c.t, c]));
  const qopts = [];
  for (const o of d.options || []) { const ch = byT.get(o.t); if (ch && o.c != null) qopts.push({a: ch.a, t: ch.t, c: o.c}); }
  for (const ch of s.choices) if (!qopts.some(q => q.a === ch.a)) qopts.push({a: ch.a, t: ch.t, c: (byA.get(ch.a) || {}).c});
  const map = actionMap(v, answered ? [] : qopts);
  map.cls = 'pick';
  S.qmap = map;
  const need = zonesOf(v, new Set(map.byId.keys()));
  S.open = {graveyard: S.userOpen.graveyard || need.has('graveyard'), exile: S.userOpen.exile || need.has('exile')};
  let h = `<div class="layout"><section class="table" aria-label="Position"><div class="phasebar">${phaseHtml(v, names)}</div><div id="qboard" class="board">${boardHtml(v, names)}</div></section>
    <aside class="side"><div class="panel"><h2>What led here</h2><ul class="log" id="qlog">${logHtml(v.log, names, v.me)}</ul></div></aside></div>
    <div class="panel" style="margin-top:14px">
    <h2>${esc(KIND[s.kind] || s.kind)} · ${where(v, names)}${S.qgame && s.place ? ` · spot ${s.place[0]} of ${s.place[1]} in this game` : ''}</h2>
    <p class="note">You are the network's seat (Player ${v.me + 1}).${v.stack.length ? ` ${v.stack.length} on the stack.` : ''} Spot ${esc(s.id)} from a ${s.source === 'bot-game' ? 'network-vs-network game' : 'game against a person'}, network ${esc(s.ckpt)}.</p>`;
  if (!answered) {
    const naming = s.kind === 'NameCard' && s.choices.filter(c => cardNameIn(c.t)).length > 1;
    h += `${naming ? nameSearchHtml('qname') : ''}<div class="choices" id="qchoices" role="radiogroup" aria-label="Your move">${s.choices.map(c => { const n = cardNameIn(c.t), cd = n && S.cards[n];
      return `<label class="choice"${n ? ` data-n="${esc(n)}"` : ''}><input type="radio" name="pick" value="${c.a}"${S.pick === c.a ? ' checked' : ''}>${cd && cd.img ? `<img src="${imgUrl(n)}" alt="">` : ''} <span>${esc(optText(s.kind === 'NameCard' && c.t === 'pass' ? 'Name a card not in this game' : c.t, names))}</span></label>`; }).join('')}</div>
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
  $('preview').hidden = true;
  markBoard($('qboard'), map, 'pick');
  markPick();
  const ql = $('qlog'); if (ql) ql.scrollTop = ql.scrollHeight;
  for (const i of document.querySelectorAll('input[name=pick]')) i.onchange = () => pickChoice(+i.value);
  if ($('qname')) wireNameSearch('qname', $('qchoices'), [...$('qchoices').children], `spot ${s.id}`, l => pickChoice(+l.querySelector('input').value));
  for (const l of document.querySelectorAll('.choice')) {
    const a = +l.querySelector('input').value, cs = qopts.filter(q => q.a === a && q.c != null).map(q => q.c);
    const hl = on => { for (const c of cs) for (const x of document.querySelectorAll(`#qboard [data-id="${c}"]`)) x.classList.toggle('hl', on); };
    if (cs.length) { l.onmouseenter = () => hl(true); l.onmouseleave = () => hl(false); }
  }
  for (const b of document.querySelectorAll('[data-cert]')) b.onclick = () => {
    S.cert = +b.dataset.cert;
    for (const x of document.querySelectorAll('[data-cert]')) x.setAttribute('aria-pressed', String(x === b));
    $('submit').disabled = S.pick == null;
  };
  if ($('submit')) $('submit').onclick = submitAnswer;
  if ($('skip')) $('skip').onclick = () => { S.skipped.push(s.id); loadSpot(); };
  if ($('nextspot')) $('nextspot').onclick = loadSpot;
}
function markPick() {
  const b = $('qboard');
  if (!b || !S.qmap) return;
  for (const el of b.querySelectorAll('.sel')) el.classList.remove('sel');
  for (const [id, os] of S.qmap.byId) if (os.some(o => o.a === S.pick)) for (const el of b.querySelectorAll(`.card[data-id="${id}"]`)) el.classList.add('sel');
  for (const [p, os] of S.qmap.byPlayer) if (os.some(o => o.a === S.pick)) { const el = b.querySelector(`.avatar[data-player="${p}"]`); if (el) el.classList.add('sel'); }
}
function pickChoice(a) {
  if (S.reveal) return;
  S.pick = a;
  for (const i of document.querySelectorAll('input[name=pick]')) i.checked = +i.value === a;
  if ($('submit')) $('submit').disabled = S.cert == null;
  markPick();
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
  for (const p of ['play', 'quiz', 'who', 'data']) $('pane-' + p).hidden = p !== t;
  if (t === 'quiz' && !S.spot && !S.reveal) loadSpot();
  if (t === 'who' && !S.who) loadWho();
  if (t === 'data') { loadStatus(); loadHistory(); }
  history.replaceState(null, '', '#' + t);
}
document.addEventListener('click', e => {
  if (!e.target.closest('#card') && !e.target.closest('.card')) $('card').hidden = true;
  if (!e.menuOpened && !e.target.closest('#menu')) $('menu').hidden = true;
});
document.addEventListener('keydown', e => { if (e.key === 'Escape') { $('card').hidden = true; $('menu').hidden = true; } });
for (const id of ['board', 'quiz', 'who', 'log']) {
  $(id).addEventListener('click', boardClick);
  $(id).addEventListener('keydown', boardKey);
  if (HOVER) {
    $(id).addEventListener('mouseover', hoverPreview);
    $(id).addEventListener('mouseleave', () => { $('preview').hidden = true; });
  }
}
for (const k of ['auto_pass', 'auto_mana']) $('g_' + k).onchange = async () => {
  try { S.view = await api(`/api/game/${S.gid}/settings`, {settings: {[k]: $('g_' + k).checked}}); drawGame(); schedule(); } catch (e) { alert(e.message); }
};
for (const b of document.querySelectorAll('.tabs button')) b.onclick = () => showTab(b.dataset.tab);
window.addEventListener('hashchange', () => { const t = location.hash.slice(1); if (['play', 'quiz', 'who', 'data'].includes(t) && t !== S.tab) showTab(t); });
$('user').value = S.user;
$('user').onchange = () => {
  S.user = $('user').value.trim().slice(0, 40);
  localStorage.setItem('fishUser', S.user);
  S.spot = null; S.reveal = null; S.skipped = [];
  S.who = null; S.whoReveal = null; S.whoSkip = [];
  if (S.tab === 'quiz') loadSpot();
  if (S.tab === 'who') loadWho();
  if (S.tab === 'data') { loadStatus(); loadHistory(); }
  loadResume();
};
$('new').onclick = newGame;
$('vs').onchange = () => { $('sims').closest('label').hidden = $('vs').value === 'person'; };   // (no bot to set)
$('quit').onclick = () => { if (S.view && (S.view.over || confirm('Leave this game? You can resume it later.'))) leaveGame(); };
$('gsims').onchange = async () => { try { S.view = await api(`/api/game/${S.gid}/settings`, {sims: +$('gsims').value}); drawGame(); } catch (e) { alert(e.message); } };
$('collect').onclick = collect;
$('qgame').onchange = () => { S.qgame = $('qgame').value; S.skipped = []; loadSpot(); };
applyZones();
document.addEventListener('pointerdown', startResize);
document.addEventListener('dblclick', resetZone);
document.addEventListener('pointerdown', startStackDrag);
document.addEventListener('dblclick', resetStackBox);
$('phases').onclick = e => { const li = e.target.closest('li[data-step]'); if (li && S.view && !S.view.over) toggleStop(li.dataset.step); };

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
  showTab(['play', 'quiz', 'who', 'data'].includes(t) ? t : 'play');
  if (S.gid) refresh(); else loadResume();
})();
