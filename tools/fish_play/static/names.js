// Plain text helpers of the page, loaded before app.js; tests/test_fish_play.py runs them under node. The name-a-card
// search (Predict and the like): which options a typed text matches, best first. Turns by round.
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
if (typeof module !== 'undefined') module.exports = {foldName, nameRank, filterNames, roundOf, turnLine};
