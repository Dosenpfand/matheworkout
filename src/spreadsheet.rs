//! CSV files as Excel in German reads and writes them.
use std::borrow::Cow;

use encoding_rs::{MACINTOSH, WINDOWS_1252};

use crate::models::users::ImportRow;

const COLUMNS: [&str; 4] = ["Vorname", "Nachname", "E-Mail-Adresse", "Klasse"];

/// Excel saves UTF-8 or, as plain "CSV", the old encoding of the system:
/// Windows-1252, or Mac Roman on a Mac. Nothing in the file says which one, and
/// `ä` of one is `Š` of the other. Nothing when it fits neither.
fn decode(bytes: &[u8]) -> Option<Cow<'_, str>> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Some(text.into());
    }
    [WINDOWS_1252, MACINTOSH]
        .into_iter()
        .map(|encoding| encoding.decode_without_bom_handling(bytes).0)
        .find(|text| is_plausible(text))
}

/// Whether the special characters are letters that make sense where they are.
/// In the wrong encoding `Müller` has a sign in it, and `Jäger` is `JŠger`.
fn is_plausible(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let is = |at: Option<usize>, test: fn(char) -> bool| {
        at.and_then(|at| chars.get(at)).is_some_and(|c| test(*c))
    };
    chars.iter().enumerate().all(|(at, c)| {
        let is_letter = c.is_alphabetic() && *c != 'Ÿ';
        let is_misplaced = c.is_uppercase()
            && is(at.checked_sub(1), char::is_alphabetic)
            && is(at.checked_add(1), char::is_lowercase);
        c.is_ascii() || (is_letter && !is_misplaced) || "’‘´–\u{a0}".contains(*c)
    })
}

/// Reads the students of an uploaded file.
///
/// # Errors
/// What is wrong with the file, for the teacher.
pub fn read_students(bytes: &[u8]) -> Result<Vec<ImportRow>, String> {
    if bytes.starts_with(b"PK") || bytes.starts_with(b"\xd0\xcf") {
        return Err("Das ist eine Excel-Datei. Bitte speichere sie in Excel mit „Speichern unter“ als CSV-Datei.".into());
    }
    let text = decode(bytes).ok_or(
        "Die Umlaute in der Datei sind nicht lesbar. Bitte speichere sie in Excel als „CSV UTF-8“.",
    )?;
    let header = text.lines().next().unwrap_or_default();
    let delimiter = if header.contains(';') { b';' } else { b',' };
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .trim(csv::Trim::All)
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers = reader
        .headers()
        .map_err(|_| "Die Datei ist nicht lesbar.".to_string())?;
    let missing: Vec<_> = COLUMNS
        .into_iter()
        .filter(|column| !headers.iter().any(|h| h == *column))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "In der ersten Zeile fehlt: {}.",
            missing.join(", ")
        ));
    }
    let mut rows = Vec::new();
    for (line, row) in (2..).zip(reader.deserialize::<ImportRow>()) {
        let row = row.map_err(|_| format!("Zeile {line} ist unvollständig."))?;
        // Excel likes to leave empty lines of separators behind.
        let empty = [&row.first_name, &row.last_name, &row.email, &row.group]
            .iter()
            .all(|field| field.is_empty());
        if !empty {
            rows.push(row);
        }
    }
    Ok(rows)
}

/// Writes rows for Excel: with a byte order mark, or it garbles umlauts.
#[must_use]
pub fn write(rows: &[Vec<String>]) -> Vec<u8> {
    let mut out = b"\xef\xbb\xbf".to_vec();
    let mut writer = csv::WriterBuilder::new()
        .delimiter(b';')
        .from_writer(&mut out);
    for row in rows {
        // Names come from users; a leading sign would make Excel run them as a formula.
        let safe = row.iter().map(|cell| {
            if cell.starts_with(['=', '+', '-', '@', '\t', '\r']) {
                format!("'{cell}")
            } else {
                cell.clone()
            }
        });
        // Writing to memory does not fail, and all rows have the same length.
        let _ = writer.write_record(safe);
    }
    drop(writer);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(bytes: &[u8]) -> Vec<String> {
        let rows = read_students(bytes).unwrap();
        rows.into_iter()
            .map(|r| format!("{} {} {} {}", r.first_name, r.last_name, r.email, r.group))
            .collect()
    }

    #[test]
    fn reads_what_excel_writes() {
        let expected = ["Zoë Müller zoe@schule.at 7A"];
        let text =
            "Vorname;Nachname;E-Mail-Adresse;Klasse\r\nZoë;Müller; zoe@schule.at ;7A\r\n;;;\r\n";
        assert_eq!(names(text.as_bytes()), expected);
        assert_eq!(names(format!("\u{feff}{text}").as_bytes()), expected);
        assert_eq!(names(text.replace(';', ",").as_bytes()), expected);
    }

    /// Plain "CSV", as Excel saves it on Windows and on a Mac.
    #[test]
    fn reads_umlauts_in_old_encodings() {
        let read = |encoding: &'static encoding_rs::Encoding, name: &str| {
            let text =
                format!("Vorname;Nachname;E-Mail-Adresse;Klasse\r\n{name};a@schule.at;7A\r\n");
            let (bytes, _, lossy) = encoding.encode(&text);
            assert!(!lossy, "{name}");
            names(&bytes)
        };
        let german = [
            "Jörg;Müller",
            "Änne;Jäger",
            "Özlem;Öllinger",
            "Übeyde;Weiß",
            "GÜNTHER;GRÖSSL",
            "Käthe;Groß-Übelhör",
            "René;Strauß",
        ];
        for name in german {
            let expected = [format!("{} a@schule.at 7A", name.replace(';', " "))];
            assert_eq!(read(WINDOWS_1252, name), expected);
            assert_eq!(read(MACINTOSH, name), expected);
        }
        for name in ["Žana;Šuša", "Dušan;Köžer", "Seán;O’Brien"] {
            let expected = [format!("{} a@schule.at 7A", name.replace(';', " "))];
            assert_eq!(read(WINDOWS_1252, name), expected);
        }
        // `Müller` as "CSV (MS-DOS)"
        let dos = b"Vorname;Nachname;E-Mail-Adresse;Klasse\nA;M\x81ller;a@schule.at;7A\n";
        assert!(read_students(dos).unwrap_err().contains("CSV UTF-8"));
    }

    #[test]
    fn the_template_works() {
        let file = std::fs::read("assets/static/import_user_template.csv").unwrap();
        assert_eq!(read_students(&file).unwrap().len(), 1);
    }

    #[test]
    fn explains_what_is_wrong() {
        let error = |bytes: &[u8]| read_students(bytes).unwrap_err();
        assert!(error(b"PK\x03\x04").contains("Excel"));
        assert!(error(b"").contains("Vorname"));
        assert!(error(b"Vorname;Nachname;Klasse\na;b;c").contains("E-Mail-Adresse"));
        assert!(error(b"Vorname;Nachname;E-Mail-Adresse;Klasse\na;b").contains("Zeile 2"));
    }

    #[test]
    fn writes_no_formulas() {
        let out = write(&[vec!["=1+1".into(), "a;b".into(), "Müller".into()]]);
        assert_eq!(out, "\u{feff}'=1+1;\"a;b\";Müller\n".as_bytes());
    }
}
