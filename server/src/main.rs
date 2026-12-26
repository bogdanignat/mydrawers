use clap::{Parser, Subcommand};
use mydrawers::{config::Config, healthcheck, serve};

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
    }
    Ok(())
}
