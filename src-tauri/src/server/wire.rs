//! Come si parlano i due launcher, e come si riconosce chi sta entrando nel gioco.

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const ALPN: &[u8] = b"novacraft/server/1";
/// Un messaggio più grande di così non è un nostro messaggio.
const MAX_MESSAGE: u32 = 512 * 1024;

/// A cosa serve un canale appena aperto.
pub const GAME: u8 = b'G';
pub const FILE: u8 = b'F';
/// La porta su cui il launcher dell'amico aspetta il gioco: serve se il server passa di
/// mano. Il canale resta aperto, e chi ospita ci scrive il link nuovo se cambia.
pub const DOOR: u8 = b'D';

/// La prima cosa che dice chi bussa.
#[derive(Serialize, Deserialize, Debug)]
pub struct Hello {
    pub token: [u8; 8],
    pub name: String,
    /// Vuole solo sapere se è acceso: niente domande a chi ospita.
    #[serde(default)]
    pub peek: bool,
    /// La sua skin, per farla vedere agli altri.
    #[serde(default)]
    pub skin: Option<String>,
    /// L'ha caricata a mano: non è quella dell'account con quel nome.
    #[serde(default)]
    pub custom: bool,
}

/// Un file che serve anche a chi entra.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Need {
    pub file: String,
    pub sha1: String,
    pub size: u64,
    /// Dove scaricarlo (Modrinth); se manca lo passa chi ospita.
    pub url: Option<String>,
}

/// Il biglietto da visita di un server.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Card {
    pub name: String,
    pub host: String,
    pub biome: String,
    pub seed: u32,
    pub version: String,
    /// Il caricatore che serve per entrare ("vanilla" se non servono mod).
    pub loader: String,
    pub loader_version: String,
    pub mods: Vec<Need>,
    /// Il modpack da cui è nato, per avere anche le sue impostazioni.
    pub pack: Option<String>,
    pub players: Vec<String>,
    pub max_players: u32,
    /// L'invito che vale chiunque lo ospiti, se il server può passare di mano.
    pub link: Option<String>,
    /// Chi legge è fra quelli a cui il server è affidato.
    pub keeper: bool,
}

#[derive(Serialize, Deserialize, Debug)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Reply {
    /// Sto chiedendo il permesso a chi ospita.
    Wait,
    Welcome {
        card: Box<Card>,
        /// Le skin di chi gioca lì.
        #[serde(default)]
        skins: Vec<super::skins::Sent>,
    },
    No { why: Refusal },
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Refusal {
    /// Il link non vale più, o è di un altro server.
    OldLink,
    /// Chi ospita ha detto di no.
    Refused,
    /// Quel nome lo usa già un altro.
    NameTaken,
    /// Il server non è ancora pronto o si sta spegnendo.
    Off,
}

pub async fn send<W: AsyncWrite + Unpin, T: Serialize>(out: &mut W, message: &T) -> Result<(), String> {
    let data = serde_json::to_vec(message).map_err(|e| e.to_string())?;
    let mut packet = (data.len() as u32).to_le_bytes().to_vec();
    packet.extend(data);
    out.write_all(&packet).await.map_err(|e| e.to_string())?;
    out.flush().await.map_err(|e| e.to_string())
}

pub async fn receive<R: AsyncRead + Unpin, T: DeserializeOwned>(input: &mut R) -> Result<T, String> {
    receive_up_to(input, MAX_MESSAGE).await
}

pub async fn receive_up_to<R: AsyncRead + Unpin, T: DeserializeOwned>(input: &mut R, max: u32) -> Result<T, String> {
    let len = input.read_u32_le().await.map_err(|e| e.to_string())?;
    if len > max {
        return Err("messaggio troppo grande".into());
    }
    let mut data = vec![0; len as usize];
    input.read_exact(&mut data).await.map_err(|e| e.to_string())?;
    serde_json::from_slice(&data).map_err(|e| e.to_string())
}

// ---------- Il protocollo di Minecraft, solo le prime due frasi ----------

#[derive(Debug, PartialEq)]
pub enum Entering {
    /// Servono altri byte per capire.
    More,
    /// Sta solo guardando se il server è acceso.
    Ping,
    /// Vuole giocare con questo nome.
    Login(String),
    /// Non è Minecraft (o è qualcosa di malfatto).
    Nonsense,
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    /// I numeri di Minecraft: 7 bit per volta.
    fn varint(&mut self) -> Option<Result<usize, ()>> {
        let mut value = 0usize;
        for i in 0..5 {
            let b = *self.0.get(i)?;
            value |= ((b & 0x7f) as usize) << (7 * i);
            if b & 0x80 == 0 {
                self.0 = &self.0[i + 1..];
                return Some(Ok(value));
            }
        }
        Some(Err(()))
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(n)?;
        self.0 = tail;
        Some(head)
    }
    /// Un pacchetto intero: lunghezza e contenuto.
    fn packet(&mut self) -> Option<Result<Reader<'a>, ()>> {
        match self.varint()? {
            Ok(len) if len <= 4096 => Some(Ok(Reader(self.take(len)?))),
            _ => Some(Err(())),
        }
    }
}

/// Guarda i primi byte che manda il gioco e capisce chi sta entrando, senza
/// modificarli: così nessuno può usare il nome di un altro.
pub fn who_enters(data: &[u8]) -> Entering {
    if data.first() == Some(&0xFE) {
        return Entering::Ping; // il saluto dei Minecraft antichi
    }
    let mut all = Reader(data);
    let mut hand = match all.packet() {
        None => return Entering::More,
        Some(Err(())) => return Entering::Nonsense,
        Some(Ok(p)) => p,
    };
    let next = (|| {
        let id = hand.varint()?.ok()?;
        hand.varint()?.ok()?; // versione del protocollo
        let host = hand.varint()?.ok()?;
        hand.take(host + 2)?; // indirizzo e porta
        let next = hand.varint()?.ok()?;
        (id == 0).then_some(next)
    })();
    match next {
        Some(1) => Entering::Ping,
        Some(2 | 3) => match all.packet() {
            None => Entering::More,
            Some(Err(())) => Entering::Nonsense,
            Some(Ok(mut login)) => {
                let name = (|| {
                    let id = login.varint()?.ok()?;
                    let len = login.varint()?.ok()?;
                    (id == 0).then_some(())?;
                    std::str::from_utf8(login.take(len)?).ok().map(String::from)
                })();
                name.map_or(Entering::Nonsense, Entering::Login)
            }
        },
        _ => Entering::Nonsense,
    }
}

/// "Un attimo": la domanda che il server può fare a chi sta entrando. Il gioco risponde
/// da solo, e intanto resta sulla schermata di caricamento invece di arrendersi.
pub fn wait_question(number: u8) -> Vec<u8> {
    const CHANNEL: &[u8] = b"novacraft:aspetta";
    let mut body = vec![4, number & 0x7f, CHANNEL.len() as u8];
    body.extend(CHANNEL);
    let mut out = vec![body.len() as u8];
    out.extend(body);
    out
}

/// Se all'inizio dei dati c'è una risposta intera a quella domanda, quanto è lunga.
/// `Err`: non è una risposta, il gioco sta dicendo altro.
pub fn wait_answer(data: &[u8]) -> Option<Result<usize, ()>> {
    let mut all = Reader(data);
    let mut packet = match all.packet()? {
        Ok(p) => p,
        Err(()) => return Some(Err(())),
    };
    let used = data.len() - all.0.len();
    Some(if matches!(packet.varint(), Some(Ok(2))) { Ok(used) } else { Err(()) })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    fn packet(body: &[u8]) -> Vec<u8> {
        let mut out = vec![body.len() as u8];
        out.extend(body);
        out
    }

    /// I primi byte di un Minecraft vero (26.x) che entra o guarda soltanto.
    pub fn hello(next: u8, name: &str) -> Vec<u8> {
        let mut hand = vec![0, 0x85, 0x06, 9];
        hand.extend(b"127.0.0.1");
        hand.extend([0x63, 0xDD, next]);
        let mut out = packet(&hand);
        if next == 1 {
            out.extend([1, 0]);
        } else {
            let mut login = vec![0, name.len() as u8];
            login.extend(name.as_bytes());
            login.extend([9; 16]); // l'identificativo
            out.extend(packet(&login));
        }
        out
    }

    #[test]
    fn recognises_who_is_entering() {
        assert_eq!(who_enters(&hello(2, "Ricky")), Entering::Login("Ricky".into()));
        assert_eq!(who_enters(&hello(3, "Sofi")), Entering::Login("Sofi".into()));
        assert_eq!(who_enters(&hello(1, "")), Entering::Ping);
        assert_eq!(who_enters(&[0xFE, 1]), Entering::Ping);
        // Arriva a pezzi: si aspetta, senza mai sbagliare
        let whole = hello(2, "Ricky");
        for n in 0..whole.len() {
            assert_eq!(who_enters(&whole[..n]), Entering::More, "{}", n);
        }
        assert_eq!(who_enters(b"GET / HTTP/1.1\r\n\r\nxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"), Entering::Nonsense);
        assert_eq!(who_enters(&[0xFF; 12]), Entering::Nonsense);
    }

    #[test]
    fn keeps_the_game_waiting() {
        let q = wait_question(3);
        assert_eq!((q[0] as usize, q[1], q[2]), (q.len() - 1, 4, 3));
        // "non capisco la domanda numero 3", seguito da altro
        let answer = [3, 2, 3, 0, 9, 9];
        assert_eq!(wait_answer(&answer), Some(Ok(4)));
        assert_eq!(wait_answer(&answer[..2]), None);
        assert_eq!(wait_answer(&[2, 5, 1]), Some(Err(())));
    }

    #[test]
    fn messages_travel_whole() {
        tauri::async_runtime::block_on(async {
            let (mut a, mut b) = tokio::io::duplex(64);
            let card = Card { name: "Prova".into(), players: vec!["Ricky".into()], ..Card::default() };
            let sent = Reply::Welcome { card: Box::new(card), skins: vec![("Ricky".into(), "x".into())] };
            let (_, got) = tokio::join!(send(&mut a, &sent), receive::<_, Reply>(&mut b));
            assert!(matches!(got.unwrap(), Reply::Welcome { card, skins } if card.players == ["Ricky"] && skins.len() == 1));
            // Un launcher di prima, che le skin non le manda
            let old: Hello = serde_json::from_str(r#"{"token":[1,2,3,4,5,6,7,8],"name":"Ricky"}"#).unwrap();
            assert!(old.skin.is_none());
            let old: Reply = serde_json::from_str(r#"{"kind":"welcome","card":{"name":"Prova"}}"#).unwrap();
            assert!(matches!(old, Reply::Welcome { skins, .. } if skins.is_empty()));
            // Una lunghezza assurda viene rifiutata, non riservata in memoria
            a.write_all(&u32::MAX.to_le_bytes()).await.unwrap();
            assert!(receive::<_, Reply>(&mut b).await.is_err());
        });
    }
}
