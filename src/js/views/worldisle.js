// L'isola presa da un mondo vero: farla la prima volta e tenerla aggiornata.

import { invoke } from '../api.js';
import { scene } from '../scene.js';
import { state } from '../state.js';
import { landOf, load } from '../world/lands.js';
import { saveLand } from './build.js';

/** Quanti blocchi di mondo si prendono all'inizio, per lato. */
const SIZE = 29;

/** Taglia un pezzo di mondo e lo fa diventare l'isola. Senza `at` sceglie dove si è vissuto di più. */
export async function islandFromWorld(profile, world, at = null) {
  await load(profile, invoke);
  const old = landOf(profile);
  const same = old?.world?.folder === world.folder && (!at || (old.world.x === at[0] && old.world.z === at[1]));
  const cut = await invoke('land_cut', { id: profile.id, folder: world.folder, at, size: same ? old.world.n : SIZE });
  // I blocchi messi a mano restano solo se il posto è lo stesso.
  return saveLand(profile, { grow: 0, world: { ...cut, folder: world.folder }, edits: same ? old.edits : [] });
}

/** Dopo aver giocato la casa può essere cambiata: si riprende lo stesso pezzo di mondo. */
export async function refreshIsland(id) {
  const profile = state.profiles.find((p) => p.id === id);
  if (!profile?.land || scene.building) return;
  await load(profile, invoke);
  const land = landOf(profile);
  if (!land?.world) return;
  const { folder, x, z, n, grid } = land.world;
  const cut = await invoke('land_cut', { id, folder, at: [x, z], size: n });
  if (cut.grid !== grid) await saveLand(profile, { ...land, world: { ...cut, folder } });
}
