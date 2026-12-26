use clap::{Parser, Subcommand};
use mydrawers::{admin, config::Config, healthcheck, serve};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the web server (default)
    Serve,
    /// Exit with 0 if the local server answers on /healthz
    Healthcheck,
    /// Manage accounts
    #[command(subcommand)]
    Admin(AdminCommand),
}

#[derive(Subcommand)]
enum AdminCommand {
    /// Print a new random password, unlink the user's Google account, sign them out everywhere and
    /// revoke their MCP tokens
    ResetPassword {
        #[arg(long)]
        email: String,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let command = Cli::parse().command.unwrap_or(Command::Serve);
    let config = Config::from_env(std::env::var)?;

    match command {
        Command::Serve => {
            tracing_subscriber::fmt().init();
            serve::run(config).await?;
        }
        Command::Healthcheck => healthcheck::run(config.bind)?,
        Command::Admin(AdminCommand::ResetPassword { email }) => {
            let password = admin::reset_password(&config, &email).await?;
            println!("{}", password.expose());
        }
    }
    Ok(())
}
