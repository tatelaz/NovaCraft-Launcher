//! Di chi sono i nomi su un server.
//!
//! In Minecraft il corpo, lo zaino e i poteri seguono il nome. Per questo un nome
//! resta di chi l'ha usato per primo, anche dopo che l'ha cambiato: il suo
//! personaggio è ancora lì, e nessun altro deve poterci entrare.

use serde::{Deserialize, Serialize};

/// Al posto della chiave, per i nomi di chi ospita.
pub const HOST: &str = "";
/// Cambiando nome di continuo non si possono occupare tutti i nomi del mondo.
const MAX_EACH: usize = 20;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Claim {
    pub name: String,
    /// La chiave del launcher, oppure `HOST`.
    pub key: String,
}

/// Chi può usare questo nome. Più chiavi = la stessa persona su più computer.
pub fn owners<'a>(claims: &'a [Claim], name: &str) -> Vec<&'a str> {
    claims.iter().filter(|c| c.name.eq_ignore_ascii_case(name)).map(|c| c.key.as_str()).collect()
}

/// Segna un nome come suo, se non è già di qualcun altro.
pub fn claim(claims: &mut Vec<Claim>, name: &str, key: &str) {
    let free = owners(claims, name).is_empty();
    if free && claims.iter().filter(|c| c.key == key).count() < MAX_EACH {
        claims.push(Claim { name: name.into(), key: key.into() });
    }
}

/// È la stessa persona su un altro computer: la chiave nuova vale per tutti i suoi nomi.
pub fn same_person(claims: &mut Vec<Claim>, name: &str, key: &str) {
    let known: Vec<String> = owners(claims, name).into_iter().filter(|k| *k != HOST).map(String::from).collect();
    let theirs: Vec<String> = claims.iter().filter(|c| known.contains(&c.key)).map(|c| c.name.clone()).collect();
    for name in theirs {
        if !owners(claims, &name).contains(&key) {
            claims.push(Claim { name, key: key.into() });
        }
    }
}

/// Tolto dalla lista: i nomi che aveva solo lui restano riservati (il personaggio
/// c'è ancora), quelli che divideva con un altro computer restano all'altro.
pub fn forget(claims: &mut Vec<Claim>, key: &str) {
    let all = claims.clone();
    claims.retain(|c| c.key != key || !owners(&all, &c.name).iter().any(|k| *k != key));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_with_people() {
        let mut c = Vec::new();
        claim(&mut c, "CR7", HOST);
        claim(&mut c, "Ricky", "k1");
        claim(&mut c, "ricky", "k2"); // già di un altro
        claim(&mut c, "Rick", "k1"); // ha cambiato nome: il vecchio resta suo
        assert_eq!(owners(&c, "RICKY"), ["k1"]);
        assert_eq!(owners(&c, "Rick"), ["k1"]);
        assert_eq!(owners(&c, "cr7"), [HOST]);
        assert!(owners(&c, "Luca").is_empty());

        same_person(&mut c, "Rick", "k3"); // computer nuovo: riprende tutti e due i nomi
        assert_eq!(owners(&c, "Ricky"), ["k1", "k3"]);
        assert_eq!(owners(&c, "Rick"), ["k1", "k3"]);
        same_person(&mut c, "CR7", "k3"); // il nome di chi ospita non si passa a nessuno
        assert_eq!(owners(&c, "CR7"), [HOST]);

        forget(&mut c, "k3");
        assert_eq!(owners(&c, "Ricky"), ["k1"]);
        forget(&mut c, "k1"); // era l'unico: il nome resta riservato
        assert_eq!(owners(&c, "Ricky"), ["k1"]);

        for i in 0..100 {
            claim(&mut c, &format!("nome{}", i), "k9");
        }
        assert_eq!(c.iter().filter(|x| x.key == "k9").count(), MAX_EACH);
    }
}
