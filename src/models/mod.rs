// sea-orm writes `pub enum Relation {}` for tables with no relations, and
// `cargo loco db entities` rewrites these files, so the allow lives here.
// `unknown_lints` keeps toolchains older than the `empty_enums` lint quiet.
#[allow(unknown_lints, clippy::empty_enums)]
pub mod _entities;
pub mod answers;
pub mod exams;
pub mod items;
pub mod loco_remember_tokens;
pub mod loco_sessions;
pub mod tasks;
pub mod topics;
pub mod user_achievements;
pub mod users;
