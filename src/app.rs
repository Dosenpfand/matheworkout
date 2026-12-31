use async_trait::async_trait;
use loco_rs::{
    app::{AppContext, Hooks, Initializer},
    bgworker::Queue,
    boot::{create_app, BootResult, StartMode},
    config::Config,
    controller::AppRoutes,
    db::truncate_table,
    environment::Environment,
    task::Tasks,
    Result,
};
use migration::Migrator;
use std::path::Path;

#[allow(unused_imports)]
use crate::{controllers, initializers, models::_entities::users, tasks};

pub struct App;
#[async_trait]
impl Hooks for App {
    fn app_name() -> &'static str {
        env!("CARGO_CRATE_NAME")
    }

    fn app_version() -> String {
        format!(
            "{} ({})",
            env!("CARGO_PKG_VERSION"),
            option_env!("BUILD_SHA")
                .or(option_env!("GITHUB_SHA"))
                .unwrap_or("dev")
        )
    }

    async fn boot(
        mode: StartMode,
        environment: &Environment,
        config: Config,
    ) -> Result<BootResult> {
        create_app::<Self, Migrator>(mode, environment, config).await
    }

    async fn initializers(_ctx: &AppContext) -> Result<Vec<Box<dyn Initializer>>> {
        Ok(vec![Box::new(
            initializers::view_engine::ViewEngineInitializer,
        )])
    }

    fn routes(ctx: &AppContext) -> AppRoutes {
        let routes = AppRoutes::with_default_routes() // controller routes below
            .add_route(controllers::auth::routes())
            .add_route(controllers::browse::routes())
            .add_route(controllers::groups::routes())
            .add_route(controllers::assignments::routes())
            .add_route(controllers::print::routes())
            .add_route(controllers::account::routes())
            .add_route(controllers::admin::routes())
            .add_route(controllers::practice::routes())
            .add_route(controllers::simulations::routes())
            .add_route(controllers::duels::routes())
            .add_route(controllers::class_exams::routes())
            .add_route(controllers::page::routes());
        // Shows solutions and writes to `content/`: never on the live site.
        if ctx.environment == Environment::Production {
            routes
        } else {
            routes.add_route(controllers::review::routes())
        }
    }
    async fn connect_workers(_ctx: &AppContext, _queue: &Queue) -> Result<()> {
        Ok(())
    }

    fn register_tasks(tasks: &mut Tasks) {
        tasks.register(tasks::content_check::ContentCheck);
        tasks.register(tasks::content_import::ContentImport);
        tasks.register(tasks::demo_accounts::DemoAccounts);
        tasks.register(tasks::legacy_import::LegacyImport);
        tasks.register(tasks::make_admin::MakeAdmin);
        // tasks-inject (do not remove)
    }
    async fn truncate(ctx: &AppContext) -> Result<()> {
        truncate_table(&ctx.db, users::Entity).await?;
        Ok(())
    }
    async fn seed(_ctx: &AppContext, _base: &Path) -> Result<()> {
        Ok(())
    }
}
