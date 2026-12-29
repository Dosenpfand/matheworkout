#![allow(elided_lifetimes_in_paths)]
#![allow(clippy::wildcard_imports)]
pub use sea_orm_migration::prelude::*;
mod m20220101_000001_users;
mod m20261225_000001_practice;
mod m20261226_000001_classes;
mod m20261226_000002_goals;
mod m20261226_000003_avatars;
mod m20261227_000001_simulations;
mod m20261227_000002_reports;
mod m20261227_000003_class_exams;
mod m20261227_000004_confirmed_reports;
mod m20261228_000001_duels;
mod m20261228_000002_drawn_avatars;
mod m20261228_000003_items_in_content;
mod m20261229_000001_earlier_answers;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20220101_000001_users::Migration),
            Box::new(m20261225_000001_practice::Migration),
            Box::new(m20261226_000001_classes::Migration),
            Box::new(m20261226_000002_goals::Migration),
            Box::new(m20261226_000003_avatars::Migration),
            Box::new(m20261227_000001_simulations::Migration),
            Box::new(m20261227_000002_reports::Migration),
            Box::new(m20261227_000003_class_exams::Migration),
            Box::new(m20261227_000004_confirmed_reports::Migration),
            Box::new(m20261228_000001_duels::Migration),
            Box::new(m20261228_000002_drawn_avatars::Migration),
            Box::new(m20261228_000003_items_in_content::Migration),
            Box::new(m20261229_000001_earlier_answers::Migration),
            // inject-above (do not remove this comment)
        ]
    }
}
