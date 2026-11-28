use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use biomeos_key_librarian::audit;
use biomeos_key_librarian::custody::{
    BearDogCustody, BearDogTransport, CustodyError, CustodyFuture, JsonRpcRequest, JsonRpcResponse,
};
use biomeos_key_librarian::intake;
use biomeos_key_librarian::policy::Policy;
use clap::{Parser, Subcommand};

#[derive(Debug, Parser)]
#[command(name = "biomeos-key-librarian")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    Policy {
        #[command(subcommand)]
        command: PolicyCommand,
    },
    Serve {
        #[arg(long)]
        policy: PathBuf,
        #[arg(long, default_value = "127.0.0.1:0")]
        listen: SocketAddr,
    },
    Ledger {
        #[command(subcommand)]
        command: LedgerCommand,
    },
}

#[derive(Debug, Subcommand)]
enum PolicyCommand {
    Validate { path: PathBuf },
}

#[derive(Debug, Subcommand)]
enum LedgerCommand {
    Verify { path: PathBuf },
}

struct UnavailableBearDog;

impl BearDogTransport for UnavailableBearDog {
    fn call(&self, _request: JsonRpcRequest) -> CustodyFuture<'_, JsonRpcResponse> {
        Box::pin(async { Err(CustodyError::Unavailable) })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::Policy {
            command: PolicyCommand::Validate { path },
        } => {
            let policy = Policy::from_path(&path)?;
            println!("valid policy: {} handle(s)", policy.handles.len());
        }
        Command::Ledger {
            command: LedgerCommand::Verify { path },
        } => {
            let count = audit::verify(&path)?;
            println!("valid ledger: {count} entries");
        }
        Command::Serve { policy, listen } => {
            refuse_non_loopback(listen.ip())?;
            let policy = Arc::new(Policy::from_path(&policy)?);
            let custody = Arc::new(BearDogCustody::new(UnavailableBearDog));
            let url = intake::serve(listen, custody, policy).await?;
            println!("Blind Librarian intake: {url}");
            futures::future::pending::<()>().await;
        }
    }
    Ok(())
}

fn refuse_non_loopback(ip: IpAddr) -> Result<(), &'static str> {
    if ip.is_loopback() {
        Ok(())
    } else {
        Err("serve refuses non-loopback listen addresses")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serve_address_must_be_loopback() {
        assert!(refuse_non_loopback(IpAddr::from([127, 0, 0, 1])).is_ok());
        assert!(refuse_non_loopback(IpAddr::from([0, 0, 0, 0])).is_err());
    }
}
