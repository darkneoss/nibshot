//! Busca datos que quizá no se quieran compartir: correos, teléfonos, tarjetas, cuentas,
//! claves. Propone; decide la persona. Ante la duda prefiere proponer de más.

use crate::{Word, Words};

/// Palabras que anuncian una contraseña si llevan dos puntos detrás.
const SECRET_LABELS: [&str; 13] = [
    "contraseña",
    "contrasena",
    "clave",
    "password",
    "passwd",
    "pwd",
    "pass",
    "pin",
    "token",
    "secret",
    "secreto",
    "cvv",
    "cvc",
];
const PHONE_LABELS: [&str; 13] = [
    "tel",
    "teléfono",
    "telefono",
    "tfno",
    "phone",
    "cel",
    "celular",
    "móvil",
    "movil",
    "mobile",
    "whatsapp",
    "fax",
    "cell",
];

/// Nombres de documentos y cuentas, con o sin dos puntos.
const DOCUMENT_LABELS: [&str; 10] = [
    "rfc",
    "curp",
    "dni",
    "nie",
    "nif",
    "nss",
    "ssn",
    "clabe",
    "iban",
    "pasaporte",
];

/// Cada dato encontrado, como posiciones seguidas en `words`.
pub fn find(words: &Words) -> Vec<Vec<usize>> {
    let list = &words.0;
    let mut found = Vec::new();
    let mut start = 0;
    while start < list.len() {
        // Lo que va junto: misma línea y sin huecos grandes, como los de una tabla.
        let mut end = start + 1;
        while end < list.len() && are_together(&list[end - 1], &list[end]) {
            end += 1;
        }
        let texts: Vec<&str> = list[start..end].iter().map(|w| w.text.as_str()).collect();
        let mut at = 0;
        while at < texts.len() {
            if let Some((skip, count)) = match_at(&texts, at) {
                let from = start + at + skip;
                found.push((from..from + count).collect());
                at += skip + count;
            } else {
                at += 1;
            }
        }
        start = end;
    }
    found
}

fn are_together(a: &Word, b: &Word) -> bool {
    let height = (a.to.y - a.from.y).max(b.to.y - b.from.y);
    let gap = b.from.x - a.to.x;
    a.line == b.line && gap > -height && gap < height * 1.5
}

/// El dato que empieza en `at`: cuántas palabras saltar y cuántas ocupa.
fn match_at(texts: &[&str], at: usize) -> Option<(usize, usize)> {
    let rest = &texts[at..];
    if let Some(found) = labeled(rest) {
        return Some(found);
    }
    let before = at.checked_sub(1).map(|i| label(texts[i]));
    let first = value(rest[0]);
    let single = is_id(first) || is_key(first) || is_ip(first);
    let split = || is_id(&[first, value(rest.get(1)?)].concat()).then_some(2);
    let count = email(rest)
        .or_else(|| iban(rest))
        .or_else(|| single.then_some(1))
        .or_else(split)
        .or_else(|| number(rest, before.as_deref()))?;
    Some((0, count))
}

/// Una palabra en minúsculas y sin puntuación, para compararla con las etiquetas.
fn label(text: &str) -> String {
    text.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// Lo que importa de una palabra: sin «RFC:» delante ni puntuación alrededor.
fn value(text: &str) -> &str {
    let text = match text.rsplit_once([':', '=']) {
        Some((name, value))
            if !value.is_empty() && !name.contains(|c: char| c.is_ascii_digit()) =>
        {
            value
        }
        _ => text,
    };
    text.trim_matches(|c: char| ",.;:\"'«»“”<>[]{}|".contains(c))
}

/// Una contraseña o un documento con su nombre delante. Así se reconoce aunque el lector
/// haya cambiado o partido lo que sigue.
fn labeled(rest: &[&str]) -> Option<(usize, usize)> {
    let (name, joined) = rest[0].split_once([':', '=']).unwrap_or((rest[0], ""));
    let name = label(name);
    let is_document = DOCUMENT_LABELS.contains(&name.as_str());
    if !is_document && !SECRET_LABELS.contains(&name.as_str()) {
        return None;
    }
    let useful = |text: &str| text.contains(char::is_alphanumeric);
    let skip = if useful(joined) {
        0
    } else if rest[0].contains([':', '=']) {
        1
    } else if rest.get(1).is_some_and(|t| matches!(*t, ":" | "=")) {
        2
    } else if is_document && rest.get(1).is_some_and(|t| digits_like(t) >= 2) {
        1
    } else {
        return None;
    };
    rest.get(skip).filter(|t| useful(t))?;
    let more = rest[skip + 1..].iter();
    Some((skip, 1 + more.take_while(|t| digits_like(t) > 0).count()))
}

/// Cifras de una palabra. El lector confunde el 0 con la O y el 1 con la I.
fn digits_like(text: &str) -> usize {
    let is_code = !text.contains(|c: char| c.is_lowercase());
    text.chars()
        .filter(|c| c.is_ascii_digit() || is_code && text.len() > 1 && matches!(c, 'O' | 'I'))
        .count()
}

/// El lector a veces parte los correos junto a la arroba o el punto.
fn email(rest: &[&str]) -> Option<usize> {
    let next = rest.get(1).copied().unwrap_or("");
    let has_dot = |text: &str| text.trim_end_matches('.').contains('.');
    let Some((name, domain)) = rest[0].split_once('@') else {
        let useful = rest[0].ends_with(char::is_alphanumeric);
        return (useful && next.starts_with('@') && has_dot(next)).then_some(2);
    };
    if !name.contains(char::is_alphanumeric) {
        return None;
    }
    if domain.is_empty() {
        return has_dot(next).then_some(2);
    }
    let continues = !has_dot(domain) && next.len() > 1 && next.starts_with('.');
    Some(if continues { 2 } else { 1 })
}

/// Dos letras de país, dos cifras y el resto, junto o en grupos de cuatro.
fn iban(rest: &[&str]) -> Option<usize> {
    let mut all = String::new();
    for (i, text) in rest.iter().enumerate() {
        let part = if i == 0 {
            value(text)
        } else {
            text.trim_end_matches([',', '.', ';'])
        };
        let fits = !part.is_empty()
            && (i == 0 || fits_iban(part))
            && part
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit());
        if !fits {
            break;
        }
        all.push_str(part);
        let ends = rest.get(i + 1).is_none_or(|next| {
            let next = next.trim_end_matches([',', '.', ';']);
            !fits_iban(next) || !next.contains(|c: char| c.is_ascii_digit())
        });
        if ends || all.len() >= 34 {
            let b = all.as_bytes();
            let digits = b.iter().filter(|c| c.is_ascii_digit()).count();
            let starts = b.len() > 4
                && b[..2].iter().all(u8::is_ascii_uppercase)
                && b[2..4].iter().all(u8::is_ascii_digit);
            return (starts && (15..=34).contains(&b.len()) && digits * 10 >= b.len() * 6)
                .then_some(i + 1);
        }
    }
    None
}

/// Un grupo de cuatro, o varios que el lector juntó.
fn fits_iban(part: &str) -> bool {
    part.len() <= 4 || part.bytes().all(|c| c.is_ascii_digit())
}

/// Si `text` sigue un molde: `A` es letra, `9` cifra y `*` cualquiera de las dos.
fn like(text: &str, mold: &str) -> bool {
    text.chars().count() == mold.len()
        && text.chars().zip(mold.chars()).all(|(c, m)| match m {
            'A' => c.is_uppercase() || c == '&',
            '9' => c.is_ascii_digit() || c == 'O' || c == 'I',
            _ => c.is_uppercase() || c.is_ascii_digit(),
        })
}

/// RFC y CURP de México; DNI y NIE de España.
fn is_id(text: &str) -> bool {
    let molds = [
        "AAAA999999***",
        "AAA999999***",
        "AAAA999999AAAAAA*9",
        "99999999A",
        "A9999999A",
    ];
    let joined = text.replace('-', "");
    molds.iter().any(|mold| like(&joined, mold))
}

/// Claves de programas: largas, sin espacios y con letras y cifras revueltas.
fn is_key(text: &str) -> bool {
    if text.starts_with("eyJ") && text.len() >= 20 {
        return true;
    }
    let plain = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let has = |test: fn(&char) -> bool| text.chars().any(|c| test(&c));
    let longest = text.split(['-', '_']).map(str::len).max().unwrap_or(0);
    text.len() >= 16
        && longest >= 12
        && text.chars().all(plain)
        && has(char::is_ascii_digit)
        && has(char::is_ascii_alphabetic)
        && (longest >= 20 || has(char::is_ascii_uppercase) && has(char::is_ascii_lowercase))
}

fn is_ip(text: &str) -> bool {
    let parts: Vec<Option<u8>> = text.split('.').map(|p| p.parse().ok()).collect();
    // Por debajo de 10 casi siempre es el número de una versión.
    parts.len() == 4 && parts.iter().all(Option::is_some) && parts[0] >= Some(10)
}

/// Longitud de cada grupo de cifras.
fn groups(texts: &[&str]) -> Vec<String> {
    let split = |text: &&str| {
        text.split(|c: char| !c.is_ascii_digit())
            .filter(|g| !g.is_empty())
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    texts.iter().flat_map(split).collect()
}

fn is_date(groups: &[String]) -> bool {
    let sizes: Vec<usize> = groups.iter().map(String::len).collect();
    let year = |g: &String| g.starts_with("19") || g.starts_with("20");
    match sizes[..] {
        [4, 1 | 2, 1 | 2] => year(&groups[0]),
        [1 | 2, 1 | 2, 4] => year(&groups[2]),
        _ => false,
    }
}

/// Si la palabra puede ser parte de un teléfono o una tarjeta.
fn is_numeric(text: &str) -> bool {
    let allowed = |c: char| c.is_ascii_digit() || "+-–—().".contains(c);
    if text.is_empty() || !text.chars().all(allowed) {
        return false;
    }
    let groups = groups(&[text]);
    // 148.50 y 1.234.567 son cantidades; 55.1234.5678 es un teléfono.
    let amount = text.contains('.')
        && (groups.len() < 3 || groups[1..].iter().all(|g| g.len() == 3) && groups[0].len() < 3);
    !amount && !is_date(&groups)
}

fn number(rest: &[&str], before: Option<&str>) -> Option<usize> {
    let texts: Vec<&str> = rest.iter().map(|t| value(t)).collect();
    if !texts[0].contains(|c: char| c.is_ascii_digit() || c == '+' || c == '(') {
        return None;
    }
    let mut run = texts.iter().take_while(|t| is_numeric(t)).count();
    // Un guion suelto al final no es parte del número.
    while run > 0 && groups(&texts[run - 1..run]).is_empty() {
        run -= 1;
    }
    if run == 0 {
        return None;
    }
    let card = |from: usize| (from + 1..=run).find(|to| is_card(&groups(&texts[from..*to])));
    if let Some(end) = card(0) {
        return Some(end);
    }
    // Lo que hay antes de una tarjeta se mira por separado.
    let run = (1..run).find(|from| card(*from).is_some()).unwrap_or(run);
    let texts = &texts[..run];
    let groups = groups(texts);
    let digits: usize = groups.iter().map(String::len).sum();
    let year = |g: &String| g.len() == 4 && (g.starts_with("19") || g.starts_with("20"));
    if groups.is_empty() || is_date(&groups) || groups.iter().all(year) {
        return None;
    }
    let first = label(rest[0]);
    let named = before.is_some_and(|b| PHONE_LABELS.contains(&b))
        || PHONE_LABELS.iter().any(|l| first.starts_with(l));
    let marked = texts[0].starts_with(['+', '(']);
    let looks = match digits {
        0..=6 => false,
        7 => named || marked,
        8 => named || marked || groups.len() > 1,
        _ => true,
    };
    // «1 2 3 4 5 6 7 8» son páginas, no un teléfono.
    (looks && digits >= groups.len() * 2).then_some(run)
}

fn is_card(groups: &[String]) -> bool {
    let number = groups.concat();
    if !(13..=19).contains(&number.len()) {
        return false;
    }
    // Aunque el lector falle una cifra, cuatro grupos de cuatro son una tarjeta.
    if groups.len() == 4 && groups.iter().all(|g| g.len() == 4) {
        return true;
    }
    // La cuenta de comprobación de las tarjetas (Luhn).
    let sum: u32 = number
        .bytes()
        .rev()
        .enumerate()
        .map(|(i, c)| {
            let digit = (c - b'0') as u32;
            match digit * 2 {
                double if i % 2 == 1 => double / 10 + double % 10,
                _ => digit,
            }
        })
        .sum();
    sum.is_multiple_of(10)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Point;

    /// Lo encontrado en una línea; dos espacios son un hueco grande.
    fn found(line: &str) -> Vec<String> {
        let mut list = Vec::new();
        let mut x = 0.0;
        for text in line.split(' ') {
            if !text.is_empty() {
                let width = text.chars().count() as f32 * 6.0;
                list.push(Word {
                    text: text.into(),
                    line: 0,
                    from: Point::new(x, 0.0),
                    to: Point::new(x + width, 12.0),
                });
                x += width + 4.0;
            } else {
                x += 60.0;
            }
        }
        let words = Words(list);
        find(&words).iter().map(|f| words.text(f)).collect()
    }

    #[track_caller]
    fn finds(line: &str, wanted: &[&str]) {
        assert_eq!(found(line), wanted, "{line}");
    }

    #[test]
    fn emails_even_when_split() {
        finds(
            "Correo: ana.p+x@ejemplo.com, gracias",
            &["ana.p+x@ejemplo.com,"],
        );
        finds("escribe a ana @ejemplo.com hoy", &["ana @ejemplo.com"]);
        finds("ana@ ejemplo.com", &["ana@ ejemplo.com"]);
        finds("ana@ejemplo .com", &["ana@ejemplo .com"]);
        finds("sigue a @nibshot en la red", &[]);
    }

    #[test]
    fn phones_in_many_forms() {
        for phone in [
            "+52 55 1234 5678",
            "(55) 1234-5678",
            "5512345678",
            "612 34 56 78",
            "55.1234.5678",
            "+1 (415) 555-0132",
            "1234-5678",
        ] {
            finds(&format!("Llama al {phone} hoy"), &[phone]);
        }
        finds("Tel: 5551234", &["5551234"]);
        finds("Tel:5551234", &["Tel:5551234"]);
    }

    #[test]
    fn cards_accounts_and_ids() {
        finds(
            "Tarjeta 4111 1111 1111 1111 vence 12/28",
            &["4111 1111 1111 1111"],
        );
        finds("4111111111111111", &["4111111111111111"]);
        finds("3782 822463 10005", &["3782 822463 10005"]);
        finds(
            "IBAN ES91 2100 0418 4502 0005 1332 gracias",
            &["ES91 2100 0418 4502 0005 1332"],
        );
        finds("IBAN: DE89370400440532013000", &["DE89370400440532013000"]);
        finds("CLABE 032180000118359719", &["032180000118359719"]);
        finds(
            "RFC: XAXX010101000 y DNI 12345678Z",
            &["XAXX010101000", "12345678Z"],
        );
        finds("CURP HEGG560427MVZRRL04", &["HEGG560427MVZRRL04"]);
    }

    #[test]
    fn reading_mistakes_do_not_leave_pieces_out() {
        // Así leyó Windows «RFC: XAXX010101000», «gato123» y un IBAN.
        finds("RFC: XAXXOIOIOI 000 hoy", &["XAXXOIOIOI 000"]);
        finds("XAXXOIOI 01000", &["XAXXOIOI 01000"]);
        finds("RFC XAXXOIOIOIOOO", &["XAXXOIOIOIOOO"]);
        finds("RFC: nxxelôleleeo", &["nxxelôleleeo"]);
        finds("Contraseña: gato 123 de ana", &["gato 123"]);
        finds(
            "ES91 21000418 4502 0005 1332",
            &["ES91 21000418 4502 0005 1332"],
        );
        finds(
            "IBAN ES91 2100 0418 eee5 1332",
            &["ES91 2100 0418 eee5 1332"],
        );
        let key = "ghp_a8Kd93jfLsô2mXq7Tz5b";
        finds(key, &[key]);
        finds("El DNI es obligatorio", &[]);
    }

    #[test]
    fn passwords_keys_and_addresses() {
        finds("Contraseña: gato123 usuario ana", &["gato123"]);
        finds("PIN : 4821", &["4821"]);
        finds("password=hola", &["password=hola"]);
        finds("La contraseña es personal", &[]);
        finds("Contraseña: ••••••", &[]);
        let key = "ghp_a8Kd93jfLs02mXq7Tz5b";
        finds(&format!("usa {key} aquí"), &[key]);
        finds("servidor 192.168.1.20", &["192.168.1.20"]);
    }

    #[test]
    fn ordinary_numbers_stay() {
        for line in [
            "Total a pagar: 148,50 euros",
            "Son $1,234,567.89 en total",
            "Son 1.234.567 personas",
            "Vence el 15 de enero de 2027",
            "Captura 2026-12-25 00.23.34",
            "25/12/2026 a las 10:30",
            "25-12-2026",
            "Años 2024 2025 2026",
            "Página 1 2 3 4 5 6 7 8 9",
            "Versión 1.0.0.0",
            "Pedido 48213",
            "1920 × 1080 px",
            "captura-de-pantalla-2026-final",
            "github.com/darkneoss/nibshot",
            "Ventas  120400  350900  480200",
        ] {
            finds(line, &[]);
        }
    }
}
