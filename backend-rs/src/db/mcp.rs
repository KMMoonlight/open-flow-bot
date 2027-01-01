use sqlx::SqlitePool;

use super::models::McpServerRow;

pub struct McpServerInput {
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub args_json: String,
    pub env_json: String,
    pub cwd: Option<String>,
    pub url: Option<String>,
    pub auth_header: Option<String>,
    pub auth_secret: Option<String>,
    pub auth_type: String,
    pub oauth_token_url: Option<String>,
    pub oauth_client_id: Option<String>,
    pub oauth_client_secret: Option<String>,
    pub oauth_refresh_token: Option<String>,
    pub oauth_scope: Option<String>,
    pub oauth_token_auth: String,
    pub enabled: bool,
}

pub async fn list_for_user(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Vec<McpServerRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM mcp_servers WHERE user_id = ? ORDER BY created_at DESC",
        super::models::MCP_SERVER_COLUMNS
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

pub async fn find_for_user(
    pool: &SqlitePool,
    server_id: &str,
    user_id: &str,
) -> Result<Option<McpServerRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM mcp_servers WHERE id = ? AND user_id = ?",
        super::models::MCP_SERVER_COLUMNS
    ))
    .bind(server_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

pub async fn list_enabled(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Vec<McpServerRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM mcp_servers WHERE enabled = 1 AND user_id = ? ORDER BY created_at ASC",
        super::models::MCP_SERVER_COLUMNS
    ))
    .bind(user_id)
    .fetch_all(pool)
    .await
}

pub async fn find_enabled(
    pool: &SqlitePool,
    server_id: &str,
    user_id: &str,
) -> Result<Option<McpServerRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "SELECT {} FROM mcp_servers WHERE id = ? AND user_id = ? AND enabled = 1",
        super::models::MCP_SERVER_COLUMNS
    ))
    .bind(server_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
}

pub async fn user_ids_with_servers(pool: &SqlitePool) -> Result<Vec<String>, sqlx::Error> {
    let rows: Vec<(String,)> = sqlx::query_as("SELECT DISTINCT user_id FROM mcp_servers")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|(user_id,)| user_id).collect())
}

pub async fn create(
    pool: &SqlitePool,
    id: &str,
    user_id: &str,
    input: &McpServerInput,
    created_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO mcp_servers(id, user_id, name, transport, command, args_json, env_json, cwd, url, \
           auth_header, auth_secret, auth_type, oauth_token_url, oauth_client_id, oauth_client_secret, \
           oauth_refresh_token, oauth_scope, oauth_token_auth, enabled, tools_json, created_at, updated_at) \
         VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, NULL, ?, ?)",
    )
    .bind(id)
    .bind(user_id)
    .bind(&input.name)
    .bind(&input.transport)
    .bind(&input.command)
    .bind(&input.args_json)
    .bind(&input.env_json)
    .bind(&input.cwd)
    .bind(&input.url)
    .bind(&input.auth_header)
    .bind(&input.auth_secret)
    .bind(&input.auth_type)
    .bind(&input.oauth_token_url)
    .bind(&input.oauth_client_id)
    .bind(&input.oauth_client_secret)
    .bind(&input.oauth_refresh_token)
    .bind(&input.oauth_scope)
    .bind(&input.oauth_token_auth)
    .bind(if input.enabled { 1 } else { 0 })
    .bind(created_at)
    .bind(created_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn update(
    pool: &SqlitePool,
    server_id: &str,
    user_id: &str,
    input: &McpServerInput,
    updated_at: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query(
        "UPDATE mcp_servers SET name = ?, transport = ?, command = ?, args_json = ?, env_json = ?, \
           cwd = ?, url = ?, auth_header = ?, auth_secret = ?, auth_type = ?, oauth_token_url = ?, \
           oauth_client_id = ?, oauth_client_secret = ?, oauth_refresh_token = ?, oauth_scope = ?, \
           oauth_token_auth = ?, enabled = ?, tools_json = NULL, updated_at = ? \
         WHERE id = ? AND user_id = ?",
    )
    .bind(&input.name)
    .bind(&input.transport)
    .bind(&input.command)
    .bind(&input.args_json)
    .bind(&input.env_json)
    .bind(&input.cwd)
    .bind(&input.url)
    .bind(&input.auth_header)
    .bind(&input.auth_secret)
    .bind(&input.auth_type)
    .bind(&input.oauth_token_url)
    .bind(&input.oauth_client_id)
    .bind(&input.oauth_client_secret)
    .bind(&input.oauth_refresh_token)
    .bind(&input.oauth_scope)
    .bind(&input.oauth_token_auth)
    .bind(if input.enabled { 1 } else { 0 })
    .bind(updated_at)
    .bind(server_id)
    .bind(user_id)
    .execute(pool)
    .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn delete(
    pool: &SqlitePool,
    server_id: &str,
    user_id: &str,
) -> Result<bool, sqlx::Error> {
    let result = sqlx::query("DELETE FROM mcp_servers WHERE id = ? AND user_id = ?")
        .bind(server_id)
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected() == 1)
}

pub async fn set_tools_json(
    pool: &SqlitePool,
    server_id: &str,
    tools_json: Option<&str>,
    updated_at: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE mcp_servers SET tools_json = ?, updated_at = ? WHERE id = ?")
        .bind(tools_json)
        .bind(updated_at)
        .bind(server_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn has_enabled_stdio(pool: &SqlitePool, user_id: &str) -> Result<bool, sqlx::Error> {
    let row: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM mcp_servers WHERE user_id = ? AND enabled = 1 AND transport = 'stdio' LIMIT 1",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.is_some())
}

pub async fn transport_of(
    pool: &SqlitePool,
    server_id: &str,
    user_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("SELECT transport FROM mcp_servers WHERE id = ? AND user_id = ?")
        .bind(server_id)
        .bind(user_id)
        .fetch_optional(pool)
        .await
}

pub async fn summaries(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Vec<(String, String, String, Option<String>, i64)>, sqlx::Error> {
    sqlx::query_as(
        "SELECT id, name, transport, url, enabled FROM mcp_servers WHERE user_id = ? ORDER BY created_at ASC",
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
}

pub async fn enable_target(
    pool: &SqlitePool,
    user_id: &str,
    target: &str,
) -> Result<Option<(String, String)>, sqlx::Error> {
    let mut rows:Vec<(String,String,i64)>=sqlx::query_as("SELECT id,updated_at,enabled FROM mcp_servers WHERE user_id=? AND (id=? OR name=?) ORDER BY (id=?) DESC LIMIT 2")
        .bind(user_id).bind(target).bind(target).bind(target).fetch_all(pool).await?;
    if rows.is_empty() || rows[0].2 != 0 || (rows.len() > 1 && rows[0].0 != target) {
        return Ok(None);
    }
    let (id, updated, _) = rows.swap_remove(0);
    Ok(Some((id, updated)))
}

pub async fn enable_checked(
    pool: &SqlitePool,
    user_id: &str,
    id: &str,
    expected: &str,
    updated_at: &str,
) -> Result<bool, sqlx::Error> {
    Ok(sqlx::query("UPDATE mcp_servers SET enabled=1,updated_at=? WHERE user_id=? AND id=? AND enabled=0 AND updated_at=?")
        .bind(updated_at).bind(user_id).bind(id).bind(expected).execute(pool).await?.rows_affected()==1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::db;

    async fn pool() -> (tempfile::TempDir, SqlitePool) {
        let dir = tempfile::TempDir::new().unwrap();
        let config = Config::build(dir.path().to_path_buf()).unwrap();
        let pool = db::connect(&config).await.unwrap();
        (dir, pool)
    }

    fn input(name: &str, transport: &str) -> McpServerInput {
        McpServerInput {
            name: name.to_string(),
            transport: transport.to_string(),
            command: None,
            args_json: "[]".to_string(),
            env_json: "{}".to_string(),
            cwd: None,
            url: Some("https://example.test/mcp".to_string()),
            auth_header: None,
            auth_secret: None,
            auth_type: "header".to_string(),
            oauth_token_url: None,
            oauth_client_id: None,
            oauth_client_secret: None,
            oauth_refresh_token: None,
            oauth_scope: None,
            oauth_token_auth: "body".to_string(),
            enabled: true,
        }
    }

    #[tokio::test]
    async fn enabling_requires_one_unchanged_connection() {
        let (_dir, pool) = pool().await;
        let mut server = input("same", "http");
        server.enabled = false;
        for id in ["a", "b"] {
            create(&pool, id, "u", &server, "v1").await.unwrap();
        }
        assert!(enable_target(&pool, "u", "same").await.unwrap().is_none());
        let (id, v) = enable_target(&pool, "u", "a").await.unwrap().unwrap();
        update(&pool, &id, "u", &server, "v2").await.unwrap();
        assert!(!enable_checked(&pool, "u", &id, &v, "v3").await.unwrap());
        assert!(enable_checked(&pool, "u", &id, "v2", "v3").await.unwrap());
        assert_eq!(
            find_for_user(&pool, "b", "u")
                .await
                .unwrap()
                .unwrap()
                .enabled,
            0
        );
    }

    #[tokio::test]
    async fn writes_land_in_the_right_columns_and_stay_scoped() {
        let (_dir, pool) = pool().await;
        let mut server = input("srv", "http");
        server.auth_secret = Some("auth-secret".into());
        server.oauth_client_secret = Some("oauth-secret".into());
        create(&pool, "s-1", "u-1", &server, "2024-01-01T00:00:00Z")
            .await
            .unwrap();

        let row = find_for_user(&pool, "s-1", "u-1").await.unwrap().unwrap();
        assert_eq!(row.auth_secret.as_deref(), Some("auth-secret"));
        assert_eq!(row.oauth_client_secret.as_deref(), Some("oauth-secret"));
        assert_eq!(row.transport, "http");
        assert!(row.tools_json.is_none());

        assert!(find_for_user(&pool, "s-1", "u-2").await.unwrap().is_none());
        assert!(
            !update(
                &pool,
                "s-1",
                "u-2",
                &input("x", "http"),
                "2024-02-01T00:00:00Z"
            )
            .await
            .unwrap()
        );
        assert!(!delete(&pool, "s-1", "u-2").await.unwrap());
        assert_eq!(
            transport_of(&pool, "s-1", "u-1").await.unwrap().as_deref(),
            Some("http")
        );
    }

    #[tokio::test]
    async fn stdio_detection_and_user_scan() {
        let (_dir, pool) = pool().await;
        create(
            &pool,
            "s-http",
            "u-1",
            &input("h", "http"),
            "2024-01-01T00:00:00Z",
        )
        .await
        .unwrap();
        assert!(!has_enabled_stdio(&pool, "u-1").await.unwrap());
        create(
            &pool,
            "s-stdio",
            "u-1",
            &input("s", "stdio"),
            "2024-01-02T00:00:00Z",
        )
        .await
        .unwrap();
        assert!(has_enabled_stdio(&pool, "u-1").await.unwrap());
        assert!(!has_enabled_stdio(&pool, "u-2").await.unwrap());

        let users = user_ids_with_servers(&pool).await.unwrap();
        assert_eq!(users, vec!["u-1".to_string()]);
        assert_eq!(list_enabled(&pool, "u-1").await.unwrap().len(), 2);
    }
}
