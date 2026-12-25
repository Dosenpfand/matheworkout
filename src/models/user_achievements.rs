use chrono::{Duration, Utc};
use loco_rs::prelude::*;
use sea_orm::{DatabaseTransaction, FromQueryResult};
use serde::Serialize;

pub use super::_entities::user_achievements::{ActiveModel, Column, Entity, Model};
use super::{items, learning_groups, select, users};

impl ActiveModelBehavior for ActiveModel {}

/// `name` is also the file name of the picture in `assets/static/img/achievements/`.
#[derive(Debug, Serialize)]
pub struct Achievement {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
}

const fn achievement(
    name: &'static str,
    title: &'static str,
    description: &'static str,
) -> Achievement {
    Achievement {
        name,
        title,
        description,
    }
}

#[rustfmt::skip]
pub const ACHIEVEMENTS: [Achievement; 16] = [
    achievement("beginner", "Volksschule", "Eine Aufgabe richtig beantwortet"),
    achievement("intermediate", "Unterstufe", "10 Aufgaben richtig beantwortet"),
    achievement("pro", "Oberstufe", "100 Aufgaben richtig beantwortet"),
    achievement("bad-luck", "Pechsträhne", "5 Aufgaben nacheinander falsch beantwortet"),
    achievement("board", "Bereit für die Matura", "Alle Aufgaben einer Matura richtig beantwortet"),
    achievement("brain", "Mathematik durchgespielt", "Alle Aufgaben richtig beantwortet"),
    achievement("first", "Klassenbeste", "Platz 1 in deiner Klasse, gewertet nach richtig beantworteten Fragen"),
    achievement("third", "Klassenpodest", "Unter den Top 3 in deiner Klasse, gewertet nach richtig beantworteten Fragen"),
    achievement("night-owl", "Nachteule", "10 Aufgaben zu später Stunde beantwortet"),
    achievement("nth-root", "Wurzelente", "Eine Aufgabe als erstes richtig beantwortet"),
    achievement("infinity-rat", "Matheratte", "Eine Frage 10 mal richtig beantwortet"),
    achievement("see-no-evil", "Selbstüberschätzung", "5 Selbstkontrolle-Aufgaben hintereinander richtig beantwortet"),
    achievement("speed", "Marathon", "50 Aufgaben innerhalb von 24 Stunden richtig beantwortet"),
    achievement("star", "Star", "Über 500 gelöste Aufgaben, mehr als 90 % davon richtig"),
    achievement("math", "Alter Hase", "Benutzer für über ein Jahr"),
    achievement("hibernation", "Winterschlaf", "Nach einer Pause von mehr als 90 Tagen wieder geübt"),
];

/// Everything the rules look at, right after an answer was stored.
#[derive(Debug, Default, FromQueryResult)]
struct Facts {
    total: i64,
    correct: i64,
    correct_today: i64,
    at_night: i64,
    /// How often the student answered this question correctly
    item_correct: i64,
    /// How often anyone did
    item_correct_by_all: i64,
    /// Questions not solved yet in the exam and in the school type
    open_in_exam: i64,
    open_in_school: i64,
    /// The latest answers in a row (up to 5) that were wrong, or self-assessed as correct
    wrong_streak: i64,
    self_assessed_streak: i64,
    last_correct: bool,
    returned_after_break: bool,
    member_for_a_year: bool,
    /// Best place in the ranking of any class, 0 without a class
    best_position: i64,
}

impl Facts {
    fn earned(&self) -> Vec<&'static str> {
        [
            ("beginner", self.correct >= 1),
            ("intermediate", self.correct >= 10),
            ("pro", self.correct >= 100),
            ("bad-luck", self.wrong_streak >= 5),
            ("board", self.last_correct && self.open_in_exam == 0),
            ("brain", self.last_correct && self.open_in_school == 0),
            ("first", self.best_position == 1),
            ("third", (1..=3).contains(&self.best_position)),
            ("night-owl", self.at_night >= 10),
            (
                "nth-root",
                self.last_correct && self.item_correct_by_all == 1,
            ),
            ("infinity-rat", self.item_correct >= 10),
            ("see-no-evil", self.self_assessed_streak >= 5),
            ("speed", self.correct_today >= 50),
            (
                "star",
                self.total > 500 && self.correct * 10 > self.total * 9,
            ),
            ("math", self.member_for_a_year),
            ("hibernation", self.returned_after_break),
        ]
        .into_iter()
        .filter_map(|(name, earned)| earned.then_some(name))
        .collect()
    }

    async fn load(
        txn: &DatabaseTransaction,
        user: &users::Model,
        item: &items::Model,
    ) -> ModelResult<Self> {
        let sql = "
            WITH mine AS (
                SELECT a.*, i.kind, row_number() OVER (ORDER BY a.id DESC) AS nr
                FROM answers a JOIN items i ON i.id = a.item_id WHERE a.user_id = $1
            ), open AS (
                SELECT t.exam_id, e.school FROM items i
                JOIN tasks t ON t.id = i.task_id JOIN exams e ON e.id = t.exam_id
                WHERE i.active
                    AND NOT EXISTS (SELECT FROM mine WHERE item_id = i.id AND mine.correct)
            ), here AS (
                SELECT e.id, e.school FROM tasks t JOIN exams e ON e.id = t.exam_id WHERE t.id = $3
            )
            SELECT count(*) AS total,
                count(*) FILTER (WHERE correct) AS correct,
                count(*) FILTER (WHERE correct AND created_at > now() - interval '1 day') AS correct_today,
                count(*) FILTER (WHERE (created_at AT TIME ZONE 'Europe/Vienna')::time >= '22:00'
                    OR (created_at AT TIME ZONE 'Europe/Vienna')::time < '04:00') AS at_night,
                count(*) FILTER (WHERE correct AND item_id = $2) AS item_correct,
                (SELECT count(*) FROM answers WHERE item_id = $2 AND correct) AS item_correct_by_all,
                (SELECT count(*) FROM open, here WHERE open.exam_id = here.id) AS open_in_exam,
                (SELECT count(*) FROM open, here WHERE open.school = here.school) AS open_in_school,
                count(*) FILTER (WHERE nr <= 5 AND NOT correct) AS wrong_streak,
                count(*) FILTER (WHERE nr <= 5 AND correct AND kind = 'self_assessed') AS self_assessed_streak,
                coalesce(bool_or(correct) FILTER (WHERE nr = 1), false) AS last_correct,
                coalesce(max(created_at) FILTER (WHERE nr = 2) < now() - interval '90 days', false)
                    AS returned_after_break,
                $4::boolean AS member_for_a_year,
                $5::bigint AS best_position
            FROM mine";
        let member_for_a_year = user.created_at < Utc::now() - Duration::days(365);
        let memberships = learning_groups::Model::memberships(txn, user.id).await?;
        let best_position = memberships.iter().map(|m| m.position).min().unwrap_or(0);
        let values = [
            user.id.into(),
            item.id.into(),
            item.task_id.into(),
            member_for_a_year.into(),
            best_position.into(),
        ];
        let facts = select::<Self>(txn, sql, values).await?.pop();
        facts.ok_or_else(|| ModelError::EntityNotFound)
    }
}

impl Model {
    /// Names of the achievements a student has, in the order they were earned.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn names<C: ConnectionTrait>(db: &C, user_id: i64) -> ModelResult<Vec<String>> {
        let rows = Entity::find()
            .filter(Column::UserId.eq(user_id))
            .all(db)
            .await?;
        Ok(rows.into_iter().map(|row| row.name).collect())
    }

    /// Stores what the latest answer earned and returns what is new. Needs the
    /// lock on the user that [`super::answers::Model::record`] takes.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn award(
        txn: &DatabaseTransaction,
        user: &users::Model,
        item: &items::Model,
    ) -> ModelResult<Vec<&'static Achievement>> {
        let owned = Self::names(txn, user.id).await?;
        let earned = Facts::load(txn, user, item).await?.earned();
        let new: Vec<_> = ACHIEVEMENTS
            .iter()
            .filter(|a| earned.contains(&a.name) && !owned.iter().any(|name| name == a.name))
            .collect();
        for achievement in &new {
            ActiveModel {
                user_id: ActiveValue::set(user.id),
                name: ActiveValue::set(achievement.name.to_string()),
                ..Default::default()
            }
            .insert(txn)
            .await?;
        }
        Ok(new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing earned yet: one wrong answer.
    fn facts() -> Facts {
        Facts {
            total: 1,
            wrong_streak: 1,
            open_in_exam: 24,
            open_in_school: 1000,
            ..Facts::default()
        }
    }

    #[test]
    fn a_wrong_answer_earns_nothing() {
        assert!(facts().earned().is_empty());
    }

    #[test]
    #[rustfmt::skip]
    fn each_achievement() {
        let cases = [
            ("beginner", Facts { correct: 1, ..facts() }),
            ("intermediate", Facts { correct: 10, ..facts() }),
            ("pro", Facts { correct: 100, ..facts() }),
            ("bad-luck", Facts { wrong_streak: 5, ..facts() }),
            ("board", Facts { last_correct: true, open_in_exam: 0, ..facts() }),
            ("brain", Facts { last_correct: true, open_in_school: 0, ..facts() }),
            ("first", Facts { best_position: 1, ..facts() }),
            ("third", Facts { best_position: 3, ..facts() }),
            ("night-owl", Facts { at_night: 10, ..facts() }),
            ("nth-root", Facts { last_correct: true, item_correct_by_all: 1, ..facts() }),
            ("infinity-rat", Facts { item_correct: 10, ..facts() }),
            ("see-no-evil", Facts { self_assessed_streak: 5, ..facts() }),
            ("speed", Facts { correct_today: 50, ..facts() }),
            ("star", Facts { total: 501, correct: 480, ..facts() }),
            ("math", Facts { member_for_a_year: true, ..facts() }),
            ("hibernation", Facts { returned_after_break: true, ..facts() }),
        ];
        for (name, facts) in cases {
            assert!(facts.earned().contains(&name), "{name}");
        }
        let just_short = Facts { total: 600, correct: 540, ..facts() };
        assert!(!just_short.earned().contains(&"star"), "90 % is not more than 90 %");
    }

    #[test]
    fn every_achievement_has_a_picture() {
        for achievement in &ACHIEVEMENTS {
            let file = format!("assets/static/img/achievements/{}.png", achievement.name);
            assert!(std::path::Path::new(&file).is_file(), "{file}");
        }
    }
}
