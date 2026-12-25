use loco_rs::prelude::*;
use sea_orm::{DbBackend, FromQueryResult, Statement};

pub use super::_entities::topics::{ActiveModel, Column, Entity, Model};

impl ActiveModelBehavior for ActiveModel {}

/// A topic with one student's progress, counted in scored questions.
#[derive(Debug, FromQueryResult)]
pub struct Progress {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub total: i64,
    pub solved: i64,
    pub failed: i64,
}

/// The subject area a competence code belongs to, as in the catalogues.
#[must_use]
pub fn area(code: &str) -> &'static str {
    // Part B of the BHS catalogue continues the chapters of part A.
    let chapter = code.strip_prefix("B_P_").unwrap_or(code);
    match chapter.split([' ', '.']).next() {
        Some("AG" | "2") => "Algebra und Geometrie",
        Some("FA") => "Funktionale Abhängigkeiten",
        Some("AN" | "4") => "Analysis",
        Some("WS") => "Wahrscheinlichkeit und Statistik",
        Some("1") => "Zahlen und Maße",
        Some("3") => "Funktionale Zusammenhänge",
        Some("5") => "Stochastik",
        _ => "Weitere Themen",
    }
}

impl Model {
    /// # Errors
    /// When there is no such topic or the query fails.
    pub async fn find_by_id(db: &DatabaseConnection, id: i64) -> ModelResult<Self> {
        Entity::find_by_id(id)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// Topics of a school type that have questions, in catalogue order.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn with_progress(
        db: &DatabaseConnection,
        school: &str,
        user_id: i64,
    ) -> ModelResult<Vec<Progress>> {
        let sql = "
            SELECT p.id, p.code, p.name, count(*) AS total,
                count(*) FILTER (WHERE s.solved) AS solved,
                count(*) FILTER (WHERE NOT s.solved) AS failed
            FROM topics p
            JOIN items i ON i.topic_id = p.id AND i.active
            LEFT JOIN (SELECT item_id, bool_or(correct) AS solved FROM answers
                WHERE user_id = $1 GROUP BY item_id) s ON s.item_id = i.id
            WHERE p.school = $2
            GROUP BY p.id ORDER BY p.position";
        let statement = Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [user_id.into(), school.into()],
        );
        Ok(Progress::find_by_statement(statement).all(db).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::area;
    use crate::content;

    #[test]
    fn every_topic_has_an_area() {
        assert_eq!(area("AG 2.1"), "Algebra und Geometrie");
        assert_eq!(area("3.10"), "Funktionale Zusammenhänge");
        assert_eq!(area("B_P_5.2"), "Stochastik");
        for codes in content::topics().unwrap().values() {
            for code in codes.keys() {
                assert_ne!(area(code), "Weitere Themen", "{code}");
            }
        }
    }
}
