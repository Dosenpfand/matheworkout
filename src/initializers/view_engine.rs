use async_trait::async_trait;
use axum::{Extension, Router as AxumRouter};
use loco_rs::{
    app::{AppContext, Initializer},
    controller::views::{engines, ViewEngine},
    Result,
};

use crate::settings::Settings;

pub struct ViewEngineInitializer;

#[async_trait]
impl Initializer for ViewEngineInitializer {
    fn name(&self) -> String {
        "view-engine".to_string()
    }

    async fn after_routes(&self, router: AxumRouter, ctx: &AppContext) -> Result<AxumRouter> {
        // Link previews need complete addresses.
        let base_url = Settings::load(ctx)?.url("");
        let engine = engines::TeraView::build_with_post_process(move |tera| {
            tera.global_context().insert("base_url", &base_url);
            Ok(())
        })?;
        Ok(router.layer(Extension(ViewEngine::from(engine))))
    }
}
