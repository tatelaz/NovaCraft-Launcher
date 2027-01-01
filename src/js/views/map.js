// La mappa di un mondo vista dall'alto, senza aprire il gioco. Da qui si sceglie anche
// quale pezzo di mondo far diventare la propria isola.

import { image, invoke } from '../api.js';
import { active, emit } from '../state.js';
import { button, failed, h, toast } from '../ui/dom.js';
import { colourOf } from '../world/blocks.js';
import { landOf } from '../world/lands.js';
import { islandFromWorld } from './worldisle.js';

const TILE = 512;
const LINES = [250, 500, 1000];

export function worldMap(page, { world }) {
  const p = active();
  const canvas = h('canvas.map', { tabIndex: 0, 'aria-label': `Mappa di ${world.name}` });
  const where = h('output.where');
  const wait = h('p.map-wait', 'Guardo il mondo…');
  const put = button('Fai qui la mia isola', { icon: 'spark', kind: 'go', disabled: true, title: 'Prima clicca un punto della mappa' });
  page.append(h('section.view.wide', h('header.head',
    button('', { icon: 'back', title: 'Torna ai mondi', onclick: () => emit('go', 'worlds') }),
    h('h1', world.name),
    h('div.tools', button('Dove hai vissuto', { icon: 'compass', onclick: () => centre(home || [0, 0], Math.max(scale, 1)) }), put)),
  h('div.map-box', canvas, where, wait)));

  const ctx = canvas.getContext('2d', { alpha: false });
  const tiles = new Map(); // "rx,rz" -> null (in arrivo) | canvas
  let known = new Set();
  let home = null;
  let pin = null;
  let [cx, cz] = [0, 0];
  let scale = 1;
  let alive = true;
  let busy = 0;
  let frame = 0;

  const paint = () => {
    frame ||= requestAnimationFrame(() => {
      frame = 0;
      draw();
    });
  };
  function centre([x, z], s = scale) {
    [cx, cz, scale] = [x, z, s];
    paint();
  }
  const ratio = () => Math.min(2, devicePixelRatio || 1);
  function resize() {
    canvas.width = Math.round(canvas.clientWidth * ratio());
    canvas.height = Math.round(canvas.clientHeight * ratio());
    paint();
  }
  const toScreen = (x, z) => [canvas.width / 2 + (x - cx) * scale * ratio(), canvas.height / 2 + (z - cz) * scale * ratio()];
  const toWorld = (px, py) => [cx + (px * ratio() - canvas.width / 2) / scale / ratio(), cz + (py * ratio() - canvas.height / 2) / scale / ratio()];

  function draw() {
    if (!alive) return;
    const css = getComputedStyle(document.documentElement);
    ctx.fillStyle = css.getPropertyValue('--panel-2');
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.imageSmoothingEnabled = scale * ratio() < 1;
    const [x0, z0] = toWorld(0, 0);
    const [x1, z1] = toWorld(canvas.clientWidth, canvas.clientHeight);
    const wanted = [];
    for (let rz = Math.floor(z0 / TILE); rz <= Math.floor(z1 / TILE); rz++) {
      for (let rx = Math.floor(x0 / TILE); rx <= Math.floor(x1 / TILE); rx++) {
        const key = `${rx},${rz}`;
        if (!known.has(key)) continue;
        const tile = tiles.get(key);
        if (!tile) {
          if (tile === undefined) wanted.push([key, Math.hypot((rx + 0.5) * TILE - cx, (rz + 0.5) * TILE - cz)]);
          continue;
        }
        const [sx, sy] = toScreen(rx * TILE, rz * TILE);
        const size = TILE * scale * ratio();
        ctx.drawImage(tile, Math.floor(sx), Math.floor(sy), Math.ceil(size + 1), Math.ceil(size + 1));
      }
    }
    wanted.sort((a, b) => a[1] - b[1]).forEach(([key]) => fetchTile(key));
    if (home) flag(home, css.getPropertyValue('--go'), 'Casa');
    if (pin) flag(pin, '#ffffff', '');
    // Una linea per capire le distanze.
    const step = LINES.find((l) => l * scale > 60) || 2000;
    ctx.fillStyle = css.getPropertyValue('--ink');
    const r = ratio();
    ctx.fillRect(18 * r, canvas.height - 22 * r, step * scale * r, 4 * r);
    ctx.font = `600 ${13 * r}px "Rubik Variable", sans-serif`;
    ctx.fillText(`${step} blocchi`, 18 * r, canvas.height - 30 * r);
  }
  function flag([x, z], colour, text) {
    const [sx, sy] = toScreen(x + 0.5, z + 0.5);
    const r = ratio();
    ctx.fillStyle = '#10131f';
    ctx.fillRect(sx - 7 * r, sy - 7 * r, 14 * r, 14 * r);
    ctx.fillStyle = colour;
    ctx.fillRect(sx - 4 * r, sy - 4 * r, 8 * r, 8 * r);
    if (!text) return;
    ctx.font = `600 ${14 * r}px "Rubik Variable", sans-serif`;
    const w = ctx.measureText(text).width;
    ctx.fillStyle = '#10131f';
    ctx.fillRect(sx + 12 * r, sy - 11 * r, w + 14 * r, 22 * r);
    ctx.fillStyle = '#ffffff';
    ctx.fillText(text, sx + 19 * r, sy + 5 * r);
  }

  /** Un quadrato alla volta (due al massimo), cominciando dal centro. */
  async function fetchTile(key) {
    if (busy >= 2 || tiles.has(key)) return;
    busy++;
    tiles.set(key, null);
    try {
      const [rx, rz] = key.split(',');
      const res = await fetch(image('tile', p.id, world.folder, `${rx}.${rz}`, String(world.lastPlayed)));
      if (!res.ok) throw new Error(`mappa ${key}: ${res.status}`);
      const made = colour(await res.arrayBuffer());
      if (alive) tiles.set(key, made);
    } catch (e) {
      console.error(e); // resta vuoto: meglio un buco che una mappa ferma
    }
    busy--;
    // Non si tengono tutti: ognuno pesa un megabyte.
    if (tiles.size > 60) for (const k of [...tiles.keys()].slice(0, 12)) tiles.delete(k);
    paint();
  }

  async function start() {
    try {
      const atlas = await invoke('world_atlas', { id: p.id, folder: world.folder });
      if (!alive) return;
      known = new Set(atlas.tiles.map(([x, z]) => `${x},${z}`));
      home = atlas.home;
      const mine = landOf(p)?.world;
      if (mine && mine.folder === world.folder) pin = [mine.x, mine.z];
      wait.hidden = known.size > 0;
      if (!known.size) wait.textContent = 'Questo mondo è di un Minecraft troppo vecchio: so leggere quelli dalla 1.18 in poi.';
      centre(pin || home || [0, 0], 1.6);
    } catch (e) {
      failed('Mappa non disponibile')(e);
    }
  }

  let from = null;
  canvas.addEventListener('pointerdown', (e) => {
    from = { x: e.clientX, y: e.clientY, cx, cz };
    canvas.setPointerCapture(e.pointerId);
  });
  canvas.addEventListener('pointermove', (e) => {
    const [x, z] = toWorld(e.offsetX, e.offsetY);
    where.textContent = `X ${Math.floor(x)}, Z ${Math.floor(z)}`;
    if (from) centre([from.cx - (e.clientX - from.x) / scale, from.cz - (e.clientY - from.y) / scale]);
  });
  canvas.addEventListener('pointerup', (e) => {
    const still = from && Math.hypot(e.clientX - from.x, e.clientY - from.y) < 5;
    from = null;
    if (!still) return;
    pin = toWorld(e.offsetX, e.offsetY).map(Math.floor);
    put.disabled = false;
    put.title = '';
    paint();
  });
  canvas.addEventListener('wheel', (e) => {
    // Ci si avvicina al punto sotto il mouse.
    const [x, z] = toWorld(e.offsetX, e.offsetY);
    const s = Math.max(0.12, Math.min(12, scale * Math.exp(-e.deltaY * 0.0016)));
    centre([x + ((cx - x) * scale) / s, z + ((cz - z) * scale) / s], s);
  }, { passive: true });
  put.onclick = async () => {
    put.disabled = true;
    try {
      await islandFromWorld(p, world, pin);
      emit('go', 'home');
      toast('Ecco il tuo mondo. Con Costruisci puoi anche cambiarlo.');
    } catch (e) {
      put.disabled = false;
      failed('Isola non creata')(e);
    }
  };

  const watch = new ResizeObserver(resize);
  watch.observe(canvas);
  start();
  return () => {
    alive = false;
    watch.disconnect();
    cancelAnimationFrame(frame);
    tiles.clear();
  };
}

/** Dai blocchi ai colori: più chiaro dove il terreno sale, più scura l'acqua profonda. */
export function colour(buffer) {
  const view = new DataView(buffer);
  const len = view.getUint32(0, true);
  const names = new TextDecoder().decode(new Uint8Array(buffer, 4, len)).split('\n');
  const rgb = names.map((n) => {
    const c = n ? colourOf(n) : 0;
    return [(c >> 16) & 255, (c >> 8) & 255, c & 255];
  });
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = TILE;
  const ctx = canvas.getContext('2d');
  const img = ctx.createImageData(TILE, TILE);
  const base = 4 + len;
  const up = (i) => view.getInt16(base + i * 5 + 2, true);
  for (let i = 0; i < TILE * TILE; i++) {
    const id = view.getUint16(base + i * 5, true);
    if (!id) continue;
    const deep = view.getUint8(base + i * 5 + 4);
    const [x, z] = [i % TILE, (i / TILE) | 0];
    let k;
    if (deep) k = 1.08 - Math.min(24, deep) * 0.022;
    else {
      const slope = (z ? up(i) - up(i - TILE) : 0) + (x ? up(i) - up(i - 1) : 0);
      k = 0.93 + Math.max(-0.28, Math.min(0.24, slope * 0.075)) + ((x ^ z) & 1) * 0.012;
    }
    const c = rgb[id];
    img.data.set([c[0] * k, c[1] * k, c[2] * k, 255], i * 4);
  }
  ctx.putImageData(img, 0, 0);
  return canvas;
}
