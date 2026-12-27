//! What every page needs besides its own data: the signed-in user and a
//! one-time message.
use chrono::Datelike;
use loco_rs::{auth::session::Session, prelude::*};
use serde_json::{json, Value};

use crate::models::{assignments, users};

const FLASH_KEY: &str = "flash";

/// Data for `avatar.html`. The address changes with the picture, so browsers can keep it.
#[must_use]
pub fn avatar(
    user_id: i64,
    first_name: &str,
    last_name: &str,
    avatar_at: Option<DateTimeWithTimeZone>,
) -> Value {
    let initials: String = [first_name, last_name]
        .iter()
        .filter_map(|name| name.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    json!({
        "url": avatar_at.map(|at| format!("/avatars/{user_id}?v={}", at.timestamp_millis())),
        "initials": initials,
    })
}

/// Never hand the model itself to a template: it carries the password hash.
#[must_use]
pub fn user_json(user: &users::Model) -> Value {
    json!({
        "first_name": user.first_name,
        "last_name": user.last_name,
        "email": user.email,
        "avatar": avatar(user.id, &user.first_name, &user.last_name, user.avatar_at),
        "role": user.role,
        "school_type": user.school_type,
        "can_teach": user.can_teach(),
        "is_admin": user.is_admin(),
        "is_verified": user.email_verified_at.is_some(),
    })
}

/// Stores a message for the next page. `level` is a Bootstrap colour name.
///
/// # Errors
/// When the session cannot hold the message.
pub fn flash(session: Session, level: &str, text: &str) -> Result<Session> {
    session.insert(FLASH_KEY, &json!({ "level": level, "text": text }))
}

/// Renders `template` with `data` plus `user`, `flash` and `season`, and uses up the flash.
///
/// # Errors
/// When the template fails to render.
pub fn page(
    v: &TeraView,
    session: Session,
    user: Option<&users::Model>,
    template: &str,
    mut data: Value,
) -> Result<Response> {
    data["user"] = user.map_or(Value::Null, user_json);
    data["flash"] = session.get(FLASH_KEY).unwrap_or(Value::Null);
    data["season"] = json!(season(today()));
    let body = format::render().view(v, template, data)?;
    Ok((session.remove(FLASH_KEY), body).into_response())
}

/// `11.05.2026`
#[must_use]
pub fn date(date: Date) -> String {
    date.format("%d.%m.%Y").to_string()
}

/// Today, as a suggestion in forms.
#[must_use]
pub fn today() -> Date {
    // The server runs in UTC; around midnight an hour or two make no difference
    // for a suggested date.
    chrono::Utc::now().date_naive()
}

/// The decoration of the site: `pride` in June, `winter` from 15 December to 15 January.
#[must_use]
pub fn season(date: Date) -> Option<&'static str> {
    match (date.month(), date.day()) {
        (6, _) => Some("pride"),
        (12, 15..) | (1, ..=15) => Some("winter"),
        _ => None,
    }
}

/// Rows for `assignments/list.html`.
#[must_use]
pub fn assignment_rows(assignments: &[assignments::Listed]) -> Value {
    let rows: Vec<_> = assignments
        .iter()
        .map(|a| {
            json!({
                "id": a.id,
                "name": a.name,
                "group": a.group_name,
                "starts_on": date(a.starts_on),
                "due_on": date(a.due_on),
                "current": a.current,
                "total": a.total,
                "solved": a.solved,
            })
        })
        .collect();
    json!(rows)
}

/// Text for the query of a link; Tera has no filter for it.
#[must_use]
pub fn encode(text: &str) -> String {
    percent_encoding::utf8_percent_encode(text, percent_encoding::NON_ALPHANUMERIC).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seasons_start_and_end_on_their_days() {
        let on = |month, day| season(Date::from_ymd_opt(2027, month, day).unwrap());
        assert_eq!(on(5, 31), None);
        assert_eq!(on(6, 1), Some("pride"));
        assert_eq!(on(6, 30), Some("pride"));
        assert_eq!(on(7, 1), None);
        assert_eq!(on(12, 14), None);
        assert_eq!(on(12, 15), Some("winter"));
        assert_eq!(on(12, 31), Some("winter"));
        assert_eq!(on(1, 1), Some("winter"));
        assert_eq!(on(1, 15), Some("winter"));
        assert_eq!(on(1, 16), None);
    }
}
