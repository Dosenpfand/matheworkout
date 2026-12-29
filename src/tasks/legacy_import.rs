//! Takes over accounts, classes and answer counts from the previous (Python) site.
use std::collections::{BTreeMap, HashSet};

use loco_rs::prelude::*;
use sea_orm::{Database, FromQueryResult, PaginatorTrait, TransactionTrait};
use uuid::Uuid;

use crate::{
    legacy_password,
    models::{
        group_members, learning_groups, select,
        user_achievements::{self, ACHIEVEMENTS},
        users,
    },
};

/// The previous site stored this instead of a hash until a student chose a password.
const NO_PASSWORD: &str = "NO_PASSWORD_IMPORTED_USER";
/// Rows per insert; Postgres takes at most 65535 values at once.
const CHUNK: usize = 1000;

pub struct LegacyImport;

#[async_trait]
impl Task for LegacyImport {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "legacy_import".to_string(),
            detail: "Copy users, classes and answer counts from the previous site at \
                LEGACY_DATABASE_URL to an empty database: legacy_import [dry_run:true]"
                .to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        // A typo such as `dryrun:true` must not import for real.
        let dry_run = match vars.args() {
            [] => false,
            [arg] if arg == "dry_run:true" => true,
            _ => return Err(Error::string("the only argument is dry_run:true")),
        };
        let url = std::env::var("LEGACY_DATABASE_URL")
            .map_err(|_| Error::string("LEGACY_DATABASE_URL is not set"))?;
        let old = Database::connect(url).await?;
        let report = import(&old, &ctx.db, dry_run).await?;
        println!("{report:#?}");
        println!(
            "{}",
            if dry_run {
                "Dry run: nothing was changed."
            } else {
                "Done."
            }
        );
        Ok(())
    }
}

/// What was copied, and the old ids of what was not.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub users_by_role: BTreeMap<String, usize>,
    /// Imported by a teacher and never signed in
    pub users_without_password: usize,
    /// They have to use "Passwort vergessen".
    pub users_with_unknown_hash: Vec<i64>,
    pub inactive_users: usize,
    pub users_without_email: Vec<i64>,
    pub groups: usize,
    pub groups_without_owner: Vec<i64>,
    pub members: usize,
    pub achievements: usize,
    pub answers: i64,
    pub correct: i64,
}

#[derive(Debug, FromQueryResult)]
struct OldUser {
    id: i64,
    first_name: String,
    last_name: String,
    email: String,
    password: String,
    active: bool,
    created_at: DateTimeWithTimeZone,
    created_by: Option<i64>,
    school_type: String,
    confirmed: bool,
    role: String,
    answers: i32,
    correct: i32,
}

#[derive(Debug, FromQueryResult)]
struct OldGroup {
    id: i64,
    name: String,
    owner: Option<i64>,
}

#[derive(Debug, FromQueryResult)]
struct OldMember {
    group_id: i64,
    user_id: i64,
}

#[derive(Debug, FromQueryResult)]
struct OldAchievement {
    user_id: i64,
    name: String,
}

async fn old_users(old: &DatabaseConnection) -> Result<Vec<OldUser>> {
    let sql = "
        SELECT u.id::bigint, coalesce(u.first_name, '') AS first_name,
            coalesce(u.last_name, '') AS last_name, coalesce(u.email, '') AS email,
            coalesce(u.password, '') AS password, coalesce(u.active, false) AS active,
            coalesce(u.created_on AT TIME ZONE 'UTC', now()) AS created_at,
            u.created_by_fk::bigint AS created_by, lower(u.school_type::text) AS school_type,
            u.email_confirmation_token IS NULL AS confirmed,
            CASE WHEN 'Admin' = ANY(r.names) THEN 'admin'
                WHEN 'Teacher' = ANY(r.names) THEN 'teacher' ELSE 'student' END AS role,
            coalesce(a.answers, 0)::integer AS answers, coalesce(a.correct, 0)::integer AS correct
        FROM ab_user u
        LEFT JOIN (SELECT x.user_id, array_agg(r.name::text) AS names
            FROM ab_user_role x JOIN ab_role r ON r.id = x.role_id GROUP BY x.user_id) r ON r.user_id = u.id
        LEFT JOIN (SELECT user_id, count(*) AS answers, count(*) FILTER (WHERE is_answer_correct) AS correct
            FROM assoc_user_question GROUP BY user_id) a ON a.user_id = u.id
        ORDER BY u.id";
    Ok(select(old, sql, []).await?)
}

/// Old ids of accounts that would have the same address in lower case.
fn duplicates(users: &[OldUser]) -> Vec<Vec<i64>> {
    let mut by_email: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for user in users {
        let ids = by_email.entry(users::normalize_email(&user.email));
        ids.or_default().push(user.id);
    }
    by_email.into_values().filter(|ids| ids.len() > 1).collect()
}

fn new_user(old: &OldUser, ids: &HashSet<i64>) -> users::ActiveModel {
    let has_password = old.password != NO_PASSWORD;
    let password = if has_password {
        old.password.clone()
    } else {
        users::NO_PASSWORD.to_string()
    };
    let imported_by = old
        .created_by
        .filter(|id| !has_password && ids.contains(id));
    let verified_at = (old.confirmed && has_password).then_some(old.created_at);
    users::ActiveModel {
        id: ActiveValue::set(old.id),
        created_at: ActiveValue::set(old.created_at),
        // Inserting many at once skips `before_save`.
        pid: ActiveValue::set(Uuid::new_v4()),
        email: ActiveValue::set(users::normalize_email(&old.email)),
        password: ActiveValue::set(password),
        first_name: ActiveValue::set(old.first_name.trim().to_string()),
        last_name: ActiveValue::set(old.last_name.trim().to_string()),
        role: ActiveValue::set(old.role.clone()),
        school_type: ActiveValue::set(old.school_type.clone()),
        email_verified_at: ActiveValue::set(verified_at),
        imported_by: ActiveValue::set(imported_by),
        earlier_answers: ActiveValue::set(old.answers),
        earlier_correct: ActiveValue::set(old.correct),
        ..Default::default()
    }
}

async fn insert<A>(txn: &impl ConnectionTrait, rows: Vec<A>) -> Result<usize>
where
    A: ActiveModelTrait + Send,
{
    let count = rows.len();
    let mut rows = rows.into_iter().peekable();
    while rows.peek().is_some() {
        let chunk: Vec<A> = rows.by_ref().take(CHUNK).collect();
        <A::Entity as EntityTrait>::insert_many(chunk)
            .exec_without_returning(txn)
            .await?;
    }
    Ok(count)
}

/// Copies everything or nothing; the old database is only read. Ids stay the
/// same. Classes get new links to join: the old ones shared their tokens.
///
/// # Errors
/// When there are users already, when two accounts have the same address, or
/// when a query fails.
pub async fn import(
    old: &DatabaseConnection,
    new: &DatabaseConnection,
    dry_run: bool,
) -> Result<Report> {
    let txn = new.begin().await?;
    if users::Entity::find().count(&txn).await? > 0 {
        return Err(Error::string("there are users already"));
    }
    let mut report = Report::default();

    let (active, inactive): (Vec<_>, Vec<_>) =
        old_users(old).await?.into_iter().partition(|u| u.active);
    report.inactive_users = inactive.len();
    let (accounts, without_email): (Vec<_>, Vec<_>) =
        active.into_iter().partition(|u| u.email.contains('@'));
    report.users_without_email = without_email.iter().map(|u| u.id).collect();
    let duplicates = duplicates(&accounts);
    if !duplicates.is_empty() {
        return Err(Error::string(&format!(
            "accounts with the same address, by id: {duplicates:?}"
        )));
    }
    let ids: HashSet<i64> = accounts.iter().map(|u| u.id).collect();
    for user in &accounts {
        *report.users_by_role.entry(user.role.clone()).or_default() += 1;
        report.answers += i64::from(user.answers);
        report.correct += i64::from(user.correct);
        if user.password == NO_PASSWORD {
            report.users_without_password += 1;
        } else if !legacy_password::is_legacy(&user.password) {
            report.users_with_unknown_hash.push(user.id);
        }
    }
    let rows = accounts.iter().map(|u| new_user(u, &ids)).collect();
    insert(&txn, rows).await?;

    let sql =
        "SELECT id::bigint, name, created_by_fk::bigint AS owner FROM learning_group ORDER BY id";
    let groups: Vec<OldGroup> = select(old, sql, []).await?;
    let mut group_ids = HashSet::new();
    let mut rows = Vec::new();
    for group in groups {
        let Some(owner) = group.owner.filter(|id| ids.contains(id)) else {
            report.groups_without_owner.push(group.id);
            continue;
        };
        group_ids.insert(group.id);
        rows.push(learning_groups::ActiveModel {
            id: ActiveValue::set(group.id),
            ..learning_groups::ActiveModel::new(owner, &group.name)
        });
    }
    report.groups = insert(&txn, rows).await?;

    let sql = "SELECT learning_group_id::bigint AS group_id, user_id::bigint FROM assoc_user_learning_group";
    let members: Vec<OldMember> = select(old, sql, []).await?;
    let rows = members
        .iter()
        .filter(|m| group_ids.contains(&m.group_id) && ids.contains(&m.user_id))
        .map(|m| group_members::ActiveModel {
            learning_group_id: ActiveValue::set(m.group_id),
            user_id: ActiveValue::set(m.user_id),
            ..Default::default()
        })
        .collect();
    report.members = insert(&txn, rows).await?;

    let sql = "SELECT x.user_id::bigint, a.name FROM assoc_user_achievement x
        JOIN achievement a ON a.id = x.achievement_id GROUP BY x.user_id, a.name";
    let achievements: Vec<OldAchievement> = select(old, sql, []).await?;
    let rows = achievements
        .into_iter()
        .filter(|x| ids.contains(&x.user_id) && ACHIEVEMENTS.iter().any(|a| a.name == x.name))
        .map(|x| user_achievements::ActiveModel {
            user_id: ActiveValue::set(x.user_id),
            name: ActiveValue::set(x.name),
            ..Default::default()
        })
        .collect();
    report.achievements = insert(&txn, rows).await?;

    // New rows continue after the ids that were taken over.
    txn.execute_unprepared(
        "SELECT setval(pg_get_serial_sequence('users', 'id'), max(id)) FROM users;
        SELECT setval(pg_get_serial_sequence('learning_groups', 'id'), max(id)) FROM learning_groups;",
    )
    .await?;
    if dry_run {
        txn.rollback().await?;
    } else {
        txn.commit().await?;
    }
    Ok(report)
}
