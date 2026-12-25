use sea_orm::entity::prelude::*;

pub use super::_entities::assignment_items::{ActiveModel, Column, Entity, Model};

impl ActiveModelBehavior for ActiveModel {}
