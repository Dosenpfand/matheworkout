use loco_rs::prelude::*;

use crate::models::users;

pub struct MakeAdmin;

#[async_trait]
impl Task for MakeAdmin {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "make_admin".to_string(),
            detail: "Give a registered user the admin role: make_admin email:a@b.at".to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let user = users::Model::find_by_email(&ctx.db, vars.cli_arg("email")?).await?;
        let user = user
            .into_active_model()
            .change_role(&ctx.db, users::ROLE_ADMIN)
            .await?;
        println!("{} is an admin now", user.email);
        Ok(())
    }
}
