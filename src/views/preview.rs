//! What messengers and social networks show for a link.
use loco_rs::prelude::*;
use serde_json::{json, Value};

use crate::models::{assignments, duels, learning_groups};

/// The preview of a link that needs an account: whoever fetches it is signed out and ends up at
/// the sign-in page. Null for the general one of the site, also when the link has expired.
///
/// The provider of the messenger reads this too, so it never names a person.
///
/// # Errors
/// When a query fails.
pub async fn of_link(ctx: &AppContext, path: &str) -> Result<Value> {
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let preview = if let Some(token) = path.strip_prefix("/join/") {
        found(learning_groups::Model::find_by_token(&ctx.db, token).await)?.map(|group| {
            json!({
                "title": format!("Tritt der Klasse „{}“ bei", group.name),
                "description": "Löse Hausübungen aus echten Maturaaufgaben und sieh sofort, was richtig ist.",
            })
        })
    } else if let Some(token) = path.strip_prefix("/share/") {
        found(assignments::Model::find_by_token(&ctx.db, token).await)?.map(|assignment| {
            json!({
                "title": format!("Hausübung „{}“ zum Kopieren", assignment.name),
                "description": "Übernimm diese Hausübung aus echten Maturaaufgaben für deine Klasse.",
            })
        })
    } else if let Some(token) = path.strip_prefix("/duels/invitation/") {
        found(duels::Model::find_by_token(&ctx.db, token).await)?.map(|duel| {
            let minutes = match duel.seconds / 60 {
                1 => "1 Minute".to_string(),
                minutes => format!("{minutes} Minuten"),
            };
            json!({
                "title": "Du bist zum Mathe-Duell herausgefordert!",
                "description": format!(
                    "{} Fragen aus der {}-Matura, {minutes} Zeit pro Frage. Wer löst sie schneller?",
                    duel.questions,
                    duel.school.to_uppercase(),
                ),
                "image": "share-duel.png",
                "image_alt": "Mathe-Duell: Wer löst es schneller?",
            })
        })
    } else if is_assignment(path) {
        // Anyone can guess these addresses, so nothing about the assignment itself.
        Some(json!({
            "title": "Deine Mathe-Hausübung",
            "description": "Löse die Aufgaben auf matheworkout.at und sieh sofort, was richtig ist.",
        }))
    } else {
        None
    };
    Ok(preview.unwrap_or(Value::Null))
}

fn is_assignment(path: &str) -> bool {
    path.strip_prefix("/assignments/")
        .is_some_and(|id| id.parse::<i64>().is_ok())
}

fn found<T>(result: ModelResult<T>) -> Result<Option<T>> {
    match result {
        Ok(model) => Ok(Some(model)),
        Err(ModelError::EntityNotFound) => Ok(None),
        Err(err) => Err(err.into()),
    }
}
