use sea_orm::entity::prelude::*;

pub use super::_entities::group_members::{ActiveModel, Column, Entity, Model};

impl ActiveModelBehavior for ActiveModel {}
