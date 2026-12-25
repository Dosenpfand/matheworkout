mod auth;
mod practice;
mod review;

use std::future::Future;

use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use matheworkout::app::App;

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
