{
const $ = s => document.querySelector(s), main = $("#main");
const esc = v => String(v).replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`);
// stage: index of the stage that the chart zooms in on, null for the whole run. sel: "<stage index>|<section id>".
const S = { screen: "latest", run: "002-10", lang: "ja", state: "normal", stage: null, sel: null, open: {}, stat: {}, all: false, only1: false, actions: false };
const SCREENS = { latest: "最新のラン", detail: "ラン詳細", challenge: "挑戦ページ" };
const STATES = { normal: "通常（実データ）", gap: "記録の欠け（架空）", early: "1面でリトライ（架空）", pending: "集計待ち（架空）", failed: "集計の失敗（架空）", empty: "ランがない（架空）" };
const LOCALE = { ja: "ja-JP", en: "en-US", zh: "zh-CN" };
let RUNS = [], t = T.ja, R = null;

// ---- reading the data
const nm = x => x.name[S.lang], kindOf = x => x.kind === "boss" ? "b" : x.kind === "midboss" ? "m" : "c";
const lostN = l => l.known + l.unknown_misses;
const lostText = l => l.unknown_misses ? (l.known ? t.atLeast(l.known) : t.unknown) : String(l.known);
const pw = (r, p) => p === null || p === undefined ? t.unknown : (Math.floor(p / r.unit * 100 + 1e-6) / 100).toFixed(2);
const played = s => s.sections.filter(x => x.visits.length);
const lastSection = r => played(r.stages.at(-1)).filter(x => x.kind !== "clear").at(-1);
// Extra has a single stage, which the title already names.
const inStage = (n, text) => n === 7 ? text : `${t.stage(n)} ${text}`, rowName = n => n === 7 ? t.whole : t.stage(n);
const place = r => inStage(r.stages.at(-1).stage, nm(lastSection(r)));
const title = r => `${t.game} ${t.diff[r.difficulty]} ${t.shot(r.shot)}`;
const midway = r => r.first > 1 && r.first < 7, practice = r => midway(r) && r.startLives === 9, continued = r => midway(r) && !practice(r);
const achieved = r => r.end === "clear" && !midway(r);
const ending = r => r.end === "clear" ? (midway(r) ? t.contClear : t.clear) : r.end === "gameover" ? t.ended(place(r)) : r.end === "retry" ? t.retry(place(r)) : t.unknownEnd(place(r));
const when = r => r.date ? new Date(r.date).toLocaleString(LOCALE[S.lang], { dateStyle: "medium", timeStyle: "short" }) : t.sample;
const day = r => r.date ? new Date(r.date).toLocaleDateString(LOCALE[S.lang], { year: "numeric", month: "numeric", day: "numeric" }) : t.sample;
const group = r => RUNS.filter(x => x.own === r.own && x.difficulty === r.difficulty && x.shot === r.shot && !practice(x));
const missesOf = (r, s, x) => r.missEvents.filter(m => m.stage === s.stage && m.section === x.id);
const at = (rows, st, fr) => { let v = null; for (const e of rows) if (e[0] < st || e[0] === st && e[1] <= fr) v = e; return v; };
// Only a timeout and a missed pickup lose a life piece. A piece that never appeared because of a miss is not counted.
const dropped = x => x.shard === "timeout" || x.shard === "uncollected";
const shards = list => ({ known: list.filter(dropped).length, unknown_misses: list.filter(x => x.shard === "unknown").length, any: list.some(x => x.shard) });
const allSections = r => r.stages.flatMap(s => s.sections);

function fake(r) {
  const c = structuredClone(r);
  if (S.state === "gap") {
    const s = c.stages.at(-1), x = played(s).findLast(x => x.kind === "boss" || x.kind === "midboss") ?? played(s).at(-1);
    x.incomplete = true; x.misses = Math.max(1, x.misses); x.lost = { known: 0, unknown_misses: 1 }; x.shard = "unknown"; x.gain = x.p0 = null; if (x.spell) x.cap = null;
    const m = c.missEvents.findLast(m => m.section === x.id); if (m) m.lost_bombs = m.power = null; else { c.missEvents.push({ stage: s.stage, frame: x.visits[0][1], section: x.id, power: null, lives: null, lost_bombs: null }); s.misses++; c.misses++; }
    const sum = l => ({ known: l.reduce((a, y) => a + y.lost.known, 0), unknown_misses: 1 }); s.lost = sum(s.sections); c.lost = sum(allSections(c)); c.damaged = true;
  }
  if (S.state === "early") {
    const s = c.stages[0], keep = played(s).slice(0, 3), end = keep.at(-1).visits[0][0] + 200; keep.at(-1).visits = [[keep.at(-1).visits[0][0], end]];
    s.sections = keep; s.length = end; s.complete = false; c.stages = [s]; c.end = "retry"; c.extends = 0; for (const x of keep) { x.shard = null; x.misses = 0; x.lost = { known: 0, unknown_misses: 0 }; }
    for (const k of ["power", "lives", "bombEvents"]) c[k] = c[k].filter(e => e[0] === s.stage && e[1] <= end);
    c.missEvents = []; c.misses = s.misses = 0; c.bombs = s.bombs = c.bombEvents.length; c.lost = s.lost = { known: 0, unknown_misses: 0 };
    const l = at(c.lives, s.stage, end); s.endLives = l[2]; s.endPieces = l[3];
  }
  return c;
}

// ---- marks: each has its own shape. Red means something that was lost.
const MK = { lost: '<path d="M7 0 14 7 7 14 0 7Z" fill="var(--loss)"/>', miss: '<path d="M2 2 12 12M12 2 2 12" stroke="var(--ink)" stroke-width="2.4"/>', bomb: '<path d="M7 1V13" stroke="var(--bomb)" stroke-width="4"/>', shard: '<path d="M7 1 14 13H0Z" fill="var(--loss)"/>' };
const mk = k => `<svg class="mk" viewBox="0 0 14 14" aria-hidden="true">${MK[k]}</svg>`;
const sw = (c, s) => `<li><span class="sw ${c}"></span>${esc(s)}</li>`;
const legend = zoom => `<ul class="key2"><li>${mk("lost")}${esc(t.lostMiss)}</li><li>${mk("miss")}${esc(t.miss)}</li><li>${mk("bomb")}${esc(t.bomb)}</li><li>${mk("shard")}${esc(t.shardMissed)}</li>${zoom ? sw("c", t.chap) + sw("m", t.mid) + sw("b", t.boss) : ""}</ul>`;

// ---- shared parts
function head(r, link) {
  const from = midway(r) ? `${t.from(t.stage(r.first))} (${practice(r) ? t.practice : t.cont})` : "", sh = shards(allSections(r));
  const big = (l, name, def) => `<div class="lost ${l.known ? "some" : ""}"><b class="num ${/^\d/.test(lostText(l)) ? "" : "txt"}">${esc(lostText(l))}</b><span>${esc(name)}</span><small>${esc(def)}</small></div>`;
  return `<div class="top"><div><div class="ttl"><h1>${esc(title(r))}</h1>${achieved(r) ? "" : `<p class="end">${esc(ending(r))}</p>`}</div><p class="goal"><span>${esc(t.goalLabel)}</span> ${esc(t.goal)}${achieved(r) ? ` <b class="badge">${esc(t.achieved)}</b>` : ""} <a class="meta" href="#" data-go="challenge">${esc(t.openChallenge)}</a></p>${from ? `<p class="meta">${esc(from)}${continued(r) ? ` <a href="#" data-nop>${esc(t.prevRun)}</a>` : ""}</p>` : ""}</div>
  <div class="side"><p class="meta when">${esc(when(r))}</p>${S.actions ? `<div class="acts"><button type="button" data-nop>${esc(t.dl)}</button><button type="button" data-nop>${esc(t.sattori)}</button><p class="meta" role="status" id="nop"></p></div>` : ""}</div></div>
  <div class="key">${big(r.lost, t.lost, t.lostDef)}${big(sh, t.shardMissed, t.shardDef)}
  <dl class="num"><div><dt>${esc(t.bomb)}</dt><dd>${r.bombs}</dd></div><div><dt>${esc(t.miss)}</dt><dd>${r.misses}</dd></div><div><dt>${esc(t.extend)}</dt><dd>${r.extends}</dd></div></dl></div>
  ${r.damaged ? `<p class="warn">${esc(t.incomplete)}</p>` : ""}`;
}
const cell = (n, cls = "") => `<td class="num ${cls} ${/^\d/.test(n) ? "" : "txt"} ${n === 0 || n === "0" ? "zero" : ""}">${esc(n)}</td>`;
const lostCell = l => cell(lostText(l), l.known ? "hit" : "");
function shardCell(list) {
  const n = shards(list); if (!n.any) return '<td class="num zero">-</td>';
  const c = {}; for (const x of list) if (dropped(x)) c[x.shard] = (c[x.shard] ?? 0) + 1;
  return `<td class="num ${n.known ? "hit" : lostN(n) ? "txt" : "zero"}">${esc(lostText(n))}${n.known ? `<span class="why">${Object.entries(c).map(([k, v]) => `${esc(t.reason[k])}${list.length > 1 ? " " + v : ""}`).join("<br>")}</span>` : ""}</td>`;
}
// The kind of a section: a tint for the row, and its name in words
const chip = x => x.kind === "boss" || x.kind === "midboss" ? `<span class="chip ${kindOf(x)}">${esc(x.kind === "boss" ? t.boss : t.mid)}</span>` : "";
const bare = x => x.kind === "midboss" ? nm(x).replace(t.midPre, "") : nm(x);
const capText = x => x.cap === true ? `<span class="cap">${esc(t.cap)}</span>` : x.cap === false ? `<span class="nocap">${esc(t.noCap)}</span>` : esc(t.unknown);
const livesText = (l, p) => l === null ? esc(t.unknown) : `${l < 0 ? "-" : l} <small>(${p ?? "?"}/5)</small>`;

function stageTable(r) {
  return `<table class="main"><thead><tr><th>${esc(t.section)}</th><th>${esc(t.spellCard)}</th><th>${esc(t.lost)}</th><th>${esc(t.miss)}</th><th>${esc(t.bomb)}</th><th>${esc(t.shardMissed)}</th><th>${esc(t.endLives)}</th></tr></thead>${r.stages.map((s, i) => {
    const full = S.open[s.stage] ?? S.stage === i, sp = played(s).filter(x => x.spell);
    return `<tbody class="st"><tr><th scope="rowgroup"><span class="sn">${esc(rowName(s.stage))}</span><button class="link" type="button" data-open="${s.stage}" aria-expanded="${full}">${esc(full ? t.hide : t.showAll)}</button></th><td class="num cp">${sp.length ? `<span class="only-s">${esc(t.cap)} </span>${sp.filter(x => x.cap).length}/${sp.length}` : "-"}</td>${lostCell(s.lost)}${cell(s.misses)}${cell(s.bombs)}${shardCell(s.sections)}<td class="num">${livesText(s.endLives, s.endPieces)}</td></tr>${!full ? "" : s.sections.map(x => { const key = `${i}|${x.id}`;
      return x.visits.length || x.passed === null
        ? `<tr class="k${kindOf(x)}" ${S.sel === key ? 'aria-current="true"' : ""}><th scope="row">${chip(x)}<button class="name" type="button" data-pick="${esc(key)}">${esc(bare(x))}</button></th><td class="cp">${x.spell ? capText(x) : ""}</td>${lostCell(x.lost)}${cell(x.misses)}${cell(x.bombs)}${shardCell([x])}<td></td></tr>`
        : `<tr class="not k${kindOf(x)}"><th scope="row">${chip(x)}${esc(bare(x))}</th><td colspan="6">${esc(t.notPassed)}</td></tr>`; }).join("")}</tbody>`;
  }).join("")}</table>`;
}

// ---- events, in order of play
function events(r) {
  const out = [];
  r.stages.forEach((s, i) => {
    for (const m of r.missEvents.filter(m => m.stage === s.stage)) out.push({ k: m.lost_bombs > 0 ? "lost" : "miss", i, fr: m.frame, id: m.section, m });
    for (const x of s.sections) if (dropped(x) && x.visits.length) out.push({ k: "shard", i, fr: x.visits.at(-1)[1], id: x.id });
  });
  return out.sort((a, b) => a.i - b.i || a.fr - b.fr);
}
const byKey = (r, key) => { if (!key) return null; const [i, id] = key.split("|"), s = r.stages[+i], x = s?.sections.find(x => x.id === id); return x ? { s, x, i: +i } : null; };
function panel(r) {
  const f = byKey(r, S.sel), w = walk(r), n = w.indexOf(S.sel), nav = `<nav><button type="button" data-step="-1" ${n > 0 ? "" : "disabled"}>${esc(t.prev)}</button><button type="button" data-step="1" ${n < w.length - 1 ? "" : "disabled"}>${esc(t.next)}</button></nav>`;
  if (!f) return `<div class="panel" data-key="${S.sel}"><p>${esc(t.stageHint)}</p>${nav}</div>`;
  const { s, x } = f, end = x.visits.length ? at(r.lives, s.stage, x.visits.at(-1)[1]) : null;
  const li = missesOf(r, s, x).map(m => [m.lost_bombs > 0 ? "lost" : "miss", t.missAt(pw(r, m.power), t.lostN(m.lost_bombs))]);
  if (dropped(x)) li.push(["shard", t.shardLost(t.reason[x.shard])]);
  if (x.shard === "got") li.push([null, t.shardGot]); if (x.incomplete) li.push([null, t.incomplete]);
  return `<div class="panel" data-key="${S.sel}" aria-live="polite"><div><strong>${s.stage === 7 ? "" : esc(t.stage(s.stage)) + " "}${chip(x)}${esc(bare(x))}</strong>${x.spell && x.visits.length ? ` ${capText(x)}` : ""}</div>${nav}
  ${!x.visits.length ? `<p>${esc(x.passed === null ? t.unknown : t.notPassed)}</p>` : `<dl class="num"><div><dt>${esc(t.p0)}</dt><dd>${esc(pw(r, x.p0))}</dd></div><div><dt>${esc(t.gain)}</dt><dd>${x.gain === null ? esc(t.unknown) : "+" + pw(r, x.gain)}</dd></div><div><dt>${esc(t.bomb)}</dt><dd>${x.bombs}</dd></div><div><dt>${esc(t.endLives)}</dt><dd>${end ? livesText(end[2], end[3]) : esc(t.unknown)}</dd></div></dl>
  ${li.length ? `<ul>${li.map(([k, v]) => `<li>${k ? mk(k) + " " : ""}${esc(v)}</li>`).join("")}</ul>` : ""}`}</div>`;
}
// Every section that was played, in the order of play
const walk = r => r.stages.flatMap((s, i) => played(s).sort((a, b) => a.visits[0][0] - b.visits[0][0]).map(x => `${i}|${x.id}`));
function step(d) { const k = walk(R)[walk(R).indexOf(S.sel) + d]; if (!k) return; S.sel = k; S.stage = +k.split("|")[0]; draw(); }

// ---- the timeline: of the whole run, or of one stage with its sections
const textW = (s, px = 12) => [...s].reduce((a, c) => a + (c.charCodeAt(0) < 256 ? .58 : 1) * px, 0);
function timeline(el, r) {
  const one = S.stage !== null, st0 = one ? [S.stage] : r.stages.map((_, i) => i), view = el.parentElement.clientWidth, narrow = view < 560;
  const segs = one ? r.stages[S.stage].sections.flatMap(x => x.visits.map(v => ({ x, v }))).sort((a, b) => a.v[0] - b.v[0]) : [];
  const W = Math.max(view, narrow ? segs.length * 26 : 0), L = narrow ? 0 : 104, gap = 4, plot = W - L - (narrow ? 9 : 12);
  const H = { loss: 34, bomb: 24, shard: 24, lives: 86, power: one ? 130 : 96 }, name = { loss: t.miss, bomb: t.bomb, shard: t.shardMissed, lives: t.lives, power: t.power }, lanes = Object.keys(H);
  const len = i => r.stages[i].length, k = (plot - gap * (st0.length - 1)) / st0.reduce((a, i) => a + len(i), 0);
  let x0 = L; const xs = {}; for (const i of st0) { xs[i] = x0; x0 += len(i) * k + gap; }
  const X = (i, f) => xs[i] + Math.min(f, len(i)) * k, top = one ? 46 : 24;
  let y = top, o = "", bg = "", lab = "", hits = ""; const Y = {};
  for (const l of lanes) { if (narrow) y += 20; Y[l] = y; if (narrow) lab += `<span style="top:${y - 17}px">${esc(name[l])}</span>`; else o += `<text x="0" y="${y + H[l] / 2 + 4}">${esc(name[l])}</text>`; y += H[l] + 8; }
  const col = (x, w, fill) => lanes.map(l => `<rect x="${x}" y="${Y[l]}" width="${w}" height="${H[l]}" fill="${fill}"/>`).join("");
  const label = (x, w, yy, list, cls) => { const s = list.find(s => textW(s) + 6 <= w); return s ? `<text class="${cls}" x="${x + w / 2}" y="${yy}" text-anchor="middle">${esc(s)}</text>` : ""; };
  if (!one) for (const i of st0) { const s = r.stages[i], w = len(i) * k; bg += `<rect x="${xs[i]}" y="0" width="${w}" height="20" fill="var(--band2)"/>${label(xs[i], w, 14, [t.stage(s.stage), s.stage === 7 ? "Ex" : String(s.stage)], "hc")}${col(xs[i], w, "var(--band)")}`; hits += `<rect class="hit" data-hit="${i}" tabindex="0" role="button" aria-label="${esc(t.stage(s.stage))}" x="${xs[i]}" y="0" width="${w}" height="${y - 8}"/>`; }
  else {
    const i = S.stage; let g = null;
    const close = () => { if (g) { const a = X(i, g.a), w = X(i, g.b) - a - 1; bg += `<rect x="${a}" y="0" width="${w}" height="20" fill="var(--h${g.k})"/>${label(a, w, 14, [g.k === "b" ? t.boss : g.k === "m" ? t.mid : t.chap], "h" + g.k)}`; } };
    for (const { x, v } of segs) {
      const kk = kindOf(x), a = X(i, v[0] - 1), w = Math.max(1, X(i, v[1]) - a - 1), num = x.id.match(/-(\d+)/g)?.at(-1)?.slice(1) ?? "", n = nm(x).match(/\d+$/)?.[0];
      const on = S.sel === `${i}|${x.id}`, spells = r.stages[i].sections.filter(q => q.spell && q.kind === x.kind);
      bg += `<rect x="${a}" y="22" width="${w}" height="20" fill="var(--h${kk})"/>${label(a, w, 36, [bare(x), x.kind === "intro" || x.kind === "clear" ? "" : x.kind === "chapter" ? num : x.spell ? t.sn + (spells.indexOf(x) + 1) : t.nn + n, x.spell ? t.sn : x.kind === "chapter" ? "" : n].filter(Boolean), "h" + kk)}${col(a, w, `var(--t${kk})`)}`;
      hits += `<rect class="hit" data-key="${i}|${x.id}" x="${a}" y="22" width="${w}" height="${y - 30}"/>`;
      if (on) o = `<rect x="${a}" y="21" width="${w}" height="${y - 27}" fill="#1c1c1e14" stroke="var(--ink)" stroke-width="2"/>` + o;
      if (!g || g.k !== kk) { close(); g = { k: kk, a: v[0] - 1 }; } g.b = v[1];
    }
    close();
  }
  // whole powers matter, because each is one bomb and one shot level
  const maxP = r.max / r.unit, yp = v => Y.power + H.power - 3 - v / maxP * (H.power - 10);
  for (let p = 1; p <= maxP; p++) { bg += `<line x1="${L}" x2="${L + plot}" y1="${yp(p)}" y2="${yp(p)}" stroke="#9a9da6" stroke-width="1" stroke-dasharray="${p === maxP ? "" : "3 3"}"/>`; if (maxP <= 4 || p % 2 === 0) if (narrow) lab += `<span class="in" style="top:${yp(p) - 8}px">${p}.00</span>`; else o += `<text x="${L - 8}" y="${yp(p) + 4}" text-anchor="end">${p}.00</text>`; }
  const mark = (kind, x, yy, n) => `<svg x="${x - n / 2}" y="${yy - n / 2}" width="${n}" height="${n}" viewBox="0 0 14 14">${MK[kind]}</svg>`;
  for (const b of r.bombEvents) { const i = r.stages.findIndex(s => s.stage === b[0]); if (i in xs) o += `<rect x="${X(i, b[1]) - 1.25}" y="${Y.bomb + 4}" width="2.5" height="${H.bomb - 8}" fill="var(--bomb)"/>`; }
  const spots = [], near = []; // misses too close for a number each share one: the sum
  for (const e of events(r)) {
    if (!(e.i in xs)) continue; const x = X(e.i, e.fr); spots.push([x, e]);
    if (e.k === "shard") { o += mark("shard", x, Y.shard + 12, 13); continue; }
    o += mark(e.k, x, Y.loss + 11, 14);
    if (e.m.lost_bombs !== 0) { const c = near.at(-1); if (c && x - c.to <= 12) { c.to = x; c.n.push(e.m.lost_bombs); } else near.push({ from: x, to: x, n: [e.m.lost_bombs] }); }
  }
  for (const c of near) o += `<text class="v" x="${(c.from + c.to) / 2}" y="${Y.loss + 31}" text-anchor="middle">${c.n.includes(null) ? "?" : c.n.reduce((a, b) => a + b)}</text>`;
  const yl = v => Y.lives + H.lives - 3 - Math.max(0, v) / 9 * (H.lives - 14);
  for (const i of st0) {
    const s = r.stages[i], path = (rows, yv) => { const p = rows.filter(e => e[0] === s.stage && e[2] !== null); if (!p.length) return ""; let d = `M${X(i, 0)} ${yv(p[0][2])}`; for (const e of p) d += `H${X(i, e[1]).toFixed(1)}V${yv(e[2]).toFixed(1)}`; return d + `H${X(i, len(i))}`; };
    const a = path(r.lives, yl), b = path(r.power, v => yp(v / r.unit));
    if (a) o += `<path d="${a}V${Y.lives + H.lives}H${X(i, 0)}Z" fill="var(--life)" opacity=".18"/><path d="${a}" fill="none" stroke="var(--life)" stroke-width="2"/>`;
    if (b) o += `<path d="${b}" fill="none" stroke="var(--power)" stroke-width="2"/>`;
    const num = (x, v, anchor) => `<text class="v" x="${x}" y="${v > 6 ? yl(v) + 15 : yl(v) - 5}" text-anchor="${anchor}">${v}</text>`;
    if (!one) { if (s.endLives >= 0 && s.endLives !== null && len(i) * k > 20) o += num(X(i, len(i)) - 4, s.endLives, "end"); }
    else { let last = null, px = -99; for (const e of r.lives.filter(e => e[0] === s.stage)) { if (e[2] === last || e[2] === null || e[2] < 0) continue; const x = X(i, e[1]) + 4; last = e[2]; if (x - px < 12 || x > L + plot - 10) continue; o += num(x, last, "start"); px = x; } }
  }
  $("#lab").innerHTML = lab; // on a phone the names of the rows stay while the chart scrolls
  el.innerHTML = `<svg style="width:${W}px;cursor:pointer" height="${y}" role="img" aria-label="${esc(t.timeline)}">${bg}${hits}<g class="over">${o}</g></svg>`;
  const find = e => {
    const x = e.clientX - el.firstChild.getBoundingClientRect().left; let best = null, bd = narrow ? 14 : 8;
    const i = st0.findLast(i => xs[i] <= x + gap); if (i === undefined || x > xs[i] + len(i) * k + 12) return null;
    for (const [sx, v] of spots) if (v.i === i && v.id && Math.abs(sx - x) < bd) { bd = Math.abs(sx - x); best = v.id; }
    const f = (x - xs[i]) / k, id = best ?? (one ? r.stages[i].sections.find(q => q.visits.some(v => f >= v[0] - 1 && f <= v[1]))?.id : null);
    return { i, key: id ? `${i}|${id}` : null };
  };
  const svg = el.firstChild;
  // Colour what a click would choose, which near a mark is the section of the mark.
  const light = v => { for (const h of svg.querySelectorAll(".hit")) h.classList.toggle("on", !!v && (one ? h.dataset.key === v.key : +h.dataset.hit === v.i)); };
  svg.onclick = e => { const v = find(e); if (!v || one && !v.key) return; if (!one) S.stage = v.i; S.sel = v.key; hideTip(); draw(); };
  svg.onpointermove = e => { if (e.pointerType !== "mouse") return; const v = find(e); light(v); const f = v && byKey(r, v.key); v ? tip(e, f ? inStage(f.s.stage, nm(f.x)) : t.stage(r.stages[v.i].stage)) : hideTip(); };
  svg.onpointerleave = () => { light(null); hideTip(); };
  svg.onkeydown = e => { const i = e.target.dataset?.hit; if (i === undefined || e.key !== "Enter" && e.key !== " ") return; e.preventDefault(); S.stage = +i; S.sel = null; draw(); $("[data-zoom]")?.focus({ preventScroll: true }); };
  const sel = one && byKey(r, S.sel); if (sel && W > view) el.parentElement.scrollLeft = X(S.stage, sel.x.visits[0]?.[0] ?? 0) - view / 3;
}
const tip = (e, s) => { const b = $("#tip"); b.hidden = false; b.textContent = s; b.style.left = Math.min(e.clientX + 14, innerWidth - b.offsetWidth - 8) + "px"; b.style.top = e.clientY + 16 + "px"; }, hideTip = () => { $("#tip").hidden = true; };

// ---- runs next to each other: one row per run, one cell per section
function order(list) { // sections of a category in the order of play
  const o = new Map(); for (const r of list) for (const s of r.stages) for (const x of s.sections) { if (!x.visits.length) continue; const e = o.get(x.id) ?? { x, st: s.stage, at: 0, n: 0, lost: 0, miss: 0, bomb: 0, tries: 0, caps: 0 }; e.at += x.visits[0][0]; e.n++; if (!x.lost.unknown_misses) { e.ln = (e.ln ?? 0) + 1; e.lost += x.lost.known; } e.miss += x.misses; e.bomb += x.bombs; if (x.spell && x.cap !== null) { e.tries++; e.caps += x.cap; } o.set(x.id, e); }
  return [...o.values()].sort((a, b) => a.st - b.st || a.at / a.n - b.at / b.n);
}
// What a cell says. Its shape tells it too, because green and red can look alike: a miss is tall, a skipped section is a thin line.
function state(r, x, e) {
  if (x?.visits.length) return x.misses ? "l" : x.incomplete ? "u" : kindOf(e.x) === "c" ? "c" : "b";
  if (x && x.passed === null) return "u";
  const last = r.stages.at(-1); if (e.st < r.first) return "z"; if (!x) return "";
  return e.st < last.stage || r.end === "clear" || played(last).some(y => y.visits[0][0] > 0 && last.sections.indexOf(y) > last.sections.indexOf(x)) ? "n" : "";
}
function strips(list, me) {
  const ord = order(RUNS.filter(r => r.difficulty === list[0].difficulty && (list[0].difficulty === 4 || r.shot === list[0].shot))).filter(e => !["intro", "clear"].includes(e.x.kind));
  const sts = [...new Set(ord.map(e => e.st))], of = st => ord.filter(e => e.st === st);
  const has = k => list.some(r => { const m = new Map(allSections(r).map(x => [x.id, x])); return ord.some(e => state(r, m.get(e.x.id), e) === k); });
  const bar = f => `<span class="bar">${sts.map(st => `<span class="g" style="flex:${of(st).length}">${f(st)}</span>`).join("")}</span>`;
  return `<ul class="key2"><li><span class="sw win"></span>${esc(t.achievedRuns)}</li>${sw("c", t.chap)}${sw("bs", `${t.mid} / ${t.boss}`)}${sw("l", t.miss)}${has("n") ? sw("n", t.notPassed) : ""}${has("u") ? sw("u", t.unknown) : ""}${sw("", t.notReached)}</ul>
  <div class="strips"><div class="strip sh" aria-hidden="true"><span class="d">${esc(t.date)}</span>${bar(st => st === 7 ? "" : esc(S.lang === "en" && innerWidth <= 600 ? String(st) : t.stage(st)))}<span class="r">${esc(t.lost)}</span></div>${list.map(r => { const m = new Map(allSections(r).map(x => [x.id, x]));
    return `<a class="strip ${achieved(r) ? "win" : ""} ${r.id === me ? "me" : ""}" href="#" data-run="${r.id}"><span class="d">${esc(day(r))}${achieved(r) ? ` <b class="badge">${esc(t.achieved)}</b>` : ""}${r.id === me ? ` <small>${esc(t.you)}</small>` : ""}</span>${bar(st => of(st).map(e => { return `<i class="${state(r, m.get(e.x.id), e)}"></i>`; }).join(""))}<span class="r num"><b${/^\d/.test(lostText(r.lost)) ? "" : ` class="txt"`}>${esc(lostText(r.lost))}</b></span></a>`; }).join("")}</div>`;
}
function statTable(list) {
  const f = (a, n) => { const v = (a / n).toFixed(2); return cell(a ? v : 0); }, ord = order(list), sts = [...new Set(ord.map(e => e.st))];
  const known = s => !s.lost.unknown_misses, avg = (a, n) => n ? f(a, n) : cell(t.unknown);
  const rate = (c, n) => `<td class="num">${n ? `${Math.round(c / n * 100)}% <small>(${c}/${n})</small>` : ""}</td>`, sum = (l, k) => l.reduce((a, e) => a + k(e), 0);
  return `<table class="stats"><thead><tr><th>${esc(t.section)}</th><th>${esc(t.reached)}</th><th>${esc(t.capRate)}</th><th>${esc(t.avgLost)}</th><th>${esc(t.avgMiss)}</th><th>${esc(t.avgBomb)}</th></tr></thead>${sts.map(st => {
    const ss = list.map(r => r.stages.find(s => s.stage === st)).filter(Boolean), es = ord.filter(e => e.st === st), open = S.stat[st] ?? sts.length === 1;
    return `<tbody><tr class="sh"><th scope="rowgroup"><span class="sn">${esc(rowName(st))}</span><button class="link" type="button" data-stat="${st}" aria-expanded="${open}">${esc(open ? t.hide : t.showAll)}</button></th><td class="num">${ss.length}</td>${rate(sum(es, e => e.caps), sum(es, e => e.tries))}${avg(sum(ss.filter(known), s => s.lost.known), ss.filter(known).length)}${f(sum(ss, s => s.misses), ss.length)}${f(sum(ss, s => s.bombs), ss.length)}</tr>${open ? es.map(e => `<tr class="k${kindOf(e.x)}"><th scope="row">${chip(e.x)}${esc(bare(e.x))}</th><td class="num">${e.n}</td>${rate(e.caps, e.tries)}${avg(e.lost, e.ln ?? 0)}${f(e.miss, e.n)}${f(e.bomb, e.n)}</tr>`).join("") : ""}</tbody>`;
  }).join("")}</table>`;
}

// ---- screens
function detail(r) {
  const many = r.stages.length > 1, one = S.stage !== null;
  const nav = many && one ? `<div class="zoomed"><strong>${esc(t.stage(r.stages[S.stage].stage))}</strong><button type="button" data-zoom="all">${esc(t.back)}</button><span class="meta">${esc(t.stageHint)}</span></div>` : `<p class="meta hint">${esc(one ? t.stageHint : t.zoomHint)}</p>`;
  return `<section id="flow"><h2>${esc(t.timeline)}</h2>${nav}${legend(S.stage !== null)}<div class="frame"><div class="scroll"><div class="chart" id="tl"></div></div><div id="lab" aria-hidden="true"></div></div>${S.stage === null ? "" : panel(r)}</section><section>${stageTable(r)}</section>`;
}
function draw() {
  t = T[S.lang]; document.documentElement.lang = S.lang === "zh" ? "zh-Hans" : S.lang; document.body.lang = document.documentElement.lang;
  const real = RUNS.find(r => r.id === S.run) ?? RUNS[0], ch = S.screen === "challenge"; R = ch ? real : fake(real);
  if (!ch) { if (R.stages.length === 1) S.stage = 0; else if (S.stage >= R.stages.length) S.stage = null; if (S.stage !== null && byKey(R, S.sel)?.i !== S.stage) S.sel = walk(R).find(k => k.startsWith(S.stage + "|")) ?? null; }
  $("#screen").querySelectorAll("button").forEach(b => b.setAttribute("aria-pressed", b.value === S.screen));
  $("#run").value = S.run; $("#lang").value = S.lang; $("#state").value = S.state; $("#stateBox").hidden = ch; $("#actions").checked = S.actions; $("#actBox").hidden = ch;
  const note = !ch && S.state !== "normal" ? `<p class="fake">${esc(t.fake)}</p>` : "", msg = (a, b, x = "") => `<div class="msg"><h2>${esc(a)}</h2><p>${esc(b)}</p>${x}</div>`;
  let h;
  if (ch) {
    const g = group(real).reverse(), full = g.filter(r => !continued(r)), shown = S.all ? full : full.slice(0, 20), st = (S.only1 ? full : g).slice(0, S.all ? undefined : 20);
    h = `<h1>${esc(title(real))}</h1><p class="goal"><span>${esc(t.goalLabel)}</span> ${esc(t.goal)}</p><div class="tools"><div class="seg" role="group"><button type="button" data-all="0" aria-pressed="${!S.all}">${esc(t.last20)}</button><button type="button" data-all="1" aria-pressed="${S.all}">${esc(t.allRuns)}</button></div><span>${esc(t.runs(shown.length))}</span></div>
    <section style="margin-top:20px"><h2>${esc(t.trend)}</h2><p class="meta" style="margin-bottom:12px">${esc(t.trendNote)}</p>${shown.length ? strips(shown, null) : ""}</section>
    <section><h2>${esc(t.sectionStats)}</h2><p class="meta">${esc(t.statsNote)}</p><div class="tools"><label><input type="checkbox" id="only1" ${S.only1 ? "checked" : ""}>${esc(t.fromStart)}</label></div>${st.length ? statTable(st) : ""}</section>`;
  } else if (S.state === "empty") h = note + msg(t.empty, t.emptyHelp, `<p style="margin-top:10px"><a href="#" data-nop>${esc(t.howto)}</a></p>`);
  else if (S.state === "pending" || S.state === "failed") h = `${note}<h1>${esc(t.latest)}</h1><p class="meta">${esc(when(real))}</p>` + msg(t[S.state], t[S.state + "Help"]);
  else {
    h = `${note}${head(R)}${detail(R)}`;
    if (S.screen === "latest") { const g = group(R).filter(r => !continued(r) || r.id === R.id), i = g.findIndex(r => r.id === R.id), near = g.slice(Math.max(0, i - 4), i + 1).reverse().map(r => r.id === R.id ? R : r);
      h = `<div class="news"><span>${esc(t.newRun)}</span><button type="button" data-next>${esc(t.show)}</button></div>${h}${near.length && i >= 0 ? `<section><h2>${esc(t.recent)}</h2>${strips(near, R.id)}</section>` : ""}`; }
  }
  main.innerHTML = h + `<footer>東方Projectの二次創作です。スペルカードの英語・中国語の名前は thprac（MIT License）の表から仮に付けています。見た目を選ぶための試作で、操作しても何も保存されません。</footer>`;
  layout();
  const hash = `#${S.screen}-${S.lang}-${S.state}-${S.run}${!ch && S.stage !== null && R.stages.length > 1 ? `-at${S.stage + 1}` : ""}`; if (location.hash !== hash) history.replaceState(null, "", hash);
}
function layout() { const a = $("#tl"); if (a) timeline(a, R); }
function fromHash() { const m = location.hash.slice(1).match(/^(latest|detail|challenge)-(ja|en|zh)-([a-z]+)-(.+?)(?:-at(\d))?$/); if (m) { [, S.screen, S.lang, S.state, S.run] = m; S.stage = m[5] ? m[5] - 1 : null; S.sel = null; if (!STATES[S.state]) S.state = "normal"; } }
const reset = () => { S.stage = S.sel = null; S.open = {}; };

document.addEventListener("click", e => {
  const b = e.target.closest("button,a[href='#']"); if (!b) return; const d = b.dataset; if (b.tagName === "A") e.preventDefault(); let back = "";
  if ("nop" in d) { const n = $("#nop"); if (n) n.textContent = t.nop; return; }
  if (b.closest("#screen")) { S.screen = b.value; reset(); }
  else if (d.open) { S.open[d.open] = b.getAttribute("aria-expanded") !== "true"; back = `[data-open="${d.open}"]`; }
  else if (d.stat) { S.stat[d.stat] = b.getAttribute("aria-expanded") !== "true"; back = `[data-stat="${d.stat}"]`; }
  else if (d.zoom) { back = `[data-hit="${S.stage}"]`; S.stage = S.sel = null; }
  else if (d.pick) { S.sel = d.pick; S.stage = +d.pick.split("|")[0]; S.open[R.stages[S.stage].stage] = true; draw(); $("#flow").scrollIntoView({ block: "start" }); return; }
  else if (d.step) { step(+d.step); $(`[data-step="${d.step}"]`)?.focus({ preventScroll: true }); return; }
  else if (d.all) { S.all = d.all === "1"; back = `[data-all="${d.all}"]`; }
  else if (d.run) { S.run = d.run; S.screen = "detail"; reset(); scrollTo(0, 0); } else if (d.go) { S.screen = d.go; reset(); scrollTo(0, 0); }
  else if ("next" in d) { const own = RUNS.filter(r => r.own), i = own.findIndex(r => r.id === S.run); S.run = own[(i + 1) % own.length].id; reset(); } else return;
  draw(); if (back) $(back)?.focus({ preventScroll: true });
});
document.addEventListener("change", e => { const i = e.target.id; if (i === "only1") S.only1 = e.target.checked; else if (i === "actions") S.actions = e.target.checked; else if (["run", "state", "lang"].includes(i)) { S[i] = e.target.value; if (i !== "lang") reset(); } else return; draw(); });
$("#bar").addEventListener("submit", e => e.preventDefault());
addEventListener("hashchange", () => { fromHash(); draw(); });
let lastW = innerWidth; addEventListener("resize", () => { if (innerWidth !== lastW) { lastW = innerWidth; layout(); } });
(async () => {
  $("#screen").insertAdjacentHTML("beforeend", Object.entries(SCREENS).map(([k, v]) => `<button type="button" value="${k}">${v}</button>`).join(""));
  $("#state").innerHTML = Object.entries(STATES).map(([k, v]) => `<option value="${k}">${v}</option>`).join("");
  try { RUNS = await (await fetch("runs.json")).json(); } catch { main.textContent = "データを読み込めませんでした。再読み込みしてください。"; return; }
  const first = {}; for (const r of RUNS) { r.startLives = r.lives[0]?.[2]; for (const s of r.stages) for (const x of s.sections) if (x.visits.length) (first[x.id] ??= []).push(x.visits[0][0]); }
  const mean = x => first[x.id] ? first[x.id].reduce((a, b) => a + b) / first[x.id].length : Infinity;
  for (const r of RUNS) for (const s of r.stages) { // a section that was not played stands where it usually comes, not at the end
    const out = s.sections.filter(x => x.visits.length);
    for (const x of s.sections.filter(x => !x.visits.length).sort((a, b) => mean(a) - mean(b) || 0)) { const i = out.findIndex(y => mean(y) > mean(x)); out.splice(i < 0 ? out.length : i, 0, x); }
    s.sections = out;
  }
  const lab = r => `${r.own ? r.date.slice(0, 10) : "例"} ${T.ja.diff[r.difficulty]} ${T.ja.shot(r.shot)} ${r.end === "clear" ? "クリア" : r.difficulty === 4 ? "途中まで" : `${T.ja.stage(r.stages.at(-1).stage)}まで`}${midway(r) ? `（${T.ja.stage(r.first)}から）` : ""}${r.note ? ` ${r.note}` : ""}`;
  const opts = (name, l) => l.length ? `<optgroup label="${name}">${l.map(r => `<option value="${r.id}">${esc(lab(r))}</option>`).join("")}</optgroup>` : "";
  $("#run").innerHTML = opts("開発者のラン", RUNS.filter(r => r.own).reverse()) + opts("他のプレイヤーの例", RUNS.filter(r => !r.own));
  fromHash(); if (!RUNS.some(r => r.id === S.run)) S.run = RUNS.filter(r => r.own).at(-1).id; draw();
})();
}
