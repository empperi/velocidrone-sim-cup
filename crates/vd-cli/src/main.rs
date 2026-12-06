//! Binary entry point for the `vd-cli` command-line tool.

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    vd_cli::run_from_env().await
}
