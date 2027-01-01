// Motore voxel di NovaCraft: disegna l'isola e il personaggio.
// Scritto apposta per restare leggerissimo: ombre, luci e "texture" vengono
// calcolate una volta sola quando l'isola nasce, poi ogni fotogramma è quasi gratis.

import { MATERIALS, rng } from './islands.js';
import { buildPlayer, PLAYER_SCALE } from './player.js';

const T = 8; // quadretti per lato di ogni faccia
const ATLAS_W = 1024;
const CELLS_ROW = ATLAS_W / T;
const STRIDE = 11; // numeri per vertice

// Le 6 facce di un blocco: normale, e assi su cui corrono u e v.
const FACES = [
  { n: [1, 0, 0], paint: 0, amb: 0.8, o: [1, 0, 1], u: [0, 0, -1], v: [0, 1, 0] },
  { n: [-1, 0, 0], paint: 0, amb: 0.72, o: [0, 0, 0], u: [0, 0, 1], v: [0, 1, 0] },
  { n: [0, 1, 0], paint: 1, amb: 1, o: [0, 1, 1], u: [1, 0, 0], v: [0, 0, -1] },
  { n: [0, -1, 0], paint: 2, amb: 0.45, o: [0, 0, 0], u: [1, 0, 0], v: [0, 0, 1] },
  { n: [0, 0, 1], paint: 3, amb: 0.68, o: [0, 0, 1], u: [1, 0, 0], v: [0, 1, 0] },
  { n: [0, 0, -1], paint: 3, amb: 0.62, o: [1, 0, 0], u: [-1, 0, 0], v: [0, 1, 0] },
];

/** Colore della luce emessa, per materiale. */
const GLOW = {
  portal: [0.62, 0.25, 1],
  crystal: [1, 0.42, 0.85],
  chorusflower: [0.8, 0.55, 0.95],
  glowshroom: [0.35, 1, 0.82],
  lava: [1, 0.42, 0.12],
};
const WARM = [1, 0.66, 0.3];

/** Luce del sole (o della luna) nei vari momenti della giornata. */
export const LIGHTING = {
  dawn: { dir: [0.78, 0.5, 0.36], sun: [1.25, 0.86, 0.62], sky: [0.5, 0.5, 0.66], glow: 0.55 },
  day: { dir: [0.34, 0.82, 0.5], sun: [1.12, 1.04, 0.9], sky: [0.5, 0.58, 0.7], glow: 0.12 },
  sunset: { dir: [-0.22, 0.42, 0.86], sun: [1.35, 0.62, 0.36], sky: [0.42, 0.34, 0.52], glow: 0.85 },
  night: { dir: [0.5, 0.78, 0.22], sun: [0.2, 0.28, 0.52], sky: [0.13, 0.17, 0.34], glow: 1.35 },
  nether: { dir: [0.45, 0.8, 0.4], sun: [0.62, 0.3, 0.24], sky: [0.4, 0.2, 0.2], glow: 1.25 },
  end: { dir: [0.4, 0.82, 0.45], sun: [0.62, 0.52, 0.8], sky: [0.32, 0.25, 0.44], glow: 1.1 },
};

// ---------- Matematica minima ----------

const norm = (v) => {
  const l = Math.hypot(...v) || 1;
  return [v[0] / l, v[1] / l, v[2] / l];
};
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const lerp = (a, b, t) => a + (b - a) * t;
const wrap = (a) => Math.atan2(Math.sin(a), Math.cos(a));

function viewProjection(eye, target, fov, aspect, shiftX, shiftY) {
  const f = 1 / Math.tan(fov / 2);
  const near = 3;
  const far = 520;
  const z = norm([eye[0] - target[0], eye[1] - target[1], eye[2] - target[2]]);
  const x = norm(cross([0, 1, 0], z));
  const y = cross(z, x);
  const view = [x[0], y[0], z[0], 0, x[1], y[1], z[1], 0, x[2], y[2], z[2], 0, -dot(x, eye), -dot(y, eye), -dot(z, eye), 1];
  const a = (far + near) / (near - far);
  const b = (2 * far * near) / (near - far);
  const p = [f / aspect, 0, 0, 0, 0, f, 0, 0, -shiftX, -shiftY, a, -1, 0, 0, b, 0];
  const out = new Float32Array(16);
  for (let c = 0; c < 4; c++) {
    for (let r = 0; r < 4; r++) {
      let s = 0;
      for (let k = 0; k < 4; k++) s += p[r + k * 4] * view[k + c * 4];
      out[r + c * 4] = s;
    }
  }
  /** La direzione in cui guarda un punto dello schermo (da -1 a 1). */
  out.ray = (px, py) => {
    const a = ((px - shiftX) * aspect) / f;
    const b = (py - shiftY) / f;
    return norm([0, 1, 2].map((i) => x[i] * a + y[i] * b - z[i]));
  };
  out.eye = eye;
  return out;
}

// ---------- Costruzione della mesh e delle luci ----------

/** Su un'isola grande il personaggio sembrerebbe una formica: cresce un po' anche lui. */
const sizeOn = (n) => 1 + Math.max(0, n - 17) * 0.018;

/** L'acqua e il vetro: ci si vede attraverso, e la luce passa. */
const seeThrough = (m) => MATERIALS[m].fluid || MATERIALS[m].clear;
/** Sopra questa misura, dentro la roccia non si disegna niente: sarebbe troppo. */
const LARGE = 23;

/** Le facce già dipinte, in qualche variante: rifarle ogni volta costava più della luce. */
const VARIANTS = 12;
const painted = new Map();
function tileOf(m, face, variant) {
  const key = m * 64 + face * 16 + variant;
  let tile = painted.get(key);
  if (!tile) {
    const rnd = rng(m * 7919 + face * 31 + variant * 104729 + 1);
    const { paint } = MATERIALS[m];
    tile = new Float32Array(T * T * 4);
    for (let j = 0; j < T; j++) {
      for (let i = 0; i < T; i++) {
        const c = paint(face, i, j, rnd);
        tile.set([c[0], c[1], c[2], Math.min(255, (c[3] || 0) * 255)], (i + j * T) * 4);
      }
    }
    painted.set(key, tile);
  }
  return tile;
}

/**
 * Prepara un'isola per la scheda video: facce, colori, luci. Con `quick` le luci sono
 * calcolate a grandi linee: serve mentre si costruisce, per rispondere subito al clic.
 */
function bake(island, quick = false) {
  const { n: N, h: H, grid, boxes, lights, spawn, spots, beacon } = island;
  const size = PLAYER_SCALE * sizeOn(N);
  const at = (x, y, z) => (x >= 0 && y >= 0 && z >= 0 && x < N && z < N && y < H ? grid[x + z * N + y * N * N] : 0);
  // Quali celle fermano luce e sguardi: chiesto milioni di volte, quindi pronto in un elenco.
  const full = Uint8Array.from(grid, (m) => (m && !seeThrough(m) ? 1 : 0));
  const solid = (x, y, z) => (x >= 0 && y >= 0 && z >= 0 && x < N && z < N && y < H ? full[x + z * N + y * N * N] : 0);
  const span = N * 0.92;
  const rnd = rng(island.seed ^ 0x5bd1e995);

  // Ordine di costruzione: l'isola cresce a partire dai piedi del giocatore.
  const order = new Float32Array(grid.length);
  for (let y = 0; y < H; y++) {
    for (let z = 0; z < N; z++) {
      for (let x = 0; x < N; x++) {
        const i = x + z * N + y * N * N;
        if (!grid[i]) continue;
        const flat = Math.hypot(x + 0.5 - spawn[0], z + 0.5 - spawn[2]) / span;
        order[i] = Math.min(0.999, flat * 0.66 + (y / H) * 0.3 + rnd() * 0.06);
      }
    }
  }

  // Dal punteggio alla classifica: così a metà download c'è davvero mezza isola.
  // Mentre si costruisce non c'è nessun download da seguire: niente classifica.
  const ranked = quick ? [] : Array.from(order.keys()).filter((i) => grid[i]).sort((a, b) => order[a] - order[b]);
  const scores = ranked.map((i) => order[i]);
  ranked.forEach((i, r) => (order[i] = (r / ranked.length) * 0.999));
  /** Posizione in classifica di un oggetto che non è un blocco intero. */
  const rankOf = (score) => {
    let lo = 0;
    let hi = scores.length;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (scores[mid] < score) lo = mid + 1;
      else hi = mid;
    }
    return scores.length ? (lo / scores.length) * 0.999 : 0.5;
  };

  const quads = [];
  const panes = [];
  const fluids = [];
  for (let y = 0; y < H; y++) {
    for (let z = 0; z < N; z++) {
      for (let x = 0; x < N; x++) {
        const i = x + z * N + y * N * N;
        const m = grid[i];
        if (!m) continue;
        const fluid = MATERIALS[m].fluid;
        const drop = fluid && !at(x, y + 1, z) ? 0.14 : 0;
        // Un blocco con almeno un lato scoperto tiene tutte le facce: mentre
        // vola al suo posto, durante la costruzione, non deve sembrare vuoto.
        const exposed = FACES.some(({ n }) => !solid(x + n[0], y + n[1], z + n[2]));
        for (let k = 0; k < 6; k++) {
          const { n } = FACES[k];
          const near = at(x + n[0], y + n[1], z + n[2]);
          if (fluid) {
            if (near && !MATERIALS[near].clear) continue;
            fluids.push({ k, x, y, z, sx: 1, sy: 1 - drop, sz: 1, m, order: order[i], open: true });
          } else if (MATERIALS[m].clear) {
            // Fra un vetro e l'altro, o contro un muro, non c'è niente da disegnare.
            if (near === m || solid(x + n[0], y + n[1], z + n[2])) continue;
            panes.push({ k, x, y, z, sx: 1, sy: 1, sz: 1, m, order: order[i], open: true, small: true });
          } else {
            const covered = near && !seeThrough(near);
            if (covered && N > LARGE) continue;
            if (covered && !exposed && order[x + n[0] + (z + n[2]) * N + (y + n[1]) * N * N] <= order[i]) continue;
            quads.push({ k, x, y, z, sx: 1, sy: 1, sz: 1, m, order: order[i], open: !covered });
          }
        }
      }
    }
  }
  for (const [x0, y0, z0, x1, y1, z1, m] of boxes) {
    const flat = Math.hypot((x0 + x1) / 2 - spawn[0], (z0 + z1) / 2 - spawn[2]) / span;
    const o = rankOf(flat * 0.66 + (y0 / H) * 0.3 + 0.05);
    const into = MATERIALS[m].clear ? panes : quads;
    for (let k = 0; k < 6; k++) into.push({ k, x: x0, y: y0, z: z0, sx: x1 - x0, sy: y1 - y0, sz: z1 - z0, m, order: o, open: true, small: true });
  }

  const all = quads.concat(panes, fluids);
  const rows = Math.ceil(all.length / CELLS_ROW);
  const height = Math.max(T, rows * T);
  const albedo = new Uint8Array(ATLAS_W * height * 4);
  const light = new Uint8Array(ATLAS_W * height * 4);
  const verts = new Float32Array(all.length * 4 * STRIDE);
  const index = new Uint32Array(all.length * 6);

  // Raggio attraverso la griglia: vero se incontra un blocco pieno.
  const blocked = (px, py, pz, dx, dy, dz, max) => {
    let x = Math.floor(px);
    let y = Math.floor(py);
    let z = Math.floor(pz);
    const sx = dx > 0 ? 1 : -1;
    const sy = dy > 0 ? 1 : -1;
    const sz = dz > 0 ? 1 : -1;
    const ix = dx ? Math.abs(1 / dx) : 1e9;
    const iy = dy ? Math.abs(1 / dy) : 1e9;
    const iz = dz ? Math.abs(1 / dz) : 1e9;
    let tx = dx ? (dx > 0 ? x + 1 - px : px - x) * ix : 1e9;
    let ty = dy ? (dy > 0 ? y + 1 - py : py - y) * iy : 1e9;
    let tz = dz ? (dz > 0 ? z + 1 - pz : pz - z) * iz : 1e9;
    for (let i = 0; i < 150; i++) {
      let t;
      if (tx < ty && tx < tz) {
        t = tx;
        x += sx;
        tx += ix;
      } else if (ty < tz) {
        t = ty;
        y += sy;
        ty += iy;
      } else {
        t = tz;
        z += sz;
        tz += iz;
      }
      if (t > max || y >= H || y < 0 || x < -1 || z < -1 || x > N || z > N) return false;
      if (solid(x, y, z)) return true;
    }
    return false;
  };

  // Le luci vicine a ogni zona di 4 blocchi: un mondo vero può avere decine di torce.
  const near4 = new Map();
  const lightsAt = (x, y, z) => {
    const key = (x >> 2) + (y >> 2) * 64 + (z >> 2) * 4096;
    if (!near4.has(key)) {
      const [cx, cy, cz] = [((x >> 2) + 0.5) * 4, ((y >> 2) + 0.5) * 4, ((z >> 2) + 0.5) * 4];
      near4.set(key, lights.filter((l) => Math.hypot(l[0] - cx, l[1] - cy, l[2] - cz) < l[3] + 3.7));
    }
    return near4.get(key);
  };

  // I punti esposti: servono per ricalcolare il sole quando cambia l'ora.
  const step = quick ? 4 : 1; // ogni quanti quadretti si calcola la luce
  let texels = new Float32Array(1 << 16);
  let count = 0;
  const lit = [0, 0, 0];
  all.forEach((q, qi) => {
    const F = FACES[q.k];
    const size = [q.sx, q.sy, q.sz];
    const base = [q.x, q.y, q.z];
    const o = [0, 1, 2].map((a) => base[a] + F.o[a] * size[a]);
    const eu = [0, 1, 2].map((a) => F.u[a] * size[a]);
    const ev = [0, 1, 2].map((a) => F.v[a] * size[a]);
    const lu = Math.abs(dot(eu, [1, 1, 1]));
    const lv = Math.abs(dot(ev, [1, 1, 1]));
    const cx = (qi % CELLS_ROW) * T;
    const cy = Math.floor(qi / CELLS_ROW) * T;
    const mat = MATERIALS[q.m];
    const centre = base.map((b, a) => b + size[a] / 2);
    const around = lightsAt(Math.floor(centre[0]), Math.floor(centre[1]), Math.floor(centre[2]));

    // Vertici
    for (let c = 0; c < 4; c++) {
      const u = c === 1 || c === 2 ? 1 : 0;
      const v = c >= 2 ? 1 : 0;
      const p = (qi * 4 + c) * STRIDE;
      for (let a = 0; a < 3; a++) {
        verts[p + a] = o[a] + eu[a] * u + ev[a] * v;
        verts[p + 3 + a] = centre[a];
      }
      verts[p + 6] = cx;
      verts[p + 7] = cy;
      verts[p + 8] = u * T;
      verts[p + 9] = v * T;
      // Un solo numero per due valori: parte intera = luce ambiente x10, decimali = ordine di costruzione.
      verts[p + 10] = Math.round(F.amb * 10) + q.order;
    }
    const b = qi * 4;
    index.set([b, b + 1, b + 2, b, b + 2, b + 3], qi * 6);

    // Occlusione ambientale classica sui 4 angoli della faccia
    const ao = [1, 1, 1, 1];
    if (q.open && !q.small && !mat.fluid) {
      const nx = q.x + F.n[0];
      const ny = q.y + F.n[1];
      const nz = q.z + F.n[2];
      const corner = (su, sv) => {
        const s1 = solid(nx + F.u[0] * su, ny + F.u[1] * su, nz + F.u[2] * su);
        const s2 = solid(nx + F.v[0] * sv, ny + F.v[1] * sv, nz + F.v[2] * sv);
        const s3 = solid(nx + F.u[0] * su + F.v[0] * sv, ny + F.u[1] * su + F.v[1] * sv, nz + F.u[2] * su + F.v[2] * sv);
        return 1 - (s1 && s2 ? 3 : s1 + s2 + s3) * 0.17;
      };
      ao[0] = corner(-1, -1);
      ao[1] = corner(1, -1);
      ao[2] = corner(1, 1);
      ao[3] = corner(-1, 1);
    }

    // Sempre la stessa variante nello stesso posto: costruendo, i vicini non devono cambiare faccia.
    const variant = Math.abs((Math.floor(q.x) * 73856093) ^ (Math.floor(q.y) * 19349663) ^ (Math.floor(q.z) * 83492791) ^ (q.k * 7)) % VARIANTS;
    const tile = tileOf(q.m, F.paint, variant);
    const [ku, kv] = q.small ? [Math.min(1, lu), Math.min(1, lv)] : [1, 1];
    for (let j = 0; j < T; j++) {
      const fv = (j + 0.5) / T;
      const row = Math.floor(j * kv) * T;
      for (let i = 0; i < T; i++) {
        const fu = (i + 0.5) / T;
        const s = (Math.floor(i * ku) + row) * 4;
        const occ = q.open ? lerp(lerp(ao[0], ao[1], fu), lerp(ao[3], ao[2], fu), fv) : 0.62;
        const t = (cx + i + (cy + j) * ATLAS_W) * 4;
        albedo[t] = Math.min(255, tile[s] * occ);
        albedo[t + 1] = Math.min(255, tile[s + 1] * occ);
        albedo[t + 2] = Math.min(255, tile[s + 2] * occ);
        albedo[t + 3] = tile[s + 3];
      }
    }
    if (!q.open) return;
    for (let j = 0; j < T; j += step) {
      for (let i = 0; i < T; i += step) {
        const fu = (i + step / 2) / T;
        const fv = (j + step / 2) / T;
        const t = (cx + i + (cy + j) * ATLAS_W) * 4;

        const px = o[0] + eu[0] * fu + ev[0] * fv + F.n[0] * 0.03;
        const py = o[1] + eu[1] * fu + ev[1] * fv + F.n[1] * 0.03;
        const pz = o[2] + eu[2] * fu + ev[2] * fv + F.n[2] * 0.03;
        if (count + 5 > texels.length) {
          const more = new Float32Array(texels.length * 2);
          more.set(texels);
          texels = more;
        }
        texels[count] = t / 4;
        texels[count + 1] = px;
        texels[count + 2] = py;
        texels[count + 3] = pz;
        texels[count + 4] = q.k;
        count += 5;

        // Luce di lanterne, finestre, lava…
        let r = 0;
        let g = 0;
        let bl = 0;
        for (const [lx, ly, lz, reach, id] of around) {
          const dx = lx - px;
          const dy = ly - py;
          const dz = lz - pz;
          const d = Math.hypot(dx, dy, dz);
          if (d > reach) continue;
          const facing = d < 0.9 ? 1 : (dx * F.n[0] + dy * F.n[1] + dz * F.n[2]) / d;
          if (facing <= -0.1) continue;
          if (d > 1.3 && blocked(px, py, pz, dx / d, dy / d, dz / d, d - 0.95)) continue;
          const k = Math.pow(1 - d / reach, 1.6) * (0.25 + 0.75 * Math.max(0, facing));
          const c = GLOW[id] || WARM;
          r += c[0] * k;
          g += c[1] * k;
          bl += c[2] * k;
        }
        if (!r && !g && !bl) continue;
        lit[0] = Math.min(255, r * 200);
        lit[1] = Math.min(255, g * 200);
        lit[2] = Math.min(255, bl * 200);
        for (let b = 0; b < step; b++) for (let a = 0; a < step; a++) light.set(lit, t + (a + b * ATLAS_W) * 4);
      }
    }
  });

  /** Calcola dove batte il sole, ombre comprese (anche quella del giocatore). */
  const relight = (dir) => {
    const d = norm(dir);
    const half = 0.27 * size * 1.1;
    const tall = 1.95 * size;
    for (let i = 0; i < count; i += 5) {
      const F = FACES[texels[i + 4]];
      const face = dot(F.n, d);
      let v = 0;
      if (face > 0) {
        const px = texels[i + 1];
        const py = texels[i + 2];
        const pz = texels[i + 3];
        v = face;
        // Ombra del personaggio (una scatola ferma al punto di partenza)
        if (Math.hypot(px - spawn[0], pz - spawn[2]) < 6) {
          let t0 = 0;
          let t1 = 20;
          for (const [p, dd, lo, hi] of [
            [px, d[0], spawn[0] - half, spawn[0] + half],
            [py, d[1], spawn[1], spawn[1] + tall],
            [pz, d[2], spawn[2] - half, spawn[2] + half],
          ]) {
            const a = (lo - p) / dd;
            const b = (hi - p) / dd;
            t0 = Math.max(t0, Math.min(a, b));
            t1 = Math.min(t1, Math.max(a, b));
          }
          if (t1 > t0) v = 0;
        }
        if (v && blocked(px, py, pz, d[0], d[1], d[2], 90)) v = 0;
      }
      const t = texels[i] * 4 + 3;
      for (let b = 0; b < step; b++) for (let a = 0; a < step; a++) light[t + (a + b * ATLAS_W) * 4] = v * 255;
    }
  };

  // Quanta luce artificiale arriva al personaggio
  const lamp = [0, 0, 0];
  for (const [lx, ly, lz, reach, id] of lights) {
    const d = Math.hypot(lx - spawn[0], ly - spawn[1] - 1, lz - spawn[2]);
    const k = Math.pow(Math.max(0, 1 - d / (reach * 1.2)), 1.4);
    const c = GLOW[id] || WARM;
    for (let a = 0; a < 3; a++) lamp[a] += c[a] * k * 0.7;
  }

  // Ingombro verticale, per inquadrare ogni isola per intero (alberi alti compresi)
  let low = H;
  let high = 0;
  for (let i = 0; i < grid.length; i++) {
    if (!grid[i] || MATERIALS[grid[i]].fluid) continue;
    const y = Math.floor(i / (N * N));
    low = Math.min(low, y);
    high = Math.max(high, y + 1);
  }
  for (const b of boxes) high = Math.max(high, b[4]);

  return { n: N, h: H, size, island, low, high, verts, index, albedo, light, height, solidCount: quads.length * 6, paneCount: panes.length * 6, fluidCount: fluids.length * 6, relight, lamp, spawn, spots, beacon };
}

// ---------- Shader ----------

const WORLD_VS = `#version 300 es
layout(location=0) in vec3 aPos; layout(location=1) in vec3 aCentre;
layout(location=2) in vec2 aCell; layout(location=3) in vec2 aLocal; layout(location=4) in float aInfo;
uniform mat4 uVP; uniform float uBuild; uniform float uBob;
out vec2 vLocal; flat out vec2 vCell; out float vAmb;
void main(){
  float order = fract(aInfo); vAmb = floor(aInfo) / 10.0;
  float t = clamp((uBuild * 1.14 - order) / 0.14, 0.0, 1.0);
  t = 1.0 - pow(1.0 - t, 3.0);
  vec3 p = aCentre + (aPos - aCentre) * t;
  p.y += (1.0 - t) * 4.0 + uBob;
  vLocal = aLocal; vCell = aCell;
  gl_Position = t <= 0.0 ? vec4(2.0, 2.0, 2.0, 1.0) : uVP * vec4(p, 1.0);
}`;

const WORLD_FS = `#version 300 es
precision highp float;
uniform sampler2D uAlbedo; uniform sampler2D uLight;
uniform vec3 uSun; uniform vec3 uSky; uniform float uGlow; uniform float uAlpha; uniform float uFlow; uniform float uGlass;
in vec2 vLocal; flat in vec2 vCell; in float vAmb; out vec4 outColor;
void main(){
  vec2 f = vLocal; vec2 w = max(fwidth(f), 1e-4);
  if (uAlpha < 1.0) f.y = mod(f.y + uFlow, 8.0);
  vec2 seam = floor(f + 0.5);
  f = seam + clamp((f - seam) / w, -0.5, 0.5);
  vec2 uv = (vCell + clamp(f, 0.5, 7.5)) / vec2(textureSize(uAlbedo, 0));
  vec4 a = texture(uAlbedo, uv); vec4 l = texture(uLight, uv);
  vec3 base = a.rgb * a.rgb;
  vec3 lit = base * (uSky * vAmb + uSun * l.a + l.rgb * 1.7 * uGlow);
  lit = mix(lit, base * (0.75 + 0.5 * min(uGlow, 1.0)), a.a);
  // Nel vetro il quarto numero dice quanto è pieno, non quanto brilla.
  if (uGlass > 0.0) lit = base * (uSky * vAmb + uSun * l.a * 0.8 + l.rgb * uGlow + 0.12);
  float alpha = uAlpha < 1.0 ? mix(uAlpha, 1.0, a.a) : 1.0;
  outColor = vec4(sqrt(lit) * alpha, alpha);
}`;

const FIGURE_VS = `#version 300 es
layout(location=0) in vec3 aPos; layout(location=1) in vec3 aNormal; layout(location=2) in vec2 aUv; layout(location=3) in vec3 aTint;
uniform mat4 uVP; out vec3 vN; out vec2 vUv; out vec3 vTint;
void main(){ vN = aNormal; vUv = aUv; vTint = aTint; gl_Position = uVP * vec4(aPos, 1.0); }`;

const FIGURE_FS = `#version 300 es
precision highp float;
uniform sampler2D uSkin; uniform vec3 uDir; uniform vec3 uSun; uniform vec3 uSky; uniform vec3 uLamp;
in vec3 vN; in vec2 vUv; in vec3 vTint; out vec4 outColor;
void main(){
  vec4 c = vUv.x < 0.0 ? vec4(vTint, 1.0) : texture(uSkin, vUv);
  if (c.a < 0.35) discard;
  vec3 n = normalize(vN);
  vec3 base = c.rgb * c.rgb;
  float amb = 0.72 + 0.28 * n.y + 0.06 * n.x;
  vec3 lit = base * (uSky * amb + uSun * max(dot(n, uDir), 0.0) + uLamp * (0.7 + 0.3 * n.z));
  outColor = vec4(sqrt(lit), 1.0);
}`;

/** Il fascio di luce di un server acceso: una colonna, più chiara al centro. */
const BEAM_VS = `#version 300 es
layout(location=0) in vec4 aPos;
uniform mat4 uVP; uniform vec3 uAt; uniform float uSize; out float vH;
void main(){ vH = aPos.y; gl_Position = uVP * vec4(uAt + vec3(aPos.x * uSize, aPos.y * 60.0, aPos.z * uSize), 1.0); }`;
const BEAM_FS = `#version 300 es
precision highp float;
uniform vec3 uColor; uniform float uPower; uniform float uTime; in float vH; out vec4 outColor;
void main(){
  float step_ = floor(vH * 90.0 - uTime);
  float a = uPower * (0.86 + 0.14 * mod(step_, 2.0));
  outColor = vec4(uColor * a, a * 0.55);
}`;

function program(gl, vs, fs) {
  const p = gl.createProgram();
  for (const [type, src] of [[gl.VERTEX_SHADER, vs], [gl.FRAGMENT_SHADER, fs]]) {
    const s = gl.createShader(type);
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(s));
    gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
  const u = {};
  for (let i = 0; i < gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS); i++) {
    const { name } = gl.getActiveUniform(p, i);
    u[name] = gl.getUniformLocation(p, name);
  }
  return { p, u };
}

// ---------- Il motore ----------

const FOV = 0.36;

export class Engine {
  constructor(canvas, { antialias = true } = {}) {
    // Isole più alte o più basse, finestre larghe o strette: ci pensa camera().
    this.canvas = canvas;
    this.gl = canvas.getContext('webgl2', { alpha: true, premultipliedAlpha: true, antialias, powerPreference: 'low-power' });
    if (!this.gl) throw new Error('WebGL2 non disponibile');
    this.build = 1;
    this.yaw = Math.PI / 4;
    this.pitchOffset = 0;
    this.blend = 0; // 0 = isola, 1 = personaggio
    // Dove stanno isola e personaggio nel riquadro (frazioni: centro x, centro y, larghezza, altezza)
    this.frame = { island: [0.5, 0.5, 0.96, 0.96], player: [0.5, 0.5, 0.5, 0.6] };
    this.look = [0, 0];
    this.guests = []; // amici in piedi sull'isola: { name, skin, slim, wave, since }
    this.beam = 0; // quanto è acceso il fascio di luce, da 0 a 1
    this.beamColor = [0.4, 1, 0.5];
    this.phase = 'day';
    this.zoom = 1; // da vicino, per costruire
    this.pan = [0, 0, 0];
    this.mark = null; // la cella indicata mentre si costruisce: { cell, colour }
    this.showPlayer = true;
    this.#setup();
    canvas.addEventListener('webglcontextlost', (e) => e.preventDefault());
    canvas.addEventListener('webglcontextrestored', () => {
      this.#setup();
      if (this.baked) this.#upload();
      if (this.skinImage) this.setSkin(this.skinImage);
      for (const g of this.guests) g.tex = null;
      this.onRestore?.();
    });
  }

  #setup() {
    const { gl } = this;
    this.world = program(gl, WORLD_VS, WORLD_FS);
    this.figure = program(gl, FIGURE_VS, FIGURE_FS);
    this.light = program(gl, BEAM_VS, BEAM_FS);
    this.vao = gl.createVertexArray();
    this.vbo = gl.createBuffer();
    this.ibo = gl.createBuffer();
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.vbo);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.ibo);
    let off = 0;
    [3, 3, 2, 2, 1].forEach((n, i) => {
      gl.enableVertexAttribArray(i);
      gl.vertexAttribPointer(i, n, gl.FLOAT, false, STRIDE * 4, off * 4);
      off += n;
    });
    this.figVao = gl.createVertexArray();
    this.figVbo = gl.createBuffer();
    gl.bindVertexArray(this.figVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.figVbo);
    off = 0;
    [3, 3, 2, 3].forEach((n, i) => {
      gl.enableVertexAttribArray(i);
      gl.vertexAttribPointer(i, n, gl.FLOAT, false, 44, off * 4);
      off += n;
    });
    // Le quattro pareti della colonna, larghe 1 e alte 1.
    this.beamVao = gl.createVertexArray();
    gl.bindVertexArray(this.beamVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    const s = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]];
    const walls = s.flatMap(([x, z], i) => {
      const [u, w] = s[(i + 1) % 4];
      return [x, 0, z, 1, u, 0, w, 1, u, 1, w, 1, x, 0, z, 1, u, 1, w, 1, x, 1, z, 1];
    });
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(walls), gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 4, gl.FLOAT, false, 0, 0);
    gl.bindVertexArray(null);
    this.texAlbedo = this.#texture(gl.LINEAR);
    this.texLight = this.#texture(gl.LINEAR);
    this.texSkin = this.#texture(gl.NEAREST);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, 1, 1, 0, gl.RGBA, gl.UNSIGNED_BYTE, new Uint8Array([0, 0, 0, 0]));
    gl.enable(gl.DEPTH_TEST);
    gl.enable(gl.CULL_FACE);
    gl.clearColor(0, 0, 0, 0);
  }

  #texture(filter) {
    const { gl } = this;
    const t = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, t);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return t;
  }

  /** Mostra un'isola (`make` la prepara); `key` la riconosce, per non rifare lo stesso lavoro. */
  setIsland(make, key, quick) {
    if (key && this.key === key) return;
    this.key = key;
    this.baked = bake(make(), quick);
    this.baked.relight(LIGHTING[this.phase].dir);
    this.#upload();
  }

  /** Che cosa c'è sotto un punto dello schermo (frazioni 0..1): la cella e la faccia colpita. */
  pick(px, py) {
    const b = this.baked;
    if (!b) return null;
    const vp = this.camera();
    const d = vp.ray(px * 2 - 1, 1 - py * 2);
    const { n, h } = b;
    // Si entra nella griglia dal bordo, poi un blocco alla volta.
    let t0 = 0;
    let t1 = 1e9;
    [n, h, n].forEach((max, a) => {
      if (Math.abs(d[a]) < 1e-9) return;
      const u = -vp.eye[a] / d[a];
      const v = (max - vp.eye[a]) / d[a];
      t0 = Math.max(t0, Math.min(u, v));
      t1 = Math.min(t1, Math.max(u, v));
    });
    if (t0 >= t1) return null;
    const p = vp.eye.map((e, a) => e + d[a] * (t0 + 1e-4));
    const cell = p.map(Math.floor);
    const step = d.map((v) => (v > 0 ? 1 : -1));
    const inv = d.map((v) => (v ? Math.abs(1 / v) : 1e9));
    const next = d.map((v, a) => (v > 0 ? cell[a] + 1 - p[a] : p[a] - cell[a]) * inv[a]);
    let face = [0, 1, 0];
    const { grid, boxes } = b.island;
    /** Un oggetto piccolo si tocca solo dov'è davvero. */
    const touches = (x, y, z) => boxes.some((k) => {
      if (Math.floor((k[0] + k[3]) / 2) !== x || Math.floor((k[1] + k[4]) / 2) !== y || Math.floor((k[2] + k[5]) / 2) !== z) return false;
      let a0 = 0;
      let a1 = 1e9;
      for (let a = 0; a < 3; a++) {
        const u = (k[a] - 0.08 - vp.eye[a]) / d[a];
        const v = (k[a + 3] + 0.08 - vp.eye[a]) / d[a];
        a0 = Math.max(a0, Math.min(u, v));
        a1 = Math.min(a1, Math.max(u, v));
      }
      return a0 < a1;
    });
    for (let i = 0; i < 400; i++) {
      const [x, y, z] = cell;
      if (x >= 0 && y >= 0 && z >= 0 && x < n && y < h && z < n) {
        if (grid[x + z * n + y * n * n]) return { cell: [x, y, z], face };
        if (touches(x, y, z)) return { cell: [x, y, z], face, small: true };
      }
      const a = next[0] < next[1] && next[0] < next[2] ? 0 : next[1] < next[2] ? 1 : 2;
      if (t0 + next[a] > t1) return null;
      cell[a] += step[a];
      next[a] += inv[a];
      face = [0, 0, 0];
      face[a] = -step[a];
    }
    return null;
  }

  setPhase(phase) {
    if (phase === this.phase) return;
    this.phase = phase;
    if (!this.baked) return;
    this.baked.relight(LIGHTING[phase].dir);
    this.#uploadLight();
  }

  #upload() {
    const { gl, baked: b } = this;
    gl.bindVertexArray(this.vao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.vbo);
    gl.bufferData(gl.ARRAY_BUFFER, b.verts, gl.STATIC_DRAW);
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, this.ibo);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, b.index, gl.STATIC_DRAW);
    gl.bindVertexArray(null);
    gl.bindTexture(gl.TEXTURE_2D, this.texAlbedo);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, ATLAS_W, b.height, 0, gl.RGBA, gl.UNSIGNED_BYTE, b.albedo);
    this.#uploadLight();
  }

  #uploadLight() {
    const { gl, baked: b } = this;
    gl.bindTexture(gl.TEXTURE_2D, this.texLight);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, ATLAS_W, b.height, 0, gl.RGBA, gl.UNSIGNED_BYTE, b.light);
  }

  /** Imposta la skin da un'immagine già caricata (64×64 o vecchia 64×32). */
  setSkin(image, slim) {
    const { gl } = this;
    this.skinImage = image;
    if (slim !== undefined) this.slim = slim;
    gl.bindTexture(gl.TEXTURE_2D, this.texSkin);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, image);
  }

  /** Chi c'è sull'isola oltre al giocatore. `skin` è un canvas 64×64. */
  setGuests(list) {
    const { gl } = this;
    const before = new Map(this.guests.map((g) => [g.name, g]));
    this.guests = list.map((g) => {
      const old = before.get(g.name);
      before.delete(g.name);
      const same = old && old.skin === g.skin;
      if (old?.tex && !same) gl.deleteTexture(old.tex);
      return { ...g, tex: same ? old.tex : null, since: old?.since ?? performance.now() };
    });
    for (const gone of before.values()) if (gone.tex) gl.deleteTexture(gone.tex);
  }

  /** Dove sta in piedi ogni ospite: posti fissi intorno al giocatore. */
  guestSpots() {
    const { spots = [] } = this.baked || {};
    return this.guests.slice(0, spots.length).map((g, i) => ({ ...g, at: spots[i] }));
  }

  resize(width, height, ratio = 1) {
    const w = Math.max(1, Math.round(width * ratio));
    const h = Math.max(1, Math.round(height * ratio));
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
  }

  camera() {
    const k = this.blend;
    const { spawn, low, high, n, size } = this.baked;
    const aspect = this.canvas.width / this.canvas.height;
    const span = 2 * Math.tan(FOV / 2);
    const pitchA = 0.46;
    // Quanta scena serve in altezza e in larghezza, e da quale distanza ci sta.
    const tall = (high - low) * Math.cos(pitchA) + (n - 6) * Math.sin(pitchA);
    const [ax, ay, aw, ah] = this.frame.island;
    const [bx, by, , bh] = this.frame.player;
    const distA = Math.max(tall / ah, ((n + 1.4) / aw) / aspect) / span / this.zoom;
    const distB = (2.15 * size) / bh / span;
    const dist = Math.exp(lerp(Math.log(distA), Math.log(distB), k));
    const a = [n / 2 + this.pan[0], (low + high) / 2 - 0.3 + this.pan[1], n / 2 + this.pan[2]];
    const b = [spawn[0], spawn[1] + 1.02 * size, spawn[2]];
    // Avvicinandosi conta di più il personaggio: così lo zoom punta dritto su di lui.
    const kt = 1 - Math.pow(1 - k, 1.6);
    const target = [0, 1, 2].map((i) => lerp(a[i], b[i], kt));
    const pitch = lerp(pitchA, 0.13, k) + this.pitchOffset;
    const { yaw } = this;
    const eye = [target[0] + Math.sin(yaw) * Math.cos(pitch) * dist, target[1] + Math.sin(pitch) * dist, target[2] + Math.cos(yaw) * Math.cos(pitch) * dist];
    const shift = [(lerp(ax, bx, k) - 0.5) * 2, (0.5 - lerp(ay, by, k)) * 2];
    return viewProjection(eye, target, FOV, aspect, shift[0], shift[1]);
  }

  render(time = 0) {
    const { gl, baked: b, canvas } = this;
    if (!b || gl.isContextLost()) return;
    const L = LIGHTING[this.phase];
    const bob = this.still || this.calm ? 0 : Math.sin(time * 0.0009) * 0.16;
    const vp = this.camera();

    gl.viewport(0, 0, canvas.width, canvas.height);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);

    // Isola
    const w = this.world;
    gl.useProgram(w.p);
    gl.uniformMatrix4fv(w.u.uVP, false, vp);
    gl.uniform1f(w.u.uBuild, this.build);
    gl.uniform1f(w.u.uBob, bob);
    gl.uniform3fv(w.u.uSun, L.sun);
    gl.uniform3fv(w.u.uSky, L.sky);
    gl.uniform1f(w.u.uGlow, L.glow);
    gl.uniform1f(w.u.uFlow, (time * 0.003) % 8);
    gl.uniform1f(w.u.uAlpha, 1);
    gl.uniform1f(w.u.uGlass, 0);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.texAlbedo);
    gl.activeTexture(gl.TEXTURE1);
    gl.bindTexture(gl.TEXTURE_2D, this.texLight);
    gl.uniform1i(w.u.uAlbedo, 0);
    gl.uniform1i(w.u.uLight, 1);
    gl.bindVertexArray(this.vao);
    gl.disable(gl.BLEND);
    gl.drawElements(gl.TRIANGLES, b.solidCount, gl.UNSIGNED_INT, 0);

    // Personaggio
    if (this.showPlayer) {
      this.#figureFrame(vp, L, b);
      this.#drawFigure(this.texSkin, {
        at: [b.spawn[0], b.spawn[1] + bob, b.spawn[2]],
        time: this.still ? 0 : time,
        look: this.look,
        face: Math.PI / 4,
        slim: this.slim,
        hop: this.hop || 0,
        wave: this.wave || 0,
        scale: b.size,
      });
      this.guests.slice(0, b.spots.length).forEach((g, i) => {
        if (!g.tex) {
          g.tex = this.#texture(gl.NEAREST);
          gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, g.skin);
        }
        // Appena arrivato fa un saltello e saluta; poi guarda gli altri.
        const age = this.still ? 1e9 : performance.now() - g.since;
        const [x, y, z] = b.spots[i];
        const toHost = Math.atan2(b.spawn[0] - x, b.spawn[2] - z);
        this.#drawFigure(g.tex, {
          at: [x, y + bob, z],
          time: this.still ? 0 : time + i * 900,
          look: [0, 0],
          face: Math.PI / 4 + Math.max(-0.75, Math.min(0.75, wrap(toHost - Math.PI / 4) * 0.4)),
          slim: g.slim,
          hop: age < 520 ? Math.sin((age / 520) * Math.PI) * 0.9 : this.hop || 0,
          wave: age < 2600 ? 1 : 0,
          scale: b.size,
        });
      });
      gl.enable(gl.CULL_FACE);
    }

    if (this.mark) this.#drawMark(vp);
    if (this.beam > 0.01) this.#drawBeam(vp, time);

    // Acqua, lava e vetri, trasparenti
    if (b.fluidCount || b.paneCount) {
      gl.useProgram(w.p);
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, this.texAlbedo);
      gl.bindVertexArray(this.vao);
      gl.enable(gl.BLEND);
      gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      gl.uniform1f(w.u.uAlpha, 0.8);
      gl.drawElements(gl.TRIANGLES, b.fluidCount, gl.UNSIGNED_INT, (b.solidCount + b.paneCount) * 4);
      gl.uniform1f(w.u.uAlpha, 0.16);
      gl.uniform1f(w.u.uFlow, 0);
      gl.uniform1f(w.u.uGlass, 1);
      gl.depthMask(false);
      gl.drawElements(gl.TRIANGLES, b.paneCount, gl.UNSIGNED_INT, b.solidCount * 4);
      gl.depthMask(true);
      gl.disable(gl.BLEND);
    }
    gl.bindVertexArray(null);
  }

  #figureFrame(vp, L, b) {
    const { gl, figure: f } = this;
    gl.useProgram(f.p);
    gl.uniformMatrix4fv(f.u.uVP, false, vp);
    gl.uniform3fv(f.u.uDir, norm(L.dir));
    gl.uniform3fv(f.u.uSun, L.sun);
    gl.uniform3fv(f.u.uSky, L.sky.map((c) => c * 1.12 + 0.03));
    gl.uniform3fv(f.u.uLamp, b.lamp.map((c) => Math.min(1.1, c) * L.glow));
    gl.uniform1i(f.u.uSkin, 0);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindVertexArray(this.figVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.figVbo);
    gl.disable(gl.CULL_FACE);
  }

  #drawFigure(texture, pose) {
    const { gl } = this;
    const mesh = buildPlayer(pose);
    gl.bindTexture(gl.TEXTURE_2D, texture);
    gl.bufferData(gl.ARRAY_BUFFER, mesh, gl.DYNAMIC_DRAW);
    gl.drawArrays(gl.TRIANGLES, 0, mesh.length / 11);
  }

  /** Il contorno della cella su cui si sta per costruire. */
  #drawMark(vp) {
    const { gl, figure: f } = this;
    const { cell, colour = [1, 1, 1] } = this.mark;
    const t = 0.035;
    const out = [];
    const bar = (lo, hi) => {
      for (const { n, o, u, v } of FACES) {
        const c = [0, 1, 2].map((a) => lo[a] + o[a] * (hi[a] - lo[a]));
        const eu = u.map((k, a) => k * (hi[a] - lo[a]));
        const ev = v.map((k, a) => k * (hi[a] - lo[a]));
        for (const [i, j] of [[0, 0], [1, 0], [1, 1], [0, 0], [1, 1], [0, 1]]) out.push(...c.map((k, a) => k + eu[a] * i + ev[a] * j), ...n, -1, -1, ...colour);
      }
    };
    // I dodici spigoli di un cubo.
    for (let a = 0; a < 3; a++) {
      for (const i of [0, 1]) {
        for (const j of [0, 1]) {
          const lo = [...cell];
          const hi = [...cell];
          const [p, q] = [0, 1, 2].filter((k) => k !== a);
          lo[a] -= t;
          hi[a] += 1 + t;
          lo[p] += i - t;
          hi[p] += i + t;
          lo[q] += j - t;
          hi[q] += j + t;
          bar(lo, hi);
        }
      }
    }
    gl.useProgram(f.p);
    gl.uniformMatrix4fv(f.u.uVP, false, vp);
    gl.uniform3fv(f.u.uSky, [1.1, 1.1, 1.1]);
    gl.uniform3fv(f.u.uSun, [0, 0, 0]);
    gl.uniform3fv(f.u.uLamp, [0, 0, 0]);
    gl.bindVertexArray(this.figVao);
    gl.bindBuffer(gl.ARRAY_BUFFER, this.figVbo);
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(out), gl.DYNAMIC_DRAW);
    gl.drawArrays(gl.TRIANGLES, 0, out.length / 11);
  }

  #drawBeam(vp, time) {
    const { gl, light: l, baked: b } = this;
    gl.useProgram(l.p);
    gl.uniformMatrix4fv(l.u.uVP, false, vp);
    gl.uniform3fv(l.u.uAt, b.beacon);
    gl.uniform1f(l.u.uTime, this.still ? 0 : time * 0.004);
    gl.bindVertexArray(this.beamVao);
    gl.disable(gl.CULL_FACE);
    gl.enable(gl.BLEND);
    gl.depthMask(false);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    const c = this.beamColor;
    for (const [size, power, white] of [[1.5, 0.16, 0], [1.0, 0.26, 0.15], [0.55, 0.62, 0.6]]) {
      gl.uniform1f(l.u.uSize, size);
      gl.uniform1f(l.u.uPower, power * this.beam);
      gl.uniform3fv(l.u.uColor, c.map((v) => v + (1 - v) * white));
      gl.drawArrays(gl.TRIANGLES, 0, 24);
    }
    gl.depthMask(true);
    gl.disable(gl.BLEND);
    gl.enable(gl.CULL_FACE);
  }

  /** Dove cade sullo schermo un punto del mondo (in frazioni 0..1 del canvas). */
  project(point) {
    const m = this.camera();
    const [x, y, z] = point;
    const cx = m[0] * x + m[4] * y + m[8] * z + m[12];
    const cy = m[1] * x + m[5] * y + m[9] * z + m[13];
    const cw = m[3] * x + m[7] * y + m[11] * z + m[15];
    return [(cx / cw) * 0.5 + 0.5, 0.5 - (cy / cw) * 0.5];
  }

  dispose() {
    this.gl.getExtension('WEBGL_lose_context')?.loseContext();
    this.baked = null;
  }
}
