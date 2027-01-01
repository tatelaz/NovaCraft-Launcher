// I blocchi di Minecraft visti da qui: di ognuno il materiale (disegnato da noi, non
// ci sono le immagini del gioco) e la forma. Servono all'isola presa da un mondo vero,
// a chi costruisce sull'isola e ai colori della mappa.

import { MATERIALS, materialId, PAINT } from './islands.js';

const { hex, shade, speckle, twoTone, capped, log, planks, bricks, glowing } = PAINT;

const WOODS = {
  oak: [0xb8945f, 0x6f5233, 0x4b9c3a], spruce: [0x82613a, 0x4a3524, 0x2f6b51], birch: [0xd7c185, 0xdedad0, 0x6fa84a], jungle: [0xb88764, 0x5a4a1f, 0x3c9a2a],
  acacia: [0xba6337, 0x6b6359, 0x6d9c33], dark_oak: [0x4f3218, 0x3b2a17, 0x3f8230], mangrove: [0x7e3a34, 0x54432a, 0x5a9a35], cherry: [0xe8bdb6, 0x4b2f3a, 0xf7a8c9],
  pale_oak: [0xe6dcd8, 0x5a4f4d, 0x77806f], bamboo: [0xd6b84a, 0x8fa33a, 0x5fa63a], crimson: [0x7e3a56, 0x6b2340, 0xa01f2c], warped: [0x398382, 0x2f5a5e, 0x17908a],
};
const DYES = {
  white: 0xe9ecec, light_gray: 0x9d9d97, gray: 0x474f52, black: 0x1d1d21, brown: 0x835432, red: 0xb02e26, orange: 0xf07613, yellow: 0xf8c527,
  lime: 0x70b919, green: 0x5e7c16, cyan: 0x158991, light_blue: 0x3aafd9, blue: 0x3c44aa, purple: 0x8932b8, magenta: 0xc74ebd, pink: 0xed8dac,
};
/** Nome (senza forma) -> colore, e se serve come dipingerlo. */
const PLAIN = {
  grass_block: [0x6cc04a, (c) => capped(c, 0x9a6b43)], dirt: [0x9a6b43, (c) => twoTone(c, 0x835936, 0.25)], coarse_dirt: [0x7d5c3c], rooted_dirt: [0x8f6b4a], podzol: [0x7a5a2c, (c) => capped(c, 0x9a6b43)],
  mycelium: [0x9b7fa6, (c) => capped(c, 0x8a6048)], dirt_path: [0xb8925c, (c) => capped(c, 0x9a6b43, 1)], farmland: [0x6e4a2b], mud: [0x3c3a3e], packed_mud: [0x8e6b50], clay: [0xa1a7b3], moss_block: [0x5a7a2e], pale_moss_block: [0x6f776a],
  stone: [0x8d929c, (c) => twoTone(c, 0x7b808b, 0.3)], smooth_stone: [0xa0a4ab], cobblestone: [0x9da2aa, (c) => twoTone(c, 0x777c86, 0.42, 0.1)], mossy_cobblestone: [0x7f8f6a, (c) => twoTone(c, 0x777c86, 0.42)],
  granite: [0x9f6b58], diorite: [0xc6c6c9, (c) => twoTone(c, 0x97979c, 0.3)], andesite: [0x888a8b], deepslate: [0x505055, (c) => twoTone(c, 0x434349, 0.35)], tuff: [0x6c6d66], calcite: [0xdfe0dc], dripstone_block: [0x866b5c],
  gravel: [0x86807e, (c) => twoTone(c, 0x6d6765, 0.4)], sand: [0xf0d79a], red_sand: [0xdc8a4c], sandstone: [0xe0cf9a, (c) => layered(c)], red_sandstone: [0xc8692c, (c) => layered(c)], bedrock: [0x4a4a4a, (c) => twoTone(c, 0x2c2c2c, 0.4)],
  snow: [0xf7fbff], snow_block: [0xf4f9ff], powder_snow: [0xf4f9ff], ice: [0xa9d9f7], packed_ice: [0x8db4f0], blue_ice: [0x74a7f5], obsidian: [0x2a2140, (c) => twoTone(c, 0x40306a, 0.18, 0.12)], crying_obsidian: [0x35206a],
  netherrack: [0x8d3b3a, (c) => twoTone(c, 0x6f2a2d, 0.35, 0.14)], soul_sand: [0x54402f], soul_soil: [0x4a3a2e], basalt: [0x55555b], smooth_basalt: [0x4a4a50], blackstone: [0x3b3540], crimson_nylium: [0xb52f38, (c) => capped(c, 0x7c3233)], warped_nylium: [0x2b8a7e, (c) => capped(c, 0x7c3233)],
  nether_wart_block: [0xa01f2c], warped_wart_block: [0x17908a], end_stone: [0xe5e3a8], purpur_block: [0xb283b6, (c) => bricks(c, 0.84)], purpur_pillar: [0xb58ab9], prismarine: [0x63a596], dark_prismarine: [0x355f50],
  bricks: [0xa0584a, (c) => bricks(c)], stone_bricks: [0x868a90, (c) => bricks(c, 0.8)], mossy_stone_bricks: [0x76836a, (c) => bricks(c, 0.8)], chiseled_stone_bricks: [0x868a90, (c) => bricks(c, 0.8)], mud_bricks: [0x8f6b50, (c) => bricks(c, 0.84)], nether_bricks: [0x33181d, (c) => bricks(c)], red_nether_bricks: [0x4e0a0c, (c) => bricks(c)],
  deepslate_bricks: [0x4a4a4f, (c) => bricks(c)], deepslate_tiles: [0x39393d, (c) => bricks(c)], end_stone_bricks: [0xdde0a5, (c) => bricks(c, 0.86)], quartz_block: [0xece7e0], smooth_quartz: [0xece7e0], quartz_bricks: [0xeae5dd, (c) => bricks(c, 0.88)], quartz_pillar: [0xece7e0], polished_blackstone_bricks: [0x36323b, (c) => bricks(c)],
  coal_ore: [0x8d929c, (c) => ore(c, 0x2a2a2c)], iron_ore: [0x8d929c, (c) => ore(c, 0xd8a987)], copper_ore: [0x8d929c, (c) => ore(c, 0xd9734a)], gold_ore: [0x8d929c, (c) => ore(c, 0xf7d43b)], diamond_ore: [0x8d929c, (c) => ore(c, 0x5decf5)], emerald_ore: [0x8d929c, (c) => ore(c, 0x2ddc6f)], lapis_ore: [0x8d929c, (c) => ore(c, 0x2d55c9)], redstone_ore: [0x8d929c, (c) => ore(c, 0xf02020)],
  coal_block: [0x19191b], iron_block: [0xdcdcdc], gold_block: [0xf6d23c], diamond_block: [0x62e2dc], emerald_block: [0x2cc75a], lapis_block: [0x24479c], redstone_block: [0xb01c07], netherite_block: [0x443f42], copper_block: [0xc06b4f], amethyst_block: [0x8661bf],
  bookshelf: [0xa5743c, () => shelf], crafting_table: [0x9a6a3c, () => framed(0x9a6a3c, 0x5e3d20)], furnace: [0x7f8287, () => framed(0x7f8287, 0x3c3d40)], blast_furnace: [0x6a6b70, () => framed(0x6a6b70, 0x35363a)], smoker: [0x6f5a40, () => framed(0x6f5a40, 0x35302a)], barrel: [0x8a6536, () => framed(0x8a6536, 0x5a3f20)],
  chest: [0xa8752b, () => framed(0xa8752b, 0x3b2a14)], ender_chest: [0x2b3a3d, () => framed(0x2b3a3d, 0x14b38a)], note_block: [0x7a4f36], jukebox: [0x7a4f36], tnt: [0xd23b2a, () => framed(0xd23b2a, 0xece6e0)], hay_block: [0xc9a51a, (c) => layered(c)], melon: [0x76a32a], pumpkin: [0xd57d1d], carved_pumpkin: [0xd57d1d], sponge: [0xc6c24a], slime_block: [0x72bf5f], honey_block: [0xf0a52e],
  bone_block: [0xdedac2], cactus: [0x4f9e4b], brown_mushroom_block: [0xa57a58], red_mushroom_block: [0xd5453c, (c) => twoTone(c, 0xf6e9e2, 0.12)], mushroom_stem: [0xeee4d3], terracotta: [0x985e44], respawn_anchor: [0x3a1d66, () => framed(0x2a2140, 0xa45cf0)], beacon: [0x9fe8e4], lodestone: [0x9b9da3], target: [0xe5c9bb, () => framed(0xe5c9bb, 0xd23b2a)],
};
/** Quelli che fanno luce: colore, colore più chiaro, portata. */
const SHINY = {
  glowstone: [0xf0b65a, 0xffeaa0, 6], sea_lantern: [0xb5d6ce, 0xeafff9, 6], shroomlight: [0xf09a4a, 0xffd9a0, 6], jack_o_lantern: [0xd57d1d, 0xffd65a, 6], redstone_lamp: [0x8a5a34, 0xf0c98a, 3], magma_block: [0x8a3a14, 0xff9a3c, 2.5],
  ochre_froglight: [0xf3e6a2, 0xfffbe0, 6], verdant_froglight: [0xd5edc8, 0xf6fff0, 6], pearlescent_froglight: [0xe9d5e3, 0xfff3fc, 6], copper_bulb: [0xc06b4f, 0xffd08a, 5],
};
const LIKE = { short_dry_grass: 'dead_bush', tall_dry_grass: 'dead_bush', bush: 'fern', grass: 'short_grass' };

function layered(base) {
  const c = hex(base);
  return (f, u, v, r) => shade(c, v % 3 === 0 && f !== 1 && f !== 2 ? 0.9 : 0.97 + r() * 0.06);
}
function ore(rock, gem) {
  const a = hex(rock);
  const b = hex(gem);
  return (f, u, v, r) => ((u * 5 + v * 3) % 7 < 2 && u > 0 && u < 7 && v > 0 && v < 7 ? shade(b, 0.92 + r() * 0.12) : shade(a, 0.92 + r() * 0.14));
}
function framed(base, trim) {
  const a = hex(base);
  const b = hex(trim);
  return (f, u, v, r) => shade(u === 0 || u === 7 || v === 0 || v === 7 || (v === 4 && f !== 1 && f !== 2) ? b : a, 0.94 + r() * 0.1);
}
const SPINES = [0xb0302a, 0x3f7a3a, 0x35508f, 0x8a6a2c];
const shelf = (f, u, v, r) => (f === 1 || f === 2 || v % 4 === 0 ? shade(hex(0xb8945f), 0.95 + r() * 0.08) : shade(hex(SPINES[(u + v * 3) % 4]), 0.85 + r() * 0.2));
/** Il vetro: bordo quasi pieno, centro trasparente. */
const pane = (base) => (f, u, v) => [...hex(base), u === 0 || u === 7 || v === 0 || v === 7 ? 0.55 : u === v || u === v + 1 ? 0.12 : 0];

const wood = (name) => Object.keys(WOODS).sort((a, b) => b.length - a.length).find((w) => name.startsWith(w) || name.startsWith(`stripped_${w}`));
const dye = (name) => Object.keys(DYES).sort((a, b) => b.length - a.length).find((d) => name.startsWith(`${d}_`));

/** Il colore di fondo di un blocco: lo usano i materiali e la mappa. */
const colours = new Map();
export function colourOf(name) {
  if (!colours.has(name)) colours.set(name, guess(name));
  return colours.get(name);
}
function guess(name) {
  if (PLAIN[name]) return PLAIN[name][0];
  if (SHINY[name]) return SHINY[name][0];
  if (/water|kelp|seagrass|bubble/.test(name)) return 0x3f8fdc;
  if (name.includes('lava')) return 0xf2701d;
  const w = wood(name);
  if (w) {
    if (/leaves|sapling|propagule/.test(name)) return WOODS[w][2];
    if (/_log|_stem|_wood|_hyphae/.test(name) && !name.startsWith('stripped')) return WOODS[w][1];
    return WOODS[w][0];
  }
  if (/leaves|vine|grass|fern|azalea|lily_pad|sugar_cane|bush|crop|wheat|carrots|potatoes|beetroots|sapling/.test(name)) return name === 'wheat' ? 0xc9a83a : 0x4b9c3a;
  const d = dye(name);
  if (d) {
    const c = DYES[d];
    return name.endsWith('terracotta') ? mix(c, 0x985e44, 0.5) : c;
  }
  for (const [part, c] of [['deepslate', 0x505055], ['tuff', 0x6c6d66], ['copper', 0xc06b4f], ['blackstone', 0x3b3540], ['sandstone', 0xe0cf9a], ['quartz', 0xece7e0], ['prismarine', 0x63a596], ['nether', 0x5a1f25], ['purpur', 0xb283b6], ['end_stone', 0xdde0a5], ['brick', 0xa0584a], ['moss', 0x5a7a2e], ['snow', 0xf7fbff], ['ice', 0xa9d9f7], ['mud', 0x6a5648], ['coral', 0xf26fa2], ['mushroom', 0xa57a58], ['iron', 0xc9c9cc], ['gold', 0xf6d23c], ['wool', 0xe9ecec], ['glass', 0xcfe8f0], ['ore', 0x8d929c], ['stone', 0x8d929c], ['dirt', 0x9a6b43], ['sand', 0xf0d79a], ['leaf', 0xa9743c], ['petals', 0xffc4db], ['lucky', 0xf7c52b]]) if (name.includes(part)) return c;
  // Un blocco di una mod che non conosco: un colore tutto suo, sempre lo stesso.
  let h = 7;
  for (const ch of name) h = (h * 31 + ch.charCodeAt(0)) >>> 0;
  return mix([0x8d929c, 0x9a6b43, 0x7f8f6a, 0x86807e, 0x9f6b58][h % 5], DYES[Object.keys(DYES)[h % 16]], 0.3);
}
const mix = (a, b, t) => [16, 8, 0].reduce((s, k) => s | (Math.round(((a >> k) & 255) * (1 - t) + ((b >> k) & 255) * t) << k), 0);

/** Il materiale di un blocco intero, creato la prima volta che serve. */
function mat(name) {
  return materialId(`mc:${name}`, () => {
    const c = colourOf(name);
    if (SHINY[name]) return { light: SHINY[name][2], paint: glowing(c, SHINY[name][1], 0.4, 0.95) };
    if (PLAIN[name]) return { paint: (PLAIN[name][1] || speckle)(c, 0.1) };
    const w = wood(name);
    if (w && /_log|_stem|_wood|_hyphae|bamboo_block/.test(name)) return { paint: log(c, WOODS[w][0]) };
    if (/leaves/.test(name)) return { paint: twoTone(c, mix(c, 0xffffff, 0.18), 0.38, 0.14) };
    if (w) return { paint: planks(c) };
    if (/brick|tile/.test(name)) return { paint: bricks(c, 0.8) };
    if (/_ore$/.test(name)) return { paint: PLAIN[name.replace('deepslate_', '').replace('nether_', '')]?.[1]?.(name.startsWith('deepslate') ? 0x505055 : name.startsWith('nether') ? 0x8d3b3a : 0x8d929c) || speckle(c) };
    return { paint: speckle(c, 0.09) };
  });
}
/** Porte e botole: con la cornice, se no si confonderebbero col muro. */
const door = (base) => materialId(`porta:${base}`, () => {
  const c = base === 'iron' ? 0xd2d2d2 : colourOf(`${base}_planks`);
  return { paint: framed(mix(c, 0x000000, 0.12), mix(c, 0x000000, 0.45)) };
});
const glass = (name) => materialId(`vetro:${name}`, () => ({ clear: true, paint: pane(DYES[dye(name)] ?? 0xdff3f8) }));
const own = (id) => MATERIALS.findIndex((m) => m?.id === id);
const FLOWERS = { dandelion: 'floweryellow', sunflower: 'floweryellow', poppy: 'flowerred', rose_bush: 'flowerred', red_tulip: 'flowerred' };

/**
 * Come si disegna un blocco: `{ solid }` se riempie la cella, `{ boxes }` se è più
 * piccolo (misure da 0 a 1 dentro alla cella), `{}` se non si vede.
 * Il nome può avere le proprietà: "oak_stairs[facing=north,half=bottom]".
 */
const shapes = new Map();
export function shapeOf(full) {
  if (!shapes.has(full)) shapes.set(full, shape(full));
  return shapes.get(full);
}
function shape(full) {
  const [name0, rest] = full.split('[');
  const name = LIKE[name0] || name0;
  const p = Object.fromEntries((rest || '').replace(']', '').split(',').filter(Boolean).map((s) => s.split('=')));
  const box = (m, ...at) => [...at, m];
  if (/^(air|cave_air|void_air|light|barrier|structure_void|tripwire|redstone_wire|bubble_column)$/.test(name)) return name === 'bubble_column' ? { solid: own('water') } : {};
  if (/^(water|seagrass|tall_seagrass|kelp|kelp_plant)$/.test(name)) return { solid: own('water') };
  if (name === 'lava') return { solid: own('lava') };
  if (/glass_pane|iron_bars/.test(name)) return { boxes: arms(name === 'iron_bars' ? mat('gray_wool') : glass(name), p, 0.06, 1) };
  if (/glass$/.test(name)) return { solid: glass(name) };

  const base = name.replace(/_(stairs|slab|wall|fence_gate|fence|trapdoor|door|carpet|button|pressure_plate|wall_sign|hanging_sign|sign|wall_banner|banner|wall_torch|bed|candle|shulker_box|wall_hanging_sign|shelf)$/, '');
  const kind = name.slice(base.length + 1);
  const m = () => mat(material(base, kind));
  const front = { north: [0, 0, 0, 1, 1, 0.19], south: [0, 0, 0.81, 1, 1, 1], west: [0, 0, 0, 0.19, 1, 1], east: [0.81, 0, 0, 1, 1, 1] };
  switch (kind) {
    case 'slab':
      return p.type === 'double' ? { solid: m() } : { boxes: [p.type === 'top' ? box(m(), 0, 0.5, 0, 1, 1, 1) : box(m(), 0, 0, 0, 1, 0.5, 1)] };
    case 'stairs': {
      const up = p.half === 'top';
      const half = { north: [0, 0, 1, 0.5], south: [0, 0.5, 1, 1], west: [0, 0, 0.5, 1], east: [0.5, 0, 1, 1] }[p.facing || 'north'];
      return { boxes: [box(m(), 0, up ? 0.5 : 0, 0, 1, up ? 1 : 0.5, 1), box(m(), half[0], up ? 0 : 0.5, half[1], half[2], up ? 0.5 : 1, half[3])] };
    }
    case 'wall':
      return { boxes: [box(m(), 0.25, 0, 0.25, 0.75, 1, 0.75), ...arms(m(), p, 0.18, 0.85)] };
    case 'fence':
      return { boxes: [box(m(), 0.37, 0, 0.37, 0.63, 1, 0.63), ...arms(m(), p, 0.07, 0.9, 0.55)] };
    case 'fence_gate':
      return { boxes: [/north|south/.test(p.facing) ? box(m(), 0, 0.3, 0.42, 1, 0.95, 0.58) : box(m(), 0.42, 0.3, 0, 0.58, 0.95, 1)] };
    case 'door': {
      const turn = { north: 'south', south: 'north', west: 'east', east: 'west' };
      const side = p.open === 'true' ? { north: 'west', south: 'east', west: 'south', east: 'north' }[p.facing] : turn[p.facing];
      return { boxes: [box(door(base), ...(front[side] || front.south))] };
    }
    case 'trapdoor':
      return { boxes: [p.open === 'true' ? box(door(base), ...(front[{ north: 'south', south: 'north', west: 'east', east: 'west' }[p.facing]] || front.south)) : p.half === 'top' ? box(door(base), 0, 0.81, 0, 1, 1, 1) : box(door(base), 0, 0, 0, 1, 0.19, 1)] };
    case 'carpet':
      return { boxes: [box(m(), 0, 0, 0, 1, 0.07, 1)] };
    case 'bed':
      return { boxes: [box(m(), 0, 0.2, 0, 1, 0.56, 1), box(mat('oak_planks'), 0.02, 0, 0.02, 0.98, 0.2, 0.98)] };
    case 'pressure_plate':
      return { boxes: [box(m(), 0.08, 0, 0.08, 0.92, 0.06, 0.92)] };
    case 'shulker_box':
      return { solid: m() };
    case 'shelf':
      return { boxes: [box(m(), ...(front[p.facing] || front.north))] };
    case 'sign':
    case 'hanging_sign':
      return { boxes: [box(m(), 0.45, 0, 0.45, 0.55, 0.5, 0.55), box(m(), 0.05, 0.5, 0.44, 0.95, 1, 0.56)] };
    case 'wall_sign':
    case 'wall_banner':
      return { boxes: [box(m(), ...{ north: [0.05, 0.25, 0.9, 0.95, 0.8, 1], south: [0.05, 0.25, 0, 0.95, 0.8, 0.1], west: [0.9, 0.25, 0.05, 1, 0.8, 0.95], east: [0, 0.25, 0.05, 0.1, 0.8, 0.95] }[p.facing || 'north'])] };
    case 'banner':
      return { boxes: [box(mat('oak_planks'), 0.46, 0, 0.46, 0.54, 1.8, 0.54), box(m(), 0.15, 0.2, 0.54, 0.85, 1.8, 0.6)] };
    case 'button':
      return {};
    case 'candle':
      return { boxes: [box(m(), 0.44, 0, 0.44, 0.56, 0.4, 0.56)] };
    default:
  }
  if (/torch$/.test(name)) return { boxes: [box(mat('oak_planks'), 0.44, 0, 0.44, 0.56, 0.5, 0.56), box(own('lantern'), 0.42, 0.5, 0.42, 0.58, 0.68, 0.58)] };
  if (/lantern$/.test(name) && !SHINY[name]) return { boxes: [box(own('lantern'), 0.3, 0.05, 0.3, 0.7, 0.55, 0.7), box(mat('gray_wool'), 0.36, 0.55, 0.36, 0.64, 0.66, 0.64)] };
  if (/campfire$/.test(name)) return { boxes: [box(mat('oak_log'), 0.05, 0, 0.05, 0.95, 0.35, 0.95), box(own('lantern'), 0.25, 0.35, 0.25, 0.75, 0.7, 0.75)] };
  if (/(^|_)fire$/.test(name)) return { boxes: [box(own('lava'), 0.2, 0, 0.2, 0.8, 0.8, 0.8)] };
  if (name === 'nether_portal') return { boxes: [p.axis === 'z' ? box(own('portal'), 0.35, 0, 0, 0.65, 1, 1) : box(own('portal'), 0, 0, 0.35, 1, 1, 0.65)] };
  if (name === 'end_rod') return { boxes: [box(mat('sea_lantern'), 0.42, 0, 0.42, 0.58, 1, 0.58)] };
  if (name === 'snow') return { boxes: [box(own('snowblock'), 0, 0, 0, 1, Math.min(1, (+p.layers || 1) / 8), 1)] };
  if (/chest$/.test(name)) return { boxes: [box(mat(name === 'trapped_chest' ? 'chest' : name), 0.06, 0, 0.06, 0.94, 0.88, 0.94)] };
  if (/^(short_grass|tall_grass|fern|large_fern|warped_roots|crimson_roots|nether_sprouts|sweet_berry_bush|hanging_roots|spore_blossom|firefly_bush)$/.test(name)) return { boxes: tufts(own('stalk'), p.half === 'upper' ? 0.5 : 0.62) };
  if (name === 'dead_bush') return { boxes: tufts(own('deadbush'), 0.6) };
  if (/^(wheat|carrots|potatoes|beetroots|torchflower_crop|pitcher_crop)$/.test(name)) return { boxes: tufts(name === 'wheat' ? mat('hay_block') : own('stalk'), 0.7) };
  if (name === 'sugar_cane' || name === 'bamboo') return { boxes: [box(own('stalk'), 0.4, 0, 0.4, 0.6, 1, 0.6), box(own('stalk'), 0.12, 0, 0.6, 0.28, 1, 0.76)] };
  if (/sapling|propagule/.test(name)) return { boxes: [box(mat('oak_log'), 0.45, 0, 0.45, 0.55, 0.3, 0.55), box(mat(`${wood(name) || 'oak'}_leaves`), 0.2, 0.3, 0.2, 0.8, 0.85, 0.8)] };
  if (/leaf_litter|petals|wildflowers/.test(name)) return { boxes: [[0.08, 0.1], [0.5, 0.2], [0.25, 0.6], [0.65, 0.62]].map(([x, z]) => box(own(name === 'pink_petals' ? 'petal' : name === 'wildflowers' ? 'floweryellow' : 'deadbush'), x, 0, z, x + 0.28, 0.04, z + 0.28)) };
  if (/^(dandelion|poppy|blue_orchid|allium|azure_bluet|.*_tulip|oxeye_daisy|cornflower|lily_of_the_valley|wither_rose|torchflower|sunflower|lilac|rose_bush|peony|closed_eyeblossom|open_eyeblossom|pitcher_plant|cactus_flower)$/.test(name)) {
    const petal = FLOWERS[name] ? own(FLOWERS[name]) : /pink|peony|allium|lilac/.test(name) ? own('petal') : /corn|orchid/.test(name) ? mat('light_blue_wool') : own('flowerwhite');
    return { boxes: [box(own('stalk'), 0.45, 0, 0.45, 0.55, 0.5, 0.55), box(petal, 0.33, 0.5, 0.33, 0.67, 0.74, 0.67)] };
  }
  if (/^(red|brown)_mushroom$/.test(name)) return { boxes: [box(own('stem'), 0.42, 0, 0.42, 0.58, 0.3, 0.58), box(own(name.startsWith('red') ? 'redcap' : 'browncap'), 0.25, 0.3, 0.25, 0.75, 0.52, 0.75)] };
  if (/^(lily_pad)$/.test(name)) return { boxes: [box(own('stalk'), 0.1, 0, 0.1, 0.9, 0.05, 0.9)] };
  if (/rail$/.test(name)) return { boxes: [box(mat('gray_wool'), 0.12, 0, 0, 0.22, 0.09, 1), box(mat('gray_wool'), 0.78, 0, 0, 0.88, 0.09, 1), box(mat('oak_planks'), 0.05, 0, 0.4, 0.95, 0.05, 0.6)] };
  if (name === 'ladder' || /vine|glow_lichen|sculk_vein/.test(name)) {
    const m1 = name === 'ladder' ? mat('oak_planks') : own('leaves');
    const sides = name === 'ladder' ? [{ north: 'south', south: 'north', west: 'east', east: 'west' }[p.facing] || 'north'] : ['north', 'south', 'east', 'west'].filter((s) => p[s] === 'true');
    const thin = { north: [0.05, 0, 0, 0.95, 1, 0.07], south: [0.05, 0, 0.93, 0.95, 1, 1], west: [0, 0, 0.05, 0.07, 1, 0.95], east: [0.93, 0, 0.05, 1, 1, 0.95] };
    return { boxes: sides.map((s) => box(m1, ...thin[s])) };
  }
  if (name === 'cactus') return { boxes: [box(own('cactus'), 0.06, 0, 0.06, 0.94, 1, 0.94)] };
  if (/^(chain|iron_chain|lightning_rod|pointed_dripstone|conduit|sea_pickle)$/.test(name)) return { boxes: [box(mat(name === 'pointed_dripstone' ? 'dripstone_block' : 'gray_wool'), 0.4, 0, 0.4, 0.6, 1, 0.6)] };
  if (/^(flower_pot|potted_)/.test(name)) return { boxes: [box(mat('terracotta'), 0.32, 0, 0.32, 0.68, 0.36, 0.68), ...(name === 'flower_pot' ? [] : [box(own('stalk'), 0.4, 0.36, 0.4, 0.6, 0.8, 0.6)])] };
  if (/^(anvil|chipped_anvil|damaged_anvil|grindstone|stonecutter|enchanting_table|brewing_stand|cauldron|water_cauldron|composter|lectern|hopper|bell|decorated_pot|cake|daylight_detector|sculk_sensor)$/.test(name)) {
    const m1 = /composter|lectern/.test(name) ? mat('oak_planks') : name === 'enchanting_table' ? mat('obsidian') : name === 'cake' ? own('snowblock') : name === 'decorated_pot' ? mat('terracotta') : mat('gray_concrete');
    return { boxes: [box(m1, 0.06, 0, 0.06, 0.94, /table|detector|sensor|cake/.test(name) ? 0.6 : 0.95, 0.94)] };
  }
  if (/lever|tripwire_hook|repeater|comparator|frogspawn|head$|skull$|amethyst_(bud|cluster)/.test(name)) return {};
  return { solid: mat(name) };
}
/** Da "oak" (di oak_stairs) al blocco da cui prende il disegno. */
function material(base, kind) {
  if (['carpet', 'bed', 'banner', 'wall_banner', 'candle', 'shulker_box'].includes(kind)) return `${base}_wool`;
  if (WOODS[base]) return `${base}_planks`;
  if (/^(brick|stone_brick|mossy_stone_brick|mud_brick|nether_brick|red_nether_brick|deepslate_brick|deepslate_tile|end_stone_brick|quartz_brick|polished_blackstone_brick|prismarine_brick|tuff_brick)$/.test(base)) return `${base}s`;
  if (base === 'quartz' || base === 'purpur') return `${base}_block`;
  return base === 'iron' ? 'iron_block' : base;
}
/** I bracci di muretti, staccionate e vetri, verso i vicini a cui sono attaccati. */
function arms(m, p, thick, tall, low = 0) {
  const a = 0.5 - thick;
  const b = 0.5 + thick;
  const yes = (s) => p[s] && p[s] !== 'false' && p[s] !== 'none';
  const out = [];
  if (yes('north')) out.push([a, low, 0, b, tall, 0.5, m]);
  if (yes('south')) out.push([a, low, 0.5, b, tall, 1, m]);
  if (yes('west')) out.push([0, low, a, 0.5, tall, b, m]);
  if (yes('east')) out.push([0.5, low, a, 1, tall, b, m]);
  if (!out.length && !low) out.push([a, 0, a, b, tall, b, m]);
  return out;
}
const tufts = (m, tall) => [[0.2, 0.25, 1], [0.6, 0.35, 0.8], [0.38, 0.68, 0.62], [0.74, 0.74, 0.9]].map(([x, z, k]) => [x, 0, z, x + 0.12, tall * k, z + 0.12, m]);

/** Si può camminarci sopra e ci si può nascondere dietro. */
export const isSolid = (id) => !!id && !MATERIALS[id].fluid;
