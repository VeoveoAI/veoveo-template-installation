use std::{path::PathBuf, process::ExitCode};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use veoveo_installer::{
    apply,
    diagnostics::{self, Code, Report},
    hub,
    identity::{self, keycloak},
    inputs::Inputs,
    run,
};

/// Makes a cluster match this installation repository.
#[derive(Parser)]
#[command(version)]
struct Cli {
    /// The installation repository.
    #[arg(long, default_value = ".")]
    repository: PathBuf,
    /// The operator's private directory (mode 0700) holding private.toml; the Mac
    /// fixtures keep theirs in the repository's ignored state/ instead.
    #[arg(long, env = "VEOVEO_INSTALLER_PRIVATE")]
    private: Option<PathBuf>,
    /// Print a typed diagnostic document for plan, doctor or preflight.
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Show, in apply's order, what differs between this repository and what runs, what
    /// could not be read and what apply still has to do. Changes nothing. Exits 0 when
    /// everything was read and matches; 2 for differences, 3 for unreadable state,
    /// 4 for both and 1 when planning fails.
    Plan {
        /// Plan only this step; repeat for several.
        #[arg(long = "step")]
        steps: Vec<String>,
    },
    /// Verify operator access to the declared owners. Makes no installation change.
    Doctor,
    /// Verify operator access, node pressure and capacity before deployment or build.
    Preflight {
        /// Estimated additional peak bytes the planned work will require.
        #[arg(long, default_value_t = 0)]
        peak_bytes: u64,
    },
    /// Make exactly the plan's changes, step by step, checking each, and stop at the first
    /// failure with its evidence. Changes nothing unless the plan read every piece and
    /// has a change for every difference. Run again, it changes nothing.
    Apply {
        /// Apply only this step; repeat for several.
        #[arg(long = "step")]
        steps: Vec<String>,
        /// Only start stopped, matching always-on sandboxes in the named steps.
        #[arg(long, requires = "steps")]
        start_stopped: bool,
    },
    /// Sign in to Hub through the browser as an installation administrator, so plan
    /// can read Hub's control plane. The grant is stored where the Hub SDK CLI keeps it.
    Login {
        /// Print the sign-in address instead of opening a browser.
        #[arg(long)]
        no_browser: bool,
    },
    /// Prepare installation identity.
    #[command(subcommand)]
    Identity(IdentityCommand),
    /// Prepare the Mac development fixtures of local Keycloak, OpenShell and Hub.
    #[command(subcommand)]
    Fixture(FixtureCommand),
}

#[derive(Subcommand)]
enum IdentityCommand {
    /// Prepare Hub's trusted files in the private directory from the identity
    /// provider's registration: hub.env with Hub's keys, made once and never replaced,
    /// the authorization server's key set and the seed hub.json.
    Hub {
        /// Verify the existing files and say what would be written; write nothing.
        #[arg(long)]
        check: bool,
        /// Rotate a secret [identity.secrets] supplies: set its hub.env line to the value
        /// its file now holds. Repeat it for more; Hub's own keys, origin and settings
        /// cannot be named.
        #[arg(long, value_name = "NAME")]
        rotate: Vec<String>,
    },
}

#[derive(Subcommand)]
enum FixtureCommand {
    /// Provision the persistent local Keycloak with its database, TLS edge, permanent
    /// administrator and realm.
    Keycloak {
        /// Renew only the identity TLS leaf under its existing CA and key.
        #[arg(long)]
        renew_identity_certificate: bool,
    },
    /// Configure the local OpenShell gateway's OIDC clients.
    Openshell,
    /// Prepare the fixture Hub's catalog, keys and local Keycloak service clients.
    Hub {
        #[arg(long, default_value = keycloak::HUB_ORIGIN)]
        hub_origin: String,
        /// Bind the private vv-services/artifact server.
        #[arg(long)]
        include_artifact: bool,
        /// Bind vv-services/media, which needs Artifact.
        #[arg(long)]
        include_media: bool,
        /// Bind vv-services/embedding, adding no role or billed risk.
        #[arg(long)]
        include_embedding: bool,
    },
    /// Configure only a local human PKCE client and write a catalog candidate, which is
    /// published separately through Hub's administrative route.
    PublicClient {
        /// A fresh snapshot of the active control plane.
        #[arg(long)]
        control_plane_file: PathBuf,
        /// The private candidate to write.
        #[arg(long)]
        output_control_plane: PathBuf,
        /// The existing MCP resource of the client.
        #[arg(long)]
        protected_resource: String,
        /// The tenant the client and its members belong to.
        #[arg(long)]
        tenant: String,
        #[arg(long = "member-object-id", required = true)]
        members: Vec<String>,
        #[arg(long = "client-redirect-uri", required = true)]
        redirects: Vec<String>,
        #[arg(long, default_value = "opencode-local")]
        application_client_id: String,
    },
}

impl Command {
    fn report_action(&self) -> Option<&'static str> {
        match self {
            Self::Plan { .. } => Some("plan"),
            Self::Doctor => Some("doctor"),
            Self::Preflight { .. } => Some("preflight"),
            _ => None,
        }
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let action = cli.command.report_action();
    let json = cli.json;
    if json && action.is_none() {
        eprintln!("veoveo-installer: --json applies only to plan, doctor and preflight");
        return ExitCode::FAILURE;
    }
    let result = match veoveo_hub_sdk::tls::install() {
        Ok(()) => run(cli).await,
        Err(error) => Err(error.into()),
    };
    match result {
        Ok(code) => code,
        Err(error) => {
            if let Some(action) = action.filter(|_| json) {
                let report = Report::initialization_failed(action, diagnostics::classify(&error));
                let _ = report.print(true);
            } else {
                eprintln!("veoveo-installer: {error:#}");
            }
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<ExitCode> {
    let inputs = || -> Result<Inputs> {
        let private = cli
            .private
            .as_deref()
            .context("this command needs --private, the operator's private directory")?;
        Inputs::read(&cli.repository, private).context(Code::InvalidConfiguration)
    };
    match &cli.command {
        Command::Plan { steps } => {
            let inputs = inputs()?;
            let (plan, _) = if cli.json {
                run::plan_with_interaction(&inputs, steps, false).await?
            } else {
                run::plan(&inputs, steps).await?
            };
            let report = Report::plan(&plan);
            if cli.json {
                report.print(true)?;
            } else {
                print!("{}", plan.render());
            }
            Ok(ExitCode::from(report.status))
        }
        Command::Doctor | Command::Preflight { .. } => {
            let peak = match &cli.command {
                Command::Preflight { peak_bytes } => Some(*peak_bytes),
                _ => None,
            };
            let report = diagnostics::run(&inputs()?, peak).await;
            report.print(cli.json)?;
            Ok(ExitCode::from(report.status))
        }
        Command::Apply {
            steps,
            start_stopped,
        } => {
            apply::apply(&inputs()?, steps, *start_stopped).await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Login { no_browser } => {
            hub::login(&inputs()?, *no_browser).await?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Identity(IdentityCommand::Hub { check, rotate }) => {
            let report = identity::hub::prepare(&inputs()?, *check, rotate)?;
            for line in report.lines {
                println!("{line}");
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Fixture(fixture) => {
            fixture_command(&cli.repository, fixture).await?;
            Ok(ExitCode::SUCCESS)
        }
    }
}

async fn fixture_command(repository: &std::path::Path, command: &FixtureCommand) -> Result<()> {
    match command {
        FixtureCommand::Keycloak {
            renew_identity_certificate,
        } => keycloak::provision(repository, *renew_identity_certificate).await,
        FixtureCommand::Openshell => keycloak::configure_openshell(repository).await,
        FixtureCommand::Hub {
            hub_origin,
            include_artifact,
            include_media,
            include_embedding,
        } => {
            keycloak::configure_hub(
                repository,
                hub_origin,
                *include_artifact,
                *include_media,
                *include_embedding,
            )
            .await
        }
        FixtureCommand::PublicClient {
            control_plane_file,
            output_control_plane,
            protected_resource,
            tenant,
            members,
            redirects,
            application_client_id,
        } => {
            keycloak::prepare_public_client(
                repository,
                control_plane_file,
                output_control_plane,
                &keycloak::PublicClient {
                    client_id: application_client_id.clone(),
                    members: members.clone(),
                    tenant: tenant.clone(),
                    resource: protected_resource.clone(),
                    redirects: redirects.clone(),
                },
            )
            .await
        }
    }
}
