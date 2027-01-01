// Costruire sull'isola: si sceglie un blocco e lo si mette con un clic, come in gioco.

import { invoke } from '../api.js';
import { scene } from '../scene.js';
import { emit, state } from '../state.js';
import { button, confirm, failed, fill, h, segmented, toast } from '../ui/dom.js';
import { shapeOf } from '../world/blocks.js';
import { finish, MATERIALS, MAX_GROW, N } from '../world/islands.js';
import { compose, HIGH, landOf, load, mid, put, remember, settle } from '../world/lands.js';
import { closeSheet, openSheet } from './sheet.js';

/** Le scatole dei blocchi. Le parole fra parentesi quadre le decide chi guarda (vedi `turned`). */
const BOXES = [
  ['Terra', ['grass_block', 'dirt', 'dirt_path', 'sand', 'red_sand', 'gravel', 'snow_block', 'ice', 'moss_block', 'mycelium', 'water', 'lava']],
  ['Pietra', ['stone', 'cobblestone', 'mossy_cobblestone', 'stone_bricks', 'andesite', 'granite', 'diorite', 'deepslate', 'deepslate_bricks', 'bricks', 'sandstone', 'quartz_block', 'blackstone', 'obsidian', 'end_stone', 'purpur_block']],
  ['Legno', ['oak_planks', 'spruce_planks', 'birch_planks', 'dark_oak_planks', 'cherry_planks', 'crimson_planks', 'warped_planks', 'oak_log', 'spruce_log', 'birch_log', 'cherry_log', 'bookshelf', 'crafting_table', 'barrel', 'chest', 'hay_block']],
  ['Forme', ['oak_stairs', 'oak_slab', 'oak_fence', 'oak_door', 'oak_trapdoor', 'spruce_stairs', 'spruce_slab', 'stone_brick_stairs', 'stone_brick_slab', 'cobblestone_wall', 'brick_stairs', 'brick_slab', 'quartz_stairs', 'quartz_slab', 'glass', 'glass_pane', 'ladder', 'red_bed']],
  ['Colori', ['white', 'light_gray', 'gray', 'black', 'brown', 'red', 'orange', 'yellow', 'lime', 'green', 'cyan', 'light_blue', 'blue', 'purple', 'magenta', 'pink'].map((c) => `${c}_concrete`)],
  ['Luci', ['torch', 'lantern', 'glowstone', 'sea_lantern', 'shroomlight', 'jack_o_lantern', 'campfire', 'end_rod', 'ochre_froglight', 'redstone_block', 'gold_block', 'diamond_block', 'emerald_block', 'amethyst_block']],
  ['Natura', ['oak_leaves', 'spruce_leaves', 'birch_leaves', 'cherry_leaves', 'poppy', 'dandelion', 'oxeye_daisy', 'allium', 'short_grass', 'red_mushroom', 'brown_mushroom', 'cactus', 'sugar_cane', 'pumpkin', 'melon', 'lily_pad']],
];
const NAMES = {
  grass_block: 'Erba', dirt: 'Terra', dirt_path: 'Sentiero', sand: 'Sabbia', red_sand: 'Sabbia rossa', gravel: 'Ghiaia', snow_block: 'Neve', ice: 'Ghiaccio', moss_block: 'Muschio', mycelium: 'Micelio', water: 'Acqua', lava: 'Lava',
  stone: 'Pietra', cobblestone: 'Pietrisco', mossy_cobblestone: 'Pietrisco muschioso', stone_bricks: 'Mattoni di pietra', andesite: 'Andesite', granite: 'Granito', diorite: 'Diorite', deepslate: 'Ardesia profonda', deepslate_bricks: 'Mattoni di ardesia', bricks: 'Mattoni', sandstone: 'Arenaria', quartz_block: 'Quarzo', blackstone: 'Pietranera', obsidian: 'Ossidiana', end_stone: 'Pietra dell’End', purpur_block: 'Purpur',
  oak_planks: 'Assi di quercia', spruce_planks: 'Assi di abete', birch_planks: 'Assi di betulla', dark_oak_planks: 'Assi di quercia scura', cherry_planks: 'Assi di ciliegio', crimson_planks: 'Assi cremisi', warped_planks: 'Assi distorte', oak_log: 'Tronco di quercia', spruce_log: 'Tronco di abete', birch_log: 'Tronco di betulla', cherry_log: 'Tronco di ciliegio', bookshelf: 'Libreria', crafting_table: 'Banco da lavoro', barrel: 'Barile', chest: 'Baule', hay_block: 'Balla di fieno',
  oak_stairs: 'Scale di quercia', oak_slab: 'Lastra di quercia', oak_fence: 'Staccionata', oak_door: 'Porta', oak_trapdoor: 'Botola', spruce_stairs: 'Scale di abete', spruce_slab: 'Lastra di abete', stone_brick_stairs: 'Scale di pietra', stone_brick_slab: 'Lastra di pietra', cobblestone_wall: 'Muretto', brick_stairs: 'Scale di mattoni', brick_slab: 'Lastra di mattoni', quartz_stairs: 'Scale di quarzo', quartz_slab: 'Lastra di quarzo', glass: 'Vetro', glass_pane: 'Vetrata', ladder: 'Scala a pioli', red_bed: 'Letto',
  torch: 'Torcia', lantern: 'Lanterna', glowstone: 'Luminite', sea_lantern: 'Lanterna marina', shroomlight: 'Fungoluce', jack_o_lantern: 'Zucca accesa', campfire: 'Falò', end_rod: 'Verga dell’End', ochre_froglight: 'Ranaluce', redstone_block: 'Redstone', gold_block: 'Oro', diamond_block: 'Diamante', emerald_block: 'Smeraldo', amethyst_block: 'Ametista',
  oak_leaves: 'Foglie di quercia', spruce_leaves: 'Foglie di abete', birch_leaves: 'Foglie di betulla', cherry_leaves: 'Foglie di ciliegio', poppy: 'Papavero', dandelion: 'Dente di leone', oxeye_daisy: 'Margherita', allium: 'Allium', short_grass: 'Erbetta', red_mushroom: 'Fungo rosso', brown_mushroom: 'Fungo marrone', cactus: 'Cactus', sugar_cane: 'Canna da zucchero', pumpkin: 'Zucca', melon: 'Anguria', lily_pad: 'Ninfea',
  white: 'Bianco', light_gray: 'Grigio chiaro', gray: 'Grigio', black: 'Nero', brown: 'Marrone', red: 'Rosso', orange: 'Arancione', yellow: 'Giallo', lime: 'Verde lime', green: 'Verde', cyan: 'Ciano', light_blue: 'Azzurro', blue: 'Blu', purple: 'Viola', magenta: 'Magenta', pink: 'Rosa',
};
export const blockName = (id) => NAMES[id] || NAMES[id.replace('_concrete', '')] || id.replaceAll('_', ' ');

// ---------- Cose già pronte ----------

const tree = (log, leaves, tall) => () => {
  const out = [];
  for (let k = 0; k < tall; k++) out.push([0, k, 0, log]);
  for (let dy = -2; dy <= 1; dy++) {
    const r = dy < 0 ? 2 : 1;
    for (let x = -r; x <= r; x++) for (let z = -r; z <= r; z++) {
      if (Math.abs(x) === r && Math.abs(z) === r && (dy === 1 || (x * 3 + z * 5 + dy * 7) % 2)) continue;
      if (x || z || dy >= 0) out.push([x, tall + dy - 1 + (dy >= 0 ? 1 : 0), z, leaves]);
    }
  }
  return out;
};
const pine = () => {
  const out = [];
  for (let k = 0; k < 6; k++) out.push([0, k, 0, 'spruce_log']);
  for (const [y, r] of [[2, 2], [3, 1], [4, 2], [5, 1], [6, 1], [7, 0]]) for (let x = -r; x <= r; x++) for (let z = -r; z <= r; z++) if (Math.abs(x) + Math.abs(z) <= r && (x || z || y > 5)) out.push([x, y, z, 'spruce_leaves']);
  return out;
};
const lamp = () => [[0, 0, 0, 'oak_fence'], [0, 1, 0, 'oak_fence'], [0, 2, 0, 'lantern']];
const well = () => {
  const out = [];
  for (let x = -1; x <= 1; x++) for (let z = -1; z <= 1; z++) {
    out.push([x, 0, z, x || z ? 'cobblestone' : 'water'], [x, 3, z, x || z ? 'spruce_slab' : 'spruce_planks']);
    if (x && z) out.push([x, 1, z, 'oak_fence'], [x, 2, z, 'oak_fence']);
  }
  return out;
};
const cabin = () => {
  const out = [];
  for (let x = -2; x <= 2; x++) for (let z = -2; z <= 2; z++) {
    out.push([x, 0, z, 'spruce_planks']);
    const side = Math.abs(x) === 2 || Math.abs(z) === 2;
    const corner = Math.abs(x) === 2 && Math.abs(z) === 2;
    for (let y = 1; y <= 3; y++) {
      const door = z === 2 && !x && y < 3;
      const window = y === 2 && ((Math.abs(x) === 2 && !z) || (z === -2 && !x));
      out.push([x, y, z, !side ? 'air' : corner ? 'oak_log' : door ? 'air' : window ? 'glass' : 'oak_planks']);
    }
  }
  out.push([0, 1, 2, 'oak_door[facing=north]'], [0, 2, 2, 'oak_door[facing=north]'], [-1, 1, -1, 'red_bed'], [1, 1, -1, 'chest'], [0, 3, 0, 'lantern']);
  for (let k = 0; k < 3; k++) for (let x = -3; x <= 3; x++) {
    out.push([x, 4 + k, -3 + k, 'brick_stairs[facing=south]'], [x, 4 + k, 3 - k, 'brick_stairs[facing=north]']);
    if (Math.abs(x) === 2) for (let z = -2 + k; z <= 2 - k; z++) out.push([x, 4 + k, z, 'oak_planks']);
  }
  for (let x = -3; x <= 3; x++) out.push([x, 7, 0, 'brick_slab']);
  return out;
};
const READY = {
  '+oak': ['Quercia', tree('oak_log', 'oak_leaves', 5), ['oak_log', 'oak_leaves']],
  '+cherry': ['Ciliegio', tree('cherry_log', 'cherry_leaves', 5), ['cherry_log', 'cherry_leaves']],
  '+pine': ['Abete', pine, ['spruce_log', 'spruce_leaves']],
  '+lamp': ['Lampione', lamp, ['lantern', 'oak_planks']],
  '+well': ['Pozzo', well, ['cobblestone', 'spruce_planks']],
  '+cabin': ['Casetta', cabin, ['oak_planks', 'bricks']],
};

// ---------- I disegnini dei blocchi ----------

const icons = new Map();
/** Un cubetto visto di tre quarti, dipinto con gli stessi colori dell'isola. */
export function blockIcon(name) {
  if (icons.has(name)) return icons.get(name);
  const c = document.createElement('canvas');
  c.width = c.height = 34;
  const ctx = c.getContext('2d');
  const { solid, boxes } = shapeOf(name);
  let seed = 9;
  const rnd = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  // Da vicino a lontano: prima le scatole più indietro e più in basso.
  const all = solid ? [[0, 0, 0, 1, 1, 1, solid]] : [...(boxes || [])].sort((a, b) => a[1] - b[1] || a[0] + a[2] - (b[0] + b[2]));
  const S = 15;
  const at = (x, y, z) => [17 + (x - z) * S, 18 + (x + z) * S * 0.5 - y * S * 1.08];
  for (const [x0, y0, z0, x1, y1, z1, m] of all) {
    const { paint, clear, fluid } = MATERIALS[m];
    ctx.globalAlpha = clear ? 0.55 : fluid ? 0.85 : 1;
    const face = (f, k, point) => {
      for (let v = 0; v < 8; v++) for (let u = 0; u < 8; u++) {
        const col = paint(f, u, v, rnd);
        ctx.fillStyle = `rgb(${col.slice(0, 3).map((n) => Math.min(255, n * (col[3] ? 1 : k))).join()})`;
        ctx.beginPath();
        for (const [a, b] of [[u, v], [u + 1.06, v], [u + 1.06, v + 1.06], [u, v + 1.06]]) ctx.lineTo(...at(...point(Math.min(8, a) / 8, Math.min(8, b) / 8)));
        ctx.fill();
      }
    };
    const mix = (a, b, t) => a + (b - a) * t;
    face(3, 0.86, (u, v) => [mix(x0, x1, u), mix(y0, y1, v), z1]);
    face(0, 0.66, (u, v) => [x1, mix(y0, y1, v), mix(z1, z0, u)]);
    face(1, 1.06, (u, v) => [mix(x0, x1, u), y1, mix(z0, z1, v)]);
  }
  const url = c.toDataURL();
  icons.set(name, url);
  return url;
}

// ---------- La modalità ----------

const clone = (land) => ({ grow: land?.grow || 0, world: land?.world || null, edits: (land?.edits || []).map((e) => [...e]) });

export async function openBuild(profile) {
  await load(profile, invoke);
  const land = clone(landOf(profile));
  let raw = compose(profile, land);
  let block = 'oak_planks';
  let tool = 'put';
  const past = []; // per annullare: come erano le celle prima di ogni gesto
  const next = [];
  const cells = new Map(land.edits.map((e) => [e.slice(0, 3).join(), e[3]]));

  const show = () => scene.setDraft(finish(raw));
  const rebuild = () => {
    land.edits = [...cells].map(([k, name]) => [...k.split(',').map(Number), name]);
    raw = compose(profile, land);
    show();
  };

  /** Dove guarda chi costruisce: scale, porte e bauli si girano verso di lui. */
  function turned(name, face) {
    const yaw = ((scene.engine.yaw % (Math.PI * 2)) + Math.PI * 2) % (Math.PI * 2);
    const away = ['north', 'west', 'south', 'east'][Math.round(yaw / (Math.PI / 2)) % 4];
    if (/_stairs$/.test(name)) return `${name}[facing=${away},half=${face[1] < 0 ? 'top' : 'bottom'}]`;
    if (/_slab$/.test(name)) return `${name}[type=${face[1] < 0 ? 'top' : 'bottom'}]`;
    if (/_door$|_trapdoor$/.test(name)) return `${name}[facing=${away}]`;
    if (name === 'ladder') {
      const wall = face[0] > 0 ? 'east' : face[0] < 0 ? 'west' : face[2] > 0 ? 'south' : 'north';
      return `ladder[facing=${wall}]`;
    }
    return name;
  }
  /** Staccionate, muretti e vetrate si attaccano ai vicini. */
  function joined(name, [x, y, z]) {
    if (!/_fence$|_wall$|glass_pane$/.test(name)) return name;
    const c = mid(raw);
    const near = (dx, dz) => {
      const [a, b] = [x + dx, z + dz];
      const other = cells.get([a - c, y, b - c].join());
      const m = raw.grid[a + b * raw.n + y * raw.n * raw.n];
      return (m && !MATERIALS[m].fluid) || /_fence|_wall|glass_pane/.test(other || '');
    };
    const sides = [['east', 1, 0], ['north', 0, -1], ['south', 0, 1], ['west', -1, 0]].filter(([, dx, dz]) => near(dx, dz)).map(([s]) => `${s}=true`);
    return sides.length ? `${name}[${sides.join()}]` : name;
  }

  /** Applica un gesto: elenco di [x, y, z, nome] nelle coordinate della griglia. */
  function apply(changes) {
    const c = mid(raw);
    const undo = [];
    for (const [x, y, z, name] of changes) {
      if (x < 0 || z < 0 || y < 0 || x >= raw.n || z >= raw.n || y >= HIGH) continue;
      const key = [x - c, y, z - c].join();
      undo.push([key, cells.get(key)]);
      cells.set(key, name);
      put(raw, [x, y, z], name);
    }
    if (!undo.length) return;
    past.push({ undo });
    next.length = 0;
    settle(raw);
    show();
    draw();
  }
  function step(from, to) {
    const move = from.pop();
    if (!move) return;
    const redo = move.undo.map(([k]) => [k, cells.get(k)]);
    const back = { undo: redo };
    if (move.land) {
      back.land = { ...land };
      Object.assign(land, move.land);
    }
    for (const [k, name] of [...move.undo].reverse()) name === undefined ? cells.delete(k) : cells.set(k, name);
    to.push(back);
    rebuild();
    draw();
  }

  /** La cella su cui si agisce: quella colpita, oppure quella accanto alla faccia colpita. */
  function target(hit, removing) {
    if (!hit) return null;
    if (removing) return hit.cell;
    const small = hit.small && !/^\+/.test(block);
    return small ? hit.cell : hit.cell.map((v, i) => v + hit.face[i]);
  }
  const outside = (c) => !c || c[0] < 0 || c[2] < 0 || c[1] < 0 || c[0] >= raw.n || c[2] >= raw.n || c[1] >= HIGH;
  let edge = false;
  const hands = {
    hover(hit) {
      const removing = tool === 'take';
      const cell = target(hit, removing);
      scene.mark(outside(cell) ? null : cell, removing ? [1, 0.35, 0.3] : [1, 1, 1]);
    },
    click(hit, right) {
      const removing = right || tool === 'take';
      const cell = target(hit, removing);
      if (!cell) return;
      if (outside(cell)) {
        if (!edge && raw.n < N + MAX_GROW * 2) toast('Qui finisce l’isola: premi Allarga per avere altra terra.');
        edge = true;
        return;
      }
      if (removing) return apply([[...cell, 'air']]);
      if (block.startsWith('+')) return apply(READY[block][1]().map(([x, y, z, name]) => [cell[0] + x, cell[1] + y, cell[2] + z, name]));
      if (/_door$/.test(block)) {
        const name = turned(block, hit.face);
        return apply([[...cell, name], [cell[0], cell[1] + 1, cell[2], name]]);
      }
      const name = joined(turned(block, hit.face), cell);
      // Chi ha accanto una staccionata la vede allungarsi verso la nuova.
      const around = [[1, 0], [-1, 0], [0, 1], [0, -1]].map(([dx, dz]) => [cell[0] + dx, cell[1], cell[2] + dz]);
      const c = mid(raw);
      apply([[...cell, name]]);
      const fences = around.map((p) => [p, cells.get([p[0] - c, p[1], p[2] - c].join())?.split('[')[0]]).filter(([, n]) => n && /_fence$|_wall$|glass_pane$/.test(n));
      if (!fences.length) return;
      const last = past.pop();
      apply(fences.map(([p, n]) => [...p, joined(n, p)]));
      const added = past.pop();
      past.push({ undo: [...last.undo, ...added.undo] });
      draw();
    },
  };

  // ---------- Il pannello ----------

  const undoButton = button('', { icon: 'undo', title: 'Annulla l’ultima mossa (Ctrl+Z)', kind: 'small', onclick: () => step(past, next) });
  const redoButton = button('', { icon: 'redo', title: 'Rifai (Ctrl+Y)', kind: 'small', onclick: () => step(next, past) });
  const size = h('b');
  const wider = button('Allarga', { icon: 'plus', kind: 'small', onclick: () => resize(1) });
  const tighter = button('Stringi', { icon: 'min', kind: 'small', onclick: () => resize(-1) });
  const picks = h('div.blocks');
  const chosen = h('p.hint');

  async function resize(by) {
    if (land.world) {
      // Dal mondo si prende un pezzo più grande, intorno allo stesso punto.
      wider.disabled = tighter.disabled = true;
      try {
        const cut = await invoke('land_cut', { id: profile.id, folder: land.world.folder, at: [land.world.x, land.world.z], size: land.world.n + by * 4 });
        past.push({ undo: [], land: { world: land.world } });
        land.world = { ...cut, folder: land.world.folder };
      } catch (e) {
        failed('Isola non allargata')(e);
      }
    } else {
      past.push({ undo: [], land: { grow: land.grow } });
      land.grow = Math.max(0, Math.min(MAX_GROW, land.grow + by * 2));
    }
    next.length = 0;
    rebuild();
    draw();
  }

  function draw() {
    undoButton.disabled = !past.length;
    redoButton.disabled = !next.length;
    size.textContent = `${raw.n} × ${raw.n}`;
    wider.disabled = raw.n >= N + MAX_GROW * 2;
    tighter.disabled = raw.n <= (land.world ? 21 : N);
    chosen.textContent = tool === 'take' ? 'Clicca un blocco per toglierlo.' : `Clicca sull’isola per mettere: ${block.startsWith('+') ? READY[block][0] : blockName(block)}. Col tasto destro togli.`;
    for (const b of picks.querySelectorAll('[data-block]')) b.setAttribute('aria-pressed', String(tool === 'put' && b.dataset.block === block));
  }
  const tools = segmented([['put', 'Metti'], ['take', 'Togli']], tool, (t) => { tool = t; draw(); }, 'Che cosa fa il clic');
  const pick = (id) => () => {
    block = id;
    tool = 'put';
    tools.set('put');
    draw();
  };
  const cell = (id, label, src) => h('button.block', { type: 'button', 'data-block': id, title: label, 'aria-label': label, onclick: pick(id) }, h('img', { src, alt: '' }));
  fill(picks,
    h('section', h('h3', 'Già pronti'), h('div.ready', Object.entries(READY).map(([id, [label, , [a, b]]]) => h('button.block.wide', { type: 'button', 'data-block': id, onclick: pick(id) }, h('img', { src: blockIcon(a), alt: '' }), h('img', { src: blockIcon(b), alt: '' }), h('span', label))))),
    BOXES.map(([title, list]) => h('section', h('h3', title), h('div.grid', list.map((id) => cell(id, blockName(id), blockIcon(id)))))));

  const keys = (e) => {
    if (document.querySelector('dialog[open]') || e.target.matches('input, textarea')) return;
    const key = e.key.toLowerCase();
    if ((e.ctrlKey || e.metaKey) && key === 'z') step(...(e.shiftKey ? [next, past] : [past, next]));
    else if ((e.ctrlKey || e.metaKey) && key === 'y') step(next, past);
    else return;
    e.preventDefault();
  };

  let saved = false;
  async function save() {
    land.edits = [...cells].map(([k, name]) => [...k.split(',').map(Number), name]);
    const empty = !land.edits.length && !land.world && !land.grow;
    try {
      await saveLand(profile, empty ? null : land);
      saved = true;
      shut();
      toast('Isola salvata.');
      scene.greet();
    } catch (e) {
      failed('Isola non salvata')(e);
    }
  }
  async function reset() {
    if (!(await confirm('Ricominciare da capo?', 'Tolgo tutto quello che hai costruito e la terra che hai aggiunto. L’isola torna com’era appena nata.', 'Ricomincia', { danger: true }))) return;
    past.push({ undo: [...cells].map(([k, name]) => [k, name]), land: { ...land } });
    cells.clear();
    Object.assign(land, { grow: 0, world: null });
    next.length = 0;
    rebuild();
    draw();
  }

  const shut = openSheet('Costruisci', {
    body: [
      h('div.row.between', tools, h('div.row', undoButton, redoButton)),
      chosen,
      h('div.field', h('div.row.between', h('span.label', 'Grandezza'), h('div.row', size, tighter, wider))),
      picks,
      h('div.row.between', h('p.hint', 'Trascina per girare, rotella per avvicinarti, Maiusc e trascina per spostarti.'), button('Ricomincia', { icon: 'trash', kind: 'small', onclick: reset })),
    ],
    footer: [button('Annulla', { onclick: closeSheet }), button('Salva isola', { kind: 'go', onclick: save })],
    close: () => {
      removeEventListener('keydown', keys);
      scene.stopBuilding();
      const made = past.length;
      if (saved || !made) return;
      // Uscire per sbaglio non deve buttare via il lavoro.
      land.edits = [...cells].map(([k, name]) => [...k.split(',').map(Number), name]);
      const lost = land;
      toast('Le modifiche all’isola non sono state salvate.', { time: 15000, action: { label: 'Salvale', run: () => saveLand(profile, lost).then(() => toast('Isola salvata.'), failed('Isola non salvata')) } });
    },
  });
  addEventListener('keydown', keys);
  scene.startBuilding(hands);
  show();
  draw();
}

/** Salva la ricetta di un'isola e lo fa sapere a tutti. */
export async function saveLand(profile, land) {
  const updated = await invoke('land_save', { id: profile.id, land });
  remember(updated, land || {});
  state.profiles = state.profiles.map((p) => (p.id === updated.id ? updated : p));
  emit('profiles');
  if (updated.id === state.active) emit('active');
  return updated;
}
