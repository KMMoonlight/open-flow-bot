use personal_agent_backend::auth::Device;
use personal_agent_backend::config::Config;
use personal_agent_backend::db;
use personal_agent_backend::services::pairing::create_pairing_code;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let args: Vec<String> = std::env::args().collect();
    let config = Config::from_env()?;
    config.ensure_dirs()?;
    let pool = db::connect(&config).await?;

    match args.get(1).map(String::as_str) {
        Some("pair") => {
            let code = create_pairing_code(&pool, 10).await?;
            println!("Pairing code: {code}");
            println!("Expires in: 10 minutes");
            if let Some(base) = &config.public_base_url {
                println!("Server: {base}");
            }
            println!();
            println!("Open the app, enter the server URL, then this code.");
        }
        Some("devices") => {
            let rows: Vec<Device> =
                sqlx::query_as("SELECT * FROM devices ORDER BY created_at DESC")
                    .fetch_all(&pool)
                    .await?;
            if rows.is_empty() {
                println!("No devices paired. Run: admin pair");
            }
            for row in rows {
                let state = if row.revoked_at.is_some() {
                    "revoked"
                } else {
                    "active"
                };
                println!(
                    "{}  {:8}  {:8}  {}  last_seen={:?}",
                    row.id, state, row.platform, row.name, row.last_seen_at
                );
            }
        }
        Some("revoke") => {
            let Some(device_id) = args.get(2) else {
                eprintln!("usage: admin revoke <device_id>");
                std::process::exit(2);
            };
            let result = sqlx::query(
                "UPDATE devices SET revoked_at = ? WHERE id = ? AND revoked_at IS NULL",
            )
            .bind(db::now_iso())
            .bind(device_id)
            .execute(&pool)
            .await?;
            if result.rows_affected() == 1 {
                println!("revoked");
            } else {
                println!("device not found or already revoked");
            }
        }
        _ => {
            eprintln!("usage: admin <pair|devices|revoke>");
            std::process::exit(2);
        }
    }
    Ok(())
}
