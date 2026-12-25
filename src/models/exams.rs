use loco_rs::prelude::*;
use sea_orm::{DbBackend, FromQueryResult, Statement};

pub use super::_entities::exams::{ActiveModel, Column, Entity, Model};

impl ActiveModelBehavior for ActiveModel {}

/// An exam with one student's progress, counted in scored questions.
#[derive(Debug, FromQueryResult)]
pub struct Progress {
    pub school: String,
    pub name: String,
    pub date: Date,
    pub total: i64,
    pub solved: i64,
    pub failed: i64,
}

/// `2026-pt1` as `Haupttermin 2026`, `2014-pt3-t2` as `2. Nebentermin 2014, Teil 2`
#[must_use]
pub fn title(name: &str) -> String {
    let mut parts = name.split('-');
    let year = parts.next().unwrap_or_default();
    let term = match parts.next() {
        Some("pt1") => "Haupttermin",
        Some("pt2") => "1. Nebentermin",
        Some("pt3") => "2. Nebentermin",
        _ => return name.to_string(),
    };
    let part = parts
        .next()
        .and_then(|p| p.strip_prefix('t'))
        .map(|p| format!(", Teil {p}"))
        .unwrap_or_default();
    format!("{term} {year}{part}")
}

impl Model {
    /// # Errors
    /// When there is no such exam or the query fails.
    pub async fn find_by_name(
        db: &DatabaseConnection,
        school: &str,
        name: &str,
    ) -> ModelResult<Self> {
        Entity::find()
            .filter(Column::School.eq(school))
            .filter(Column::Name.eq(name))
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// Exams of a school type, newest first.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn with_progress(
        db: &DatabaseConnection,
        school: &str,
        user_id: i64,
    ) -> ModelResult<Vec<Progress>> {
        let sql = "
            SELECT e.school, e.name, e.date, count(*) AS total,
                count(*) FILTER (WHERE s.solved) AS solved,
                count(*) FILTER (WHERE NOT s.solved) AS failed
            FROM exams e
            JOIN tasks t ON t.exam_id = e.id
            JOIN items i ON i.task_id = t.id AND i.active
            LEFT JOIN (SELECT item_id, bool_or(correct) AS solved FROM answers
                WHERE user_id = $1 GROUP BY item_id) s ON s.item_id = i.id
            WHERE e.school = $2
            GROUP BY e.id ORDER BY e.date DESC, e.name";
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
    use super::title;

    #[test]
    fn titles() {
        assert_eq!(title("2026-pt1"), "Haupttermin 2026");
        assert_eq!(title("2014-pt3-t2"), "2. Nebentermin 2014, Teil 2");
        assert_eq!(title("probe"), "probe");
    }
}
