//! Duels: two students answer the same questions at the same time.
//!
//! Nothing runs in the background. Whoever looks at a duel first moves it on
//! to where it has to be by now, see [`Game::advance`].
use chrono::{DateTime, Duration, Utc};
use loco_rs::{hash, prelude::*};
use sea_orm::{sea_query::Expr, Condition, FromQueryResult, QueryOrder, QuerySelect};

pub use super::_entities::duels::{ActiveModel, Column, Entity, Model};
use super::{answers, duel_answers, duel_rounds, items, select, users};
use crate::{
    content::Item,
    grading::{Given, Submission, Verdict},
};

/// How many questions there can be, and how many seconds for each.
pub const QUESTIONS: [i32; 3] = [3, 5, 10];
pub const SECONDS: [i32; 3] = [60, 120, 180];

/// Between the start and the first question
const COUNTDOWN_SECONDS: i64 = 5;
/// To look at the solution before the next question
const REVIEW_SECONDS: i64 = 10;
/// For what is on its way when the time is up
const GRACE_SECONDS: i64 = 3;
/// An invitation nobody accepts is gone after this time, and so is an accepted
/// one when the opponent does not come back for as long.
pub const INVITATION_HOURS: i64 = 24;
/// Browsers ask for news every second.
const PRESENT_SECONDS: i64 = 6;

const POINTS: i64 = 100;
/// On top for an answer in no time, less the longer it takes
const SPEED_POINTS: i64 = 50;
pub const MAX_POINTS: i64 = POINTS + SPEED_POINTS;

const MAX_FIELDS: usize = 20;
const MAX_FIELD_LENGTH: usize = 200;

impl ActiveModelBehavior for ActiveModel {}

/// Whether a duel that has not started waits for too long. Accepting sets
/// `opponent_seen_at`.
fn is_expired() -> Expr {
    let oldest = Utc::now() - Duration::hours(INVITATION_HOURS);
    Expr::cust_with_values("coalesce(opponent_seen_at, created_at) < $1", [oldest])
}

/// A question with the answers so far.
#[derive(Debug)]
pub struct Round {
    pub row: duel_rounds::Model,
    pub answers: Vec<duel_answers::Model>,
}

impl Round {
    #[must_use]
    pub fn answer_of(&self, user_id: i64) -> Option<&duel_answers::Model> {
        self.answers.iter().find(|a| a.user_id == user_id)
    }
}

/// A duel with everything that has happened in it.
#[derive(Debug)]
pub struct Game {
    pub duel: Model,
    pub rounds: Vec<Round>,
}

/// Where a duel is; the numbers are indices of `rounds`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nobody has accepted yet
    Invited,
    /// Both are in, the challenger has to start
    Ready,
    /// The first question is about to come
    Countdown,
    Question(usize),
    /// The solution of a question, before the next one
    Review(usize),
    Finished,
}

/// What came of an answer.
#[derive(Debug)]
pub enum Outcome {
    Accepted,
    /// Something is missing; the form comes again with this.
    Incomplete(String, Given),
    /// Answered already, or the question is over
    TooLate,
}

/// A duel in the list of a student.
#[derive(Debug, FromQueryResult)]
pub struct Listed {
    pub id: i64,
    pub opponent: Option<String>,
    pub created_on: Date,
    pub created_at: DateTimeWithTimeZone,
    pub started_at: Option<DateTimeWithTimeZone>,
    pub finished_at: Option<DateTimeWithTimeZone>,
    pub points: i64,
    pub opponent_points: i64,
    pub gave_up: Option<bool>,
}

/// An answer in the data export.
#[derive(Debug, FromQueryResult)]
pub struct Exported {
    pub key: String,
    pub given: serde_json::Value,
    pub correct: bool,
    pub points: i32,
}

/// How a duel ended for one of the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Won,
    Lost,
    Draw,
}

impl Ending {
    /// Giving up loses, whatever the points say.
    #[must_use]
    pub fn new(points: i64, opponent_points: i64, gave_up: Option<bool>) -> Self {
        match gave_up {
            Some(true) => Self::Lost,
            Some(false) => Self::Won,
            None => match points.cmp(&opponent_points) {
                std::cmp::Ordering::Greater => Self::Won,
                std::cmp::Ordering::Less => Self::Lost,
                std::cmp::Ordering::Equal => Self::Draw,
            },
        }
    }
}

#[derive(Debug, FromQueryResult)]
struct Picked {
    id: i64,
}

/// The stored fields of an answer, as the form sent them.
#[must_use]
pub fn submission(answer: Option<&duel_answers::Model>) -> Submission {
    let fields = answer.and_then(|a| serde_json::from_value(a.given.clone()).ok());
    Submission::new(fields.unwrap_or_default())
}

/// Points for a right answer.
fn points(started_at: DateTime<Utc>, now: DateTime<Utc>, seconds: i32) -> i64 {
    let total = i64::from(seconds) * 1000;
    let left = (total - (now - started_at).num_milliseconds()).clamp(0, total);
    POINTS + SPEED_POINTS * left / total
}

impl Model {
    /// # Errors
    /// When a query fails.
    pub async fn create(
        db: &impl ConnectionTrait,
        user: &users::Model,
        questions: i32,
        seconds: i32,
    ) -> ModelResult<Self> {
        Self::insert(db, user, &user.school_type, questions, seconds).await
    }

    async fn insert(
        db: &impl ConnectionTrait,
        user: &users::Model,
        school: &str,
        questions: i32,
        seconds: i32,
    ) -> ModelResult<Self> {
        // Nobody can accept or start these any more.
        Entity::delete_many()
            .filter(Column::StartedAt.is_null())
            .filter(is_expired())
            .exec(db)
            .await?;
        Ok(ActiveModel {
            token: ActiveValue::set(hash::random_string(20)),
            school: ActiveValue::set(school.to_string()),
            questions: ActiveValue::set(questions),
            seconds: ActiveValue::set(seconds),
            user_id: ActiveValue::set(user.id),
            ..Default::default()
        }
        .insert(db)
        .await?)
    }

    /// Duels of others count as not found.
    ///
    /// # Errors
    /// When there is none or the query fails.
    pub async fn find_visible(
        db: &impl ConnectionTrait,
        user: &users::Model,
        id: i64,
    ) -> ModelResult<Self> {
        Entity::find_by_id(id)
            .filter(
                Condition::any()
                    .add(Column::UserId.eq(user.id))
                    .add(Column::OpponentId.eq(user.id)),
            )
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// Expired invitations count as not found.
    ///
    /// # Errors
    /// When there is none or the query fails.
    pub async fn find_by_token(db: &DatabaseConnection, token: &str) -> ModelResult<Self> {
        Entity::find()
            .filter(Column::Token.eq(token))
            .filter(
                Condition::any()
                    .add(Column::StartedAt.is_not_null())
                    .add(sea_orm::ExprTrait::not(is_expired())),
            )
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// Takes the place of the opponent. False when someone else has it.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn accept(&self, db: &DatabaseConnection, user: &users::Model) -> ModelResult<bool> {
        let updated = Entity::update_many()
            .col_expr(Column::OpponentId, Expr::value(user.id))
            .col_expr(Column::OpponentSeenAt, Expr::value(Utc::now()))
            .filter(Column::Id.eq(self.id))
            .filter(Column::OpponentId.is_null())
            .filter(Column::UserId.ne(user.id))
            .exec(db)
            .await?;
        Ok(updated.rows_affected > 0)
    }

    /// Newest first.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn list(db: &DatabaseConnection, user_id: i64) -> ModelResult<Vec<Listed>> {
        let sql = "
            SELECT d.id, u.first_name AS opponent, d.created_at, d.started_at, d.finished_at,
                (d.created_at AT TIME ZONE 'Europe/Vienna')::date AS created_on,
                coalesce(sum(a.points) FILTER (WHERE a.user_id = $1), 0) AS points,
                coalesce(sum(a.points) FILTER (WHERE a.user_id <> $1), 0) AS opponent_points,
                d.gave_up_id = $1 AS gave_up
            FROM duels d
            LEFT JOIN users u ON u.id = CASE WHEN d.user_id = $1 THEN d.opponent_id ELSE d.user_id END
            LEFT JOIN duel_rounds r ON r.duel_id = d.id
            LEFT JOIN duel_answers a ON a.duel_round_id = r.id
            WHERE (d.user_id = $1 OR d.opponent_id = $1)
                AND (d.started_at IS NOT NULL
                    OR coalesce(d.opponent_seen_at, d.created_at) > now() - $2 * interval '1 hour')
            GROUP BY d.id, u.id ORDER BY d.id DESC";
        select(db, sql, [user_id.into(), INVITATION_HOURS.into()]).await
    }

    /// What one of the two has answered in a duel, for the data export.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn answers_of(
        db: &DatabaseConnection,
        id: i64,
        user_id: i64,
    ) -> ModelResult<Vec<Exported>> {
        let sql = "SELECT i.key, a.given, a.correct, a.points FROM duel_answers a
            JOIN duel_rounds r ON r.id = a.duel_round_id JOIN items i ON i.id = r.item_id
            WHERE r.duel_id = $1 AND a.user_id = $2 ORDER BY r.position";
        select(db, sql, [id.into(), user_id.into()]).await
    }

    /// Remembers that the browser of this student is still asking for news.
    ///
    /// # Errors
    /// When the update fails.
    pub async fn seen(&mut self, db: &DatabaseConnection, user: &users::Model) -> ModelResult<()> {
        let now = Utc::now();
        let (column, seen_at) = if self.user_id == user.id {
            (Column::SeenAt, &mut self.seen_at)
        } else {
            (Column::OpponentSeenAt, &mut self.opponent_seen_at)
        };
        if seen_at.is_some_and(|at| now - at.to_utc() < Duration::seconds(PRESENT_SECONDS / 3)) {
            return Ok(());
        }
        *seen_at = Some(now.into());
        Entity::update_many()
            .col_expr(column, Expr::value(now))
            .filter(Column::Id.eq(self.id))
            .exec(db)
            .await?;
        Ok(())
    }

    #[must_use]
    pub fn is_present(&self, user_id: i64) -> bool {
        let seen_at = if self.user_id == user_id {
            self.seen_at
        } else {
            self.opponent_seen_at
        };
        seen_at.is_some_and(|at| Utc::now() - at.to_utc() < Duration::seconds(PRESENT_SECONDS))
    }

    /// The other one, if there is one yet.
    #[must_use]
    pub fn other_id(&self, user_id: i64) -> Option<i64> {
        if self.user_id == user_id {
            self.opponent_id
        } else {
            Some(self.user_id)
        }
    }

    /// Questions both can answer without the parts of the task before them.
    /// What one of the two has answered before comes last.
    async fn pick(&self, db: &impl ConnectionTrait) -> ModelResult<Vec<i64>> {
        let sql = "
            WITH candidates AS (
                SELECT i.id, i.topic_id, EXISTS (SELECT FROM answers a
                    WHERE a.item_id = i.id AND a.user_id IN ($2, $3)) AS known
                FROM items i JOIN topics p ON p.id = i.topic_id
                WHERE i.active AND p.school = $1 AND i.kind <> 'self_assessed'
                    AND NOT EXISTS (SELECT FROM items e
                        WHERE e.task_id = i.task_id AND e.position < i.position)
            ), numbered AS (
                SELECT *, row_number() OVER (PARTITION BY topic_id ORDER BY known, random()) AS nr
                FROM candidates
            )
            SELECT id FROM numbered ORDER BY known, nr, random() LIMIT $4";
        let values = [
            self.school.as_str().into(),
            self.user_id.into(),
            self.opponent_id.into(),
            i64::from(self.questions).into(),
        ];
        let rows: Vec<Picked> = select(db, sql, values).await?;
        Ok(rows.into_iter().map(|row| row.id).collect())
    }

    /// Draws the questions and begins the countdown. Does nothing when it has
    /// started already. `EntityNotFound` when there are no questions.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn start(&self, db: &DatabaseConnection) -> ModelResult<()> {
        let txn = db.begin().await?;
        let duel = Self::lock(&txn, self.id).await?;
        if duel.started_at.is_some() || duel.opponent_id.is_none() {
            return Ok(());
        }
        let picked = duel.pick(&txn).await?;
        if picked.is_empty() {
            return Err(ModelError::EntityNotFound);
        }
        let now = Utc::now();
        let first = (now + Duration::seconds(COUNTDOWN_SECONDS)).fixed_offset();
        let rounds = (1..).zip(picked).map(|(position, item_id)| {
            let started_at = (position == 1).then_some(first);
            duel_rounds::ActiveModel {
                duel_id: ActiveValue::set(duel.id),
                item_id: ActiveValue::set(item_id),
                position: ActiveValue::set(position),
                started_at: ActiveValue::set(started_at),
                ..Default::default()
            }
        });
        duel_rounds::Entity::insert_many(rounds)
            .exec_without_returning(&txn)
            .await?;
        let mut duel = duel.into_active_model();
        duel.started_at = ActiveValue::set(Some(now.into()));
        duel.update(&txn).await?;
        txn.commit().await?;
        Ok(())
    }

    /// Ends the duel with a win for the other one. Before the start it is
    /// deleted instead; then this returns false.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn give_up(&self, db: &DatabaseConnection, user: &users::Model) -> ModelResult<bool> {
        let txn = db.begin().await?;
        let mut game = Game::load(&txn, Self::lock(&txn, self.id).await?).await?;
        let started = game.duel.started_at.is_some();
        if started {
            game.save_progress(&txn, Utc::now()).await?;
            if game.duel.finished_at.is_none() {
                let mut duel = game.duel.into_active_model();
                duel.finished_at = ActiveValue::set(Some(Utc::now().into()));
                duel.gave_up_id = ActiveValue::set(Some(user.id));
                duel.update(&txn).await?;
            }
        } else {
            game.duel.delete(&txn).await?;
        }
        txn.commit().await?;
        Ok(started)
    }

    /// The next duel of the same two, whoever asks for it first. The other
    /// one accepts it like any invitation.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn rematch(&self, db: &DatabaseConnection, user: &users::Model) -> ModelResult<Self> {
        let txn = db.begin().await?;
        let duel = Self::lock(&txn, self.id).await?;
        if duel.finished_at.is_none() {
            return Err(ModelError::EntityNotFound);
        }
        if let Some(next) = duel.next(&txn).await? {
            return Ok(next);
        }
        let next = Self::insert(&txn, user, &duel.school, duel.questions, duel.seconds).await?;
        let mut duel = duel.into_active_model();
        duel.rematch_id = ActiveValue::set(Some(next.id));
        duel.update(&txn).await?;
        txn.commit().await?;
        Ok(next)
    }

    /// The rematch, if someone asked for one.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn next(&self, db: &impl ConnectionTrait) -> ModelResult<Option<Self>> {
        let Some(id) = self.rematch_id else {
            return Ok(None);
        };
        Ok(Entity::find_by_id(id).one(db).await?)
    }

    async fn lock(txn: &impl ConnectionTrait, id: i64) -> ModelResult<Self> {
        Entity::find_by_id(id)
            .lock_exclusive()
            .one(txn)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }
}

impl Game {
    async fn load(db: &impl ConnectionTrait, duel: Model) -> ModelResult<Self> {
        let rounds = duel_rounds::Entity::find()
            .filter(duel_rounds::Column::DuelId.eq(duel.id))
            .order_by_asc(duel_rounds::Column::Position)
            .find_with_related(duel_answers::Entity)
            .all(db)
            .await?
            .into_iter()
            .map(|(row, answers)| Round { row, answers })
            .collect();
        Ok(Self { duel, rounds })
    }

    /// The duel as it is now.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn current(db: &DatabaseConnection, duel: Model) -> ModelResult<Self> {
        let id = duel.id;
        let mut game = Self::load(db, duel).await?;
        if !game.advance(Utc::now()) {
            return Ok(game);
        }
        // Both browsers ask at the same time, so look again with a lock.
        let txn = db.begin().await?;
        let mut game = Self::load(&txn, Model::lock(&txn, id).await?).await?;
        game.save_progress(&txn, Utc::now()).await?;
        txn.commit().await?;
        Ok(game)
    }

    /// Closes the questions that both have answered or whose time is up, and
    /// begins the ones after them. After a long time without a visit that can
    /// be several at once. Returns whether anything changed.
    fn advance(&mut self, now: DateTime<Utc>) -> bool {
        if self.duel.finished_at.is_some() {
            return false;
        }
        let seconds = i64::from(self.duel.seconds);
        let mut changed = false;
        for at in 0..self.rounds.len() {
            let round = &mut self.rounds[at];
            if round.row.closed_at.is_some() {
                continue;
            }
            let Some(started_at) = round.row.started_at else {
                break;
            };
            let end = started_at + Duration::seconds(seconds);
            let last_answer = round.answers.iter().map(|a| a.created_at).max();
            let closed_at = match last_answer {
                Some(answered_at) if round.answers.len() > 1 => answered_at,
                _ if now >= end + Duration::seconds(GRACE_SECONDS) => end,
                _ => break,
            };
            round.row.closed_at = Some(closed_at);
            match self.rounds.get_mut(at + 1) {
                Some(next) => {
                    next.row.started_at = Some(closed_at + Duration::seconds(REVIEW_SECONDS));
                }
                None => self.duel.finished_at = Some(closed_at),
            }
            changed = true;
        }
        changed
    }

    /// Only with a lock on the duel.
    async fn save_progress(
        &mut self,
        txn: &impl ConnectionTrait,
        now: DateTime<Utc>,
    ) -> ModelResult<()> {
        if !self.advance(now) {
            return Ok(());
        }
        for round in &self.rounds {
            let mut row = round.row.clone().into_active_model();
            row.started_at = ActiveValue::set(round.row.started_at);
            row.closed_at = ActiveValue::set(round.row.closed_at);
            row.update(txn).await?;
        }
        let mut duel = self.duel.clone().into_active_model();
        duel.finished_at = ActiveValue::set(self.duel.finished_at);
        duel.update(txn).await?;
        Ok(())
    }

    #[must_use]
    pub fn phase(&self) -> Phase {
        let now = Utc::now();
        if self.duel.finished_at.is_some() {
            return Phase::Finished;
        }
        if self.duel.opponent_id.is_none() {
            return Phase::Invited;
        }
        if self.duel.started_at.is_none() {
            return Phase::Ready;
        }
        let begun = |r: &Round| r.row.started_at.is_some_and(|at| at.to_utc() <= now);
        match self.rounds.iter().rposition(begun) {
            None => Phase::Countdown,
            Some(at) if self.rounds[at].row.closed_at.is_some() => Phase::Review(at),
            Some(at) => Phase::Question(at),
        }
    }

    /// Milliseconds until the time for the question is up, or the next one begins.
    #[must_use]
    pub fn milliseconds_left(&self) -> Option<i64> {
        let length = Duration::seconds(self.duel.seconds.into());
        let until = match self.phase() {
            Phase::Countdown => self.rounds.first()?.row.started_at?,
            Phase::Question(at) => self.rounds[at].row.started_at? + length,
            Phase::Review(at) => self.rounds.get(at + 1)?.row.started_at?,
            Phase::Invited | Phase::Ready | Phase::Finished => return None,
        };
        Some((until.to_utc() - Utc::now()).num_milliseconds().max(0))
    }

    /// How many questions someone has answered correctly.
    #[must_use]
    pub fn correct_of(&self, user_id: i64) -> usize {
        self.rounds
            .iter()
            .filter(|r| r.answer_of(user_id).is_some_and(|a| a.correct))
            .count()
    }

    #[must_use]
    pub fn points_of(&self, user_id: i64) -> i64 {
        let answers = self.rounds.iter().filter_map(|r| r.answer_of(user_id));
        answers.map(|a| i64::from(a.points)).sum()
    }

    #[must_use]
    pub fn ending(&self, user_id: i64) -> Ending {
        let other = self.duel.other_id(user_id).map_or(0, |o| self.points_of(o));
        let gave_up = self.duel.gave_up_id.map(|id| id == user_id);
        Ending::new(self.points_of(user_id), other, gave_up)
    }
}

/// Takes the only answer of a student to the question at `position`. With
/// `pass`, or when the time is up, it does not have to be complete.
///
/// # Errors
/// When a query fails.
pub async fn answer(
    db: &DatabaseConnection,
    duel: &Model,
    user: &users::Model,
    position: i32,
    fields: Vec<(String, String)>,
    pass: bool,
) -> ModelResult<Outcome> {
    let txn = db.begin().await?;
    let now = Utc::now();
    let mut game = Game::load(&txn, Model::lock(&txn, duel.id).await?).await?;
    game.save_progress(&txn, now).await?;
    let round = match game.phase() {
        Phase::Question(at) => &game.rounds[at],
        _ => {
            txn.commit().await?;
            return Ok(Outcome::TooLate);
        }
    };
    let started_at = match round.row.started_at {
        Some(at) if round.row.position == position && round.answer_of(user.id).is_none() => {
            at.to_utc()
        }
        _ => {
            txn.commit().await?;
            return Ok(Outcome::TooLate);
        }
    };
    let (model, item) = question(&txn, round).await?;
    let fields: Vec<(String, String)> = fields
        .into_iter()
        .filter(|(name, _)| !pass && (name == "choice" || name.parse::<u8>().is_ok()))
        .take(MAX_FIELDS)
        .map(|(name, value)| (name, value.chars().take(MAX_FIELD_LENGTH).collect()))
        .collect();
    let stored = serde_json::to_value(&fields).map_err(|e| ModelError::Any(e.into()))?;
    let (given, verdict) = item.answer.grade(&Submission::new(fields));
    let is_over = now >= started_at + Duration::seconds(game.duel.seconds.into());
    let correct = match verdict {
        Verdict::Graded(correct) => correct,
        Verdict::Incomplete(message) if !pass && !is_over => {
            txn.commit().await?;
            return Ok(Outcome::Incomplete(message, given));
        }
        _ => false,
    };
    let points = if correct {
        points(started_at, now, game.duel.seconds)
    } else {
        0
    };
    duel_answers::ActiveModel {
        created_at: ActiveValue::set(now.into()),
        duel_round_id: ActiveValue::set(round.row.id),
        user_id: ActiveValue::set(user.id),
        given: ActiveValue::set(stored),
        correct: ActiveValue::set(correct),
        points: ActiveValue::set(i32::try_from(points).unwrap_or(0)),
        ..Default::default()
    }
    .insert(&txn)
    .await?;
    // Counts for the statistics like any other answer, but not a question
    // that was left open.
    if matches!(verdict, Verdict::Graded(_)) {
        answers::Model::store(&txn, user, &model, correct).await?;
    }
    txn.commit().await?;
    Ok(Outcome::Accepted)
}

/// The question of a round.
///
/// # Errors
/// When the query fails or the question is malformed.
pub async fn question(
    db: &impl ConnectionTrait,
    round: &Round,
) -> ModelResult<(items::Model, Item)> {
    let model = items::Entity::find_by_id(round.row.item_id)
        .one(db)
        .await?
        .ok_or_else(|| ModelError::EntityNotFound)?;
    let item = model.content().map_err(|e| ModelError::Any(e.into()))?;
    Ok((model, item))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn time(second: i64) -> DateTime<Utc> {
        DateTime::UNIX_EPOCH + Duration::seconds(second)
    }

    /// Started, with the first question at second 0 and 60 seconds for each.
    fn game(questions: i32) -> Game {
        let start = time(0).fixed_offset();
        let duel = Model {
            created_at: start,
            updated_at: start,
            id: 1,
            token: String::new(),
            school: "ahs".into(),
            questions,
            seconds: 60,
            started_at: Some(start),
            finished_at: None,
            seen_at: None,
            opponent_seen_at: None,
            user_id: 1,
            opponent_id: Some(2),
            gave_up_id: None,
            rematch_id: None,
        };
        let rounds = (1..=questions).map(|position| Round {
            row: duel_rounds::Model {
                created_at: start,
                updated_at: start,
                id: position.into(),
                position,
                started_at: (position == 1).then_some(start),
                closed_at: None,
                duel_id: 1,
                item_id: 1,
            },
            answers: vec![],
        });
        Game {
            duel,
            rounds: rounds.collect(),
        }
    }

    fn answer(user_id: i64, second: i64, points: i32) -> duel_answers::Model {
        let at = time(second).fixed_offset();
        duel_answers::Model {
            created_at: at,
            updated_at: at,
            id: 0,
            given: serde_json::json!([]),
            correct: points > 0,
            points,
            duel_round_id: 1,
            user_id,
        }
    }

    #[test]
    fn a_question_ends_with_the_second_answer() {
        let mut game = game(2);
        game.rounds[0].answers.push(answer(1, 10, 140));
        assert!(!game.advance(time(20)));
        game.rounds[0].answers.push(answer(2, 25, 0));
        assert!(game.advance(time(26)));
        assert_eq!(game.rounds[0].row.closed_at, Some(time(25).into()));
        assert_eq!(game.rounds[1].row.started_at, Some(time(35).into()));
        assert!(!game.advance(time(26)));
        assert_eq!(game.points_of(1), 140);
    }

    #[test]
    fn time_runs_out_with_some_grace() {
        let mut game = game(2);
        assert!(!game.advance(time(62)));
        assert!(game.advance(time(63)));
        assert_eq!(game.rounds[0].row.closed_at, Some(time(60).into()));
        assert!(game.duel.finished_at.is_none());
    }

    #[test]
    fn a_duel_that_both_left_ends_on_its_own() {
        let mut game = game(3);
        assert!(game.advance(time(10_000)));
        assert_eq!(game.duel.finished_at, Some(time(3 * 60 + 2 * 10).into()));
        assert_eq!(game.phase(), Phase::Finished);
        assert_eq!(game.ending(1), Ending::Draw);
        game.duel.gave_up_id = Some(1);
        assert_eq!(game.ending(1), Ending::Lost);
        assert_eq!(game.ending(2), Ending::Won);
    }

    #[test]
    fn faster_answers_get_more_points() {
        assert_eq!(points(time(0), time(0), 60), 150);
        assert_eq!(points(time(0), time(30), 60), 125);
        assert_eq!(points(time(0), time(62), 60), 100);
    }
}
