//! Accounts and classes to try the site with, for a demo or development.
use std::fmt;

use loco_rs::{hash, prelude::*};
use sea_orm::{PaginatorTrait, TransactionTrait};

use crate::models::{
    learning_groups,
    users::{self, RegisterParams},
};

const PASSWORD_LENGTH: usize = 16;
const TEACHER: (&str, &str) = ("Tina", "Lehner");
const CLASSES: [(&str, [(&str, &str); 4]); 2] = [
    (
        "7A",
        [
            ("Anna", "Auer"),
            ("Ben", "Berger"),
            ("Clara", "Czerny"),
            ("David", "Dorfer"),
        ],
    ),
    (
        "8B",
        [
            ("Emma", "Egger"),
            ("Felix", "Fuchs"),
            ("Greta", "Gruber"),
            ("Hannes", "Huber"),
        ],
    ),
];

pub struct DemoAccounts;

#[async_trait]
impl Task for DemoAccounts {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "demo_accounts".to_string(),
            detail: "Create an admin, a teacher and two classes with random passwords and print \
                them. Does nothing when there are users already"
                .to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, _vars: &task::Vars) -> Result<()> {
        let accounts = create(&ctx.db).await?;
        if accounts.is_empty() {
            println!("There are users already, no demo accounts created.");
            return Ok(());
        }
        println!("Demo accounts, their passwords are shown only this once:");
        for account in accounts {
            println!("{account}");
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Account {
    pub user: users::Model,
    pub password: String,
    pub class: Option<&'static str>,
}

impl fmt::Display for Account {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (role, email) = (&self.user.role, &self.user.email);
        write!(f, "  {role:<8} {email:<28} {}", self.password)?;
        self.class.map_or(Ok(()), |class| write!(f, "  {class}"))
    }
}

/// Creates all of them or none. Empty when the database had users already.
///
/// # Errors
/// When hashing or a query fails.
pub async fn create(db: &DatabaseConnection) -> Result<Vec<Account>> {
    if users::Entity::find().count(db).await? > 0 {
        return Ok(Vec::new());
    }
    let txn = db.begin().await?;
    let admin = account(&txn, "admin", ("Ada", "Admin"), users::ROLE_ADMIN, None).await?;
    let teacher = account(&txn, "teacher", TEACHER, users::ROLE_TEACHER, None).await?;
    let mut students = Vec::new();
    for (class, names) in CLASSES {
        let group = learning_groups::Model::create(&txn, &teacher.user, class).await?;
        for name in names {
            let mailbox = name.0.to_lowercase();
            let student = account(&txn, &mailbox, name, users::ROLE_STUDENT, Some(class)).await?;
            group.add_member(&txn, student.user.id).await?;
            students.push(student);
        }
    }
    txn.commit().await?;
    let mut accounts = vec![admin, teacher];
    accounts.append(&mut students);
    Ok(accounts)
}

/// An account that can sign in right away.
async fn account(
    db: &impl ConnectionTrait,
    mailbox: &str,
    (first_name, last_name): (&str, &str),
    role: &str,
    class: Option<&'static str>,
) -> Result<Account> {
    let password = hash::random_string(PASSWORD_LENGTH);
    let params = RegisterParams {
        first_name: first_name.to_string(),
        last_name: last_name.to_string(),
        email: format!("{mailbox}@example.com"),
        password: password.clone(),
        password_confirmation: password.clone(),
        role: role.to_string(),
        school_type: "ahs".to_string(),
    };
    let user = users::Model::register(db, &params).await?;
    let user = user.into_active_model().verified(db).await?;
    Ok(Account {
        user,
        password,
        class,
    })
}
