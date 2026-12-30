use serde_json::json;
use sqlx::SqliteConnection;

use crate::repo::members::Person;

/// Shares the drawer only with these users.
pub async fn replace(
    db: &mut SqliteConnection,
    drawer_id: &str,
    members: &[Person],
) -> sqlx::Result<()> {
    sqlx::query("DELETE FROM drawer_members WHERE drawer_id = ?")
        .bind(drawer_id)
        .execute(&mut *db)
        .await?;
    let ids: Vec<_> = members.iter().map(|member| &member.id).collect();
    sqlx::query(
        "INSERT INTO drawer_members (drawer_id, user_id) SELECT ?, value FROM json_each(?)",
    )
    .bind(drawer_id)
    .bind(json!(ids).to_string())
    .execute(db)
    .await?;
    Ok(())
}
