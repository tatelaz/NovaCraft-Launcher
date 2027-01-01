// Generatore di isole: ogni profilo del launcher è un'isola voxel.
// Qui si decide DOVE va ogni blocco; il disegno vero è in engine.js.
// Tutto è procedurale (nessuna immagine), e lo stesso seme dà sempre la stessa isola.

export const N = 17; // lato dell'isola appena nata
export const H = 26; // altezza della griglia
export const GROUND = 11; // quota del terreno
export const MAX_GROW = 14; // di quanti blocchi per lato si può allargare
const MID = (N - 1) / 2;

/** I mondi disponibili. `hue` colora tutta l'interfaccia quando l'isola è attiva. */
export const BIOMES = {
  plains: { name: 'Pianura', hue: 142 },
  cherry: { name: 'Ciliegi', hue: 355 },
  desert: { name: 'Deserto', hue: 72 },
  snow: { name: 'Neve', hue: 235 },
  lagoon: { name: 'Laguna', hue: 200 },
  mushroom: { name: 'Funghi', hue: 18 },
  nether: { name: 'Nether', hue: 38, sky: 'nether' },
  end: { name: 'End', hue: 310, sky: 'end' },
};
export const BIOME_IDS = Object.keys(BIOMES);

// ---------- Numeri casuali ripetibili ----------

export function rng(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function hashString(s) {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619);
  return h >>> 0;
}

export function hash2(x, z, seed) {
  let h = Math.imul(x | 0, 374761393) ^ Math.imul(z | 0, 668265263) ^ Math.imul(seed | 0, 1274126177);
  h = Math.imul(h ^ (h >>> 13), 1103515245);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
}

/** Rumore morbido 0..1. */
export function noise(x, z, seed) {
  const xi = Math.floor(x);
  const zi = Math.floor(z);
  const fx = x - xi;
  const fz = z - zi;
  const s = (t) => t * t * (3 - 2 * t);
  const a = hash2(xi, zi, seed);
  const b = hash2(xi + 1, zi, seed);
  const c = hash2(xi, zi + 1, seed);
  const d = hash2(xi + 1, zi + 1, seed);
  const u = s(fx);
  return (a + (b - a) * u) * (1 - s(fz)) + (c + (d - c) * u) * s(fz);
}

// ---------- Materiali ----------
// Ogni materiale sa colorare un quadretto (u, v da 0 a 7) di una faccia.
// face: 0 = lato x, 1 = sopra, 2 = sotto, 3 = lato z. Il quarto valore è quanto brilla.

const hex = (h) => [(h >> 16) & 255, (h >> 8) & 255, h & 255];
const shade = (c, k) => [c[0] * k, c[1] * k, c[2] * k];

const speckle = (base, amount = 0.1) => {
  const c = hex(base);
  return (f, u, v, r) => shade(c, 1 - amount / 2 + r() * amount);
};
const twoTone = (a, b, chance, amount = 0.08) => {
  const ca = hex(a);
  const cb = hex(b);
  return (f, u, v, r) => shade(r() < chance ? cb : ca, 1 - amount / 2 + r() * amount);
};
/** Terra con sopra uno strato (erba, neve, micelio…) che scende irregolare sui lati. */
const capped = (top, soil, depth = 2) => {
  const t = speckle(top, 0.13);
  const s = twoTone(soil, soil - 0x101008, 0.25, 0.12);
  return (f, u, v, r) => {
    if (f === 1) return t(f, u, v, r);
    if (f === 2) return s(f, u, v, r);
    const drip = depth + (((u * 7 + u * u * 3) % 5) > 2 ? 1 : 0);
    return v >= 8 - drip ? shade(t(f, u, v, r), 0.95) : s(f, u, v, r);
  };
};
const log = (bark, inner) => {
  const b = hex(bark);
  const i = hex(inner);
  return (f, u, v, r) => {
    if (f === 1 || f === 2) {
      const ring = Math.max(Math.abs(u - 3.5), Math.abs(v - 3.5));
      return shade(ring > 3 ? b : i, ring % 2 > 1 ? 0.92 : 1.04);
    }
    return shade(b, (u % 3 === 0 ? 0.84 : 1) * (0.95 + r() * 0.1));
  };
};
const planks = (base) => {
  const c = hex(base);
  return (f, u, v, r) => shade(c, v % 4 === 0 || (u === (v > 3 ? 2 : 6) && v % 4 !== 0) ? 0.78 : 0.96 + r() * 0.08);
};
const bricks = (base, gap = 0.72) => {
  const c = hex(base);
  return (f, u, v, r) => shade(c, v % 4 === 0 || u === (v > 3 ? 1 : 5) ? gap : 0.93 + r() * 0.12);
};
const glowing = (a, b, chance, power) => {
  const ca = hex(a);
  const cb = hex(b);
  return (f, u, v, r) => {
    const hot = r() < chance;
    return [...(hot ? cb : ca), hot ? power : power * 0.72];
  };
};

const MATS = [
  null, // 0 = aria
  { id: 'grass', paint: capped(0x6cc04a, 0x9a6b43) },
  { id: 'dirt', paint: twoTone(0x9a6b43, 0x835936, 0.25) },
  { id: 'stone', paint: twoTone(0x8d929c, 0x7b808b, 0.3) },
  { id: 'deep', paint: twoTone(0x6a6e7b, 0x5b5f6c, 0.3) },
  { id: 'sand', paint: speckle(0xf0d79a, 0.09) },
  { id: 'sandstone', paint: (f, u, v, r) => shade(hex(0xe0bf7d), v % 3 === 0 ? 0.9 : 0.98 + r() * 0.05) },
  { id: 'redsand', paint: speckle(0xdc8a4c, 0.1) },
  { id: 'snow', paint: capped(0xf7fbff, 0x9a6b43, 3) },
  { id: 'snowblock', paint: speckle(0xf4f9ff, 0.05) },
  { id: 'ice', paint: twoTone(0xa9d9f7, 0xc9ebff, 0.25, 0.05) },
  { id: 'cherrygrass', paint: capped(0x9ccc66, 0x96684a) },
  { id: 'mycelium', paint: capped(0x9b7fa6, 0x8a6048) },
  { id: 'oaklog', paint: log(0x6f5233, 0xc29d62) },
  { id: 'cherrylog', paint: log(0x4b2f3a, 0xe2a7a5) },
  { id: 'sprucelog', paint: log(0x4a3524, 0x9a7447) },
  { id: 'palmlog', paint: log(0xa8814f, 0xd8b477) },
  { id: 'leaves', paint: twoTone(0x4b9c3a, 0x6cbb4c, 0.38, 0.14) },
  { id: 'cherryleaves', paint: twoTone(0xf7a8c9, 0xffcfe1, 0.36, 0.08) },
  { id: 'spruceleaves', paint: twoTone(0x2f6b51, 0x3f8163, 0.35, 0.12) },
  { id: 'palmleaves', paint: twoTone(0x4fae4a, 0x79cf56, 0.35, 0.12) },
  { id: 'planks', paint: planks(0xc79a5f) },
  { id: 'darkplanks', paint: planks(0x7d5233) },
  { id: 'cobble', paint: twoTone(0x9da2aa, 0x777c86, 0.42, 0.1) },
  { id: 'roof', paint: bricks(0xb5503f, 0.76) },
  { id: 'window', light: 5.5, paint: (f, u, v) => (f === 1 || f === 2 ? hex(0xc79a5f) : u === 0 || u === 7 || v === 0 || v === 7 || u === 3 ? [...hex(0x8a5f38), 0] : [...hex(0xffdc8a), 0.95]) },
  { id: 'lantern', light: 6.5, paint: (f, u, v) => (v === 0 || v === 7 ? hex(0x4a4350) : [...hex(u > 1 && u < 6 ? 0xffe9a8 : 0xffb84d), 1]) },
  { id: 'cactus', paint: (f, u, v, r) => (f === 0 || f === 3 ? shade(hex(0x4f9e4b), u % 3 === 1 ? 1.16 : 0.92 + r() * 0.08) : shade(hex(0x77bd5c), 0.95 + r() * 0.1)) },
  { id: 'terracotta', paint: bricks(0xc9693f, 0.82) },
  { id: 'redcap', paint: speckle(0xd5453c, 0.12) },
  { id: 'redspot', paint: (f, u, v, r) => shade(hex(u > 1 && u < 6 && v > 1 && v < 6 ? 0xfff1ea : 0xd5453c), 0.95 + r() * 0.08) },
  { id: 'browncap', paint: twoTone(0xa57a58, 0x8f6747, 0.3) },
  { id: 'stem', paint: speckle(0xeee4d3, 0.08) },
  { id: 'glowshroom', light: 4.5, paint: glowing(0x7de0c8, 0xc9fff0, 0.3, 0.9) },
  { id: 'netherrack', paint: twoTone(0x8d3b3a, 0x6f2a2d, 0.35, 0.14) },
  { id: 'nylium', paint: capped(0xb52f38, 0x7c3233) },
  { id: 'blackstone', paint: twoTone(0x3b3540, 0x2c2730, 0.35, 0.14) },
  { id: 'crimsonstem', paint: log(0x6b2340, 0xa24a62) },
  { id: 'wart', paint: twoTone(0xa01f2c, 0xc2353b, 0.3, 0.12) },
  { id: 'glowstone', light: 6, paint: glowing(0xf0b65a, 0xffeaa0, 0.45, 1) },
  { id: 'obsidian', paint: twoTone(0x2a2140, 0x40306a, 0.18, 0.12) },
  { id: 'portal', light: 5.5, paint: glowing(0x8b3df0, 0xc48bff, 0.35, 0.95) },
  { id: 'endstone', paint: twoTone(0xe5e3a8, 0xcfcc8c, 0.3, 0.07) },
  { id: 'purpur', paint: bricks(0xb283b6, 0.84) },
  { id: 'chorus', paint: twoTone(0x7a5a86, 0x92709d, 0.3, 0.1) },
  { id: 'chorusflower', light: 3, paint: glowing(0xd9b3e6, 0xf7e2ff, 0.4, 0.55) },
  { id: 'crystal', light: 7, paint: glowing(0xff7bd8, 0xffe0f7, 0.35, 1) },
  { id: 'coralpink', paint: twoTone(0xf26fa2, 0xff9cc0, 0.35, 0.1) },
  { id: 'coralorange', paint: twoTone(0xf79445, 0xffb878, 0.35, 0.1) },
  { id: 'petal', paint: speckle(0xffc4db, 0.08) },
  { id: 'flowerred', paint: speckle(0xe8483f, 0.08) },
  { id: 'floweryellow', paint: speckle(0xffd23f, 0.08) },
  { id: 'flowerwhite', paint: speckle(0xffffff, 0.04) },
  { id: 'stalk', paint: speckle(0x4f9e3c, 0.12) },
  { id: 'deadbush', paint: speckle(0x94683a, 0.16) },
  { id: 'path', paint: capped(0xb8925c, 0x9a6b43, 1) },
  { id: 'cloud', paint: speckle(0xffffff, 0.01) },
  { id: 'water', fluid: true, paint: twoTone(0x3f8fdc, 0x5aa6ea, 0.25, 0.05) },
  { id: 'clearwater', fluid: true, paint: twoTone(0x37b9cf, 0x5fd3de, 0.25, 0.05) },
  { id: 'lava', fluid: true, light: 5.5, paint: glowing(0xf2701d, 0xffc53d, 0.28, 1) },
];
export const MATERIALS = MATS;
const M = Object.fromEntries(MATS.map((m, i) => [m ? m.id : 'air', i]));

/** Le tecniche per dipingere, per chi aggiunge materiali (blocks.js). */
export const PAINT = { hex, shade, speckle, twoTone, capped, log, planks, bricks, glowing };

/** Il numero di un materiale; se è nuovo lo si aggiunge. */
export function materialId(id, make) {
  if (M[id] === undefined) {
    M[id] = MATS.length;
    MATS.push({ id, ...make() });
  }
  return M[id];
}

// ---------- Costruttore ----------

// Le ricette ragionano sempre sul quadrato di partenza (da 0 a 16). Se l'isola è
// stata allargata di `grow`, intorno c'è altra terra e le coordinate vanno anche
// sotto zero: così il centro resta uguale a prima, e i ruscelli arrivano al nuovo bordo.
class Builder {
  constructor(seed, grow = 0) {
    this.seed = seed;
    this.rnd = rng(seed);
    this.grow = grow;
    this.n = N + grow * 2;
    this.grid = new Uint16Array(this.n * this.n * H);
    this.boxes = []; // oggetti più piccoli di un blocco
    this.top = new Int8Array(this.n * this.n).fill(-1); // quota del terreno per colonna
  }
  inside(x, y, z) {
    const { grow: g } = this;
    return x >= -g && z >= -g && y >= 0 && x < N + g && z < N + g && y < H;
  }
  at(x, y, z) {
    return x + this.grow + (z + this.grow) * this.n + y * this.n * this.n;
  }
  get(x, y, z) {
    return this.inside(x, y, z) ? this.grid[this.at(x, y, z)] : 0;
  }
  set(x, y, z, mat) {
    if (this.inside(x, y, z)) this.grid[this.at(x, y, z)] = M[mat];
  }
  setHeight(x, z, h) {
    this.top[this.at(x, 0, z)] = h;
  }
  /** Tutte le colonne, anche quelle della terra aggiunta. */
  columns(visit) {
    for (let x = -this.grow; x < N + this.grow; x++) for (let z = -this.grow; z < N + this.grow; z++) visit(x, z);
  }
  /** Mette il blocco solo se c'è aria. */
  add(x, y, z, mat) {
    if (!this.get(x, y, z)) this.set(x, y, z, mat);
  }
  height(x, z) {
    return this.inside(x, 0, z) ? this.top[this.at(x, 0, z)] : -1;
  }
  box(x0, y0, z0, x1, y1, z1, mat) {
    this.boxes.push([x0, y0, z0, x1, y1, z1, M[mat]]);
  }

  /** Il corpo dell'isola: un cono rovesciato di roccia con sopra il terreno. */
  terrain({ radius = 7, top, under, rock, deep, hill = 2.4, depth = 7.5, flat = 0 }) {
    this.topMat = top;
    const wide = radius + this.grow;
    const tall = depth + Math.min(2.2, this.grow * 0.35);
    this.columns((x, z) => {
      const dx = x - MID;
      const dz = z - MID;
      const wobble = (noise(x * 0.42, z * 0.42, this.seed) - 0.5) * 2.4;
      const d = Math.hypot(dx, dz) + wobble;
      if (d > wide) return;
      // La collina sta dietro (lontano dalla telecamera), davanti resta spazio per il giocatore.
      const back = Math.min(1.15, Math.max(0, -(dx + dz) / (radius * 1.5)));
      const bump = noise(x * 0.3 + 9, z * 0.3 + 4, this.seed + 7);
      const h = GROUND + Math.round(Math.max(0, back * hill + (bump - 0.55) * 1.6) * (1 - flat));
      const edge = Math.max(0, 1 - Math.max(0, d) / wide);
      const low = Math.round(GROUND - 1 - Math.pow(edge, 0.75) * tall - hash2(x, z, this.seed + 3) * 1.8);
      for (let y = Math.max(0, low); y <= h; y++) {
        const below = h - y;
        this.set(x, y, z, below === 0 ? top : below <= 1 ? under : below <= 4 ? rock : deep);
      }
      this.setHeight(x, z, h);
    });
  }

  /** Spiana una zona rettangolare alla quota y. */
  level(x0, z0, x1, z1, y, mat) {
    for (let x = x0; x <= x1; x++) {
      for (let z = z0; z <= z1; z++) {
        if (this.height(x, z) < 0) continue;
        for (let k = y + 1; k < H; k++) this.set(x, k, z, 'air');
        for (let k = y; k > y - 3; k--) this.add(x, k, z, mat);
        this.set(x, y, z, mat);
        this.setHeight(x, z, y);
      }
    }
  }

  /** Laghetto; se tocca il bordo, l'acqua cade nel vuoto. */
  pond(cx, cz, r, fluid, bed, fall) {
    this.columns((x, z) => {
      const h = this.height(x, z);
      if (h < 0) return;
      const d = Math.hypot(x - cx, z - cz) + (hash2(x, z, this.seed + 21) - 0.5) * 0.9;
      if (d > r) return;
      for (let y = GROUND; y <= h; y++) this.set(x, y, z, 'air');
      this.set(x, GROUND, z, fluid);
      this.set(x, GROUND - 1, z, bed);
      this.setHeight(x, z, GROUND);
    });
    if (fall) {
      // Cerca il bordo più vicino al laghetto, verso la telecamera.
      const [sx, sz] = fall;
      let x = Math.round(cx);
      let z = Math.round(cz);
      while (this.height(x, z) >= 0) {
        for (let y = GROUND; y <= this.height(x, z); y++) this.set(x, y, z, 'air');
        this.set(x, GROUND, z, fluid);
        this.set(x, GROUND - 1, z, bed);
        this.setHeight(x, z, GROUND);
        x += sx;
        z += sz;
      }
      const len = 6 + Math.floor(this.rnd() * 3);
      for (let k = 0; k < len; k++) this.add(x, GROUND - k, z, fluid);
      this.fallAt = [x, z];
    }
  }

  tree(x, z, trunk, leaves, tall = 4) {
    const y = this.height(x, z) + 1;
    if (y <= 0) return;
    for (let k = 0; k < tall; k++) this.set(x, y + k, z, trunk);
    for (let dy = -2; dy <= 1; dy++) {
      const r = dy < 0 ? 2 : 1;
      for (let dx = -r; dx <= r; dx++) {
        for (let dz = -r; dz <= r; dz++) {
          const corner = Math.abs(dx) === r && Math.abs(dz) === r;
          if (corner && (dy === 1 || this.rnd() < 0.55)) continue;
          this.add(x + dx, y + tall + dy - 1 + (dy > 0 ? 0 : 0), z + dz, leaves);
        }
      }
    }
  }

  spruce(x, z, tall = 6, snowy = true) {
    const y = this.height(x, z) + 1;
    if (y <= 0) return;
    for (let k = 0; k < tall; k++) this.set(x, y + k, z, 'sprucelog');
    for (let k = 1; k <= tall; k++) {
      const r = k === tall ? 0 : (tall - k) % 2 ? 1 : k < tall - 2 ? 2 : 1;
      for (let dx = -r; dx <= r; dx++) {
        for (let dz = -r; dz <= r; dz++) {
          if (Math.abs(dx) + Math.abs(dz) > r + (r > 1 ? 0 : 0)) continue;
          this.add(x + dx, y + k, z + dz, 'spruceleaves');
          if (snowy && this.rnd() < 0.5) this.box(x + dx, y + k + 1, z + dz, x + dx + 1, y + k + 1.13, z + dz + 1, 'snowblock');
        }
      }
    }
    this.add(x, y + tall + 1, z, 'spruceleaves');
  }

  flower(x, z, mat, tall = 0.5) {
    const y = this.height(x, z) + 1;
    if (y <= 0 || this.get(x, y, z)) return;
    const ox = x + 0.3 + this.rnd() * 0.4;
    const oz = z + 0.3 + this.rnd() * 0.4;
    this.box(ox - 0.05, y, oz - 0.05, ox + 0.05, y + tall, oz + 0.05, 'stalk');
    this.box(ox - 0.15, y + tall, oz - 0.15, ox + 0.15, y + tall + 0.22, oz + 0.15, mat);
  }

  tuft(x, z, mat = 'stalk') {
    const y = this.height(x, z) + 1;
    if (y <= 0 || this.get(x, y, z)) return;
    for (let i = 0; i < 3; i++) {
      const ox = x + 0.2 + this.rnd() * 0.6;
      const oz = z + 0.2 + this.rnd() * 0.6;
      this.box(ox - 0.06, y, oz - 0.06, ox + 0.06, y + 0.2 + this.rnd() * 0.3, oz + 0.06, mat);
    }
  }

  /** Sparge piccoli oggetti sulle colonne libere, lontano dal giocatore. */
  scatter(count, place, on) {
    const room = (this.n * this.n) / (N * N); // più terra, più cose
    for (let i = 0, tries = 0; i < count * room && tries < 200 * room; tries++) {
      const x = Math.floor(this.rnd() * this.n) - this.grow;
      const z = Math.floor(this.rnd() * this.n) - this.grow;
      const h = this.height(x, z);
      if (h < 0 || this.get(x, h + 1, z)) continue;
      if (on && !on.includes(MATS[this.get(x, h, z)]?.id)) continue;
      if (this.spawn && Math.hypot(x + 0.5 - this.spawn[0], z + 0.5 - this.spawn[2]) < 1.6) continue;
      place(x, z, h);
      i++;
    }
  }

  /** Lanterna su un palo: di notte illumina davvero i blocchi intorno. */
  lamppost(x, z, wood = 'darkplanks') {
    const y = this.height(x, z) + 1;
    if (y <= 0) return;
    this.box(x + 0.38, y, z + 0.38, x + 0.62, y + 1.5, z + 0.62, wood);
    this.box(x + 0.25, y + 1.5, z + 0.25, x + 0.75, y + 2.1, z + 0.75, 'lantern');
    this.box(x + 0.18, y + 2.1, z + 0.18, x + 0.82, y + 2.22, z + 0.82, wood);
  }

  house(x, z, w, d, { wall, base, roof, post }) {
    const y = GROUND + 1;
    this.level(x - 0, z - 0, x + w - 1, z + d - 1, GROUND, base);
    for (let i = 0; i < w; i++) {
      for (let k = 0; k < d; k++) {
        const border = i === 0 || k === 0 || i === w - 1 || k === d - 1;
        if (!border) continue;
        const corner = (i === 0 || i === w - 1) && (k === 0 || k === d - 1);
        for (let j = 0; j < 3; j++) this.set(x + i, y + j, z + k, corner ? post : wall);
      }
    }
    // Porta verso la telecamera e finestre accese.
    const door = Math.floor(w / 2);
    this.set(x + door, y, z + d - 1, 'air');
    this.set(x + door, y + 1, z + d - 1, 'air');
    this.box(x + door + 0.05, y, z + d - 0.3, x + door + 0.95, y + 1.95, z + d - 0.15, 'darkplanks');
    this.set(x + w - 1, y + 1, z + Math.floor(d / 2), 'window');
    if (w > 4) this.set(x + door - 2 + (w > 5 ? 0 : 1), y + 1, z + d - 1, 'window');
    // Tetto a gradoni.
    const layers = Math.ceil((d + 2) / 2);
    for (let l = 0; l < layers; l++) {
      for (let i = -1; i <= w; i++) {
        for (let k = -1 + l; k <= d - l; k++) {
          const edge = k === -1 + l || k === d - l;
          if (!edge && i !== 0 && i !== w - 1) continue;
          this.set(x + i, y + 3 + l, z + k, edge ? roof : wall);
        }
      }
    }
  }
}

// ---------- Le ricette dei mondi ----------

const RECIPES = {
  plains(b) {
    b.terrain({ top: 'grass', under: 'dirt', rock: 'stone', deep: 'deep', hill: 1.6 });
    b.pond(12, 5, 2.1, 'water', 'dirt', [1, 0]);
    b.house(4, 4, 5, 4, { wall: 'planks', base: 'cobble', roof: 'roof', post: 'oaklog' });
    b.tree(3, 11, 'oaklog', 'leaves', 5);
    if (b.rnd() < 0.7) b.tree(11, 2, 'oaklog', 'leaves', 4);
    for (const [x, z] of [[6, 8], [6, 9], [7, 9], [7, 10], [8, 10]]) if (b.height(x, z) >= 0) b.level(x, z, x, z, GROUND, 'path');
    b.lamppost(9, 8);
    b.plant = (x, z) => b.tree(x, z, 'oaklog', 'leaves', 4 + Math.floor(b.rnd() * 2));
    b.scatter(7, (x, z) => b.flower(x, z, ['flowerred', 'floweryellow', 'flowerwhite'][Math.floor(b.rnd() * 3)]), ['grass']);
    b.scatter(9, (x, z) => b.tuft(x, z), ['grass']);
  },

  cherry(b) {
    b.terrain({ top: 'cherrygrass', under: 'dirt', rock: 'stone', deep: 'deep', hill: 2.6 });
    b.pond(12, 6, 2, 'water', 'stone', [1, 0]);
    // Il grande ciliegio, col tronco che piega.
    const y = b.height(5, 6) + 1;
    for (let k = 0; k < 4; k++) b.set(5, y + k, 6, 'cherrylog');
    b.set(6, y + 3, 6, 'cherrylog');
    b.set(6, y + 4, 6, 'cherrylog');
    b.set(4, y + 3, 6, 'cherrylog');
    b.set(4, y + 4, 5, 'cherrylog');
    for (let dx = -4; dx <= 4; dx++) {
      for (let dz = -4; dz <= 4; dz++) {
        for (let dy = 0; dy < 4; dy++) {
          const d = Math.hypot(dx, dz * 1.05, (dy - 0.8) * 1.7) + b.rnd() * 0.9;
          if (d < 4.1) b.add(5 + dx, y + 5 + dy, 6 + dz, 'cherryleaves');
        }
        // Rami che scendono dal bordo della chioma.
        if (Math.hypot(dx, dz) > 2.8 && Math.hypot(dx, dz) < 3.8 && b.rnd() < 0.4) b.add(5 + dx, y + 4, 6 + dz, 'cherryleaves');
      }
    }
    b.lamppost(8, 9);
    b.lamppost(3, 12);
    b.plant = (x, z) => b.tree(x, z, 'cherrylog', 'cherryleaves', 4);
    b.scatter(26, (x, z, h) => {
      const ox = x + b.rnd() * 0.6;
      const oz = z + b.rnd() * 0.6;
      b.box(ox, h + 1, oz, ox + 0.38, h + 1.04, oz + 0.38, 'petal');
    }, ['cherrygrass']);
    b.scatter(6, (x, z) => b.tuft(x, z), ['cherrygrass']);
  },

  desert(b) {
    b.terrain({ top: 'sand', under: 'sand', rock: 'sandstone', deep: 'sandstone', hill: 1.6 });
    // Un tempio a gradoni.
    b.level(3, 3, 9, 9, GROUND, 'sandstone');
    for (let l = 0; l < 4; l++) {
      for (let x = 3 + l; x <= 9 - l; x++) {
        for (let z = 3 + l; z <= 9 - l; z++) b.set(x, GROUND + 1 + l, z, l === 3 ? 'terracotta' : (x + z) % 5 === 0 ? 'terracotta' : 'sandstone');
      }
    }
    b.set(6, GROUND + 5, 6, 'glowstone');
    b.set(6, GROUND + 1, 9, 'air');
    b.set(6, GROUND + 2, 9, 'air');
    b.set(6, GROUND + 1, 8, 'glowstone');
    const cactus = (x, z, tall) => {
      const y = b.height(x, z) + 1;
      if (y <= 0) return;
      b.box(x + 0.1, y, z + 0.1, x + 0.9, y + tall, z + 0.9, 'cactus');
      b.box(x + 0.35, y + tall, z + 0.35, x + 0.65, y + tall + 0.2, z + 0.65, 'coralpink');
    };
    b.plant = (x, z) => cactus(x, z, 2 + Math.floor(b.rnd() * 2));
    cactus(12, 6, 3);
    cactus(7, 13, 2);
    cactus(13, 9, 2);
    b.pond(4.2, 11.6, 1.7, 'clearwater', 'sand');
    b.lamppost(8, 11, 'sandstone');
    b.scatter(7, (x, z) => b.tuft(x, z, 'deadbush'), ['sand']);
  },

  snow(b) {
    b.terrain({ top: 'snow', under: 'dirt', rock: 'stone', deep: 'deep', hill: 3.2 });
    b.pond(11.5, 5.5, 2.3, 'ice', 'ice');
    b.plant = (x, z) => b.spruce(x, z, 5 + Math.floor(b.rnd() * 3));
    b.spruce(3, 9, 7);
    b.spruce(8, 3, 6);
    b.spruce(3, 4, 5);
    // Igloo con la luce accesa.
    const cx = 6;
    const cz = 8;
    b.level(cx - 2, cz - 2, cx + 2, cz + 2, GROUND, 'snow');
    for (let dx = -2; dx <= 2; dx++) {
      for (let dz = -2; dz <= 2; dz++) {
        for (let dy = 0; dy <= 2; dy++) {
          const d = Math.hypot(dx, dz, dy * 1.05);
          if (d <= 2.45 && d > 1.4) b.set(cx + dx, GROUND + 1 + dy, cz + dz, 'snowblock');
        }
      }
    }
    b.set(cx, GROUND + 1, cz + 2, 'air');
    b.set(cx, GROUND + 1, cz + 1, 'lantern');
    b.set(cx + 2, GROUND + 1, cz, 'window');
    b.lamppost(9, 9);
    b.scatter(6, (x, z, h) => b.box(x + 0.1, h + 1, z + 0.1, x + 0.9, h + 1.3, z + 0.9, 'snowblock'), ['snow']);
  },

  lagoon(b) {
    b.terrain({ top: 'sand', under: 'sand', rock: 'sandstone', deep: 'stone', hill: 1.4, flat: 0.2 });
    b.pond(10, 5, 3.6, 'clearwater', 'sand', [1, 0]);
    for (const [x, z, mat] of [[9, 5, 'coralpink'], [11, 4, 'coralorange'], [10, 7, 'coralpink']]) {
      if (b.height(x, z) >= 0) b.box(x + 0.15, GROUND, z + 0.15, x + 0.85, GROUND + 1.15, z + 0.85, mat);
    }
    const palm = (x, z, tall, lean) => {
      const y = b.height(x, z) + 1;
      if (y <= 0) return;
      let px = x;
      for (let k = 0; k < tall; k++) {
        if (k === tall - 2) px += lean;
        b.set(px, y + k, z, 'palmlog');
      }
      const t = y + tall;
      b.add(px, t, z, 'palmleaves');
      for (const [dx, dz] of [[1, 0], [-1, 0], [0, 1], [0, -1]]) {
        b.add(px + dx, t, z + dz, 'palmleaves');
        b.add(px + dx * 2, t, z + dz * 2, 'palmleaves');
        b.add(px + dx * 3, t - 1, z + dz * 3, 'palmleaves');
      }
      for (const [dx, dz] of [[1, 1], [-1, 1], [1, -1], [-1, -1]]) b.add(px + dx, t - 1, z + dz, 'palmleaves');
      b.box(px + 0.9, t - 0.5, z + 0.2, px + 1.3, t - 0.05, z + 0.6, 'darkplanks');
    };
    b.plant = (x, z) => palm(x, z, 5, b.rnd() < 0.5 ? 1 : -1);
    palm(4, 9, 6, 1);
    palm(5, 4, 5, -1);
    // Capanna sulla spiaggia.
    for (const [x, z] of [[7, 9], [9, 9], [7, 11], [9, 11]]) {
      const y = b.height(x, z) + 1;
      if (y > 0 && !(x === 9 && z === 11)) b.box(x + 0.35, y, z + 0.35, x + 0.65, y + 2.2, z + 0.65, 'palmlog');
    }
    b.lamppost(3, 12, 'palmlog');
    b.scatter(4, (x, z) => b.tuft(x, z), ['sand']);
    b.boxes = b.boxes.filter((k) => !(k[6] === M.palmlog && k[4] - k[1] > 2)); // spazio libero davanti
    b.box(12.1, GROUND + 0.9, 7.1, 13.9, GROUND + 1.15, 7.9, 'darkplanks');
    b.box(12.1, GROUND + 1.1, 7.0, 13.9, GROUND + 1.4, 7.15, 'planks');
    b.box(12.1, GROUND + 1.1, 7.85, 13.9, GROUND + 1.4, 8.0, 'planks');
  },

  mushroom(b) {
    b.terrain({ top: 'mycelium', under: 'dirt', rock: 'stone', deep: 'deep', hill: 2.2 });
    const y = b.height(5, 5) + 1;
    for (let k = 0; k < 6; k++) b.set(5, y + k, 5, 'stem');
    for (let dx = -3; dx <= 3; dx++) {
      for (let dz = -3; dz <= 3; dz++) {
        const m = Math.max(Math.abs(dx), Math.abs(dz));
        const corner = Math.abs(dx) === 3 && Math.abs(dz) === 3;
        if (m === 3 && !corner) {
          b.set(5 + dx, y + 5, 5 + dz, (dx + dz) % 2 ? 'redspot' : 'redcap');
          b.set(5 + dx, y + 4, 5 + dz, 'redcap');
        }
        if (m <= 2) b.set(5 + dx, y + 6, 5 + dz, (dx * 2 + dz) % 3 === 0 ? 'redspot' : 'redcap');
      }
    }
    const y2 = b.height(11, 4) + 1;
    if (y2 > 0) {
      for (let k = 0; k < 4; k++) b.set(11, y2 + k, 4, 'stem');
      for (let dx = -2; dx <= 2; dx++) for (let dz = -2; dz <= 2; dz++) if (Math.abs(dx) + Math.abs(dz) < 4) b.set(11 + dx, y2 + 4, 4 + dz, 'browncap');
    }
    const little = (x, z, h, cap, s = 1) => {
      b.box(x + 0.4, h + 1, z + 0.4, x + 0.6, h + 1 + 0.4 * s, z + 0.6, 'stem');
      b.box(x + 0.2, h + 1 + 0.4 * s, z + 0.2, x + 0.8, h + 1 + 0.7 * s, z + 0.8, cap);
    };
    b.plant = (x, z) => {
      const g = b.height(x, z) + 1;
      for (let k = 0; k < 4; k++) b.set(x, g + k, z, 'stem');
      const cap = b.rnd() < 0.5 ? 'redcap' : 'browncap';
      for (let dx = -2; dx <= 2; dx++) for (let dz = -2; dz <= 2; dz++) if (Math.abs(dx) + Math.abs(dz) < 4) b.add(x + dx, g + 4, z + dz, cap);
    };
    b.scatter(5, (x, z, h) => little(x, z, h, 'glowshroom', 1.3), ['mycelium']);
    b.scatter(8, (x, z, h) => little(x, z, h, b.rnd() < 0.5 ? 'redcap' : 'browncap'), ['mycelium']);
    b.pond(3.2, 11, 1.5, 'water', 'dirt', [-1, 0]);
  },

  nether(b) {
    b.terrain({ top: 'nylium', under: 'netherrack', rock: 'netherrack', deep: 'blackstone', hill: 2.6 });
    b.pond(12, 6, 2.2, 'lava', 'blackstone', [1, 0]);
    // Portale.
    const y = GROUND + 1;
    b.level(3, 7, 7, 8, GROUND, 'blackstone');
    for (let i = 0; i < 4; i++) {
      for (let j = 0; j < 5; j++) {
        const frame = i === 0 || i === 3 || j === 0 || j === 4;
        if (frame) b.set(3 + i, y + j, 7, 'obsidian');
        else b.box(3 + i, y + j, 7.35, 4 + i, y + j + 1, 7.65, 'portal');
      }
    }
    const fungus = (x, z, tall) => {
      const g = b.height(x, z) + 1;
      if (g <= 0) return;
      for (let k = 0; k < tall; k++) b.set(x, g + k, z, 'crimsonstem');
      for (let dx = -2; dx <= 2; dx++) {
        for (let dz = -2; dz <= 2; dz++) {
          const m = Math.abs(dx) + Math.abs(dz);
          if (m <= 3) b.add(x + dx, g + tall, z + dz, 'wart');
          if (m <= 1) b.add(x + dx, g + tall + 1, z + dz, 'wart');
          if (m === 3 && b.rnd() < 0.5) b.add(x + dx, g + tall - 1, z + dz, 'wart');
        }
      }
      b.set(x + 1, g + tall - 1, z, 'glowstone');
    };
    b.plant = (x, z) => fungus(x, z, 4);
    fungus(8, 3, 5);
    fungus(3, 12, 4);
    b.scatter(8, (x, z) => b.tuft(x, z, 'wart'), ['nylium']);
    b.scatter(2, (x, z, h) => b.set(x, h, z, 'glowstone'), ['nylium']);
  },

  end(b) {
    b.terrain({ top: 'endstone', under: 'endstone', rock: 'endstone', deep: 'endstone', hill: 1.8 });
    // Torre di ossidiana col cristallo.
    const g = b.height(5, 5);
    for (let dx = -1; dx <= 1; dx++) {
      for (let dz = -1; dz <= 1; dz++) {
        for (let k = 0; k < 6 - (dx && dz ? 1 : 0); k++) b.set(5 + dx, g + k, 5 + dz, 'obsidian');
      }
    }
    b.box(5.15, g + 6.4, 5.15, 5.85, g + 7.1, 5.85, 'crystal');
    b.box(5.0, g + 6, 5.0, 6.0, g + 6.18, 6.0, 'blackstone');
    const chorus = (x, z, tall) => {
      const y = b.height(x, z) + 1;
      if (y <= 0) return;
      const seg = (px, py, pz) => b.box(px + 0.2, py, pz + 0.2, px + 0.8, py + 1, pz + 0.8, 'chorus');
      for (let k = 0; k < tall; k++) seg(x, y + k, z);
      b.box(x + 0.8, y + tall - 1.7, z + 0.3, x + 1.7, y + tall - 1.3, z + 0.7, 'chorus');
      b.box(x + 1.2, y + tall - 1.3, z + 0.2, x + 1.8, y + tall - 0.5, z + 0.8, 'chorusflower');
      b.box(x + 0.12, y + tall, z + 0.12, x + 0.88, y + tall + 0.7, z + 0.88, 'chorusflower');
    };
    b.plant = (x, z) => chorus(x, z, 3 + Math.floor(b.rnd() * 2));
    chorus(11, 4, 5);
    chorus(3, 11, 4);
    chorus(13, 9, 3);
    b.level(8, 3, 9, 4, b.height(8, 4), 'purpur');
    b.lamppost(8, 9, 'purpur');
    b.lamppost(9, 4, 'purpur');
  },
};

/** Alberi sulla terra aggiunta: dietro, dove non coprono la vista. */
function wild(b) {
  const taken = [];
  for (let i = 0; i < b.grow * 14 && taken.length < b.grow * 1.6; i++) {
    const x = Math.floor(b.rnd() * b.n) - b.grow;
    const z = Math.floor(b.rnd() * b.n) - b.grow;
    const h = b.height(x, z);
    const far = Math.hypot(x - MID, z - MID);
    if (h < 0 || far < 9 || far > 5.5 + b.grow || x + z > 14 || b.get(x, h + 1, z)) continue;
    if (MATS[b.get(x, h, z)]?.fluid || taken.some(([a, c]) => Math.hypot(a - x, c - z) < 4)) continue;
    taken.push([x, z]);
    b.plant?.(x, z);
  }
}

/**
 * Genera un'isola, allargata di `grow` blocchi per lato. Il risultato contiene solo
 * dati: griglia, oggetti e punto di partenza. Le luci e i posti li aggiunge `finish`.
 */
export function rawIsland(biome, seed, grow = 0) {
  const recipe = RECIPES[biome] || RECIPES.plains;
  const b = new Builder((seed >>> 0) || 1, Math.max(0, Math.min(MAX_GROW, grow | 0)));

  // Il giocatore sta davanti, sul lato verso la telecamera.
  b.spawn = [11.4, GROUND + 1, 11.4];
  recipe(b);
  // Davanti al giocatore il terreno è sempre piano e libero.
  const topMat = { plains: 'grass', cherry: 'cherrygrass', desert: 'sand', snow: 'snow', lagoon: 'sand', mushroom: 'mycelium', nether: 'nylium', end: 'endstone' }[biome] || 'grass';
  for (let x = 10; x <= 12; x++) {
    for (let z = 10; z <= 12; z++) {
      if (b.height(x, z) < 0) b.setHeight(x, z, GROUND);
      b.level(x, z, x, z, GROUND, topMat);
      for (let y = GROUND - 1; y > GROUND - 3; y--) b.add(x, y, z, biome === 'end' ? 'endstone' : 'stone');
    }
  }
  b.boxes = b.boxes.filter((k) => Math.hypot((k[0] + k[3]) / 2 - b.spawn[0], (k[2] + k[5]) / 2 - b.spawn[2]) > 1.25 || k[4] - k[1] < 0.1);
  if (b.grow) wild(b);

  // Da qui in poi le coordinate partono dall'angolo della griglia intera.
  const g = b.grow;
  return {
    biome, seed, n: b.n, h: H, grid: b.grid,
    boxes: b.boxes.map((k) => [k[0] + g, k[1], k[2] + g, k[3] + g, k[4], k[5] + g, k[6]]),
    spawn: [b.spawn[0] + g, b.spawn[1], b.spawn[2] + g],
  };
}

/** Aggiunge a un'isola ciò che dipende da tutto il resto: le luci e i posti dove stare in piedi. */
export function finish(raw) {
  const { n, h, grid, boxes } = raw;
  const lights = [];
  for (let i = 0; i < grid.length; i++) {
    const m = grid[i] && MATS[grid[i]];
    // Un blocco luminoso chiuso fra altri blocchi non illumina niente.
    if (m?.light) lights.push([(i % n) + 0.5, Math.floor(i / (n * n)) + 0.5, (Math.floor(i / n) % n) + 0.5, m.light, m.id]);
  }
  for (const k of boxes) {
    const m = MATS[k[6]];
    if (m.light) lights.push([(k[0] + k[3]) / 2, (k[1] + k[4]) / 2, (k[2] + k[5]) / 2, m.light, m.id]);
  }
  return { ...raw, lights, ...standing({ n, h, grid, boxes, spawn: raw.spawn }) };
}

export const generateIsland = (biome, seed, grow) => finish(rawIsland(biome, seed, grow));

/** Dove possono stare in piedi gli amici, e da dove parte il fascio di luce. */
function standing(b) {
  const [sx, sy, sz] = b.spawn;
  const { n, h: tall } = b;
  const corner = (n - N) / 2;
  const free = [];
  for (let z = 1; z < n - 1; z++) {
    for (let x = 1; x < n - 1; x++) {
      let y = tall - 1;
      while (y >= 0 && !b.grid[x + z * n + y * n * n]) y--;
      if (y < 0 || MATS[b.grid[x + z * n + y * n * n]].fluid) continue;
      const blocked = b.boxes.some((k) => k[4] - k[1] > 0.7 && k[3] > x - 0.1 && k[0] < x + 1.1 && k[5] > z - 0.1 && k[2] < z + 1.1);
      free.push({ at: [x + 0.5, y + 1, z + 0.5], blocked });
    }
  }
  // Prima i posti vicini al giocatore, purché nessuno copra un altro alla vista.
  const across = (p) => (p[0] - p[2]) / Math.SQRT2;
  const near = free
    .filter((c) => !c.blocked && Math.abs(c.at[1] - sy) <= 1 && c.at[0] + c.at[2] > sx + sz - 7)
    .map((c) => ({ at: c.at, far: Math.hypot(c.at[0] - sx, c.at[2] - sz) + Math.abs(c.at[1] - sy) * 0.6 }))
    .sort((a, c) => a.far - c.far);
  const spots = [];
  for (const { at } of near) {
    const crowd = [[sx, sy, sz], ...spots].some((p) => Math.hypot(p[0] - at[0], p[2] - at[2]) < 2.1 || (Math.abs(across(p) - across(at)) < 1.5 && Math.abs(p[0] + p[2] - at[0] - at[2]) < 4.5));
    if (!crowd) spots.push(at);
    if (spots.length === 8) break;
  }
  const beacon = free
    .filter((c) => c.at[1] <= sy + 2)
    .sort((a, c) => Math.hypot(a.at[0] - corner - 3.5, a.at[2] - corner - 8.5) - Math.hypot(c.at[0] - corner - 3.5, c.at[2] - corner - 8.5))[0]?.at || [n / 2, sy, n / 2];
  return { spots, beacon };
}
