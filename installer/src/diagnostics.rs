//! Read the operator's existing owners and deployment capacity. Reports contain
//! fixed categories and numeric measurements, never object payloads or credentials.
use std::{
    collections::BTreeMap,
    fmt,
    future::Future,
    io,
    process::Stdio,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use k8s_openapi::api::{
    apps::v1::StatefulSet,
    core::v1::{Node, Pod, Service},
    discovery::v1::EndpointSlice,
};
use kube::{Api, Client, ResourceExt as _, api::ListParams};
use openshell_sdk::{SdkError, ServiceStatus, raw::proto};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::time::timeout;

use crate::{
    capacity::Capacity,
    declaration::StepKind,
    hub,
    inputs::Inputs,
    kubernetes, openshell,
    plan::{Plan, State},
    yaml,
};

const READ_LIMIT: Duration = Duration::from_secs(15);
const GATEWAY_LIMIT: Duration = Duration::from_secs(45);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Name {
    Initialization,
    Comparison,
    LocalTools,
    Kubernetes,
    #[serde(rename = "openshell")]
    OpenShell,
    Sandbox,
    Hub,
    Nodes,
    NodeFilesystem,
    ImageFilesystem,
    Registry,
    Buildkit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    Ok,
    Skipped,
    Missing,
    Unreachable,
    Unauthenticated,
    Refused,
    Unreadable,
    Unhealthy,
    InsufficientCapacity,
    InvalidConfiguration,
    Timeout,
    Failed,
    Matches,
    Differences,
    DifferencesAndUnreadable,
    NotReady,
    RuntimeTerminated,
    Stopped,
    DiskPressure,
    MemoryPressure,
    PidPressure,
    MissingHelm,
    MissingKubectl,
}

impl fmt::Display for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Code {}

impl Code {
    fn remedy(self) -> &'static str {
        match self {
            Self::Ok | Self::Matches | Self::Skipped => "",
            Self::MissingHelm => "Install Helm for the declared releases.",
            Self::MissingKubectl => "Install kubectl for the declared Kubernetes rendering steps.",
            Self::Unauthenticated => {
                "Verify the existing operator sign-in and renew it interactively if required."
            }
            Self::Refused => "Check the operator's permissions at the indicated owner.",
            Self::Unreachable | Self::Timeout => {
                "Check connectivity to the declared service before retrying."
            }
            Self::InsufficientCapacity | Self::DiskPressure => {
                "Provide sufficient available capacity before starting the planned work."
            }
            Self::RuntimeTerminated | Self::Stopped => {
                "Review the scoped installation plan. If the sandbox should run, use recover --step <step> --start-stopped."
            }
            Self::NotReady | Self::MemoryPressure | Self::PidPressure | Self::Unhealthy => {
                "Inspect the affected node or workload and restore readiness."
            }
            Self::Unreadable | Self::InvalidConfiguration => {
                "Inspect the declaration, permissions, or required measurements."
            }
            _ => "Inspect the failed check before applying changes.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Outcome {
    Ready,
    Failed,
    Matches,
    Differences,
    Unreadable,
    DifferencesAndUnreadable,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
struct Counts {
    matching: u64,
    differences: u64,
    unreadable: u64,
}

impl Counts {
    fn comparison(self) -> (u8, Outcome, Code) {
        match (self.differences > 0, self.unreadable > 0) {
            (false, false) => (0, Outcome::Matches, Code::Matches),
            (true, false) => (2, Outcome::Differences, Code::Differences),
            (false, true) => (3, Outcome::Unreadable, Code::Unreadable),
            (true, true) => (
                4,
                Outcome::DifferencesAndUnreadable,
                Code::DifferencesAndUnreadable,
            ),
        }
    }

    fn add(&mut self, other: Self) {
        self.matching += other.matching;
        self.differences += other.differences;
        self.unreadable += other.unreadable;
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Check {
    name: Name,
    code: Code,
    elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    step: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sandbox: Option<u32>,
    #[serde(skip)]
    sandbox_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    node: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    route: Option<openshell::Route>,
    #[serde(skip_serializing_if = "Option::is_none")]
    counts: Option<Counts>,
    #[serde(skip_serializing_if = "Option::is_none")]
    available_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    capacity_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    eviction_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    minimum_reclaim_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    peak_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    required_bytes: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    node_count: Option<u32>,
}

impl Check {
    fn new(name: Name, code: Code, started: Instant) -> Self {
        Self {
            name,
            code,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
            step: None,
            sandbox: None,
            sandbox_label: None,
            node: None,
            route: None,
            counts: None,
            available_bytes: None,
            capacity_bytes: None,
            eviction_bytes: None,
            minimum_reclaim_bytes: None,
            peak_bytes: None,
            required_bytes: None,
            node_count: None,
        }
    }
    fn measured(name: Name, code: Code, elapsed_ms: u64) -> Self {
        let mut check = Self::new(name, code, Instant::now());
        check.elapsed_ms = elapsed_ms;
        check
    }
    fn with_node(mut self, node: u32) -> Self {
        self.node = Some(node);
        self
    }
    fn with_capacity(mut self, capacity: Capacity) -> Self {
        self.available_bytes = Some(capacity.available);
        self.capacity_bytes = Some(capacity.capacity);
        self.eviction_bytes = Some(capacity.eviction);
        self.minimum_reclaim_bytes = Some(capacity.minimum_reclaim);
        self.peak_bytes = Some(capacity.peak);
        self.required_bytes = Some(capacity.required);
        self
    }
}

#[derive(Serialize)]
pub struct Report {
    action: &'static str,
    pub status: u8,
    outcome: Outcome,
    checks: Vec<Check>,
    #[serde(skip_serializing_if = "Option::is_none")]
    counts: Option<Counts>,
}

impl Report {
    pub fn initialization_failed(action: &'static str, code: Code) -> Self {
        Self {
            action,
            status: 1,
            outcome: Outcome::Failed,
            checks: vec![Check::new(Name::Initialization, code, Instant::now())],
            counts: None,
        }
    }

    pub fn plan(plan: &Plan) -> Self {
        let mut total = Counts::default();
        let mut checks = Vec::new();
        for step in &plan.steps {
            let mut counts = Counts::default();
            for item in &step.items {
                match item.state {
                    State::Unread(_) | State::Refused(_) | State::Unusable(_) => {
                        counts.unreadable += 1
                    }
                    _ if item.matches() => counts.matching += 1,
                    _ => counts.differences += 1,
                }
            }
            total.add(counts);
            let mut check = Check::new(Name::Comparison, counts.comparison().2, Instant::now());
            check.elapsed_ms = step.elapsed_ms;
            check.step = Some(u32::try_from(step.position).unwrap_or(u32::MAX));
            check.counts = Some(counts);
            checks.push(check);
        }
        if checks.is_empty() {
            return Self::initialization_failed("plan", Code::InvalidConfiguration);
        }
        let (status, outcome, _) = total.comparison();
        Self {
            action: "plan",
            status,
            outcome,
            checks,
            counts: Some(total),
        }
    }

    fn diagnostic(action: &'static str, checks: Vec<Check>) -> Self {
        let failed = checks
            .iter()
            .any(|check| !matches!(check.code, Code::Ok | Code::Skipped));
        Self {
            action,
            status: u8::from(failed),
            outcome: if failed {
                Outcome::Failed
            } else {
                Outcome::Ready
            },
            checks,
            counts: None,
        }
    }

    pub fn print(&self, json: bool) -> Result<()> {
        if json {
            println!("{}", serde_json::to_string_pretty(self)?);
        } else {
            for check in &self.checks {
                print!("{:?}", check.name);
                if let Some(label) = &check.sandbox_label {
                    print!(" {label}");
                }
                if let Some(node) = check.node {
                    print!(" node {node}");
                }
                if let Some(route) = check.route {
                    print!(" via {route:?}");
                }
                println!("  {} ({} ms)", check.code, check.elapsed_ms);
                if let (Some(available), Some(required)) =
                    (check.available_bytes, check.required_bytes)
                {
                    println!(
                        "  {available} bytes available; {required} bytes required (eviction threshold, minimum reclaim and peak estimate)"
                    );
                }
                let remedy = match (check.name, check.code) {
                    (Name::OpenShell, Code::Missing | Code::Unauthenticated) => {
                        "Verify the configured OpenShell gateway profile and operator sign-in."
                    }
                    (Name::Hub, Code::Unauthenticated) => {
                        "Verify the operator's Hub administrator grant with veoveo-installer login when a human can approve it."
                    }
                    (Name::OpenShell, Code::Unreadable) => {
                        "Check the gateway configuration, connectivity and existing sign-in or token refresh."
                    }
                    (
                        Name::Registry | Name::Buildkit,
                        Code::Missing | Code::NotReady | Code::Unreachable,
                    ) => {
                        "Inspect the declared Service and its workload readiness before starting a build."
                    }
                    _ => check.code.remedy(),
                };
                if !remedy.is_empty() {
                    println!("  {remedy}");
                }
            }
        }
        Ok(())
    }
}

/// Classify typed errors only. Provider error text and URLs never enter the report.
pub fn classify(error: &anyhow::Error) -> Code {
    if let Some(code) = error.downcast_ref::<Code>() {
        return *code;
    }
    for cause in error.chain() {
        if cause.is::<tokio::time::error::Elapsed>() {
            return Code::Timeout;
        }
        if let Some(kube::Error::Api(status)) = cause.downcast_ref::<kube::Error>() {
            return match status.code {
                401 => Code::Unauthenticated,
                403 => Code::Refused,
                404 => Code::Missing,
                500..=599 => Code::Unreachable,
                _ => Code::Unreadable,
            };
        }
        if let Some(status) = cause.downcast_ref::<tonic::Status>() {
            return rpc_code(status);
        }
        if let Some(error) = cause.downcast_ref::<SdkError>() {
            if let Some(status) = error.grpc_status() {
                return rpc_code(status);
            }
            match error {
                SdkError::Auth { retryable, .. } => {
                    return if *retryable {
                        Code::Unreachable
                    } else {
                        Code::Unauthenticated
                    };
                }
                SdkError::Connect { .. } => return Code::Unreachable,
                SdkError::Tls { .. } | SdkError::InvalidConfig { .. } => {
                    return Code::InvalidConfiguration;
                }
                _ => {}
            }
        }
        if let Some(error) = cause.downcast_ref::<reqwest::Error>() {
            if error.is_timeout() {
                return Code::Timeout;
            }
            if error.is_connect() {
                return Code::Unreachable;
            }
        }
        if let Some(error) = cause.downcast_ref::<veoveo_hub_sdk::client::CallError>() {
            return match error {
                veoveo_hub_sdk::client::CallError::Refused {
                    error: veoveo_hub_sdk::calls::TokenErrorCode::InvalidGrant,
                    ..
                } => Code::Unauthenticated,
                veoveo_hub_sdk::client::CallError::Refused { .. } => Code::Refused,
                veoveo_hub_sdk::client::CallError::Timeout(_) => Code::Timeout,
                veoveo_hub_sdk::client::CallError::Transport(_) => Code::Unreachable,
                _ => Code::Unreadable,
            };
        }
        if let Some(error) = cause.downcast_ref::<io::Error>() {
            match error.kind() {
                io::ErrorKind::NotFound => return Code::Missing,
                io::ErrorKind::PermissionDenied => return Code::Refused,
                io::ErrorKind::TimedOut => return Code::Timeout,
                io::ErrorKind::ConnectionRefused
                | io::ErrorKind::ConnectionReset
                | io::ErrorKind::NetworkUnreachable => return Code::Unreachable,
                _ => {}
            }
        }
    }
    Code::Unreadable
}

fn rpc_code(status: &tonic::Status) -> Code {
    match status.code() {
        tonic::Code::Unauthenticated => Code::Unauthenticated,
        tonic::Code::PermissionDenied => Code::Refused,
        tonic::Code::DeadlineExceeded => Code::Timeout,
        tonic::Code::Unavailable => Code::Unreachable,
        _ => Code::Unreadable,
    }
}

async fn bounded<T>(limit: Duration, operation: impl Future<Output = Result<T>>) -> Result<T> {
    timeout(limit, operation).await?
}

fn code<T>(result: &Result<T>) -> Code {
    result.as_ref().map_or_else(classify, |_| Code::Ok)
}

async fn timed<T>(operation: impl Future<Output = Result<T>>) -> (Result<T>, u64) {
    let started = Instant::now();
    let result = operation.await;
    (
        result,
        u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
}

pub async fn run(inputs: &Inputs, peak: Option<u64>) -> Report {
    let ((helm, helm_ms), (kubectl, kubectl_ms), (cluster, cluster_ms)) = tokio::join!(
        timed(tool("helm", &["version", "--short"], Code::MissingHelm)),
        timed(tool(
            "kubectl",
            &["version", "--client"],
            Code::MissingKubectl
        )),
        timed(bounded(READ_LIMIT, cluster(inputs))),
    );
    let mut checks = vec![
        Check::measured(Name::LocalTools, code(&helm), helm_ms),
        Check::measured(Name::LocalTools, code(&kubectl), kubectl_ms),
        Check::measured(Name::Kubernetes, code(&cluster), cluster_ms),
    ];
    let needs_gateway = inputs
        .declaration
        .steps
        .iter()
        .any(|step| crate::run::Needs::of(inputs, step).gateway);
    let needs_hub = inputs
        .declaration
        .steps
        .iter()
        .any(|step| matches!(step.kind, StepKind::Hub(_)));
    let client = cluster.as_ref().ok().cloned();
    let ((gateway, gateway_ms), (hub, hub_ms)) = tokio::join!(
        timed(async {
            if !needs_gateway {
                return Ok(None);
            }
            bounded(GATEWAY_LIMIT, gateway(inputs, client.clone()))
                .await
                .map(Some)
        }),
        timed(async {
            if !needs_hub {
                return Ok(());
            }
            bounded(READ_LIMIT, hub::diagnostic_access(inputs)).await
        }),
    );
    match gateway {
        Ok(Some((gateway, code))) => {
            let mut check = Check::measured(Name::OpenShell, code, gateway_ms);
            check.route = Some(gateway.route);
            checks.push(check);
            if code == Code::Ok {
                checks.extend(sandbox_checks(inputs, &gateway).await);
            }
        }
        Ok(None) => checks.push(Check::measured(Name::OpenShell, Code::Skipped, gateway_ms)),
        Err(error) => checks.push(Check::measured(
            Name::OpenShell,
            classify(&error),
            gateway_ms,
        )),
    }
    checks.push(Check::measured(
        Name::Hub,
        if needs_hub { code(&hub) } else { Code::Skipped },
        hub_ms,
    ));
    if let Some(peak) = peak {
        if let Some(client) = client {
            checks.extend(preflight(inputs, client, peak).await);
        } else {
            for name in [
                Name::Nodes,
                Name::NodeFilesystem,
                Name::ImageFilesystem,
                Name::Registry,
                Name::Buildkit,
            ] {
                checks.push(Check::new(name, Code::Unreadable, Instant::now()));
            }
        }
    }
    Report::diagnostic(
        if peak.is_some() {
            "preflight"
        } else {
            "doctor"
        },
        checks,
    )
}

async fn tool(program: &str, arguments: &[&str], missing: Code) -> Result<()> {
    let mut child = tokio::process::Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| {
            if error.kind() == io::ErrorKind::NotFound {
                anyhow::Error::new(missing)
            } else {
                error.into()
            }
        })?;
    match timeout(Duration::from_secs(5), child.wait()).await {
        Ok(status) => {
            ensure!(status?.success(), Code::Failed);
            Ok(())
        }
        Err(error) => {
            let _ = child.kill().await;
            Err(error.into())
        }
    }
}

async fn cluster(inputs: &Inputs) -> Result<Client> {
    let client = kubernetes::connect(inputs.private.kubernetes.context.as_deref(), false).await?;
    // A protected list verifies the actual Kubernetes credentials and RBAC; building
    // a kubeconfig client or calling an unauthenticated health route does not.
    Api::<Node>::all(client.clone())
        .list(&ListParams::default().limit(1))
        .await?;
    Ok(client)
}

async fn gateway(inputs: &Inputs, cluster: Option<Client>) -> Result<(openshell::Gateway, Code)> {
    let gateway = openshell::connect(inputs, cluster, false).await?;
    let result = bounded(READ_LIMIT, async {
        ensure!(gateway.health == ServiceStatus::Healthy, Code::Unhealthy);
        let identity = gateway
            .client
            .raw_grpc()
            .get_current_user(proto::GetCurrentUserRequest {})
            .await?
            .into_inner();
        ensure!(!identity.subject.is_empty(), Code::Unauthenticated);
        Ok(())
    })
    .await;
    Ok((gateway, code(&result)))
}

/// Use the authenticated connection and one shared timeout for all the reads.
async fn sandbox_checks(inputs: &Inputs, gateway: &openshell::Gateway) -> Vec<Check> {
    let mut checks = Vec::new();
    let deadline = tokio::time::Instant::now() + READ_LIMIT;
    for (index, step) in inputs.declaration.steps.iter().enumerate() {
        let StepKind::Sandboxes(sandboxes) = &step.kind else {
            continue;
        };
        for (position, sandbox) in sandboxes.iter().enumerate() {
            let started = Instant::now();
            let result = tokio::time::timeout_at(
                deadline,
                gateway.sandbox(&sandbox.workspace, &sandbox.name),
            )
            .await;
            let code = match result {
                Ok(Ok(Some(live))) => openshell::runtime_code(&live),
                Ok(Ok(None)) => Code::Missing,
                Ok(Err(error)) => classify(&error),
                Err(_) => Code::Timeout,
            };
            let mut check = Check::new(Name::Sandbox, code, started);
            check.step = Some(u32::try_from(index + 1).unwrap_or(u32::MAX));
            check.sandbox = Some(u32::try_from(position + 1).unwrap_or(u32::MAX));
            check.sandbox_label = Some(format!("{} (step {})", sandbox.key(), step.name));
            checks.push(check);
        }
    }
    checks
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct KubeletConfig {
    kubeletconfig: EvictionConfig,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EvictionConfig {
    eviction_hard: BTreeMap<String, String>,
    #[serde(default)]
    eviction_minimum_reclaim: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
struct Stats {
    node: NodeStats,
}
#[derive(Deserialize)]
struct NodeStats {
    fs: Option<Filesystem>,
    runtime: Option<RuntimeStats>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RuntimeStats {
    image_fs: Option<Filesystem>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Filesystem {
    available_bytes: Option<u64>,
    capacity_bytes: Option<u64>,
}

async fn node_storage(client: &Client, name: &str) -> Result<(EvictionConfig, NodeStats)> {
    ensure!(
        !name.is_empty()
            && name.bytes().all(|byte| byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'-' | b'.')),
        Code::InvalidConfiguration
    );
    let request = |path: &str| {
        http::Request::get(format!("/api/v1/nodes/{name}/proxy/{path}")).body(Vec::new())
    };
    let (config, stats): (KubeletConfig, Stats) = tokio::try_join!(
        async { Ok::<_, anyhow::Error>(client.request(request("configz")?).await?) },
        async { Ok::<_, anyhow::Error>(client.request(request("stats/summary")?).await?) },
    )?;
    Ok((config.kubeletconfig, stats.node))
}

fn filesystem(
    name: Name,
    node: u32,
    signal: &str,
    fs: Option<Filesystem>,
    config: &EvictionConfig,
    peak: u64,
    started: Instant,
) -> Check {
    let measured = (|| {
        let fs = fs.context("the kubelet did not report this filesystem")?;
        Capacity::measure(
            fs.available_bytes
                .context("the kubelet did not report available bytes")?,
            fs.capacity_bytes
                .context("the kubelet did not report capacity bytes")?,
            config
                .eviction_hard
                .get(signal)
                .context("the kubelet did not report this hard eviction threshold")?,
            config
                .eviction_minimum_reclaim
                .as_ref()
                .and_then(|values| values.get(signal))
                .map_or("0", String::as_str),
            peak,
        )
    })();
    match measured {
        Ok(capacity) => Check::new(
            name,
            if capacity.sufficient() {
                Code::Ok
            } else {
                Code::InsufficientCapacity
            },
            started,
        )
        .with_node(node)
        .with_capacity(capacity),
        Err(_) => Check::new(name, Code::Unreadable, started).with_node(node),
    }
}

fn node_conditions(node: &Node, index: u32, started: Instant) -> Vec<Check> {
    let mut checks = Vec::new();
    let conditions = node
        .status
        .as_ref()
        .and_then(|status| status.conditions.as_ref());
    for (condition, expected, failure) in [
        ("Ready", "True", Code::NotReady),
        ("DiskPressure", "False", Code::DiskPressure),
        ("MemoryPressure", "False", Code::MemoryPressure),
        ("PIDPressure", "False", Code::PidPressure),
    ] {
        match conditions
            .and_then(|conditions| conditions.iter().find(|value| value.type_ == condition))
            .map(|value| value.status.as_str())
        {
            Some(status) if status == expected => {}
            Some("True" | "False") => {
                checks.push(Check::new(Name::Nodes, failure, started).with_node(index))
            }
            _ => checks.push(Check::new(Name::Nodes, Code::Unreadable, started).with_node(index)),
        }
    }
    if checks.is_empty() {
        checks.push(Check::new(Name::Nodes, Code::Ok, started).with_node(index));
    }
    checks
}

async fn nodes(client: Client, peak: u64) -> Vec<Check> {
    let started = Instant::now();
    let listed = bounded(READ_LIMIT, async {
        Ok(Api::<Node>::all(client.clone())
            .list(&ListParams::default())
            .await?
            .items)
    })
    .await;
    let mut nodes = match listed {
        Ok(nodes) if !nodes.is_empty() => nodes,
        result => {
            let failure = match result {
                Err(error) => classify(&error),
                Ok(_) => Code::Unreadable,
            };
            return [Name::Nodes, Name::NodeFilesystem, Name::ImageFilesystem]
                .into_iter()
                .map(|name| Check::new(name, failure, started))
                .collect();
        }
    };
    nodes.sort_by_key(|node| node.name_any());
    let mut checks = Vec::new();
    let mut node_count = Check::new(Name::Nodes, Code::Ok, started);
    node_count.node_count = u32::try_from(nodes.len()).ok();
    checks.push(node_count);
    for (position, node) in nodes.iter().enumerate() {
        let index = u32::try_from(position + 1).unwrap_or(u32::MAX);
        let started = Instant::now();
        checks.extend(node_conditions(node, index, started));
        match bounded(READ_LIMIT, node_storage(&client, &node.name_any())).await {
            Ok((config, stats)) => {
                checks.push(filesystem(
                    Name::NodeFilesystem,
                    index,
                    "nodefs.available",
                    stats.fs,
                    &config,
                    peak,
                    started,
                ));
                checks.push(filesystem(
                    Name::ImageFilesystem,
                    index,
                    "imagefs.available",
                    stats.runtime.and_then(|runtime| runtime.image_fs),
                    &config,
                    peak,
                    started,
                ));
            }
            Err(error) => {
                checks.push(
                    Check::new(Name::NodeFilesystem, classify(&error), started).with_node(index),
                );
                checks.push(
                    Check::new(Name::ImageFilesystem, classify(&error), started).with_node(index),
                );
            }
        }
    }
    checks
}

/// The registry and BuildKit names and ports are part of the installation declaration,
/// so a preflight resolves only their declared Services and checks the ready backends.
fn declared_service(inputs: &Inputs, name: &str) -> Result<Service> {
    let mut found = None;
    for step in &inputs.declaration.steps {
        let StepKind::Kubernetes(objects) = &step.kind else {
            continue;
        };
        for file in &objects.manifests {
            let text = inputs.text(file)?;
            for document in yaml::documents(&text)? {
                if document["kind"] != "Service" || document["metadata"]["name"] != name {
                    continue;
                }
                ensure!(found.is_none(), Code::InvalidConfiguration);
                found = Some(serde_json::from_value(document)?);
            }
        }
    }
    found.context(Code::InvalidConfiguration)
}

async fn ready_service(
    inputs: &Inputs,
    client: Client,
    name: &str,
    port_name: &str,
) -> Result<Service> {
    let declared = declared_service(inputs, name)?;
    let namespace = declared.namespace().context(Code::InvalidConfiguration)?;
    let live = Api::<Service>::namespaced(client.clone(), &namespace)
        .get(name)
        .await?;
    let spec = live.spec.as_ref().context(Code::Unreadable)?;
    let expected = declared.spec.as_ref().context(Code::InvalidConfiguration)?;
    ensure!(
        spec.selector == expected.selector
            && spec
                .selector
                .as_ref()
                .is_some_and(|selector| !selector.is_empty()),
        Code::InvalidConfiguration
    );
    let declared_port = expected
        .ports
        .as_ref()
        .and_then(|ports| {
            ports
                .iter()
                .find(|port| port.name.as_deref() == Some(port_name))
        })
        .context(Code::InvalidConfiguration)?;
    ensure!(
        spec.ports
            .as_ref()
            .is_some_and(
                |ports| ports.iter().any(|port| port.name == declared_port.name
                    && port.port == declared_port.port
                    && port.target_port == declared_port.target_port
                    && port.protocol.as_deref().unwrap_or("TCP")
                        == declared_port.protocol.as_deref().unwrap_or("TCP"))
            ),
        Code::InvalidConfiguration
    );
    let uid = live.metadata.uid.as_deref().context(Code::Unreadable)?;
    let slices = Api::<EndpointSlice>::namespaced(client.clone(), &namespace)
        .list(&ListParams::default().labels(&format!("kubernetes.io/service-name={name}")))
        .await?;
    let pods = Api::<Pod>::namespaced(client, &namespace);
    let selector = spec.selector.as_ref().context(Code::Unreadable)?;
    for slice in slices.items {
        if !slice
            .metadata
            .owner_references
            .as_ref()
            .is_some_and(|owners| {
                owners
                    .iter()
                    .any(|owner| owner.kind == "Service" && owner.name == name && owner.uid == uid)
            })
        {
            continue;
        }
        if !slice.ports.as_ref().is_some_and(|ports| {
            ports
                .iter()
                .any(|port| port.name.as_deref() == Some(port_name) && port.port.is_some())
        }) {
            continue;
        }
        for endpoint in slice.endpoints.unwrap_or_default() {
            if !endpoint.conditions.as_ref().is_some_and(|conditions| {
                conditions.ready == Some(true) && conditions.terminating != Some(true)
            }) {
                continue;
            }
            let Some(reference) = endpoint.target_ref else {
                continue;
            };
            if reference.kind.as_deref() != Some("Pod")
                || reference.namespace.as_deref() != Some(namespace.as_str())
            {
                continue;
            }
            if let Some(pod_name) = reference.name
                && let Some(pod) = pods.get_opt(&pod_name).await?
                && pod.metadata.uid == reference.uid
                && pod.metadata.deletion_timestamp.is_none()
                && pod.metadata.labels.as_ref().is_some_and(|labels| {
                    selector
                        .iter()
                        .all(|(key, value)| labels.get(key) == Some(value))
                })
                && pod
                    .status
                    .as_ref()
                    .and_then(|status| status.conditions.as_ref())
                    .is_some_and(|conditions| {
                        conditions.iter().any(|condition| {
                            condition.type_ == "Ready" && condition.status == "True"
                        })
                    })
            {
                return Ok(live);
            }
        }
    }
    Err(anyhow::Error::new(Code::NotReady))
}

async fn registry(inputs: &Inputs, client: Client) -> Result<()> {
    let service = ready_service(inputs, client.clone(), "registry", "registry").await?;
    let namespace = service.namespace().context(Code::Unreadable)?;
    ensure!(
        !namespace.is_empty()
            && namespace
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'),
        Code::InvalidConfiguration
    );
    let request = http::Request::get(format!(
        "/api/v1/namespaces/{namespace}/services/http:registry:registry/proxy/v2/"
    ))
    .body(Vec::new())?;
    let answer = client.request_text(request).await?;
    ensure!(
        answer.trim().is_empty()
            || serde_json::from_str::<Value>(&answer)
                .is_ok_and(|value| value.as_object().is_some_and(|object| object.is_empty())),
        Code::Unreadable
    );
    Ok(())
}

async fn buildkit(inputs: &Inputs, client: Client) -> Result<()> {
    let service = ready_service(inputs, client.clone(), "buildkitd", "buildkit").await?;
    let namespace = service.namespace().context(Code::Unreadable)?;
    let workload = Api::<StatefulSet>::namespaced(client, &namespace)
        .get("buildkitd")
        .await?;
    let desired = workload
        .spec
        .as_ref()
        .and_then(|spec| spec.replicas)
        .unwrap_or(1);
    let status = workload.status.as_ref().context(Code::Unreadable)?;
    ensure!(
        desired > 0
            && status.ready_replicas == Some(desired)
            && status.observed_generation.is_some_and(|observed| workload
                .metadata
                .generation
                .is_some_and(|generation| observed >= generation)),
        Code::NotReady
    );
    Ok(())
}

async fn preflight(inputs: &Inputs, client: Client, peak: u64) -> Vec<Check> {
    let (mut checks, (registry, registry_ms), (buildkit, buildkit_ms)) = tokio::join!(
        nodes(client.clone(), peak),
        timed(bounded(READ_LIMIT, registry(inputs, client.clone()))),
        timed(bounded(READ_LIMIT, buildkit(inputs, client)))
    );
    checks.push(Check::measured(
        Name::Registry,
        code(&registry),
        registry_ms,
    ));
    checks.push(Check::measured(
        Name::Buildkit,
        code(&buildkit),
        buildkit_ms,
    ));
    checks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Item, StepPlan};
    use serde_json::json;

    #[test]
    fn plan_outcomes_distinguish_failed_comparison_from_actual_drift() {
        for (difference, unreadable, status, outcome) in [
            (false, false, 0, "matches"),
            (true, false, 2, "differences"),
            (false, true, 3, "unreadable"),
            (true, true, 4, "differences_and_unreadable"),
        ] {
            let mut items = vec![
                Item::new("matching", State::Same),
                Item::new(
                    "deliberate omission",
                    State::NotCompared("no change".into()),
                ),
            ];
            if difference {
                items.push(Item::new(
                    "fixture-private-object",
                    State::Absent { note: None },
                ));
            }
            if unreadable {
                items.push(Item::new(
                    "fixture-private-object",
                    State::Refused("fixture-secret-reason".into()),
                ));
                items.push(Item::unusable(
                    "fixture-private-declaration",
                    &anyhow::anyhow!("fixture-secret-reason"),
                ));
                items.push(Item::unread(
                    "fixture-private-read",
                    "fixture-secret-reason",
                ));
            }
            let plan = Plan {
                steps: vec![StepPlan::new(
                    2,
                    "fixture-private-step",
                    "fixture-private-owner",
                    items,
                )],
            };
            let report = Report::plan(&plan);
            assert_eq!(report.status, status);
            let value = serde_json::to_value(report).unwrap();
            assert_eq!(value["outcome"], outcome);
            assert_eq!(value["counts"]["differences"], u64::from(difference));
            assert_eq!(value["counts"]["matching"], 2);
            assert_eq!(
                value["counts"]["unreadable"],
                if unreadable { 3 } else { 0 }
            );
            assert_eq!(value["checks"][0]["step"], 2);
            assert_eq!(value["checks"][0]["counts"], value["counts"]);
            assert!(!value.to_string().contains("fixture-private"));
            assert!(!value.to_string().contains("fixture-secret"));
        }
    }

    #[test]
    fn missing_storage_evidence_and_node_pressure_cannot_pass() {
        let config = EvictionConfig {
            eviction_hard: BTreeMap::from([("nodefs.available".into(), "5%".into())]),
            eviction_minimum_reclaim: Some(BTreeMap::from([(
                "nodefs.available".into(),
                "10%".into(),
            )])),
        };
        let check = filesystem(
            Name::NodeFilesystem,
            1,
            "nodefs.available",
            Some(Filesystem {
                available_bytes: Some(160),
                capacity_bytes: Some(1000),
            }),
            &config,
            20,
            Instant::now(),
        );
        assert_eq!(check.code, Code::InsufficientCapacity);
        assert_eq!(check.required_bytes, Some(170));
        assert_eq!(check.node, Some(1));
        let missing = filesystem(
            Name::ImageFilesystem,
            1,
            "imagefs.available",
            Some(Filesystem {
                available_bytes: Some(1000),
                capacity_bytes: Some(1000),
            }),
            &config,
            0,
            Instant::now(),
        );
        assert_eq!(missing.code, Code::Unreadable);
        let node: Node = serde_json::from_value(json!({"metadata":{"name":"fixture"},"status":{"conditions":[{"type":"Ready","status":"True"},{"type":"DiskPressure","status":"True"},{"type":"MemoryPressure","status":"False"},{"type":"PIDPressure","status":"Unknown"}]}})).unwrap();
        let checks = node_conditions(&node, 2, Instant::now());
        assert!(
            checks
                .iter()
                .any(|check| check.code == Code::DiskPressure && check.node == Some(2))
        );
        assert!(checks.iter().any(|check| check.code == Code::Unreadable));
        assert!(checks.iter().all(|check| check.code != Code::Ok));
    }

    #[test]
    fn sandbox_check_keeps_identifiers_out_of_json() {
        let mut check = Check::new(Name::Sandbox, Code::RuntimeTerminated, Instant::now());
        check.step = Some(4);
        check.sandbox = Some(1);
        check.sandbox_label = Some("private fixture".into());
        let value = serde_json::to_value(Report::diagnostic("doctor", vec![check])).unwrap();
        assert_eq!(value["status"], 1);
        assert_eq!(value["checks"][0]["step"], 4);
        assert_eq!(value["checks"][0]["sandbox"], 1);
        assert_eq!(value["checks"][0]["code"], "runtime_terminated");
        assert!(!value.to_string().contains("private fixture"));
    }

    #[test]
    fn report_categories_withhold_untrusted_owner_messages() {
        assert_eq!(
            classify(&tonic::Status::permission_denied("private fixture").into()),
            Code::Refused
        );
        assert_eq!(
            classify(&tonic::Status::unauthenticated("private fixture").into()),
            Code::Unauthenticated
        );
        let mut check = Check::new(Name::OpenShell, Code::Refused, Instant::now());
        check.route = Some(openshell::Route::KubernetesPortforward);
        let value = serde_json::to_value(Report::diagnostic("doctor", vec![check])).unwrap();
        assert_eq!(value["checks"][0]["name"], "openshell");
        assert_eq!(value["checks"][0]["route"], "kubernetes_portforward");
        assert_eq!(value["status"], 1);
        assert_eq!(value["outcome"], "failed");
    }
}
