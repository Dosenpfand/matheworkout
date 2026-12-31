mod account;
mod auth;
mod class_exams;
mod demo_accounts;
mod duels;
mod legacy_import;
mod pages;
mod practice;
mod reports;
mod review;
mod simulations;
mod teaching;

use std::future::Future;

use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use matheworkout::{
    app::App,
    models::users::{self, RegisterParams},
};

/// Runs a test against its own database, so tests can run in parallel, with a
/// client that keeps cookies like a browser.
pub async fn with_app<F, Fut>(test: F)
where
    F: FnOnce(TestServer, AppContext) -> Fut,
    Fut: Future<Output = ()>,
{
    let config = RequestConfigBuilder::new().save_cookies(true).build();
    request_config_with_create_db::<App, _, _>(config, |request, ctx| async move {
        let db = ctx.db.clone();
        test(request, ctx).await;
        // Postgres refuses to drop a database that still has connections.
        db.close().await.expect("close the test database");
    })
    .await;
}

/// Creates a user with the password `sehr-geheim-1`.
pub async fn register_user(ctx: &AppContext, email: &str, role: &str) -> users::Model {
    let params = RegisterParams {
        first_name: "Ada".into(),
        last_name: "Lovelace".into(),
        email: email.into(),
        password: "sehr-geheim-1".into(),
        password_confirmation: "sehr-geheim-1".into(),
        role: role.into(),
        school_type: "ahs".into(),
    };
    users::Model::register(&ctx.db, &params).await.unwrap()
}

/// Opens a page that has to work.
pub async fn visit(request: &TestServer, path: &str) -> String {
    let res = request.get(path).await;
    assert_eq!(res.status_code(), 200, "{path}: {}", res.text());
    res.text()
}

/// Sends a form that has to end in a redirect.
pub async fn post(request: &TestServer, path: &str, form: &[(&str, &str)]) {
    let res = request.post(path).form(form).await;
    let status = res.status_code();
    assert!(status.is_redirection(), "{path}: {status} {}", res.text());
}
