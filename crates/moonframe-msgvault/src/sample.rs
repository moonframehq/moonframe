//! Made-up mail, to try and to show it without anyone's: `sample = true` in
//! the provider's settings.

use {
    crate::archive::{Archive, File, Found, Message, Person},
    std::{
        sync::atomic::{AtomicBool, Ordering},
        thread,
        time::Duration,
    },
};

/// About what msgvault takes for a year.
const TAKES: Duration = Duration::from_millis(90);

/// Day, who, subject, what it says, thousands of bytes, its file.
type Mail = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    u64,
    &'static str,
);

const MAIL: &[Mail] = &[
    (
        "2026-11-08",
        "Darty",
        "Your loyalty card has changed",
        "Your past purchases, washing machine included, are now under My Account.",
        31,
        "",
    ),
    (
        "2026-02-03",
        "Leo Martin",
        "Flat inventory",
        "Fridge, washing machine, oven. Do you still have the receipts?",
        6,
        "",
    ),
    (
        "2025-09-19",
        "Home insurance",
        "Renewal: check your appliances",
        "Washing machine (2021), dishwasher (2019). Tell us what changed.",
        88,
        "appliances.pdf",
    ),
    (
        "2024-11-30",
        "Camille Roux",
        "Re: that noise again",
        "It's the washing machine. Is it still under warranty?",
        9,
        "",
    ),
    (
        "2024-06-11",
        "Darty",
        "Entretien de votre lave-linge",
        "Un détartrage par an prolonge la vie de votre machine.",
        42,
        "",
    ),
    (
        "2024-01-06",
        "Repair Café",
        "Your booking on Saturday",
        "Bring the pump, not the whole washing machine, please.",
        12,
        "",
    ),
    (
        "2022-12-01",
        "Darty",
        "Votre garantie se termine",
        "La garantie de votre lave-linge Bosch prend fin le 14 mars.",
        38,
        "",
    ),
    (
        "2022-08-22",
        "Leo Martin",
        "Re: moving day",
        "The washing machine goes last, so it comes out first.",
        7,
        "",
    ),
    (
        "2022-05-04",
        "Bosch Home",
        "Your filter reminder",
        "Clean your washing machine's filter every three months.",
        29,
        "",
    ),
    (
        "2022-01-17",
        "Camille Roux",
        "Leak!",
        "Under the washing machine. Call me.",
        4,
        "",
    ),
    (
        "2021-12-02",
        "Darty",
        "Vos achats de l'année",
        "Lave-linge Bosch Serie 6, et aussi un grille-pain.",
        51,
        "",
    ),
    (
        "2021-10-11",
        "Bosch Home",
        "Registration confirmed",
        "Washing machine, serial ending 208.",
        24,
        "",
    ),
    (
        "2021-06-28",
        "Home insurance",
        "Policy updated",
        "Added: washing machine, 549 €.",
        76,
        "policy.pdf",
    ),
    (
        "2021-05-15",
        "Darty",
        "Offre: extension de garantie",
        "Protégez votre lave-linge 3 ans de plus.",
        47,
        "",
    ),
    (
        "2021-04-09",
        "Darty",
        "Votre avis nous intéresse",
        "Que pensez-vous de votre lave-linge Bosch Serie 6 ?",
        33,
        "",
    ),
    (
        "2021-04-02",
        "Home insurance",
        "Your list of appliances",
        "Washing machine: please send the receipt so we can add it to the policy.",
        71,
        "form.pdf",
    ),
    (
        "2021-03-20",
        "Bosch Home",
        "Register your appliance",
        "Register your washing machine within 30 days for an extended warranty.",
        26,
        "",
    ),
    (
        "2021-03-16",
        "Camille Roux",
        "Re: the new washing machine",
        "It fits! Two centimetres to spare. Keep the receipt this time.",
        8,
        "",
    ),
    (
        "2021-03-15",
        "Darty",
        "Votre livraison est confirmée",
        "Mardi 16 mars, entre 8 h et 12 h. Reprise de l'ancien lave-linge incluse.",
        35,
        "",
    ),
    (
        "2021-03-14",
        "Darty",
        "Votre facture n° 4471 est disponible",
        "Lave-linge Bosch Serie 6, 549,00 €. Garantie 2 ans, jusqu'au 14 mars 2023.",
        84,
        "facture-4471.txt",
    ),
    (
        "2021-03-14",
        "Darty",
        "Merci pour votre commande",
        "Commande 88120: 1 × lave-linge Bosch Serie 6. Paiement accepté.",
        40,
        "",
    ),
    (
        "2020-12-19",
        "Leo Martin",
        "Re: laundry",
        "Ours died too. Get a Bosch washing machine.",
        5,
        "",
    ),
    (
        "2020-11-27",
        "Darty",
        "Black Friday: lave-linge dès 299 €",
        "Jusqu'à dimanche seulement.",
        58,
        "",
    ),
    (
        "2020-10-02",
        "Camille Roux",
        "Launderette hours",
        "Until we have a washing machine again.",
        3,
        "",
    ),
    (
        "2020-09-30",
        "Repair Café",
        "We're sorry",
        "Your washing machine can't be saved.",
        11,
        "",
    ),
    (
        "2020-09-12",
        "Repair Café",
        "Booking received",
        "One washing machine, won't drain.",
        10,
        "",
    ),
    (
        "2020-02-08",
        "Darty",
        "Soldes: gros électroménager",
        "Lave-linge, frigos, fours.",
        55,
        "",
    ),
    (
        "2019-07-21",
        "Leo Martin",
        "Used washing machine?",
        "A friend is giving one away.",
        6,
        "",
    ),
    (
        "2019-03-05",
        "Darty",
        "Nos conseils lavage",
        "Bien doser dans votre lave-linge.",
        44,
        "",
    ),
    (
        "2018-05-30",
        "Agence Nord",
        "Inventory of the flat",
        "Washing machine: worn, works.",
        120,
        "inventory.pdf",
    ),
    (
        "2016-10-10",
        "Agence Nord",
        "Your new flat",
        "Kitchen, washing machine, cellar.",
        98,
        "lease.pdf",
    ),
    (
        "2016-06-01",
        "Leo Martin",
        "Things to buy",
        "Bed, table, washing machine.",
        4,
        "",
    ),
    (
        "2016-01-22",
        "Darty",
        "Bienvenue",
        "Lave-linge, télé, photo: tout Darty.",
        36,
        "",
    ),
    (
        "2015-04-13",
        "Camille Roux",
        "Your jumper",
        "The washing machine ate it. Sorry.",
        3,
        "",
    ),
    (
        "2013-09-09",
        "Agence Nord",
        "House rules",
        "No washing machine after 22:00.",
        18,
        "",
    ),
    (
        "2013-02-02",
        "Leo Martin",
        "Re: rent",
        "Plus 5 € for the washing machine.",
        4,
        "",
    ),
    (
        "2011-08-19",
        "Residence Sud",
        "Laundry room",
        "The washing machine takes tokens.",
        9,
        "",
    ),
];

pub(crate) struct Sample;

fn email(name: &str) -> String {
    let name: String = name
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    format!("{name}@example.com")
}

fn found(id: usize, mail: &Mail) -> Found {
    Found {
        id: i64::try_from(id).unwrap_or_default(),
        subject: mail.2.to_owned(),
        from_name: mail.1.to_owned(),
        from_email: email(mail.1),
        sent_at: format!("{}T17:22:00Z", mail.0),
        snippet: mail.3.to_owned(),
        size_estimate: mail.4 * 1000,
        has_attachments: !mail.5.is_empty(),
        ..Found::default()
    }
}

/// The words and phrases of a query.
fn terms(query: &str) -> Vec<String> {
    let mut terms = Vec::new();
    for (at, part) in query.split('"').enumerate() {
        if at % 2 == 1 {
            terms.push(part.to_lowercase());
        } else {
            terms.extend(part.split_whitespace().map(str::to_lowercase));
        }
    }
    terms
}

/// Enough of msgvault's search to show one.
fn matches(mail: &Mail, terms: &[String]) -> bool {
    terms.iter().all(|term| match term.split_once(':') {
        Some(("from", who)) => mail.1.to_lowercase().contains(who),
        Some(("has", _)) => !mail.5.is_empty(),
        // Their dates sort as text.
        Some(("after", day)) => mail.0 >= day,
        Some(("before", day)) => mail.0 < day,
        _ => format!("{} {}", mail.2, mail.3)
            .to_lowercase()
            .contains(term),
    })
}

impl Archive for Sample {
    fn first_year(&self) -> Option<i32> {
        Some(2008)
    }

    fn search(&self, query: &str, stop: &AtomicBool) -> Result<Vec<Found>, String> {
        thread::sleep(TAKES);
        if stop.load(Ordering::SeqCst) {
            return Err("stopped".to_owned());
        }
        let sides: Vec<Vec<String>> = query.split(" | ").map(terms).collect();
        Ok(MAIL
            .iter()
            .enumerate()
            .filter(|(_, mail)| sides.iter().any(|terms| matches(mail, terms)))
            .map(|(at, mail)| found(at + 1, mail))
            .collect())
    }

    fn message(&self, id: i64) -> Result<Message, String> {
        thread::sleep(TAKES);
        let at = usize::try_from(id).ok().and_then(|id| id.checked_sub(1));
        let mail = at
            .and_then(|at| MAIL.get(at))
            .ok_or("there is no such message")?;
        let person = |name: &str| Person {
            name: name.to_owned(),
            email: email(name),
        };
        Ok(Message {
            id,
            subject: mail.2.to_owned(),
            from: vec![person(mail.1)],
            to: vec![person("You")],
            sent_at: format!("{}T17:22:00Z", mail.0),
            body_text: format!("Hello,\n\n{}\n\n{}", mail.3, mail.1),
            attachments: (!mail.5.is_empty())
                .then(|| File {
                    content_hash: format!("{id:x}"),
                    filename: mail.5.to_owned(),
                    size: mail.4 * 1000,
                })
                .into_iter()
                .collect(),
            ..Message::default()
        })
    }

    fn attachment(&self, _hash: &str) -> Result<Vec<u8>, String> {
        Ok(b"A made-up file.\n".to_vec())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn it_searches_as_msgvault_does() {
        let search = |query: &str| {
            let found = Sample.search(query, &AtomicBool::new(false)).unwrap();
            found.into_iter().map(|one| one.id).collect::<Vec<_>>()
        };
        assert!(search("\"washing machine receipt\"").is_empty());
        let invoice = search("from:darty lave-linge has:attachment");
        assert_eq!(invoice.len(), 1);
        let message = Sample.message(invoice[0]).unwrap();
        assert_eq!(message.attachments[0].filename, "facture-4471.txt");
        let year = "after:2020-01-01 before:2021-01-01";
        let both = search(&format!("lave-linge {year} | \"washing machine\" {year}"));
        assert!(both.len() > 3 && both.len() < MAIL.len());
    }
}
