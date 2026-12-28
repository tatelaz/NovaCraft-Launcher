// L'unico punto di contatto col backend Rust.
// Aperto in un normale browser (solo durante lo sviluppo) usa un finto backend.

import { convertFileSrc, invoke as tauriInvoke } from '@tauri-apps/api/core';
import { listen as tauriListen } from '@tauri-apps/api/event';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import { getCurrentWindow } from '@tauri-apps/api/window';

export const inApp = '__TAURI_INTERNALS__' in window;
const mock = !inApp && import.meta.env.DEV ? await import('./mock.js') : null;

export const invoke = mock ? mock.invoke : tauriInvoke;

/** Ascolta un evento del backend. */
export const listen = (name, handler) => (mock ? mock.listen(name, handler) : tauriListen(name, (e) => handler(e.payload)));

/** Indirizzo di un'immagine dell'isola (foto, icone di mondi e mod). */
export const image = (...parts) => (mock ? mock.image(...parts) : convertFileSrc(parts.join('/'), 'nova'));

export const isMac = navigator.userAgent.includes('Mac OS X');

export async function windowAction(name) {
  if (!inApp) return;
  await getCurrentWindow()[name]();
}

/** File trascinati sulla finestra. */
export async function onFileDrop({ over, leave, drop }) {
  if (!inApp) return;
  await getCurrentWebview().onDragDropEvent(({ payload }) => {
    if (payload.type === 'enter' && payload.paths.length) over();
    else if (payload.type === 'leave') leave();
    else if (payload.type === 'drop') {
      leave();
      if (payload.paths.length) drop(payload.paths);
    }
  });
}

export async function openWeb(url) {
  if (!inApp) return window.open(url);
  return tauriInvoke('plugin:opener|open_url', { url });
}
