// Lo stato del launcher e chi vuole sapere quando cambia.

import { invoke } from './api.js';

export const state = {
  settings: null,
  profiles: [],
  active: 'default',
  game: { status: 'idle', profileId: '', since: 0 },
  progress: { phase: 'check', done: 0, total: 0, speed: 0 },
  versions: [],
  systemRamMb: 0,
  dataDir: '',
  version: '',
};

const listeners = new Map();

export function on(name, fn) {
  if (!listeners.has(name)) listeners.set(name, new Set());
  listeners.get(name).add(fn);
  return () => listeners.get(name).delete(fn);
}

export function emit(name, data) {
  for (const fn of listeners.get(name) || []) fn(data);
}

export const active = () => state.profiles.find((p) => p.id === state.active) || state.profiles[0];

export function applyStore(store) {
  state.settings = store.settings;
  state.profiles = store.profiles;
  state.active = store.active;
}

const only = (from, keys) => Object.fromEntries(keys.map((k) => [k, from[k]]));

/** Si vede subito, e se non si riesce a salvare torna com'era. */
export async function saveSettings(patch) {
  const keys = Object.keys(patch);
  const before = only(state.settings, keys);
  state.settings = { ...state.settings, ...patch };
  emit('settings', patch);
  try {
    // Solo le voci cambiate: intanto può esserne stata toccata un'altra.
    state.settings = { ...state.settings, ...only(await invoke('save_settings', { patch }), keys) };
  } catch (e) {
    state.settings = { ...state.settings, ...before };
    emit('settings', before);
    throw e;
  }
}

export async function select(id) {
  if (id === state.active) return;
  state.active = id;
  emit('active');
  await invoke('select_profile', { id });
}

export async function updateProfile(id, patch) {
  const updated = await invoke('update_profile', { id, patch });
  state.profiles = state.profiles.map((p) => (p.id === id ? updated : p));
  emit('profiles');
  if (id === state.active) emit('active');
  return updated;
}

export async function reloadStore() {
  applyStore(await invoke('store_get'));
  emit('profiles');
  emit('active');
}

/** Le isole da mostrare: quelle per entrare nei propri server restano dietro le quinte. */
export const islands = () => state.profiles.filter((p) => !p.hidden);

export const profileOf = (id) => state.profiles.find((p) => p.id === id);

/** L'ultima versione stabile di Minecraft. */
export const latestRelease = () => state.versions.find((v) => v.kind === 'release')?.id || '';

export async function loadVersions(refresh) {
  const list = await invoke('versions', { refresh });
  state.versions = list;
  emit('versions');
  return list;
}
