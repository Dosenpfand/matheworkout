// sea-orm writes `pub enum Relation {}` for tables with no relations, and
// `cargo loco db entities` rewrites these files, so the allow lives here.
// `unknown_lints` keeps toolchains older than the `empty_enums` lint quiet.
#[allow(unknown_lints, clippy::empty_enums)]
pub mod _entities;
pub mod answers;
pub mod assignment_items;
pub mod assignments;
pub mod attempts;
pub mod avatars;
pub mod class_exams;
pub mod duel_answers;
pub mod duel_rounds;
pub mod duels;
pub mod exams;
pub mod group_members;
pub mod items;
pub mod learning_groups;
pub mod loco_remember_tokens;
pub mod loco_sessions;
pub mod reports;
pub mod simulation_items;
pub mod simulations;
pub mod tasks;
pub mod topics;
pub mod user_achievements;
pub mod users;

use loco_rs::prelude::*;
use sea_orm::{DbBackend, FromQueryResult, Statement, Value};

/// Rows of a hand-written query, for what the entities cannot express.
pub(crate) async fn select<T: FromQueryResult>(
    db: &impl ConnectionTrait,
    sql: &str,
    values: impl IntoIterator<Item = Value>,
) -> ModelResult<Vec<T>> {
    let statement = Statement::from_sql_and_values(DbBackend::Postgres, sql, values);
    Ok(T::find_by_statement(statement).all(db).await?)
}
