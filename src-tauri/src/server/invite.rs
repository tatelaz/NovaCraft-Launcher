//! L'invito: un codice che contiene tutto ciò che serve per trovare un server.
//!
//! Non c'è nessun sito in mezzo che lo conserva. Nel link il codice sta dopo il
//! `#`, la parte che i browser non spediscono mai a nessuno.

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::Serialize;

use crate::store::{clean_username, BIOMES};

/// La pagina che apre il launcher (o lo fa scaricare a chi non ce l'ha).
pub const PAGE: &str = "https://tatelaz.github.io/NovaCraft-Launcher/";
const FORMAT: u8 = 1;
const MAX_TEXT: usize = 48;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    /// Chi ospita: la chiave pubblica del suo launcher.
    #[serde(skip)]
    pub host_key: [u8; 32],
    /// Quale dei suoi server. Cambiandolo, i vecchi link smettono di funzionare.
    #[serde(skip)]
    pub token: [u8; 8],
    pub biome: String,
    pub seed: u32,
    pub version: String,
    pub host: String,
    pub name: String,
}

/// L'invito di un server: legato alla sua chiave se può passare di mano, se no a questo launcher.
pub fn of(server: &super::store::Server, host: &str) -> Result<Invite, String> {
    Ok(Invite {
        host_key: match &server.relay {
            Some(r) => r.public()?,
            None => super::link::public_key()?,
        },
        token: server.token_bytes(),
        biome: server.biome.clone(),
        seed: server.seed,
        version: server.version.clone(),
        host: host.to_string(),
        name: server.name.clone(),
    })
}

impl Invite {
    pub fn code(&self) -> String {
        let mut out = vec![FORMAT];
        out.extend(self.host_key);
        out.extend(self.token);
        out.push(BIOMES.iter().position(|b| *b == self.biome).unwrap_or(0) as u8);
        out.extend(self.seed.to_le_bytes());
        for text in [&self.version, &self.host, &self.name] {
            let short: String = text.chars().take(MAX_TEXT / 2).collect();
            out.push(short.len() as u8);
            out.extend(short.as_bytes());
        }
        URL_SAFE_NO_PAD.encode(out)
    }

    pub fn link(&self) -> String {
        format!("{}#{}", PAGE, self.code())
    }

    /// Accetta il link intero, quello che apre il launcher o il solo codice.
    pub fn parse(text: &str) -> Result<Invite, String> {
        let bad = || "Questo non è un invito di NovaCraft. Fattelo rimandare e copialo per intero".to_string();
        let code = text.trim().trim_end_matches('/').rsplit(['#', '/']).next().unwrap_or_default();
        let data = URL_SAFE_NO_PAD.decode(code).map_err(|_| bad())?;
        let mut rest = data.as_slice();
        let mut take = |n: usize| -> Result<&[u8], String> {
            if rest.len() < n {
                return Err(bad());
            }
            let (head, tail) = rest.split_at(n);
            rest = tail;
            Ok(head)
        };
        if take(1)?[0] != FORMAT {
            return Err("Questo invito è di una versione più nuova: aggiorna NovaCraft".to_string());
        }
        let host_key = take(32)?.try_into().map_err(|_| bad())?;
        let token = take(8)?.try_into().map_err(|_| bad())?;
        let biome = BIOMES.get(take(1)?[0] as usize).unwrap_or(&BIOMES[0]).to_string();
        let seed = u32::from_le_bytes(take(4)?.try_into().map_err(|_| bad())?);
        let mut texts = Vec::new();
        for _ in 0..3 {
            let len = take(1)?[0] as usize;
            let text = std::str::from_utf8(take(len)?).map_err(|_| bad())?;
            texts.push(text.chars().filter(|c| !c.is_control()).collect::<String>());
        }
        let [version, host, name] = <[String; 3]>::try_from(texts).map_err(|_| bad())?;
        Ok(Invite { host_key, token, biome, seed, version, host: clean_username(&host), name })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_survive_the_trip() {
        let invite = Invite {
            host_key: [7; 32],
            token: [1, 2, 3, 4, 5, 6, 7, 8],
            biome: "cherry".into(),
            seed: 91822,
            version: "26.3".into(),
            host: "CR7".into(),
            name: "Città degli Esploratori".into(),
        };
        for text in [invite.link(), invite.code(), format!("  novacraft://entra/{}/ \n", invite.code())] {
            assert_eq!(Invite::parse(&text).unwrap(), invite, "{}", text);
        }
        assert!(invite.link().len() < 220);
        let code = invite.code();
        for bad in ["", "ciao", "https://example.com/#abc", &code[..40], "https://youtu.be/dQw4w9WgXcQ"] {
            assert!(Invite::parse(bad).is_err(), "{}", bad);
        }
    }
}
