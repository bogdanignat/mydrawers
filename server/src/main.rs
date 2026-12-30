use clap::{Parser, Subcommand};
use mydrawers::{admin, config::Config, healthcheck, mcp, serve};
use tracing::Level;
use tracing_subscriber::{filter::Targets, fmt::MakeWriter, prelude::*};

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
    /// Serve MCP on stdin and stdout, for the user of the token in MYDRAWERS_TOKEN
    Mcp,
    /// Exit with 0 if the local server answers on /healthz
    Healthcheck,
    /// Manage accounts and make backups
    #[command(subcommand)]
    Admin(AdminCommand),
}

#[derive(Subcommand)]
enum AdminCommand {
    /// Print a new random password, unlink the user's Google account, sign them out everywhere,
    /// revoke their MCP tokens and disconnect their apps
    ResetPassword {
        #[arg(long)]
        email: String,
    },
    /// Write a copy of the whole database to stdout, also while the server is running
    Backup,
    /// Write the content of a file from a drawer to stdout, also while the server is running
    File {
        /// From the table `drawer_files`
        id: String,
    },
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let command = Cli::parse().command.unwrap_or(Command::Serve);
    let config = Config::from_env(std::env::var)?;

    match command {
        Command::Serve => {
            start_log(std::io::stdout);
            serve::run(config).await?;
        }
        Command::Mcp => {
            // Stdout is only for the protocol.
            start_log(std::io::stderr);
            mcp::stdio::run(config).await?;
        }
        Command::Healthcheck => healthcheck::run(config.bind)?,
        Command::Admin(AdminCommand::ResetPassword { email }) => {
            let password = admin::reset_password(&config, &email).await?;
            println!("{}", password.expose());
        }
        Command::Admin(AdminCommand::Backup) => {
            admin::backup(&config, &mut std::io::stdout()).await?;
        }
        Command::Admin(AdminCommand::File { id }) => {
            admin::file(&config, &id, &mut std::io::stdout()).await?;
        }
    }
    Ok(())
}

fn start_log(writer: impl for<'a> MakeWriter<'a> + Send + Sync + 'static) {
    // rmcp reports the start and the end of every request as info.
    let levels = Targets::new()
        .with_default(Level::INFO)
        .with_target("rmcp", Level::WARN);
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_writer(writer))
        .with(levels)
        .init();
}
