use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use biomeos_key_librarian::audit;
use biomeos_key_librarian::broker::Broker;
use biomeos_key_librarian::cloudflare::DnsRecord;
use biomeos_key_librarian::custodian::{
    BearDogIdentityVerifier, CloudflareHttpSender, CustodianHandler, ProviderHttpConfig,
};
use biomeos_key_librarian::custody::{BearDogCustody, KeyringCustody};
use biomeos_key_librarian::identity::BearDogAuthenticator;
use biomeos_key_librarian::intake;
use biomeos_key_librarian::ipc::{
    IpcConfig, LocalEndpoint, LocalJsonRpcTransport, serve_custodian,
};
use biomeos_key_librarian::policy::Policy;
use biomeos_key_librarian::vps::{VpsDeploymentSpec, VpsProvider};
use clap::{Parser, Subcommand};
use zeroize::Zeroizing;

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
        #[arg(long, default_value_t = default_custodian_endpoint().to_owned())]
        custodian_endpoint: String,
        #[arg(long, default_value_t = default_bear_dog_endpoint().to_owned())]
        bear_dog_endpoint: String,
        #[arg(long)]
        principal: String,
        #[arg(long)]
        proof_file: PathBuf,
    },
    Custodian {
        #[arg(long, default_value_t = default_custodian_endpoint().to_owned())]
        listen: String,
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        ledger: PathBuf,
        #[arg(long, default_value_t = default_bear_dog_endpoint().to_owned())]
        bear_dog_endpoint: String,
        #[arg(long, default_value = "eco.primals.gaia.librarian")]
        vault_service: String,
    },
    Cloudflare {
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        ledger: PathBuf,
        #[arg(long, default_value_t = default_custodian_endpoint().to_owned())]
        custodian_endpoint: String,
        #[arg(long, default_value_t = default_bear_dog_endpoint().to_owned())]
        bear_dog_endpoint: String,
        #[arg(long)]
        principal: String,
        #[arg(long)]
        proof_file: PathBuf,
        #[command(subcommand)]
        operation: CloudflareCommand,
    },
    Hetzner {
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        ledger: PathBuf,
        #[arg(long, default_value_t = default_custodian_endpoint().to_owned())]
        custodian_endpoint: String,
        #[arg(long, default_value_t = default_bear_dog_endpoint().to_owned())]
        bear_dog_endpoint: String,
        #[arg(long)]
        principal: String,
        #[arg(long)]
        proof_file: PathBuf,
        #[command(subcommand)]
        operation: VpsCommand,
    },
    DigitalOcean {
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        ledger: PathBuf,
        #[arg(long, default_value_t = default_custodian_endpoint().to_owned())]
        custodian_endpoint: String,
        #[arg(long, default_value_t = default_bear_dog_endpoint().to_owned())]
        bear_dog_endpoint: String,
        #[arg(long)]
        principal: String,
        #[arg(long)]
        proof_file: PathBuf,
        #[command(subcommand)]
        operation: VpsCommand,
    },
    Vultr {
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        ledger: PathBuf,
        #[arg(long, default_value_t = default_custodian_endpoint().to_owned())]
        custodian_endpoint: String,
        #[arg(long, default_value_t = default_bear_dog_endpoint().to_owned())]
        bear_dog_endpoint: String,
        #[arg(long)]
        principal: String,
        #[arg(long)]
        proof_file: PathBuf,
        #[command(subcommand)]
        operation: VpsCommand,
    },
    Ovh {
        #[arg(long)]
        policy: PathBuf,
        #[arg(long)]
        ledger: PathBuf,
        #[arg(long, default_value_t = default_custodian_endpoint().to_owned())]
        custodian_endpoint: String,
        #[arg(long, default_value_t = default_bear_dog_endpoint().to_owned())]
        bear_dog_endpoint: String,
        #[arg(long)]
        principal: String,
        #[arg(long)]
        proof_file: PathBuf,
        #[command(subcommand)]
        operation: VpsCommand,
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

#[derive(Debug, Subcommand)]
enum CloudflareCommand {
    TokenVerify {
        handle: String,
    },
    ZonesRead {
        handle: String,
    },
    DnsRead {
        handle: String,
        zone_id: String,
    },
    DnsPlan {
        handle: String,
        current: PathBuf,
        desired: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum VpsCommand {
    #[command(
        visible_alias = "servers-read",
        visible_alias = "droplets-read",
        visible_alias = "instances-read",
        visible_alias = "vps-read"
    )]
    InventoryRead { handle: String },
    #[command(
        visible_alias = "server-plan",
        visible_alias = "droplet-plan",
        visible_alias = "instance-plan",
        visible_alias = "vps-plan"
    )]
    DeploymentPlan { handle: String, spec: PathBuf },
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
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
        Command::Serve {
            policy,
            listen,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
        } => {
            refuse_non_loopback(listen.ip())?;
            let policy = Arc::new(Policy::from_path(&policy)?);
            let proof = Zeroizing::new(tokio::fs::read(proof_file).await?);
            let verified = BearDogAuthenticator::new(local_transport(&bear_dog_endpoint)?)
                .verify(principal, proof.clone())
                .await?;
            let transport = local_transport(&custodian_endpoint)?;
            let custody = Arc::new(BearDogCustody::new(transport, verified.authorize(proof)));
            let url = intake::serve(listen, custody, policy).await?;
            println!("Blind Librarian intake: {url}");
            futures::future::pending::<()>().await;
        }
        Command::Custodian {
            listen,
            policy,
            ledger,
            bear_dog_endpoint,
            vault_service,
        } => {
            launch_custodian(listen, policy, ledger, bear_dog_endpoint, vault_service).await?;
        }
        Command::Cloudflare {
            policy,
            ledger,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
            operation,
        } => {
            run_cloudflare(
                policy,
                ledger,
                custodian_endpoint,
                bear_dog_endpoint,
                principal,
                proof_file,
                operation,
            )
            .await?;
        }
        command @ (Command::Hetzner { .. }
        | Command::DigitalOcean { .. }
        | Command::Vultr { .. }
        | Command::Ovh { .. }) => run_vps_command(command).await?,
    }
    Ok(())
}

async fn run_vps_command(command: Command) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let (provider, policy, ledger, custodian, bear_dog, principal, proof, operation) = match command
    {
        Command::Hetzner {
            policy,
            ledger,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
            operation,
        } => (
            VpsProvider::Hetzner,
            policy,
            ledger,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
            operation,
        ),
        Command::DigitalOcean {
            policy,
            ledger,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
            operation,
        } => (
            VpsProvider::DigitalOcean,
            policy,
            ledger,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
            operation,
        ),
        Command::Vultr {
            policy,
            ledger,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
            operation,
        } => (
            VpsProvider::Vultr,
            policy,
            ledger,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
            operation,
        ),
        Command::Ovh {
            policy,
            ledger,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
            operation,
        } => (
            VpsProvider::Ovh,
            policy,
            ledger,
            custodian_endpoint,
            bear_dog_endpoint,
            principal,
            proof_file,
            operation,
        ),
        _ => return Err("not a VPS command".into()),
    };
    run_vps(
        provider, policy, ledger, custodian, bear_dog, principal, proof, operation,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn run_cloudflare(
    policy: PathBuf,
    ledger: PathBuf,
    custodian_endpoint: String,
    bear_dog_endpoint: String,
    principal: String,
    proof_file: PathBuf,
    operation: CloudflareCommand,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let proof = Zeroizing::new(tokio::fs::read(proof_file).await?);
    let verified = BearDogAuthenticator::new(local_transport(&bear_dog_endpoint)?)
        .verify(principal, proof.clone())
        .await?;
    let broker = Broker::new(
        Policy::from_path(&policy)?,
        Arc::new(BearDogCustody::new(
            local_transport(&custodian_endpoint)?,
            verified.authorize(proof),
        )),
        Arc::new(audit::AuditLedger::open(ledger)?),
    );
    match operation {
        CloudflareCommand::TokenVerify { handle } => {
            print_provider_response(&broker.token_verify(&verified, &handle).await?);
        }
        CloudflareCommand::ZonesRead { handle } => {
            print_provider_response(&broker.zones_read(&verified, &handle).await?);
        }
        CloudflareCommand::DnsRead { handle, zone_id } => {
            print_provider_response(&broker.dns_read(&verified, &handle, &zone_id).await?);
        }
        CloudflareCommand::DnsPlan {
            handle,
            current,
            desired,
        } => {
            let current = read_dns_records(&current).await?;
            let desired = read_dns_records(&desired).await?;
            let plan = broker.dns_plan(&verified, &handle, &current, &desired)?;
            println!("{}", serde_json::to_string_pretty(&plan)?);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn run_vps(
    provider: VpsProvider,
    policy: PathBuf,
    ledger: PathBuf,
    custodian_endpoint: String,
    bear_dog_endpoint: String,
    principal: String,
    proof_file: PathBuf,
    operation: VpsCommand,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let proof = Zeroizing::new(tokio::fs::read(proof_file).await?);
    let verified = BearDogAuthenticator::new(local_transport(&bear_dog_endpoint)?)
        .verify(principal, proof.clone())
        .await?;
    let broker = Broker::new(
        Policy::from_path(&policy)?,
        Arc::new(BearDogCustody::new(
            local_transport(&custodian_endpoint)?,
            verified.authorize(proof),
        )),
        Arc::new(audit::AuditLedger::open(ledger)?),
    );
    match operation {
        VpsCommand::InventoryRead { handle } => {
            let response = match provider {
                VpsProvider::Hetzner => broker.hetzner_servers_read(&verified, &handle).await?,
                VpsProvider::DigitalOcean => {
                    broker
                        .digitalocean_droplets_read(&verified, &handle)
                        .await?
                }
                VpsProvider::Vultr => broker.vultr_instances_read(&verified, &handle).await?,
                VpsProvider::Ovh => broker.ovh_vps_read(&verified, &handle).await?,
            };
            print_provider_response(&response);
        }
        VpsCommand::DeploymentPlan { handle, spec } => {
            let spec: VpsDeploymentSpec = serde_json::from_slice(&tokio::fs::read(spec).await?)?;
            let plan = match provider {
                VpsProvider::Hetzner => broker.hetzner_server_plan(&verified, &handle, spec)?,
                VpsProvider::DigitalOcean => {
                    broker.digitalocean_droplet_plan(&verified, &handle, spec)?
                }
                VpsProvider::Vultr => broker.vultr_instance_plan(&verified, &handle, spec)?,
                VpsProvider::Ovh => broker.ovh_vps_plan(&verified, &handle, spec)?,
            };
            println!("{}", serde_json::to_string_pretty(&plan)?);
        }
    }
    Ok(())
}

async fn launch_custodian(
    listen: String,
    policy: PathBuf,
    ledger: PathBuf,
    bear_dog_endpoint: String,
    vault_service: String,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let sender = Arc::new(CloudflareHttpSender::new(&ProviderHttpConfig {
        timeout: std::time::Duration::from_secs(30),
        connect_timeout: std::time::Duration::from_secs(10),
        max_response_bytes: 1024 * 1024,
    })?);
    let custody = Arc::new(KeyringCustody::new(vault_service, sender));
    let verifier = Arc::new(BearDogIdentityVerifier::new(local_transport(
        &bear_dog_endpoint,
    )?));
    let handler = Arc::new(CustodianHandler::new(
        custody,
        verifier,
        Arc::new(Policy::from_path(&policy)?),
        Arc::new(audit::AuditLedger::open(ledger)?),
    ));
    run_custodian(listen, handler).await?;
    Ok(())
}

async fn read_dns_records(
    path: &std::path::Path,
) -> Result<Vec<DnsRecord>, Box<dyn std::error::Error + Send + Sync>> {
    Ok(serde_json::from_slice(&tokio::fs::read(path).await?)?)
}

fn print_provider_response(response: &biomeos_key_librarian::custody::ProviderResponse) {
    let document = serde_json::from_slice::<serde_json::Value>(&response.body).ok();
    let success = document
        .as_ref()
        .and_then(|value| value.get("success"))
        .and_then(serde_json::Value::as_bool);
    let result_count = document
        .as_ref()
        .and_then(|value| value.get("result"))
        .and_then(serde_json::Value::as_array)
        .map(Vec::len);
    println!(
        "{}",
        serde_json::json!({
            "http_status": response.status,
            "success": success,
            "result_count": result_count,
            "body_bytes": response.body.len(),
        })
    );
}

fn local_transport(
    endpoint: &str,
) -> Result<LocalJsonRpcTransport, Box<dyn std::error::Error + Send + Sync>> {
    LocalJsonRpcTransport::new(IpcConfig {
        endpoint: local_endpoint(endpoint)?,
        connect_timeout: std::time::Duration::from_secs(5),
        request_timeout: std::time::Duration::from_secs(60),
        max_request_bytes: 128 * 1024,
        max_response_bytes: 2 * 1024 * 1024,
    })
    .map_err(Into::into)
}

fn local_endpoint(endpoint: &str) -> Result<LocalEndpoint, &'static str> {
    if let Some(address) = endpoint.strip_prefix("tcp://") {
        let address = address
            .parse::<SocketAddr>()
            .map_err(|_| "invalid loopback TCP endpoint")?;
        if !address.ip().is_loopback() {
            return Err("TCP endpoint must be loopback");
        }
        return Ok(LocalEndpoint::Tcp(address));
    }
    #[cfg(windows)]
    {
        Ok(LocalEndpoint::NamedPipe(endpoint.to_owned()))
    }
    #[cfg(unix)]
    {
        Ok(LocalEndpoint::Unix(PathBuf::from(endpoint)))
    }
}

async fn run_custodian<C, V>(
    endpoint: String,
    handler: Arc<CustodianHandler<C, V>>,
) -> Result<(), biomeos_key_librarian::ipc::IpcError>
where
    C: biomeos_key_librarian::custody::SecretCustody + 'static,
    V: biomeos_key_librarian::custodian::IdentityVerifier + 'static,
{
    #[cfg(windows)]
    {
        serve_custodian(endpoint, handler, 128 * 1024).await
    }
    #[cfg(unix)]
    {
        serve_custodian(PathBuf::from(endpoint), handler, 128 * 1024).await
    }
}

#[cfg(windows)]
fn default_custodian_endpoint() -> &'static str {
    r"\\.\pipe\gaia-key-custodian"
}

#[cfg(unix)]
fn default_custodian_endpoint() -> &'static str {
    "/tmp/gaia-key-custodian.sock"
}

#[cfg(windows)]
fn default_bear_dog_endpoint() -> &'static str {
    r"\\.\pipe\beardog"
}

#[cfg(unix)]
fn default_bear_dog_endpoint() -> &'static str {
    "/tmp/beardog.sock"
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

    #[test]
    fn bear_dog_tcp_transport_is_loopback_only() {
        assert!(local_endpoint("tcp://127.0.0.1:9200").is_ok());
        assert!(local_endpoint("tcp://0.0.0.0:9200").is_err());
        assert!(local_endpoint("tcp://192.0.2.1:9200").is_err());
    }
}
