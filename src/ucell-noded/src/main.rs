//! Foreground per-host node-port registry. This is not an Erlang EPMD endpoint.
use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use ucell_distributed::discovery::{DiscoveryConfig, DiscoveryServer, DEFAULT_DISCOVERY_PORT};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => { eprintln!("ucell-noded: {error}"); ExitCode::FAILURE }
    }
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut listen = SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_DISCOVERY_PORT));
    let mut seen_listen = false;
    let mut remote_queries = false;
    let mut check_only = false;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.as_str() {
            "--version" if !seen_listen && !remote_queries && !check_only && arguments.len() == 0 => {
                println!("ucell-noded {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" | "-h" => {
                println!("ucell-noded [--listen <IP:PORT>] [--allow-remote-queries] [--check]\n\
                    ucell-noded --version\n\
                    Per-host ucell node-port discovery (not Erlang EPMD).\n\
                    Default: 127.0.0.1:{DEFAULT_DISCOVERY_PORT}; loopback only.\n\
                    --allow-remote-queries enables trusted-network LOOKUP/LIST; REGISTER stays loopback.\n\
                    --check validates configuration without binding a socket.\n\
                    Port 0 selects an available port. Ctrl-C terminates this foreground process.\n\
                    Registration TCP connections hold their leases; messages use a separate transport.");
                return Ok(());
            }
            "--listen" if !seen_listen => {
                listen = arguments.next().ok_or("--listen requires IP:PORT")?.parse()?;
                seen_listen = true;
            }
            "--listen" => return Err("--listen was specified more than once".into()),
            "--allow-remote-queries" if !remote_queries => remote_queries = true,
            "--allow-remote-queries" => return Err("duplicate --allow-remote-queries".into()),
            "--check" if !check_only => check_only = true,
            "--check" => return Err("duplicate --check".into()),
            _ => return Err(format!("unknown argument {argument:?}; use --help").into()),
        }
    }
    let config = DiscoveryConfig { listen, allow_remote_queries: remote_queries, ..DiscoveryConfig::default() };
    config.validate()?;
    if check_only {
        println!("checked node-port discovery: listen={listen} remoteQueries={remote_queries}");
        return Ok(());
    }
    let server = DiscoveryServer::bind(config)?;
    println!("ucell node-port discovery listening on {} (Ctrl-C to stop)", server.local_addr()?);
    server.run()?;
    Ok(())
}
