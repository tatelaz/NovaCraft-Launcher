// I tipi di mod: come si chiamano, a cosa servono e quali mod fanno funzionare.

export const LOADERS = {
  vanilla: { name: 'Senza mod', text: 'Il gioco originale' },
  fabric: { name: 'Fabric', text: 'Fluidità e shader' },
  neoforge: { name: 'NeoForge', text: 'Le mod grosse di oggi' },
  forge: { name: 'Forge', text: 'I grandi classici' },
  quilt: { name: 'Quilt', text: 'Usa anche le mod Fabric' },
};

export const isModded = (p) => p.loader !== 'vanilla';
export const loaderName = (id) => (id === 'paper' ? 'Paper' : LOADERS[id]?.name || '');

/** I tipi di mod che funzionano su un'isola. */
function runs(loader, version) {
  if (loader === 'quilt') return ['quilt', 'fabric'];
  if (loader === 'neoforge' && version === '1.20.1') return ['neoforge', 'forge']; // erano ancora uguali
  return [loader];
}

/** Questa mod funziona qui? Nel dubbio sì. */
export const works = (mod, loader, version) => !mod.loaders?.length || runs(loader, version).some((l) => mod.loaders.includes(l));

/** "Fabric e NeoForge", tenendo solo i tipi di mod che conosciamo. */
export const loaderList = (ids) => new Intl.ListFormat('it').format(Object.keys(LOADERS).filter((l) => l !== 'vanilla' && ids?.includes(l)).map(loaderName));
