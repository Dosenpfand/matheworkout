//! CSV files as Excel in German reads and writes them.
use crate::models::users::ImportRow;

const COLUMNS: [&str; 4] = ["Vorname", "Nachname", "E-Mail-Adresse", "Klasse"];

/// Excel saves UTF-8 or, by default, Windows-1252. The latter is read as
/// Latin-1, which differs only in signs that do not occur in names.
fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    std::str::from_utf8(bytes).map_or_else(
        |_| bytes.iter().map(|b| char::from(*b)).collect(),
        str::to_string,
    )
}

/// Reads the students of an uploaded file.
///
/// # Errors
/// What is wrong with the file, for the teacher.
pub fn read_students(bytes: &[u8]) -> Result<Vec<ImportRow>, String> {
    if bytes.starts_with(b"PK") || bytes.starts_with(b"\xd0\xcf") {
        return Err("Das ist eine Excel-Datei. Bitte speichere sie in Excel mit „Speichern unter“ als CSV-Datei.".into());
    }
    let text = decode(bytes);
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
        let latin1: Vec<u8> = text.chars().map(|c| c as u8).collect();
        assert_eq!(names(&latin1), expected);
        assert_eq!(names(text.replace(';', ",").as_bytes()), expected);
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
