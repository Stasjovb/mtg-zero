// Name-a-card search (Predict and the like): which options a typed text matches, best first. Plain functions, loaded
// before app.js; tests/test_fish_play.py runs them under node.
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
if (typeof module !== 'undefined') module.exports = {foldName, nameRank, filterNames};
