// Plain text helpers of the page, loaded before app.js; tests/test_fish_play.py runs them under node. The name-a-card
// search (Predict and the like): which options a typed text matches, best first. Turns by round. The game log's rows.
'use strict';
// "Dandân" -> "dandan": lower case, accents dropped
const foldName = s => String(s ?? '').normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase();
// 0: the name starts with the text, 1: one of its words does, 2: it holds the text anywhere; -1: no match
function nameRank(query, name) {
  const q = foldName(query).trim(), n = foldName(name);
  if (!q) return 0;
  if (n.startsWith(q)) return 0;
  if (n.split(/[\s\-,']+/).some(w => w.startsWith(q))) return 1;
  return n.includes(q) ? 2 : -1;
}
// the items that match, by rank, keeping their order inside a rank; name(item) gives an item's card name
function filterNames(query, items, name) {
  return items.map((it, i) => ({it, i, r: nameRank(query, name(it))}))
    .filter(x => x.r >= 0).sort((a, b) => a.r - b.r || a.i - b.i).map(x => x.it);
}
// Turns by round (the user, 2026-12-13): both players have turn 1, then both have turn 2. The engine counts each
// player's turn on its own (1 the starting player's, 2 the other's, 3, ...); the page shows the round, (turn + 1) // 2,
// with whose turn it is. The engine's own counter is unchanged (and 0 before the game).
const roundOf = t => Math.floor((+t + 1) / 2);
// a log line's "turn 5: P0" -> "Turn 3 - <P0's name>"
const turnLine = (body, names) => String(body).replace(/^turn (\d+): P([01])\b/, (m, n, p) => `Turn ${roundOf(n)} - ${names[+p]}`);
// The game log, readable (the user asked for a better play screen, 2026-12-14). The engine's lines "T<turn> <Step>
// <text>" -> rows {turn, step, who, text}: who is the seat a line is about (0 / 1, null for none); names stay P0 / P1
// (the page puts in its own). A zone move another line already tells is dropped ("Predict Hand -> Stack" beside "P0
// casts Predict"), a spell leaving the stack says it resolved, every other zone move is worded ("Portent: library →
// graveyard"); a cast or activation takes its targets ("P0 casts Metamorphose → Izzet Boilerworks"), and a run of one
// seat's mana abilities is one row ("P0 taps Island, Island for mana").
const MOVE_RE = /^(.+) (Hand|Library|Battlefield|Graveyard|Stack|Exile) -> (Hand|Library|Battlefield|Graveyard|Stack|Exile)$/;
const reLit = s => String(s).replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
function logRows(lines) {
  const raw = lines.map(l => { const m = /^T(\d+) (\S+) (.*)$/.exec(l); return m ? {step: m[2], text: m[3]} : {step: '', text: String(l)}; });
  const near = (i, re, js) => js.some(j => raw[i + j] && re.test(raw[i + j].text));
  const rows = [];
  raw.forEach((r, i) => {
    const t = r.text, last = rows[rows.length - 1];
    const push = (text, who) => rows.push({turn: false, step: r.step, who: who === undefined ? (/^P([01])\b/.test(text) ? +text[1] : null) : who, text});
    let m;
    if ((m = /^turn (\d+): P([01])\b/.exec(t))) { rows.push({turn: true, step: r.step, who: +m[2], text: t}); return; }
    if ((m = MOVE_RE.exec(t))) {
      const [, card, from, to] = m, c = reLit(card);
      if (from === 'Hand' && to === 'Stack' && near(i, new RegExp(`^P[01] casts ${c}\\b`), [1, 2, -1])) return;
      if (from === 'Hand' && to === 'Battlefield' && near(i, new RegExp(`^P[01] (plays|puts) ${c}\\b`), [1, -1])) return;
      if (from === 'Battlefield' && to === 'Hand' && near(i, new RegExp(`returns ${c} to`), [-1, 1])) return;
      const countered = near(i, new RegExp(`counters ${c}$`), [-1, -2, -3]);
      if (from === 'Stack' && to === 'Graveyard') { if (!countered) push(`${card} resolves`, null); return; }
      if (from === 'Stack' && to === 'Battlefield') { push(`${card} resolves and enters the battlefield`, null); return; }
      push(`${card}: ${from.toLowerCase()} → ${to.toLowerCase()}`, null);
      return;
    }
    if ((m = /^P([01]) activates a mana ability of (.+)$/.exec(t))) {
      if (last && last.mana && last.who === +m[1] && last.step === r.step) { last.mana.push(m[2]); last.text = `P${m[1]} taps ${last.mana.join(', ')} for mana`; return; }
      rows.push({turn: false, step: r.step, who: +m[1], text: `P${m[1]} taps ${m[2]} for mana`, mana: [m[2]]});
      return;
    }
    if ((m = /^target (.+)$/.exec(t)) && last && !last.turn && /^P[01] (casts|activates) /.test(last.text)) {
      last.text += last.targeted ? `, ${m[1]}` : ` → ${m[1]}`; last.targeted = true; return;
    }
    if ((m = /^trigger of (.+) goes on the stack$/.exec(t))) { push(`${m[1]} triggers`, null); return; }
    push(t.replace(/^(P[01] casts .+) \(Hand\)$/, '$1').replace(/ names a card no card of the game is$/, ' names a card not in this game'));
  });
  return rows.map(({turn, step, who, text}) => ({turn, step, who, text}));
}
// a log row's step, "Main1" -> "Main 1", "BeginCombat" -> "Begin combat"
const stepWord = s => String(s).replace(/(\d)/, ' $1').replace(/([a-z])([A-Z])/g, (m, a, b) => `${a} ${b.toLowerCase()}`);
if (typeof module !== 'undefined') module.exports = {foldName, nameRank, filterNames, roundOf, turnLine, logRows, stepWord};
