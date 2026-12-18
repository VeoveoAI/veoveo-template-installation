//! Native Kubernetes port-forward as a tonic connector. It owns no local listener;
//! each new channel connection resolves the installed Helm Service's ready backend.
use std::{
    io,
    pin::Pin,
    task::{Context as TaskContext, Poll},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use hyper_util::rt::TokioIo;
use k8s_openapi::{
    api::{
        core::v1::{Pod, Service},
        discovery::v1::EndpointSlice,
    },
    apimachinery::pkg::util::intstr::IntOrString,
};
use kube::{
    Api, Client,
    api::{ListParams, Portforwarder},
};
use openshell_sdk::{AuthConfig, ClientConfig, OpenShellClient, auth::EdgeAuthInterceptor};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tonic::transport::{Certificate, ClientTlsConfig, Endpoint, Identity};
use url::{Host, Url};

use crate::{declaration::StepKind, helm, inputs::Inputs};

const DEFAULT_GATEWAY_PORT: u64 = 8080;

#[derive(Clone)]
struct GatewayService {
    namespace: String,
    release: String,
    name: String,
    service_port: u16,
}

impl GatewayService {
    fn declared(inputs: &Inputs) -> Result<Self> {
        let mut releases = inputs
            .declaration
            .steps
            .iter()
            .filter_map(|step| match &step.kind {
                StepKind::Helm(release) if release.chart == "deploy/helm/openshell" => {
                    Some(release)
                }
                _ => None,
            });
        let release = releases
            .next()
            .context("the installation declares no OpenShell Helm release")?;
        ensure!(
            releases.next().is_none(),
            "the installation declares multiple OpenShell releases"
        );
        let values = helm::unfilled(inputs, release)?;
        let name = if let Some(name) = values["fullnameOverride"]
            .as_str()
            .filter(|name| !name.is_empty())
        {
            name.to_owned()
        } else {
            let chart_name = values["nameOverride"]
                .as_str()
                .filter(|name| !name.is_empty())
                .unwrap_or("openshell");
            if release.release.contains(chart_name) {
                release.release.clone()
            } else {
                format!("{}-{chart_name}", release.release)
            }
        };
        ensure!(
            name.is_ascii(),
            "the declared OpenShell Service name must be ASCII"
        );
        let name = name[..name.len().min(63)].trim_end_matches('-').to_owned();
        ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-'),
            "invalid declared OpenShell Service name"
        );
        let service_port = match values.pointer("/service/port") {
            None => DEFAULT_GATEWAY_PORT,
            Some(port) => port
                .as_u64()
                .context("the declared OpenShell Service port is not a positive integer")?,
        };
        let service_port = u16::try_from(service_port)
            .context("the declared OpenShell Service port is outside its valid range")?;
        ensure!(
            service_port > 0,
            "the declared OpenShell Service port is zero"
        );
        Ok(Self {
            namespace: release.namespace.clone(),
            release: release.release.clone(),
            name,
            service_port,
        })
    }

    async fn connect(&self, client: Client) -> Result<Forwarded> {
        let services: Api<Service> = Api::namespaced(client.clone(), &self.namespace);
        let service = services
            .get(&self.name)
            .await
            .context("read the declared OpenShell Service")?;
        let service_uid = service
            .metadata
            .uid
            .as_deref()
            .context("the OpenShell Service has no UID")?;
        let annotations = service
            .metadata
            .annotations
            .as_ref()
            .context("the OpenShell Service has no Helm ownership")?;
        ensure!(
            annotations.get("meta.helm.sh/release-name") == Some(&self.release)
                && annotations.get("meta.helm.sh/release-namespace") == Some(&self.namespace),
            "the OpenShell Service is not owned by the declared Helm release"
        );
        let spec = service
            .spec
            .as_ref()
            .context("the OpenShell Service has no specification")?;
        let selector = spec
            .selector
            .as_ref()
            .filter(|selector| !selector.is_empty())
            .context("the OpenShell Service has no pod selector")?;
        ensure!(spec.ports.as_ref().is_some_and(|ports| ports.iter().any(|port| port.name.as_deref() == Some("grpc") && port.port == i32::from(self.service_port) && port.protocol.as_deref().unwrap_or("TCP") == "TCP" && matches!(&port.target_port, Some(IntOrString::String(target)) if target == "grpc"))), "the OpenShell Service does not expose its declared native gRPC port");
        let slices: Api<EndpointSlice> = Api::namespaced(client.clone(), &self.namespace);
        let pods: Api<Pod> = Api::namespaced(client, &self.namespace);
        let slices = slices
            .list(
                &ListParams::default().labels(&format!("kubernetes.io/service-name={}", self.name)),
            )
            .await?;
        let candidates = self.ready_candidates(service_uid, slices.items);
        for (name, uid, port) in candidates {
            let Some(pod) = pods.get_opt(&name).await? else {
                continue;
            };
            if pod.metadata.uid.as_ref() != Some(&uid)
                || pod.metadata.deletion_timestamp.is_some()
                || !pod.metadata.labels.as_ref().is_some_and(|labels| {
                    selector
                        .iter()
                        .all(|(key, value)| labels.get(key) == Some(value))
                })
                || !pod
                    .status
                    .as_ref()
                    .and_then(|status| status.conditions.as_ref())
                    .is_some_and(|conditions| {
                        conditions.iter().any(|condition| {
                            condition.type_ == "Ready" && condition.status == "True"
                        })
                    })
                || !pod.spec.as_ref().is_some_and(|spec| {
                    spec.containers.iter().any(|container| {
                        container.ports.as_ref().is_some_and(|ports| {
                            ports.iter().any(|container_port| {
                                container_port.name.as_deref() == Some("grpc")
                                    && container_port.container_port == i32::from(port)
                            })
                        })
                    })
                })
            {
                continue;
            }
            let mut forwarder = pods
                .portforward(&name, &[port])
                .await
                .context("open the native OpenShell port-forward")?;
            let Some(stream) = forwarder.take_stream(port) else {
                forwarder.abort();
                anyhow::bail!("the native OpenShell port-forward did not provide a stream");
            };
            return Ok(Forwarded {
                stream: Box::new(stream),
                forwarder,
            });
        }
        anyhow::bail!("the declared OpenShell Service has no ready native gRPC pod")
    }
    fn ready_candidates(
        &self,
        service_uid: &str,
        slices: Vec<EndpointSlice>,
    ) -> Vec<(String, String, u16)> {
        let mut candidates = Vec::new();
        for slice in slices {
            if !slice
                .metadata
                .owner_references
                .as_ref()
                .is_some_and(|owners| {
                    owners.iter().any(|owner| {
                        owner.kind == "Service"
                            && owner.name == self.name
                            && owner.uid == service_uid
                    })
                })
            {
                continue;
            }
            let Some(port) = slice
                .ports
                .as_ref()
                .and_then(|ports| {
                    ports.iter().find(|port| {
                        port.name.as_deref() == Some("grpc")
                            && port.protocol.as_deref().unwrap_or("TCP") == "TCP"
                    })
                })
                .and_then(|port| port.port)
                .and_then(|port| u16::try_from(port).ok())
                .filter(|port| *port > 0)
            else {
                continue;
            };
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
                    || reference.namespace.as_deref() != Some(self.namespace.as_str())
                {
                    continue;
                }
                if let (Some(name), Some(uid)) = (reference.name, reference.uid) {
                    candidates.push((name, uid, port));
                }
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        candidates
    }
}

/// Only a typed refused TCP connection at a configured local HTTPS gateway permits
/// this route. A TLS verification or identity error cannot change recipients.
pub fn local_https_refused(config: &ClientConfig, error: &anyhow::Error) -> bool {
    let Ok(endpoint) = Url::parse(&config.gateway) else {
        return false;
    };
    let local = match endpoint.host() {
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost"),
        None => false,
    };
    endpoint.scheme() == "https"
        && local
        && endpoint.username().is_empty()
        && endpoint.password().is_none()
        && endpoint.path() == "/"
        && endpoint.query().is_none()
        && endpoint.fragment().is_none()
        && matches!(config.auth, Some(AuthConfig::Oidc { .. }))
        && !config.insecure_skip_verify
        && !error.chain().any(|cause| {
            cause.is::<rustls::Error>()
                || matches!(
                    cause.downcast_ref::<openshell_sdk::SdkError>(),
                    Some(
                        openshell_sdk::SdkError::Auth { .. } | openshell_sdk::SdkError::Tls { .. }
                    )
                )
        })
        && error.chain().any(|cause| {
            cause
                .downcast_ref::<io::Error>()
                .is_some_and(|cause| cause.kind() == io::ErrorKind::ConnectionRefused)
        })
}

pub async fn connect(
    inputs: &Inputs,
    client: Client,
    config: &ClientConfig,
) -> Result<OpenShellClient> {
    let service = GatewayService::declared(inputs)?;
    let mut tls = config.ca_cert.as_ref().map_or_else(
        || ClientTlsConfig::new().with_enabled_roots(),
        |ca| ClientTlsConfig::new().ca_certificate(Certificate::from_pem(ca)),
    );
    if let Some(identity) = &config.client_identity {
        tls = tls.identity(Identity::from_pem(
            &identity.certificate,
            &identity.private_key,
        ));
    }
    let token = match &config.auth {
        Some(AuthConfig::Oidc { token, .. }) => token,
        _ => anyhow::bail!("the configured gateway has no OIDC identity"),
    };
    let interceptor = EdgeAuthInterceptor::new(Some(token), None)?;
    // tonic uses the original URI's name for TLS verification, HTTP authority and
    // ALPN. The connector supplies only a stream to the declared gateway pod.
    let endpoint = Endpoint::from_shared(config.gateway.clone())?
        .connect_timeout(Duration::from_secs(10))
        .http2_adaptive_window(true)
        .http2_keep_alive_interval(Duration::from_secs(10))
        .keep_alive_while_idle(true)
        .tls_config(tls)?;
    let connector = tower::service_fn(move |_: http::Uri| {
        let service = service.clone();
        let client = client.clone();
        async move {
            let stream =
                tokio::time::timeout(Duration::from_secs(10), service.connect(client)).await??;
            Ok::<_, anyhow::Error>(TokioIo::new(stream))
        }
    });
    Ok(OpenShellClient::from_parts(
        endpoint
            .connect_with_connector(connector)
            .await
            .context("connect to the configured OpenShell identity through Kubernetes")?,
        interceptor,
    ))
}

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

struct Forwarded {
    stream: Box<dyn Stream>,
    forwarder: Portforwarder,
}

impl AsyncRead for Forwarded {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Forwarded {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut TaskContext<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut *self.stream).poll_write(cx, bytes)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut *self.stream).poll_shutdown(cx)
    }
}

impl Drop for Forwarded {
    fn drop(&mut self) {
        self.forwarder.abort();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_resolution_uses_the_new_ready_pod_of_the_same_service() {
        let service = GatewayService {
            namespace: "fixture".into(),
            release: "openshell".into(),
            name: "gateway".into(),
            service_port: 8443,
        };
        let slice = |service_uid: &str,
                     pod: &str,
                     ready: bool,
                     terminating: bool|
         -> EndpointSlice {
            serde_json::from_value(serde_json::json!({
                "addressType": "IPv4", "metadata": {"name": "fixture", "ownerReferences":[{"apiVersion":"v1", "kind":"Service", "name":"gateway", "uid":service_uid}]},
                "ports": [{"name":"grpc", "port":8080, "protocol":"TCP"}],
                "endpoints":[{"addresses":["192.0.2.1"],"conditions":{"ready":ready,"terminating":terminating},"targetRef":{"kind":"Pod","namespace":"fixture","name":pod,"uid":format!("uid-{pod}")}}]
            })).unwrap()
        };
        assert_eq!(
            service.ready_candidates(
                "uid-service",
                vec![slice("uid-service", "old", true, false)]
            ),
            vec![("old".into(), "uid-old".into(), 8080)]
        );
        // A reconnect resolves current EndpointSlices from the same declared Service;
        // the old terminating pod and an endpoint owned by a different Service are excluded.
        assert_eq!(
            service.ready_candidates(
                "uid-service",
                vec![
                    slice("other-service", "foreign", true, false),
                    slice("uid-service", "old", true, true),
                    slice("uid-service", "new", true, false)
                ]
            ),
            vec![("new".into(), "uid-new".into(), 8080)]
        );
    }

    #[tokio::test]
    async fn native_sdk_preserves_a_real_loopback_connection_refusal() {
        veoveo_hub_sdk::tls::install().unwrap();
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap();
        drop(socket);
        let mut config = ClientConfig::new(format!("https://{address}"));
        config.auth = Some(AuthConfig::oidc("synthetic"));
        let result = OpenShellClient::connect(config.clone()).await;
        let error = match result {
            Ok(_) => panic!("fixture port was unexpectedly listening"),
            Err(error) => anyhow::Error::new(error),
        };
        assert!(local_https_refused(&config, &error));
    }

    #[test]
    fn forwarding_requires_refusal_at_the_configured_local_tls_gateway() {
        let refused =
            anyhow::Error::new(io::Error::new(io::ErrorKind::ConnectionRefused, "fixture"));
        let tls_failure = anyhow::Error::new(io::Error::new(
            io::ErrorKind::InvalidData,
            "fixture TLS failure",
        ));
        let mut config = ClientConfig::new("https://127.0.0.1:18443");
        config.auth = Some(AuthConfig::oidc("synthetic"));
        assert!(local_https_refused(&config, &refused));
        assert!(!local_https_refused(&config, &tls_failure));
        config.gateway = "https://example.test:18443".into();
        assert!(!local_https_refused(&config, &refused));
        config.gateway = "http://localhost:18443".into();
        assert!(!local_https_refused(&config, &refused));
        config.gateway = "https://localhost:18443".into();
        config.auth = None;
        assert!(!local_https_refused(&config, &refused));
    }
}
