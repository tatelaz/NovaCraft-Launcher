// Legge l'invito scritto dopo il # e apre NovaCraft.
// Quella parte del link resta nel browser: non arriva a nessun sito, nemmeno a questo.

const BIOMES = [['plains', 142], ['cherry', 355], ['desert', 72], ['snow', 235], ['lagoon', 200], ['mushroom', 18], ['nether', 38], ['end', 310]];
const $ = (id) => document.getElementById(id);

/** Lo stesso formato che scrive il launcher (src-tauri/src/server/invite.rs). */
function read(code) {
  const data = Uint8Array.from(atob(code.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));
  if (data[0] !== 1 || data.length < 49) throw new Error('formato');
  const biome = BIOMES[data[41]] || BIOMES[0];
  let at = 46;
  const text = () => {
    const end = at + 1 + data[at];
    if (end > data.length) throw new Error('troncato');
    const out = new TextDecoder().decode(data.subarray(at + 1, end));
    at = end;
    return out;
  };
  return { biome, version: text(), host: text(), name: text() };
}

function show() {
  const code = location.hash.slice(1);
  if (!code) return;
  let invite;
  try {
    invite = read(code);
  } catch {
    $('name').textContent = 'Link rovinato';
    $('meta').textContent = 'Manca un pezzo: fattelo rimandare e copialo per intero.';
    return;
  }
  document.documentElement.style.setProperty('--hue', invite.biome[1]);
  $('isle').src = `isole/${invite.biome[0]}.webp`;
  $('who').textContent = `${invite.host} ti invita su`;
  $('who').hidden = false;
  $('name').textContent = invite.name;
  $('meta').textContent = `Minecraft ${invite.version}. NovaCraft prepara versione e mod, e ti porta dentro.`;
  document.title = `${invite.name} su NovaCraft`;
  if (/Android|iPhone|iPad/i.test(navigator.userAgent)) {
    $('phone').hidden = false;
    $('get').hidden = true;
    return;
  }
  $('go').href = `novacraft://entra/${code}`;
  $('go').hidden = false;
  $('why').textContent = 'Non succede niente? Ti manca NovaCraft';
  $('again').hidden = false;
}

show();
addEventListener('hashchange', () => location.reload());
