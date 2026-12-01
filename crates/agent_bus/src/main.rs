use anyhow::{bail, Result};
use rmcp::ServiceExt;
use warp_agent_bus::mcp::{Bridge, INSTRUCTIONS};

#[tokio::main]
async fn main() -> Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("mcp") => {
            let bridge = Bridge::from_env()?;
            let bridge = if std::env::args().nth(2).as_deref() == Some("--native-directory") {
                let directory = std::env::current_dir()?;
                bridge.with_native_directory(directory.to_str().ok_or_else(|| anyhow::anyhow!("Native workspace must be UTF-8"))?.to_owned())
            } else { bridge };
            bridge.serve(warp_agent_bus::mcp::legacy_transport(rmcp::transport::stdio()).await?).await?.waiting().await?;
        }
        Some("remote-stdio") => {
            warp_agent_bus::transport::retired_remote_stdio().await?;
        }
        Some("memory-import") => {
            let mut args = std::env::args_os().skip(2);
            let directory = args.next().map(std::path::PathBuf::from)
                .ok_or_else(|| anyhow::anyhow!("Usage: warpai-agent memory-import <state-directory> <memory.toml>"))?;
            let source = args.next().map(std::path::PathBuf::from)
                .ok_or_else(|| anyhow::anyhow!("Missing memory TOML path"))?;
            anyhow::ensure!(args.next().is_none(), "Unexpected memory import argument");
            let count = warp_agent_bus::memory_library::import(&directory, &source)?;
            println!("Published {count} memory notes");
        }
        Some("instructions") => println!("{INSTRUCTIONS}"),
        Some("forward") => {
            let endpoint = std::env::args().nth(2).ok_or_else(|| anyhow::anyhow!("Missing native MCP relay"))?;
            warp_agent_bus::session::forward(&endpoint).await?;
        }
        _ => bail!("Usage: warpai-agent <mcp|instructions|memory-import>. Configure this executable as a local stdio MCP server in a managed Warpai terminal."),
    }
    Ok(())
}
