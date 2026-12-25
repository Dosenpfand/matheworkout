use axum::http::Uri;
use loco_rs::prelude::*;
use sea_orm::QueryOrder;

pub use super::_entities::videos::{ActiveModel, Column, Entity, Model};

impl ActiveModelBehavior for ActiveModel {}

/// Stored name and title of each category.
pub const CATEGORIES: [(&str, &str); 3] = [
    ("geogebra", "GeoGebra"),
    ("classpad", "CASIO ClassPad II"),
    ("nspire", "TI-Nspire™ CX CAS"),
];

/// ID and start second of a YouTube link, e.g. `https://youtu.be/abc?t=30s`.
#[must_use]
pub fn parse_youtube(url: &str) -> Option<(String, i32)> {
    let url: Uri = url.trim().parse().ok()?;
    let parameter = |name: &str| {
        url.query()?
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
    };
    let id = match url.host()? {
        "youtu.be" => url.path().trim_start_matches('/'),
        "www.youtube.com" | "youtube.com" | "m.youtube.com" => parameter("v")?,
        _ => return None,
    };
    let valid = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_".contains(c));
    let start = parameter("t")
        .and_then(|t| t.trim_end_matches('s').parse().ok())
        .unwrap_or(0);
    valid.then(|| (id.to_string(), start))
}

impl Model {
    /// # Errors
    /// When the query fails.
    pub async fn list(db: &DatabaseConnection) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .order_by_asc(Column::Name)
            .order_by_asc(Column::Id)
            .all(db)
            .await?)
    }

    /// # Errors
    /// `ModelError::Message` when the category or link is wrong, or when the insert fails.
    pub async fn create(
        db: &DatabaseConnection,
        name: &str,
        category: &str,
        url: &str,
    ) -> ModelResult<Self> {
        let (youtube_id, start) = parse_youtube(url).ok_or_else(|| {
            ModelError::Message("Das ist kein Link zu einem YouTube-Video.".into())
        })?;
        if name.trim().is_empty() || !CATEGORIES.iter().any(|(key, _)| *key == category) {
            return Err(ModelError::Message("Bitte fülle alle Felder aus.".into()));
        }
        Ok(ActiveModel {
            name: ActiveValue::set(name.trim().to_string()),
            category: ActiveValue::set(category.to_string()),
            youtube_id: ActiveValue::set(youtube_id),
            start: ActiveValue::set(start),
            ..Default::default()
        }
        .insert(db)
        .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::parse_youtube;

    #[test]
    fn youtube_links() {
        let id = |url| parse_youtube(url).map(|(id, start)| format!("{id} {start}"));
        let some = |text: &str| Some(text.to_string());
        assert_eq!(id("https://youtu.be/a-B_1"), some("a-B_1 0"));
        assert_eq!(id("https://youtu.be/ab?si=x&t=30s"), some("ab 30"));
        assert_eq!(id("https://www.youtube.com/watch?v=ab&t=5"), some("ab 5"));
        for bad in [
            "",
            "ab",
            "https://evil.at/watch?v=ab",
            "https://youtu.be/",
            "https://youtu.be/a%22b",
            "https://www.youtube.com/watch",
        ] {
            assert_eq!(id(bad), None, "{bad}");
        }
    }
}
