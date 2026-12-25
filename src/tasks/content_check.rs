use loco_rs::prelude::*;

use crate::content;

pub struct ContentCheck;

#[async_trait]
impl Task for ContentCheck {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "content_check".to_string(),
            detail: "Validate the question files under content/".to_string(),
        }
    }

    async fn run(&self, _ctx: &AppContext, _vars: &task::Vars) -> Result<()> {
        let problems = content::check()?;
        for problem in &problems {
            println!("{problem}");
        }
        if problems.is_empty() {
            println!("content is valid");
            Ok(())
        } else {
            Err(Error::string(&format!("{} problems", problems.len())))
        }
    }
}
