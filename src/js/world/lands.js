// Di che cosa è fatta un'isola: quella inventata, oppure un pezzo di un mondo vero, e
// sopra i blocchi messi da chi gioca.
//
// Si salva solo la ricetta: { grow, world, edits }. `world` è il pezzo di mondo tagliato
// dal backend; `edits` sono i blocchi cambiati, con le coordinate contate dal centro:
// così restano al loro posto anche quando l'isola si allarga o il mondo cambia.

import { shapeOf } from './blocks.js';
import { finish, GROUND, H, hash2, MATERIALS, noise, rawIsland } from './islands.js';

export const HIGH = 48; // fin dove si può costruire
const lands = new Map(); // id dell'isola:versione -> ricetta

/** Riconosce l'aspetto di un'isola: se non cambia, non c'è niente da ridisegnare. */
export const keyOf = (p) => (p.land ? `${p.biome}:${p.seed}:${p.id}:${p.land}` : `${p.biome}:${p.seed}`);

export const isReady = (p) => !p.land || lands.has(`${p.id}:${p.land}`);
export function remember(p, land) {
  for (const k of lands.keys()) if (k.startsWith(`${p.id}:`)) lands.delete(k);
  if (p.land) lands.set(`${p.id}:${p.land}`, land);
}
export const landOf = (p) => (p.land && lands.get(`${p.id}:${p.land}`)) || null;

/** Legge la ricetta dal disco, una volta sola. */
export async function load(p, invoke) {
  if (!isReady(p)) remember(p, (await invoke('land_get', { id: p.id }).catch(() => null)) || {});
  return landOf(p);
}

/** L'isola pronta da disegnare. */
export function islandOf(p) {
  const land = landOf(p);
  return finish(land ? compose(p, land) : rawIsland(p.biome, p.seed));
}

/** Mette insieme terreno e blocchi. Il risultato si può ancora modificare con `put`. */
export function compose(p, land) {
  const raw = land.world ? fromWorld(land.world) : rawIsland(p.biome, p.seed, land.grow || 0);
  for (const [x, y, z, name] of land.edits || []) put(raw, [x + mid(raw), y, z + mid(raw)], name);
  settle(raw);
  return raw;
}

export const mid = (raw) => (raw.n - 1) / 2;

/** Cambia un blocco. "air" toglie quello che c'è, piccoli oggetti compresi. */
export function put(raw, [x, y, z], name) {
  const { n } = raw;
  if (x < 0 || z < 0 || y < 0 || x >= n || z >= n || y >= HIGH) return false;
  if (y >= raw.h) {
    // Si costruisce più in alto di quanto fosse previsto.
    const taller = new Uint16Array(n * n * Math.min(HIGH, y + 6));
    taller.set(raw.grid);
    raw.grid = taller;
    raw.h = Math.min(HIGH, y + 6);
  }
  const { solid = 0, boxes = [] } = name === 'air' ? {} : shapeOf(name);
  raw.grid[x + z * n + y * n * n] = Math.max(0, solid);
  const inCell = (k) => Math.floor((k[0] + k[3]) / 2) === x && Math.floor((k[1] + k[4]) / 2) === y && Math.floor((k[2] + k[5]) / 2) === z;
  raw.boxes = raw.boxes.filter((k) => !inCell(k));
  for (const b of boxes) raw.boxes.push([b[0] + x, b[1] + y, b[2] + z, b[3] + x, b[4] + y, b[5] + z, b[6]]);
  return true;
}

/** Il personaggio sta in piedi sopra a quello che c'è: né dentro un muro né nel vuoto. */
export function settle(raw) {
  const { n, h, grid, spawn } = raw;
  const x = Math.floor(spawn[0]);
  const z = Math.floor(spawn[2]);
  const full = (y) => y >= 0 && y < h && grid[x + z * n + y * n * n] && !MATERIALS[grid[x + z * n + y * n * n]].fluid;
  let y = Math.round(spawn[1]);
  while (y < h && full(y)) y++;
  while (y > 1 && !full(y - 1)) y--;
  // Tutto scavato sotto i piedi: resta alla quota del terreno.
  raw.spawn = [spawn[0], y > 1 ? y : GROUND + 1, spawn[2]];
}

// ---------- Un pezzo di mondo vero ----------

const TREES = /leaves|_log|_stem|vine|mushroom_block|bamboo|cactus/;
/** Blocchi che in natura non ci sono: intorno a loro le stanze restano vuote. */
const MADE = /planks|stairs|slab|fence|door|glass|torch|wool|carpet|_bed|chest|crafting|furnace|bricks|concrete|lantern|ladder|bookshelf|sign|_wall|barrel|polished|chiseled|quartz|rail|stripped/;

function unpack(cut) {
  if (cut.cells) return cut.cells;
  const bytes = Uint8Array.from(atob(cut.grid), (c) => c.charCodeAt(0));
  // Tenuto da parte senza finire nel file salvato.
  Object.defineProperty(cut, 'cells', { value: new Uint16Array(bytes.buffer), enumerable: false });
  return cut.cells;
}

/** Il quadrato tagliato dal mondo diventa un'isola: bordo irregolare, e sotto un cono di roccia. */
export function fromWorld(cut) {
  const { n, level, names } = cut;
  const cells = unpack(cut);
  const h = Math.min(HIGH, Math.max(H, cut.h));
  const grid = new Uint16Array(n * n * h);
  const boxes = [];
  const shapes = names.map((name) => (name === 'air' ? {} : shapeOf(name)));
  const tree = names.map((name) => TREES.test(name));
  const made = names.map((name) => MADE.test(name));
  const c = (n - 1) / 2;
  const R = n / 2 - 0.4;
  const seed = (cut.x * 31 + cut.z) | 0;
  const at = (x, y, z) => cells[x + z * n + y * n * n];
  const roof = new Int16Array(n * n).fill(-1);
  const top = Math.min(cut.h, h);
  // Le celle vicine a qualcosa di costruito: lì un vuoto è una stanza, non una grotta.
  const lived = new Uint8Array(n * n * h);
  for (let y = 0; y < top; y++) for (let z = 0; z < n; z++) for (let x = 0; x < n; x++) {
    if (!made[at(x, y, z)]) continue;
    for (let b = Math.max(0, y - 3); b <= Math.min(h - 1, y + 3); b++) for (let c1 = Math.max(0, z - 3); c1 <= Math.min(n - 1, z + 3); c1++) lived.fill(1, Math.max(0, x - 3) + c1 * n + b * n * n, Math.min(n - 1, x + 3) + 1 + c1 * n + b * n * n);
  }
  for (let z = 0; z < n; z++) {
    for (let x = 0; x < n; x++) {
      const d = Math.hypot(x - c, z - c) + (noise(x * 0.35, z * 0.35, seed) - 0.5) * 3.4;
      if (d > R) continue;
      // Il terreno di questa colonna, sotto a chiome e tronchi.
      let ground = top - 1;
      while (ground > 0 && (!at(x, ground, z) || tree[at(x, ground, z)] || !shapes[at(x, ground, z)].solid)) ground--;
      const edge = 1 - Math.max(0, d) / R;
      const deep = Math.round(level - 1 - Math.pow(Math.max(0, edge), 0.75) * Math.min(level - 3, 6 + n * 0.22) - hash2(x, z, seed) * 1.8);
      const low = Math.max(0, Math.min(deep, ground - 2));
      let last = 0;
      for (let y = low; y < top; y++) {
        const id = at(x, y, z);
        const s = shapes[id];
        const i = x + z * n + y * n * n;
        if (s.solid) {
          grid[i] = s.solid;
          if (!MATERIALS[s.solid].fluid) last = s.solid;
        } else if (!id && y < ground && last && !lived[i]) {
          grid[i] = last; // le grotte farebbero sembrare l'isola bucata
        }
        for (const b of s.boxes || []) boxes.push([b[0] + x, b[1] + y, b[2] + z, b[3] + x, b[4] + y, b[5] + z, b[6]]);
      }
      roof[x + z * n] = ground;
    }
  }
  const spawn = standHere({ n, h, grid, boxes, roof, c, R });
  return { n, h, grid, boxes: dropCrumbs({ n, h, grid, boxes }), spawn };
}

/** Tagliando un mondo restano dei pezzetti sospesi (mezzo ponte, la punta di un tetto): via. */
function dropCrumbs({ n, h, grid, boxes }) {
  const small = new Set(boxes.map((k) => cellOf(k, n)));
  const here = (i) => grid[i] || small.has(i);
  const group = new Int32Array(grid.length);
  const sizes = [0];
  const queue = [];
  for (let s = 0; s < grid.length; s++) {
    if (group[s] || !here(s)) continue;
    const id = sizes.length;
    let count = 0;
    group[s] = id;
    queue.push(s);
    while (queue.length) {
      const i = queue.pop();
      count++;
      const [x, z, y] = [i % n, Math.floor(i / n) % n, Math.floor(i / (n * n))];
      for (const [ok, j] of [[x > 0, i - 1], [x < n - 1, i + 1], [z > 0, i - n], [z < n - 1, i + n], [y > 0, i - n * n], [y < h - 1, i + n * n]]) {
        if (ok && !group[j] && here(j)) {
          group[j] = id;
          queue.push(j);
        }
      }
    }
    sizes.push(count);
  }
  const enough = Math.max(...sizes) * 0.08;
  const keep = (i) => sizes[group[i]] >= enough;
  for (let i = 0; i < grid.length; i++) if (grid[i] && !keep(i)) grid[i] = 0;
  return boxes.filter((k) => keep(cellOf(k, n)));
}
const cellOf = (k, n) => Math.floor((k[0] + k[3]) / 2) + Math.floor((k[2] + k[5]) / 2) * n + Math.floor((k[1] + k[4]) / 2) * n * n;

/** Il posto migliore per il personaggio: davanti, all'aperto, con niente che lo copra. */
function standHere({ n, h, grid, boxes, roof, c, R }) {
  const full = (x, y, z) => x >= 0 && z >= 0 && y >= 0 && x < n && z < n && y < h && !!grid[x + z * n + y * n * n];
  const wanted = c + R * 0.42;
  let best = null;
  for (let z = 1; z < n - 1; z++) {
    for (let x = 1; x < n - 1; x++) {
      const y = roof[x + z * n] + 1;
      if (y < 2 || !full(x, y - 1, z) || MATERIALS[grid[x + z * n + (y - 1) * n * n]].fluid) continue;
      // Il personaggio è più grande del vero: gli servono quattro blocchi di altezza.
      let cost = Math.hypot(x - wanted, z - wanted);
      for (let k = 0; k < 4; k++) if (full(x, y + k, z)) cost += 40;
      for (let k = 1; k < 9; k++) for (let up = 0; up < 3; up++) if (full(x + k, y + up + Math.floor(k * 0.7), z + k)) cost += 5;
      if (boxes.some((b) => b[0] < x + 1.1 && b[3] > x - 0.1 && b[2] < z + 1.1 && b[5] > z - 0.1 && b[4] - b[1] > 0.5 && b[4] > y && b[1] < y + 3)) cost += 12;
      if (!best || cost < best.cost) best = { cost, at: [x + 0.5, y, z + 0.5] };
    }
  }
  return best?.at || [c + 0.5, GROUND + 1, c + 0.5];
}
