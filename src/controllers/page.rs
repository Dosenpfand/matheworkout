use loco_rs::{
    auth::session::{MaybeCurrentUser, Session},
    prelude::*,
};
use serde_json::json;

use crate::{models::users, views::layout::page};

#[debug_handler]
async fn index(
    ViewEngine(v): ViewEngine<TeraView>,
    MaybeCurrentUser(user): MaybeCurrentUser<users::Model>,
    session: Session,
    State(_ctx): State<AppContext>,
) -> Result<Response> {
    page(&v, session, user.as_ref(), "home/index.html", json!({}))
}

pub fn routes() -> Routes {
    Routes::new().add("/", get(index))
}
