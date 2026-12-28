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

export async function saveSettings(patch) {
  state.settings = { ...state.settings, ...patch };
  emit('settings', patch);
  state.settings = await invoke('save_settings', { settings: state.settings });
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
  const { store } = await invoke('boot');
  applyStore(store);
  emit('profiles');
  emit('active');
}

/** Le isole da mostrare: quelle per entrare nei propri server restano dietro le quinte. */
export const islands = () => state.profiles.filter((p) => !p.hidden);

/** L'ultima versione stabile di Minecraft. */
export const latestRelease = () => state.versions.find((v) => v.kind === 'release')?.id || '';

export async function loadVersions(refresh) {
  const list = await invoke('versions', { refresh });
  state.versions = list;
  emit('versions');
  return list;
}
