//! Extractors for pages that not every signed-in user may see.
use axum::{
    extract::{FromRef, FromRequestParts},
    http::{request::Parts, StatusCode},
};
use loco_rs::{auth::session::CurrentUser, prelude::*};

use crate::models::users;

/// A signed-in teacher or admin.
pub struct Teacher(pub users::Model);

pub struct Admin(pub users::Model);

async fn user_if<S>(
    parts: &mut Parts,
    state: &S,
    allowed: impl Fn(&users::Model) -> bool,
) -> Result<users::Model, Response>
where
    AppContext: FromRef<S>,
    S: Send + Sync,
{
    let CurrentUser(user) =
        <CurrentUser<users::Model> as FromRequestParts<S>>::from_request_parts(parts, state)
            .await?;
    if allowed(&user) {
        Ok(user)
    } else {
        let text = "Diese Seite ist für dein Konto nicht freigeschaltet.";
        Err((StatusCode::FORBIDDEN, text).into_response())
    }
}

impl<S> FromRequestParts<S> for Teacher
where
    AppContext: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        user_if(parts, state, users::Model::can_teach)
            .await
            .map(Self)
    }
}

impl<S> FromRequestParts<S> for Admin
where
    AppContext: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Response> {
        user_if(parts, state, users::Model::is_admin)
            .await
            .map(Self)
    }
}
