# Installation Design

Linux uses K3s for foundation services and OpenShell's native Kubernetes driver
for Hub/MCP, Computer and factory workloads. This document owns how an installation
is assembled and deployed: placement, images, versions, configuration ownership,
identity wiring, policies and providers. The platform's components and trust
boundaries are in the
[architecture](https://github.com/VeoveoAI/veoveo-docs/blob/main/ARCHITECTURE.md), and
qualification status in the
[checklist](https://github.com/VeoveoAI/veoveo-docs/blob/main/QUALIFICATION_CHECKLIST.md).

## Placement

The ordinary [Kubernetes inputs](kubernetes/README.md) bootstrap PostgreSQL as a plain
StatefulSet, SeaweedFS, single-replica Lore, OpenShell gateway and the existing public
tunnel. K3s has an independent embedded datastore. Gateway and application PostgreSQL
roles/databases are distinct and share one PostgreSQL instance. This is a
single-node recovery target, not qualified multi-host HA.

K3s serves only TLS 1.3, and its certificate authorities are created before its first
start: RSA-4096 root and intermediate, P-384 below them and an RSA-3072
service-account key. The leaf keys K3s generates itself stay P-256, an exception the
platform records.

Cilium enforces Kubernetes ingress and egress policy; K3s's own Flannel, network
policy, Traefik and ServiceLB are disabled. The Agent Sandbox controller and CRDs are
a prerequisite of OpenShell's Kubernetes driver. Workloads live in OpenShell
workspaces: `installation` holds the Computer template, `vv-control` holds Hub,
`vv-services` holds the platform MCP servers (console among them), `vv-factory`
holds factory instances, and Hub creates one workspace for each Computer owner.

These runtime names are the installation's. Foundation services run in the
`veoveo-system` namespace and the gateway in `openshell`; OpenShell creates a
namespace for each workspace. A platform sandbox is named after what it runs: `hub`,
`console`, `artifact`, `media`, `media-provider`, `embedding` and `embedding-runtime`.
Hub names a factory instance's sandbox after its deployment ID and a Computer's after
its Computer ID. The Computer template is `computer-v<n>`, and provider profiles are
`vv-<role>`.

Mac remains normal native source development and component/integration testing,
including Docker fixtures. Local Keycloak and its database may remain external.
No Mac Lima/K3s deployment is required. Compose recipes serve the Mac test and
identity fixtures; Linux deploys only on Kubernetes.

## Configuration Ownership

Kubernetes/Helm owns foundation resources only. OpenShell owns dynamic workspace
namespaces, sandbox resources, policies, providers, templates, lifecycle and
persistent workspace PVCs. Existing APIs create/remove workloads; Helm values
must not inventory runtime sandboxes or force unrelated rollouts. Hub catalogs
are database-authoritative: initial files seed only an empty installation. Live
MCP request destinations, Computer defaults and explicit repository grants adopt
through the admitted control-plane path, preserving active state on rejection.
New defaults make a new Computer version, which new sandboxes start at; an existing
Computer keeps its recorded version until its owner restarts it.

A value that would differ in a second installation belongs here; a value that changes
with a server's code belongs to that server's repository. The installation owns the
base policies, provider profiles, the Computer image and template, the Factory
template, public origins and identity-provider clients. The shared Factory template,
`factory-v1` in workspace `installation`, holds the default sandbox limits and mounts.
Hub's `factory.template` names it. The installation can set a memory limit for an
ordinary Factory instance in `factory.resourceOverrides` by exact Lore repository ID
and branch name. This affects no repository permissions. Linked runners inherit the
shared template unchanged. The overrides, soft caps and base branch live in Hub's
control plane, seeded from [hub.example.json](kubernetes/hub.example.json) and changed
through Hub's live control-plane route.

Media calls Artifact and Embedding through the Hub profiles for its caller. The installation
admits the Media executable on the existing exact `/mcp/local` and `/mcp/computer` MCP
endpoints with enforce mode and explicit methods and tool names. In addition to the
declared Artifact upload calls, `embedding__embed` is permitted for Media's authorized
knowledge queries and explicit model-index Tasks. Hub still narrows token exchange to
the server's declared uses and the caller's current permissions. The egress rule admits
only the named tools and explicit methods at these two endpoints. The installer applies
this policy as part of the Media sandbox declaration.

Sandboxes share the node; none reserves any of it. A sandbox's size is a ceiling: its
Kubernetes driver configuration sets the agent container's limits to that size and its
requests to zero, so the scheduler sets nothing aside for an idle Computer or instance,
and each uses what it needs, up to its size, as the node has free. The installation
declares no portable CPU or memory, because OpenShell makes those a request as well as
a limit.

## Images

Veoveo's own images are built from source and served only by the installation's
registry; third-party images stay at their upstream registries. Every image is pinned
by digest.

Platform tools reach the workloads that use them from their own image. The Lore image
provides the standalone Lore executable: the Lore server runs it, and Hub, Computers and factory
instances mount it read-only at `/opt/veoveo/lore` as a Kubernetes image volume pinned
by digest, through OpenShell's driver configuration. Computers mount the SDK CLI image
the same way at `/opt/veoveo/hub-sdk-cli`. That image holds the `veoveo` binary with its
embedded Lore client. The Computer image provides `/usr/local/bin/veoveo` as a
read-only symlink to the mounted executable, so the default login shell can
resolve the command through its system path. OpenShell policies continue to
name the mounted executable. No other image copies either tool, and Hub
holds no image reference for them: a Computer takes its mounts from the Computer
template, and a factory instance from the factory template, whose size and mounts Hub
applies with the branch's own image. Policies name the mounted binaries' paths. A
mounted binary uses the workload image's C library, as a copied one did. Image volumes
are stable in the installation's Kubernetes 1.36. OpenShell's resource admission,
which approves every attachment a sandbox requests, admits an image volume only when
it is pinned by digest and its repository is one the installation lists; upgrading a
tool changes its digest, never that list.

Hub mounts the `file-viewer` image read-only at `/opt/veoveo/file-viewer` the same way, and
serves its files on the content domain. It holds files only, as published, built by
[FileViewer.Dockerfile](factory/FileViewer.Dockerfile), and no other workload mounts it.

The installation names each image once, in `component-lock.json`, and fills every
manifest, template and driver configuration that uses it from there. Upgrading Lore
builds one image and changes one value. The Computer image is the one that copies a
component's build: n8n, from veoveo-mcp-n8n's `computer` image, since n8n's node, its
modules and `veoveo-n8n-computer` run as programs of the Computer version. Each workload picks it up at its next start:
Hub when it restarts, a Computer as a new Computer version, and a factory instance
when its next push recreates it.

OpenShell's gateway, supervisor and sandbox images come from one revision of the
VeoveoAI fork. An installation adopts a revision only after
[veoveo-qualify-openshell](https://github.com/VeoveoAI/veoveo-qualify-openshell)
reports no failed scenario for it on macOS and on a Linux host with a GPU, run against
a standalone gateway built from that revision. The suite commits its reports under
`results/<version>/`, and the adoption's record names them. A limit the revision lifts
is a design to revisit; a limit it adds, or a failure, stops the adoption until a design
decides it.

## Identity

Lore owns source/revision semantics and enforces its unchanged native signed-token
contract. Entra authenticates humans; Hub's existing issuer and revisioned control
plane own explicit repository assignments/native token issuance. Creating a
repository through Hub makes its creator the owner; no other grant is automatic,
and no administrator role grants repositories. There is no Desktop adapter,
standalone signer, custom Lore permission layer or token worker. Factory renewal/injection belongs to native
OpenShell. Human native Lore grants remain in each private Computer.

The installation's identity provider (Entra in the reference, local Keycloak for Mac
development, or a customer's own OIDC provider) authenticates people for Hub through
Hub's authorization-code broker. Hub's authorization server, at `{origin}/oauth`,
issues the application tokens and the native Lore tokens. The OpenShell gateway
validates the same provider for its own management API under a separate audience;
Hub's control identity is a client-credentials application of that provider, renewed
in OpenShell custody. A local Keycloak stays outside OpenShell: the gateway
initializes its OIDC issuer before it recovers workloads, so an issuer hosted inside it
could never start. An installation that uses Entra or another external issuer runs no
Keycloak.

An installation that wants its own identity provider on Linux runs Keycloak in the
cluster, as a Kubernetes workload beside PostgreSQL and Lore, never as an OpenShell
sandbox, for the same reason. Its realm is imported at its start from
[identity/keycloak-realm.example.json](identity/keycloak-realm.example.json): the Hub's
broker client, which puts `groups`, `roles` and `tenant` in the ID token; the OpenShell
resource `openshell`, whose roles carry the gateway's roles and scopes in `roles`, as
Entra's app roles do; Hub's native-control client with exactly the scopes the Entra
reference assigns; and the operators' OpenShell command-line client. Its database and
login are its own on the installation's PostgreSQL. The issuer is public
(`https://auth.{host}/realms/veoveo`), since browsers sign in there, and the Hub and the
gateway reach it by that address, as they reach Entra; it must answer before the
gateway starts. Choosing Keycloak swaps four inputs for their Keycloak examples: Hub's
seed, Hub's network policy, Hub's native-control provider profile and the gateway's
OIDC values. Nothing in Hub, Lore, Computers or factories depends on the choice. The
realm signs its tokens with ES384 on a P-384 key, which Hub and the gateway accept
from an identity provider, until Keycloak signs with ML-DSA-87. The
[identity guide](identity/README.md#keycloak-in-the-cluster) lists the steps.

Installation administration is the identity provider's `administrator` app role,
which Hub reads from the token's `roles` claim and which the control-plane policy rule
`installation-administration` names. Hub's `admin` installation role governs only
server tool permissions.

Hub's seed catalog is [identity/entra.example.json](identity/entra.example.json) merged
with [kubernetes/hub.example.json](kubernetes/hub.example.json) by typed keys. Its names
are one set: identity provider and broker client `entra`, tenant `reference`,
policy revision `reference-policy`, profiles `local` and
`computer`, and authorization server `hub`. The OpenShell gateway accepts the same
provider for its management API, with its role names in the `roles` claim.

Lore's server settings ([lore.toml](kubernetes/lore.toml)) trust only Hub's
`{origin}/oauth` issuer, with audience `{origin}/resources/lore`, `at+jwt` tokens and
resource IDs `urc-{id}`; Lore's public client is `lore-computer`, with the `lore:login`
scope and the scope template `lore-repo-{id}`. QUIC is off, so every Lore operation is
gRPC that OpenShell mediates, but for Hub's reads of a file by its content address. Those
go to Lore's HTTP endpoint, on port 41339 with the same certificate as gRPC, as the person
whose token they carry; the [NetworkPolicy](kubernetes/lore.yaml) and Hub's sandbox policy
admit that port for Hub alone. Lore runs no hook: what a workload may do in Lore is its
token's grants and its provider profile's endpoint rules.

Lore lists each person's repositories with its `auth_service` catalog, which asks Hub's
[`UrcAuthApi.LookupUserPermissions`](https://github.com/VeoveoAI/veoveo-hub/blob/main/crates/veoveo-hub/DESIGN.md#repository-listing)
with the caller's token, and only when something lists. It tells the same endpoint of each
repository it creates and deletes, through Hub's
[`RebacApi`](https://github.com/VeoveoAI/veoveo-hub/blob/main/crates/veoveo-hub/DESIGN.md#repositories-lore-creates-and-deletes),
so `lore repository create` makes its creator the owner and an owner deletes with
`lore repository delete`. `auth_url` stays unset, so Lore still authorizes every request
from the token alone. With `resource_claim` set, that is Lore's per-repository authorizer:
a token holds exactly the actions its repository entry's `permission` names, plus read,
which any entry for the repository implies. Hub puts a
[level's actions](https://github.com/VeoveoAI/veoveo-hub/blob/main/crates/veoveo-hub/DESIGN.md#groups-and-sharing)
there: none for a reader, `write` for a member and `write` and `owner` for an owner, so a
reader clones and pulls and pushes nothing. `[server.auth] implicit_actions`, the actions
Lore gives every token holder, belongs to its global authorizer, which applies only
without `resource_claim`, so the settings leave it unset; Lore refuses to start with it
beside `resource_claim`. Its `repository_catalog_url`
is Hub's existing `http` service route, `https://vv-control--hub--http.openshell.localhost:8080`,
through the gateway, which carries gRPC on a service route to Hub over HTTP/2 and,
under the route's `bearer-passthrough`, passes the caller's token. Lore is no sandbox,
so [lore.yaml](kubernetes/lore.yaml) gives it the three things a sandbox's supervisor
would: a host alias that resolves the route's name to the gateway Service's cluster IP,
which the installation declares in the chart's `service.clusterIP`
([openshell.values.yaml](kubernetes/openshell.values.yaml)) and the alias repeats; the
gateway CA beside the image's own roots (`SSL_CERT_FILE` names the
image's bundle and `SSL_CERT_DIR` the `gateway.crt` of `public-tunnel-ca`, the public
copy the tunnel already verifies the gateway with); and an egress rule to the gateway's
port 8080 in its network policy.

## Storage

PostgreSQL is one StatefulSet with one volume, the `veoveo-postgres-rw` Service, TLS
from the installation's own PostgreSQL CA and no operator. Its image is the pinned
PostgreSQL server plus pinned pgvector and PostGIS packages; the extensions live in
the bootstrap-owned `_extensions` schema, usable by every login and writable by none.
The first start creates only `veoveo_owner` (`LOGIN CREATEROLE CREATEDB`, a member of
`pg_signal_backend`) with the `veoveo` database, the gateway's and Lore's logins, the
`openshell_gateway` database, the `lore` schema and `max_connections = 512`. Everything
after is plain SQL: Hub creates server roles and data-environment databases, and
settings change with `ALTER SYSTEM`. A new PostgreSQL major version starts only on data
`pg_upgrade` moved to it, run once against the volume while the StatefulSet is stopped;
development data may instead start from an empty volume. An operator's declared roles would fight the
memberships PostgreSQL gives Hub's role in every role it creates. `pg_hba.conf` admits
TLS with a password to every database, so databases created at run time are reachable.
The server speaks only TLS 1.3 with `TLS_AES_256_GCM_SHA384`, and offers `MLKEM1024`,
then the hybrids `SecP384r1MLKEM1024` and `X25519MLKEM768`, then `secp384r1` for a
client with no ML-KEM, as the platform's
[cryptography profile](https://github.com/VeoveoAI/veoveo-docs/blob/main/ARCHITECTURE.md#cryptography)
asks. Its CA and certificate are P-384.
The gateway, Lore and Hub name the CA through `sslrootcert`; servers in sandboxes
verify against the platform roots, so the server database URL Hub hands out keeps
`sslmode=verify-full` without `sslrootcert`. There is no connection pooler: Core-backed
processes hold session locks and listeners.

SeaweedFS runs from its official chart with TLS on every component. Each consumer has
its own bucket and bucket-scoped identity: `artifacts` for Artifact, which alone holds
`Admin` on its bucket for its startup configuration, and `lore` for Lore. Sharing the
store combines no credentials. Lore keeps its immutable and mutable stores in the
`s3_postgres` plugin of the maintained Lore fork, over the `lore` schema and bucket,
with a local lock store; one Lore process owns those locks, so Lore runs one replica.
Storage credentials stay in trusted private installation state and never enter
images or factories.

## Policies And Providers

The installation explicitly enables native gateway service routing through
`openshell.gateway.enable_gateway_service_routing=true`; OpenShell's default
remains independent. This selects the existing authenticated native service
routes used by the platform, without bypassing workspace/service admission,
network policy, TLS or credential constraints.

It also enables OpenShell's updates of stopped sandboxes through
`openshell.gateway.enable_sandbox_updates=true`, again leaving OpenShell's default
independent. The Hub restarts a factory sandbox whose image, policy, shape and providers
are unchanged by stopping it, giving it the start command and the environment that names
the pushed revision through `SandboxUpdates/UpdateSandbox`, and starting it, so the
sandbox keeps its disk and its start syncs only that revision. OpenShell's Kubernetes
driver applies such an update; its Docker driver refuses command and environment
changes, so factory sandboxes stay on the Kubernetes gateway. The flag is OpenShell's
operator attestation: the installation runs one gateway replica of one pinned release,
earlier gateway releases are retired with their rollback targets, and a change to a
gateway release without the update protocol turns the flag off first.

Mac Docker Computer fixtures set native `persist_workspace=true` in the trusted
gateway driver's configuration, rather than a per-template storage flag. The
matching negotiated Docker compute extension attests persistent same-ID storage
for stop/resume and native image update. It does not promise home adoption by a
new sandbox ID. Kubernetes retains its native automatic private `/sandbox` PVC
and its supported same-owner retained-PVC replacement lifecycle.

Trusted server configuration lives in operator-populated, admitted, workspace-local
PVCs mounted read-only outside `/sandbox`. No caller Secret/ConfigMap/hostPath or
protected `/run` bypass is introduced. Computer `/sandbox` uses native automatic
per-sandbox persistence, never a shared explicit claim. Actual credentials,
private TLS/signing material and operator state are never tracked or included in
agent-controlled images. Only reviewed public CAs enter application build contexts.

Services/DNS provide private PostgreSQL, S3 and Lore addressing. Every workload's
policy is in OpenShell's own schema under [policies](kubernetes/policies). An endpoint
that carries a credential comes from the attached provider's profile, so Lore is
reached only through the credential-bound endpoint of `vv-lore` or `vv-factory-lore` and
no policy has a passthrough Lore rule. A profile's endpoint rules bound what its
credential may do, whatever the token allows. The public-only `platform-destination-roots-v1` bundle holds the
gateway CA, the Lore and SeaweedFS destination roots and the PostgreSQL CA; the
supervisor injects it into every workload's trust, and changing it means recreating
the affected runtimes.

Real credentials stay in the gateway's encrypted custody; a workload sees only the
placeholder its provider's environment names, which OpenShell replaces on the request.
A credential that must sign stays with its signer, such as Artifact's bucket key. The
provider profiles are global: `vv-lore` (a Computer's Lore access as its owner, every
method, with one token per repository, for the repository each request names), `vv-factory-lore` (a factory instance's Lore access as its latest pusher,
reads only, with one token per repository each request names: the instance's own, and
for a runner its linked repository's, as its tracked branch's latest pusher), both
refreshed by the gateway with each one's own Hub client,
`vv-factory-registration` (an instance's registration token), the Computer's
`vv-computer-hub`, and its model vendors' `vv-computer-model` (DeepInfra) and
`vv-computer-anthropic` (Anthropic, its key in the `x-api-key` header), each platform server's
`vv-<server>-registration`, and Hub's own `vv-hub-native-control` and
`vv-hub-forwarder`, which never attach to a Computer.

A factory instance may also get grantable providers: `vv-factory-model`, the model
endpoint for a server that calls a model, and one profile for each integration the
installation enables, such as `vv-factory-map-tiles`
([profile](openshell/providers/factory-map-tiles.yaml)), a Google Maps Platform key for
the Earth server's forwarder and place search, whose placeholder the proxy replaces only in
the `key` query parameter of Photorealistic 3D Tiles' GET routes and the Geocoding API's GET
route, with strict binding. A branch requests profiles by name; Hub attaches to the instance
only those the control plane grants to its repository, and the instance's status names
each requested profile that was not granted. A request never adds a policy rule beyond
the profile's own endpoints, so a branch still cannot raise its own authority. An
integration that refreshes its own tokens keeps its refresh material in the gateway's
custody, set up once by an operator or by a person connecting the service through Hub.

## Public Ingress

One public host and one wildcard below it serve the installation, such as
`veoveo.example.com` and `*.apps.veoveo.example.com`. The wildcard holds the Hub's app
origins: `sandbox.apps.{host}` for the sandbox proxy of every self-contained app, and
`{slug}.apps.{host}` for a server's own app origin, so a server that ships a full web
application needs no DNS or certificate change. An installation asks its domain owner
for both names once. A two-level wildcard needs a certificate that names it: on
Cloudflare, Advanced Certificate Manager issues one, because Universal SSL covers only
one level below the zone.

Previews of files and other untrusted content run on a content domain, such as
`veoveo-content.example.net`, which the installation sets as Hub's `VEOVEO_CONTENT_ORIGIN`. It
is another registrable domain from the public host's, so a browser sends it none of Hub's or
an App's cookies, and Universal SSL's `*.{domain}` covers its one label. Its zone
bypasses the edge cache and rewrites nothing, because a cached file would skip the check Hub
makes on every request and a rewritten one would not be the file. Its wildcard reaches Hub's
`apps` service as the Apps wildcard does.

The remotely managed Cloudflare tunnel's routes are, in order: `/artifacts/` on the
public host goes to SeaweedFS's S3 Service with the public Host, path, query and headers
unchanged, because SigV4 binds them. Everything else on the public host
goes to Hub's `http` service through OpenShell's native service exposure, and every
name under the wildcard and under the content domain goes to Hub's `apps` service the same way.
Provider webhooks reach the registered deployment through the Hub's public routes under
`/instances/{deployment}/{slug}/`. Media enables signed provider callbacks with
`MEDIA_COMPLETION=webhook` and uses the HTTPS public base returned by its registration.
Native ingress selects
a service by its own hostname and rewrites the Host Hub sees, so the tunnel route names
the service, and Hub tells the public host from the app origins by the listener a request
arrives on, never by a Host header. On the wildcard route, which overrides the Host,
`cloudflared` sets `X-Forwarded-Host` to the name the browser asked for, replacing any
value a client sent, and native ingress passes it on; Hub reads it on its `apps` listener
alone, to tell the sandbox origin and each server's app origin apart. An ingress other
than Cloudflare's must set that header the same way. The tunnel
verifies TLS to every Service against its public CA. Public origins stay installation
data. `cloudflared` runs with `--post-quantum`, so its connections to the edge use a
post-quantum key exchange over QUIC or do not come up; the installation's network must
let the tunnel reach Cloudflare over UDP. The public host, its wildcard and the content
domain accept only TLS 1.3, and browsers reach the edge with `X25519MLKEM768`. Where the
zone also serves other sites, the minimum is set per hostname, which Advanced Certificate
Manager allows; a zone the installation has to itself, such as the content domain's, sets
it zone-wide. The certificate for the public host and its wildcard is an advanced one from
Let's Encrypt, whose chain is P-384 from the leaf to the root, since Chrome stops trusting
P-256 certificate authorities on 15 March 2027.

An installation may also serve static pages, such as its documentation, under one path of
its public host from Cloudflare's edge. A Workers route, `{host}/{path}/*`, answers those
requests before the tunnel, so they reach neither the tunnel nor Hub, and the pages stay
up while the cluster is down. The path must not overlap the tunnel's routes or a path Hub
serves. The pages are public unless a Cloudflare Access application in front of the path
signs people in with the installation's identity provider. The Worker, its route and
the Access application live in Cloudflare, outside `veoveo-installer apply`; the
installation records them in [edge-routes.yaml](kubernetes/edge-routes.yaml), as it records
the tunnel's routes. The steps are in the
[workload guide](kubernetes/WORKLOADS.md#static-pages-at-the-edge).

## Factory

Factory sandboxes run in `vv-factory`. Each gets the base policy
[factory-base.yaml](kubernetes/policies/factory-base.yaml): its checkout in
`/sandbox/src`, Hub's metadata and token endpoints, PostgreSQL, and open internet
access stated as one explicit rule, every name of three or more labels plus the
two-label names people need on ports 80 and 443, since OpenShell refuses a wildcard of two
labels or fewer, so it can be tightened later. Inspected
rules for exact hosts still apply and private addresses stay closed. A repository's
`openshell/policy.yaml` adds rules only for something else. The base policy withholds
the log store, so no branch reads another instance's output. Each sandbox also gets the
shared Factory template's
[driver configuration](kubernetes/factory-driver-config.json), which holds its size and
mounts the Lore image read-only, with the branch's own image. An override replaces the
existing memory limit of the agent in that instance's inline OpenShell driver
configuration. The memory request, CPU resources, mounts and runtime class stay as
declared by the shared template. The installer publishes overrides through the
ordinary control-plane step. Hub reads them at each push. Publishing an override
leaves running workloads in place. A later push recreates an instance if its sandbox
shape has changed.

Factory services discover selected resources over the ordinary authenticated Hub
MCP route. Exact Lore tree and file reads remain separately authorized.

The factory's caller-bound Lore HTTP read rules also admit `GET
/lore/repositories/*/links/*/**` for exact native mount resolution. This adds
only that read path: Hub independently authorizes the parent and target as the
current caller, and Lore enforces their separate repository-scoped tokens.
A parent grant does not grant the target, and the policy admits no repository write.
No Lore rule names a profile, since no Hub route under `/lore` does: each URL is the
same for every reader, and Hub chooses the profile by the bearer's audience and then
authenticates the bearer as that profile.

Three installation services serve every repository and branch: Vector on every node
ships all container output to single-node VictoriaLogs, where it outlives its pod; one
BuildKit daemon in its user-namespace variant, which only Hub reaches, builds
environment images; and one plain Distribution registry, at a Service with a fixed
ClusterIP that the node's container runtime mirrors, stores them. Vector discovers
files every second and keeps its checkpoints on a volume, so short-lived pods are
captured and a restart re-reads nothing. Registry cleanup deletes unused tags under
`factory/`. No installation-wide factory client or secret exists: each instance's
Lore access comes from its own Hub client.

Factory builds share no writable cache. Branch code is untrusted, and Lore permissions
can differ between branches of one repository, so a cache that one build writes and
another reads would let a branch plant compiled code in a build it has no right to
change. Each instance compiles on its own sandbox's disk, and a new branch or a
recreated sandbox compiles from nothing.

The image builder keeps that rule for `openshell/image/`. Hub builds every branch with
BuildKit's cache-mount namespace (`BUILDKIT_CACHE_MOUNT_NS`, a build option the client
sets and a `Dockerfile` cannot) set to the SHA-256 of its repository ID and branch name,
so one branch's `RUN --mount=type=cache` directory is never another's, and prunes
BuildKit's cache mounts before and after every build, so one lives for one build only.
BuildKit keys a cached step by its instruction and inputs and not by what a cache mount
held, so a cache mount's content must not outlive its build. Layers stay cached: a push
that changes nothing in `openshell/image/` gets the same image back. The builder runs
no frontend but `docker/dockerfile`'s, whatever a `# syntax=` line names.

Build steps share the BuildKit daemon's network, so Kubernetes network policy, which
Cilium enforces, bounds what a build reaches: the daemon reaches the public internet,
the registry and cluster DNS and no other private or cluster address, and only Hub's
supervisor reaches the daemon. The log store admits only Vector, which writes to it,
and the supervisors of `vv-services`, where console reads it; no factory sandbox or
build reaches it. Console serves the built-in VictoriaLogs UI through its registered
app origin. The OpenShell policy admits only the Console binary to the UI's assets,
read endpoints and live tail. Hub requires `console.logs.read` with the Sensitive
and Administer risks to open the app and admit each request. The app uses the
existing wildcard ingress and DNS. The registry has no authentication yet, so a
build step can still push an image to it. Every workload names its image by digest, so a pushed image
redirects nothing, but the registry's authentication stays open.

The Hub installation sets `VEOVEO_AUDIT_VIEWER_APP` to the exact Audit App URI
`ui://console/audit`. This admits installation administrators and auditors
through their existing browser sessions for partition discovery, view receipts
and record reads when they hold the exact permission `console.audit.read` through
the installation's grants. A dedicated audit-only role permits Read with the
Sensitive and Administer risks and names only that permission. The identity
provider's app role and the Hub's installation grant are independent requirements.
The browser proof names Console's installed deployment and each read rechecks
the App grant. The Console OpenShell policy admits
only those three audit routes on the Computer profile. OAuth scope remains
the authority for programmatic audit access.

The four Console explorers use separate browser grants. Each setting in the
Hub environment identifies one registered App. The resource and its linked
tool require the same permission. Each requires Read access and the
Sensitive risk. An explicit permission list can grant just the desired
pages. An existing role that allows only Audit stays limited to Audit.

| Hub setting | Registered App | Read permission |
|---|---|---|
| `VEOVEO_ACTORS_VIEWER_APP` | `ui://console/actors` | `console.actors.read` |
| `VEOVEO_TASKS_VIEWER_APP` | `ui://console/tasks` | `console.tasks.read` |
| `VEOVEO_USAGE_VIEWER_APP` | `ui://console/usage` | `console.usage.read` |
| `VEOVEO_OVERVIEW_VIEWER_APP` | `ui://console/overview` | `console.overview.read` |

Console reaches only the four corresponding read endpoints under
`/admin/computer/console/` in addition to its existing routes. The Hub
checks the selected installed deployment, signed App identity, live browser
session and current permission on each request. A personal view stays with
its caller. A tenant-wide read requires the identity provider's
`administrator` role and a single installation role covering that App's
exact permission with Read access, the Sensitive and Administer risks
and any additional risks the installation requires. A denied permission
stays denied. The Computer profile needs no general `admin_read` grant.
Following a link does not change the reader's rights. The installation
keeps the audit ledger and log store under their separate access policies.

A factory instance reads Lore and never writes to it. Its Lore token is the latest
pusher's, with that person's grants, and the branch's code runs beside it: with write
access, code an earlier push planted would act with a later pusher's rights. So Hub's
`factory.loreProfile` names `vv-factory-lore`, whose endpoint admits only the read
methods the instance's start command uses, `lore clone` and `lore sync --reset`:
OpenShell refuses every other Lore method before the token is attached. Computers keep
`vv-lore`, with every method, since their owner pushes from them. The Factory reads a
branch’s top-level Lore links on each push. The installation declares no workflow repository
names or fixed number of runners. Each runner reads two repositories: its parent's branch
and its linked repository's tracked branch. `vv-factory-lore` therefore scopes each
request's token to the repository it names in `lore-partition-bin`, as `vv-lore` does,
and Hub's instance client answers that scope with the parent branch's latest pusher's
token for the parent and the tracked branch's latest pusher's for the linked repository,
and refuses any other. The setting requires a Hub that answers the scope, so it deploys
after that Hub. The runner's program is still the parent's, built and run under
`/sandbox/src`: the linked repository, checked out at `/sandbox/link`, is content the
program reads, never code of its own. No rule of a runner's policy names a program
under `/sandbox/link`: the factory base policy admits programs under `/sandbox/src` alone
to Hub's metadata and token endpoints and to the database, and Hub refuses a linked
repository's `openshell/policy.yaml` rule whose binary path or glob can match a path
under `/sandbox/link`. So nothing under `/sandbox/link` reaches Hub, the database or a
linked repository's endpoints as a program of its own. OpenShell matches a rule against
a program and the programs that started it, so a program the parent's program starts
from `/sandbox/link` runs with the parent's rules; and the base policy's `internet` rule
names every program.

## Computers

The Computer template `computer-v1`, in workspace `installation`, its
[policy](kubernetes/policies/computer-v1.yaml) and Hub's `computers` settings make the
Computer version. Its release note, the template's `veoveo.ai/release-note` annotation,
describes the version this repository declares, so `installation.toml` declares it
beside the template; a template that declares none has none. The template may appear
before or after Hub starts; Hub reads it when a Computer is entered.

The Computer command requires nonempty `PUBLIC_BASE_PATH`, `COMPUTER_HUB_URL` and
`COMPUTER_HUB_REFERENCE` before it starts OpenCode and n8n. The reference is an
opaque placeholder provided by OpenShell. If a credential is unavailable at launch,
the command exits without logging its value. The Computer's `Always` restart policy
starts a fresh runtime that receives the current provider environment at launch and
keeps the person's home.

`/sandbox` is the person's home: the image sets `HOME=/sandbox`, ships only the empty
mount point and sets no XDG or Lore paths, and the platform never writes there. It sets
`CARGO_HOME=/sandbox/.cargo`, cargo's default under a home, because the toolchain's own
is read-only.
Everything outside `/sandbox` and `/tmp` comes with the Computer version and is
read-only; `/etc/computer` holds the immutable connection configuration. The Hub's own
skills for Computers are [computer/skills/](computer/skills/), one directory per skill,
published as `computers.skills` through the live control plane; the Hub serves them to
Computer clients at `skill://veoveo/{name}/…`. They hold only what no single server
owns: the Computer, Lore, and contracts or host behavior that span servers. A server's
tools are taught by that server's own skills, which reach the agent through discovery,
so these name no server, server tool or server skill.

The [knowledge skill](computer/skills/knowledge/SKILL.md) covers discovery
and use of independent contracts. A client can [find a record](https://github.com/VeoveoAI/veoveo-hub-sdk/blob/main/crates/veoveo-hub-sdk/DESIGN.md#knowledge)
and can [read its description](https://github.com/VeoveoAI/veoveo-hub-sdk/blob/main/crates/veoveo-hub-sdk/DESIGN.md#ontology)
when the owner advertises one. The skill teaches clients to follow the current
caller's links, use available results while discovery continues and distinguish
an incomplete search from an empty one. Keep each URI with the client connection
that supplied it. A resource read through an aggregate uses the aggregate’s
configured connection name and the owner’s original URI. The client refreshes
this pairing on discovery. It grants no access. Opening a listing must not implicitly
authorize an indexing Task. Ordinary reads remain useful while a provider
prepares a collection for search. Verify the subject and direction of
each relationship. For a [metric](https://github.com/VeoveoAI/veoveo-hub-sdk/blob/main/crates/veoveo-hub-sdk/DESIGN.md#metric-role),
follow the listed definition and evidence tools. The client checks the
provider's receipt against the pinned definition and fresh native evidence
using a trusted implementation of the advertised runtime. Use vocabulary
types for search and check the exact domain and revision when resolving a
term. Distinguish declared relationships from evidence about an instance.
Before proposing a native action, verify its target and selected record.
When a tool accepts a script, use its
[Rhai context and validator](https://github.com/VeoveoAI/veoveo-hub-sdk/blob/main/crates/veoveo-hub-sdk/DESIGN.md#rhai).
Discovery, reading an action and validating a script confer no right
to perform an operation.

The immutable Computer configuration opts into OpenCode's native verified MCP
skills with `experimental.mcp_skills`. Its per-server `skills.approved` policy
accepts an exact SKILL.md URI or a trailing-slash URI prefix. The Hub server's
`skill://` prefix approves only skills confirmed by that configured server; it
does not approve another server serving the same URI. Unapproved sources require
an explicit version-bound load decision and per-command approval while their
content remains in model-visible history. Native size/digest verification and
ordinary tool permissions apply to approved and unapproved sources alike.

OpenCode's configuration ([opencode.json](computer/opencode.json)) selects
`deepinfra/XiaomiMiMo/MiMo-V2.6-Pro` by default and offers DeepInfra's models and four of
Anthropic's, Claude Haiku 5.5, Sonnet 5.5, Opus 5.5 and Fable 5.1, the two vendors whose
endpoints the policy binds a credential to; a person picks the model of each session. Its
policies deny `provider.use` for every provider but `deepinfra` and `anthropic`, so a key
someone pastes for another vendor offers nothing the Computer could not reach, and it
hides Anthropic's older models and the Fast modes OpenCode makes of Opus models. It turns off OpenCode's own provider, whose free models
it would otherwise offer. The model catalog is the one OpenCode was built with
(`OPENCODE_DISABLE_MODELS_FETCH`), so a new model appears with a new OpenCode. A session's
small tasks, such as its title, use a small model of the session's own vendor. Hub
seeds each vendor's key as its own workspace provider, each bound by name in its own
policy rule: `computers.modelProvider` the default vendor's, `computer-model`, and
`computers.additionalModelProviders` Anthropic's, `computer-anthropic`.
It turns off its Git and Mercurial plugins and its snapshots, since Lore owns source history and undo, and connects one
MCP server, `hub`, with the Computer's own Hub credential. The mounted `veoveo` CLI acts
as the owner the same way: the template sets `VEOVEO_CLI_HUB` to the Hub's public
origin, `VEOVEO_CLI_PROFILE=computer` and `VEOVEO_CLI_BEARER_ENV=COMPUTER_HUB_REFERENCE`,
and the policy's `hub` rule admits `/mcp/computer`, with the `computer-hub` credential
binding, for both OpenCode and the CLI's binary, so `veoveo tools` and `veoveo call`
need no flags. `veoveo lore repositories` calls `repo__list_files` through that MCP
endpoint. A clone by name resolves the repository there, and a clone by exact ID
asks Lore directly. Native `veoveo lore` commands for clone, sync and push use
`VEOVEO_LORE_REMOTE` and the ordinary working tree's configured remote. The Computer's
`vv-lore` provider admits the exact mounted `veoveo` path and the standalone Lore
path. Both use `LORE_ACCESS_TOKEN` and `LORE_IDENTITY` as supplied by the native
Computer credential handoff, with the same repository-scoped grants. Agent commands
verify and reuse existing credentials without starting a browser or device session.
A human can explicitly approve a native Lore device sign-in from the Computer's
terminal. The mounted binary reaches only the issuer's named discovery, device,
token, revocation and key routes for that flow. Those routes carry none of the
Computer's substituted credentials. Lore keeps the resulting direct sign-in in its
own store. Ordinary calls to the configured managed Lore remote still act as the
Computer's owner. On the MCP endpoint, OpenShell admits the named extension methods `skills/list` and
`skills/get`. Hub checks the caller's current access
to each skill and each file in its manifest. Clients read files with
`resources/read`. The model endpoint allows uninspected request bodies: a chat sends its whole
history each time, and a credential placeholder quoted in it, as from printing the
environment, would otherwise get every later request of that chat refused. Its key stays
bound to the endpoint's header, and a placeholder in a body reaches the provider as text
that resolves to nothing. The model endpoint is OpenCode's and `veoveo-n8n-computer`'s
alone, and Anthropic's Messages API, `POST /v1/messages` on `api.anthropic.com`, which
the `anthropic` rule admits likewise, is OpenCode's alone: n8n's Assistant keeps
DeepInfra's model. In a Computer the runtime supplies Hub and Lore credentials, and
OpenCode runs the agent. The Hub CLI uses the runtime session and has no model of its own.
`computers.collectAfterSeconds`
sets idle collection (7200 in the reference); the forwarding capacity is Hub's
`computers.forwardingConnectionLimit`, beside the gateway's per-sandbox and per-replica
TCP limits, which are separate from SSH's.

A Computer has the factory's open internet access, stated as the same one rule, so its
toolchain fetches packages and clones and OpenCode fetches pages. A program that a rule
for an exact host names keeps to that rule there, and `hub_computer` names every program
on Hub's host: the Computer's own status, restart, previous version, keep-on and stop,
which its programs and the Hub CLI call with the owner's credential. Credentials stay with the proxy: it puts one in place of its placeholder
only at the endpoint bound to it, for the programs that rule names, and refuses a
request that carries a placeholder anywhere else (`credential_endpoint_mismatch`).
`npm_registry` is one such exact-host rule: Node.js, which runs npm, reads the npm
registry through an inspected, read-only endpoint that admits the encoded slash of a
scoped package's name (`@scope%2Fname`), which OpenShell refuses by default, so npm
installs scoped packages for n8n's Assistant and for the person. npm's audit is a `POST`
the read-only endpoint refuses, so installs pass `--no-audit`, as the Assistant's do.
OpenCode's file search and its `grep` and `glob` tools run ripgrep, which the factory
base installs; without it OpenCode would download its own.

n8n runs in every Computer as its program `n8n`, which `computers.apps` names on
loopback port 5680, so the Hub forwards `/computer/c/{computer}/apps/n8n/…` to it. The
image copies Node.js and n8n from the n8n fork's image, `veoveo-n8n-computer` and the
Veoveo nodes, all from veoveo-mcp-n8n's `computer` image at the lock's revision; the
factory base installs `librdkafka1`, which n8n's native modules load, and has no Node.js
of its own. The fixed command starts `veoveo-n8n-computer` in the background, again ten
seconds after every exit, and replaces itself with OpenCode, so n8n never delays or
stops OpenCode, and both write to the Computer's output. `veoveo-n8n-computer` runs n8n
with SQLite under `$HOME/.veoveo/n8n` and is the one program that calls the Hub and the
model for n8n: the policy names its binary in the `hub` and `model` rules, beside
OpenCode's, and n8n's own `node` in none, and adds `/opt/veoveo/n8n`, the Veoveo nodes,
to what the Computer reads. n8n's Assistant uses OpenCode's model, which the image names
in `VEOVEO_N8N_MODEL`, through `veoveo-n8n-computer`'s loopback endpoint, and runs its
commands as the person in sandboxes that `veoveo-n8n-computer` keeps as directories of
the person's home, `$HOME/n8n/.sandboxes/{id}`; its web search and browser use are off.
The image checks as the Computer's user, uid 10001, that it reads n8n's trees and the
nodes and runs Node.js, npm, n8n and `veoveo-n8n-computer`. The image copies npm from the fork's image too, which installs the Assistant's workspace
packages from the npm registry through the `npm_registry` rule, which admits Node.js to `registry.npmjs.org`. The [n8n server's design](https://github.com/VeoveoAI/veoveo-mcp-n8n/blob/main/crates/veoveo-mcp-n8n/DESIGN.md#n8n-in-a-persons-computer)
holds the rest. The Computer template's memory limit is 6 GiB, up from 4: n8n's node
holds several hundred MiB and more while it runs workflows, beside OpenCode and the
builds a Computer runs; with zero requests, no Computer reserves any of it.

The factory base is the components' toolchain as their own factory images have it: clang
for bindgen, cmake and pkg-config, and rustup's `clippy` and `rustfmt`, which a
component's `rust-toolchain.toml` names. A Computer's toolchain is read-only, so rustup
cannot add a missing component there, and `cargo` in such a repository would fail.

## Recovery

OpenShell's gateway owns the observed sandbox phase. A running Kubernetes
application pod can outlive its supervisor. Doctor and preflight therefore
read each declared platform sandbox through the authenticated gateway and
report readiness separately from operator access. Human output identifies
the sandbox. JSON identifies its declaration step and position within that
step, both one-based, and distinguishes a terminated runtime, a stopped
sandbox and a runtime still coming up. It omits gateway messages.

Plan shows a stopped, matching `always` sandbox with no pending restart or
process result as a separate runtime difference. An operator can explicitly
start it with `apply --step <step> --start-stopped`, exposed through
`veoveo installation recover --step <step> --start-stopped`. A normal
apply never infers permission to undo a stop. This scoped mode accepts only
start actions, verifies identity and stopped state again, and uses OpenShell
StartSandbox on the existing sandbox. It preserves claims, services, policy
and identity, waits for readiness, and runs the usual application checks.
OpenShell retains ownership of scheduled retries, transitions and suspension.

The tunnel preserves public signed S3 bytes and uses verified TLS to native Services.
Native controllers, readiness/restarts and application retry/reconnect handle
recovery; there is no custom startup DAG or proxy. Lore reads Hub's OIDC discovery at
startup and restarts until Hub serves its issuer; no init Job orders them.

## Applying An Installation

This repository's installer, `veoveo-installer`, makes a cluster match this
repository. It is an operator's command,
not a service: it keeps no state of its own, runs only when an operator runs it, and
exits, so it is neither an orchestrator nor a second launcher. It installs and
upgrades only the substrate the platform cannot deploy itself: the Kubernetes
foundation (Cilium, the Agent Sandbox controller, PostgreSQL, SeaweedFS, Vector and
VictoriaLogs, the registry and BuildKit), OpenShell, the Lore server, Hub, the
platform servers while they run as installation sandboxes, the provider profiles and
the Computer and factory templates. K3s comes first, from K3s's own installer.
Everything built on the platform is deployed by the factory, never by the installer.

The installer uses the pinned Hub SDK and its CLI library for the operator's browser
sign-in and stored grant. Its Cargo lock records that client dependency separately
from deployed component images. Updating that dependency selects no Computer, CLI
image or OpenShell release; those remain explicit installation inputs.

The installer pins OpenShell's SDK, policy and provider-profile crates together.
Plans use the native policy/profile canonical forms and native gateway objects;
there is no separate profile codec. A source adoption is qualified with its matching
gateway release before substrate apply. The operator's Helm chart source is a
detached checkout of that qualified revision; its Git commit/tree and the rendered
routing setting are release evidence, without exposing private values. Native service exposure retains the
HTTP/1.1 loopback default by leaving the backend HTTP version unspecified;
this client adoption does not opt existing services into HTTP/2.

Its inputs are this repository (the lock, manifests, Helm values, policies, provider
profiles, templates and Hub's seed) and the operator's private directory of
installation values and secrets, which never enters Git. Image digests come only from
the lock.

[installation.toml](installation.toml) declares the substrate as an ordered list of
steps, each changing through one owner: Kubernetes manifests and ConfigMaps built from
repository files, a Helm release and its values files, OpenShell workspaces, provider
profiles, templates and sandboxes, and last Hub's control plane with the files of Hub's
trusted claim that come from this repository. The order is the dependency order apply
takes. A file names an image as `@image:<name>@`, which the installer fills from the
lock, or its digest alone as `@digest:<name>@`, as a chart's values do; plan requires
the registry and repository the chart composes the image from, given by the values or
by the chart's defaults (`helm show values`), to be
the lock entry's repository; a file still holding a `REPLACE_WITH_` marker is not
ready and is not compared.
The private directory, mode `0700`, holds `private.toml`: the Kubernetes context and
OpenShell CLI sign-in the operator uses, where the Hub sign-in is kept (the Hub SDK
CLI's grant directory unless it names another), the private values files layered over
a release's own, a sandbox's private environment values (those its declaration lists
as `private_environment`, such as a server's deployment ID) and the identity
provider's registration (`[identity]`), from which the installer prepares Hub's
trusted files. Its paths are relative to the directory, and the installer writes
nothing there.

### Checking operator access and capacity

The installer owns live diagnostics and the connections it opens. The
[`veoveo` CLI](https://github.com/VeoveoAI/veoveo-hub-sdk/blob/main/crates/veoveo-hub-sdk-cli/DESIGN.md#installation-operations)
delegates to it with the same repository and private directory it uses to plan.
A workstation using Hub or Lore needs none of the operator's configuration.

`veoveo-installer doctor` checks the declared owners independently, using
bounded reads. It verifies Kubernetes access in the operator's context, the
OpenShell gateway's health and authenticated caller, and Hub administrative
read access when declared. It checks the local tools needed to render or
inspect the declaration. An expired or absent sign-in, a refusal and an
unreachable service call for different remedies. The command never starts
a sign-in, edits operator configuration, applies a change or prints credential
values. The native clients can renew existing sessions during a read. The Hub
SDK retains a rotated grant under its normal lock. The installer uses an
OpenShell refresh in memory.

Kubernetes diagnostics and a plan with redirected input or output use the selected
kubeconfig in memory with the exec credential plugin's `interactiveMode` set to
`Never`. If a provider expressly requires an interactive session, a noninteractive
invocation declines that provider with a sign-in remedy. An interactive operator plan
can still use the configured provider behavior. A third-party executable must honor
Kubernetes' noninteractive credential contract; the installer does not implement
its own credential process or browser flow.

The OpenShell SDK uses the configured endpoint first. When the operator's
local HTTPS gateway has no listener, the installer can open a Kubernetes
port-forward to the declared OpenShell Service's ready gRPC backend for
this invocation. It uses the operator's Kubernetes context and the original
OpenShell TLS name, CA and identity. Resolution runs again for a new
connection after a pod is replaced. A nonlocal endpoint, a TLS error or a
refused identity never triggers a route change. A healthy existing listener
stays in place. The installer opens no persistent listener and changes no
gateway profile. The same connection logic serves doctor, preflight and
the steps of plan and apply that use OpenShell. No mutation is retried on a
lost connection.

`veoveo-installer preflight` checks readiness before a deployment or build.
It checks operator access, Kubernetes node readiness and pressure, the
registry and BuildKit. For each relevant filesystem it compares the
[kubelet's available bytes](https://kubernetes.io/docs/reference/instrumentation/node-metrics/)
with the hard eviction threshold plus
[minimum reclaim](https://kubernetes.io/docs/concepts/scheduling-eviction/node-pressure-eviction/#minimum-eviction-reclaim).
An operator can add the estimated peak additional space for the planned
work with `--peak-bytes`. A zero estimate only checks the current margin.
A passing snapshot cannot reserve capacity for a concurrent build. The
report distinguishes insufficient capacity from missing measurements.
Missing required evidence cannot produce a passing result. The command
does not start a build, prune a cache or modify workloads. Initial
bootstrap and repair can still use the existing scoped plan and apply.

Doctor and preflight exit 0 when required checks pass and 1 on failure.
The plan reports 0 for a match, 2 for differences, 3 for state that could
not be compared, and 4 when both differences and failed comparisons occur.
It returns 1 when it cannot start the plan. A deliberate omission without
an action counts as matching. A deferred action counts as a difference.
A refused, unreadable or unusable item cannot establish drift by itself.
A change with no applicable action still counts as a difference and blocks
apply. The optional `--json` report gives counts, per-check codes and
measurements without private paths, server messages or object payloads. The wire
report has `action`, `status`, `outcome`, `checks`, and optional `counts`.
Each check has a fixed `name`, `code`, `elapsedMs`, and only applicable numeric
measurements, a 1-based declaration step or sorted node index, or a fixed route
(`configured` or `kubernetes_portforward`). Plan `counts` contain `matching`,
`differences`, and `unreadable` item counts, also reported for each step.
Diagnostic outcomes are `ready` or `failed`; plan outcomes are `matches`,
`differences`, `unreadable`, `differences_and_unreadable`, or `failed` before
planning starts. The CLI validates this report before displaying it. No raw
provider, cluster or credential response enters a JSON diagnostic.

### Comparing and applying the declaration

`veoveo-installer plan` compares each piece's declared state with what runs and
prints the difference without changing anything. It reads each piece from its owner:
a Kubernetes object as a server-side dry-run apply would leave it, against the object
as it is, with the fields an earlier `kubectl apply` set that the declaration no longer
has; a release's chart, status and supplied values; profiles and policies in
OpenShell's canonical form, parsed by OpenShell's own crates, without the rules
providers add to a sandbox's policy; a template's or sandbox's image, environment,
resources, driver configuration, providers, command and restart policy, and a template's
release note; Hub's control plane through `GET /admin/{profile}/control-plane`, against
the seed merged by typed keys and the Computers' skills, leaving out the members people
change (grants, repositories, assignments and groups), which a publication carries from
the active revision, so the seed's example people are never published; and Hub's
trusted files, read in Hub's sandbox through native exec. It lists, in step order, what
differs, what it could not read and what apply still has to do, and succeeds only when
everything was read and matches. What plan deliberately does not compare counts as
matching and is not listed: a seed Job, which runs once and is deleted, so plan does
not read the claim it fills; a file still holding a `REPLACE_WITH_` marker; and the
control plane of a first installation, whose Hub does not run yet. The control plane
while the claim step has still to write a file it names is not compared either, but
apply still has its publication to make, so it is listed and its step does not match.
An error never counts as matching: a declaration that cannot be read or filled, or a
piece whose running state cannot be read, fails plan and keeps apply from changing
anything. A template that differs from what runs but declares the release note that
runs is refused, with that reason: a new version needs its own note. A template that
declares no note, such as the factory template, needs none.

`veoveo-installer apply` makes only those changes, in dependency order, checks each one
(readiness, registration with Hub, the standard probes) and stops at the first failure
with its evidence; run again, it changes nothing. First installation and every upgrade
take the same path. It changes nothing unless the plan read every piece and has a
change for each difference. A Kubernetes object is server-side applied as
`veoveo-installer`, which takes over the fields an earlier `kubectl apply` set and
removes the members it no longer declares, and a workload that reads a changed object
only when it starts is restarted; a release is upgraded with exactly its declared
values; a profile is linted, then imported or updated at the version read. OpenShell
has no template or sandbox update, so a template or a platform sandbox whose declared
state differs is deleted and created again: a template with its declared release note,
and a sandbox is stopped first and keeps its workspace, claims and providers. Each
change is checked (a rollout complete, a sandbox ready, Hub serving its issuer and the
Computer version, a server's deployment healthy in Hub's server health), and its step
is then planned again and must match; workloads that become ready only once Hub
serves, such as Lore, are checked after the last step.

Hub's trusted files that come from this repository, the Computer and factory base
policies, are named by their content: `<name>-<the first 12 hexadecimal digits of
their SHA-256>.yaml`. The seed names them as `@claim:<name>@`; the installer writes a
missing one into Hub's claim with the claim's seed Job, which copies every key of a
temporary Secret, and the control plane names the one Hub uses. A changed policy is a
new file, so no revision reads a file it did not name. The claim's policy files that
the new revision does not name are removed only after it is active.

It changes each piece through its owner's interface and adds no logic the owner
already has: Kubernetes through its API, Helm releases with `helm`, OpenShell through
its Rust SDK as the operator's OpenShell identity, and Hub's live control plane through
Hub's administrative route. Hub alone decides what a control plane is: plan sends the
document it would publish to Hub's validation
(`POST /admin/{profile}/control-plane/validate`), which answers it as Hub would keep it,
with its SHA-256, compares that with the active revision's, and shows the members where
Hub's two forms differ. While the claim step has still to write a file the document
names, which Hub reads to validate it, apply has Hub validate it once the file is
written. It publishes only what differs from the active revision and never resets the
control plane, so what people created since the seed, such as their repositories,
survives every apply: a publication takes the members people change from the revision
active at that moment and names that revision in `If-Match`, so Hub refuses it (412)
when another became active first, and apply reads, validates and publishes again,
three times at most. Hub reads its `factory` section only when it starts, but for the
provider grants, `factory.providers`, which it reads afresh at each push, so a
publication that changes another member of `factory`, as Hub's validation shows,
restarts Hub, and one that changes only grants restarts nothing. To read or
publish it, the operator signs in to Hub in the browser as themselves, an installation
administrator, with `veoveo-installer login` (the Hub SDK's sign-in, as its
`veoveo-hub-sdk-cli` client), so Hub's audit names the person and no standing
administrator credential exists; Hub refuses a document it does not admit, with the
reason, and keeps its active revision. A first installation needs no sign-in: Hub
seeds an empty control plane from this repository.


`veoveo-installer identity hub` prepares Hub's trusted files in the private
directory from the identity provider's registration: `hub.env` with Hub's own keys
(the forwarded-token and access-token ML-DSA-87 keys, the audit seed and the
refresh-delivery key
and the registration secret), the secrets `[identity.secrets]` supplies and the
settings `[identity.environment]` holds; the authorization server's public key set,
an RFC 9964 `AKP` key whose key ID is its RFC 7638 thumbprint; and the seed `hub.json`, the repository's seed
with that key ID and the people of the earlier seed or of `[identity] people`, never
the examples; a seed holding the same document however laid out is kept. Keys are
made once: over existing files it recovers them, checks that they agree with what the
private directory supplies, and otherwise refuses without writing, since a rotation is
a reviewed act of its own. A secret `[identity.secrets]` newly supplies, such as a
further model vendor's key, is an addition, not a rotation: `identity hub` appends it to
`hub.env` and keeps every line it held. Rotating a supplied secret is that reviewed act:
the operator replaces its file and names it, `identity hub --rotate NAME`, which sets
that variable's line to the file's value and keeps every other line; a supplied secret
whose file differs without being named is still refused, and Hub's own keys, its origin
and its settings cannot be named. The claim step writes these files into Hub's claim
when the claim lacks them, as on a first installation, a changed seed, and a `hub.env`
that only adds or rotates supplied secrets. It tells that by digests alone: each
variable of the claim's file, read in Hub's sandbox as its name and the SHA-256 of its
line, against the private directory's; every other variable keeps its digest and none
goes, and plan names the variables added and rotated. Hub reads `hub.env` only when it
starts, so apply restarts Hub after writing it and waits until it serves, and Hub gives
each Computer a rotated model key when it next enters or is replaced. Any other changed
key is refused. The Mac fixtures are
`veoveo-installer fixture keycloak` (the persistent local Keycloak, its TLS leaf and
realm), `fixture openshell` (the native gateway's OIDC clients), `fixture hub` (the
fixture Hub's catalog, keys and service clients) and `fixture public-client` (a local
human PKCE client), each changing Keycloak only through its administration API.

The installer is Rust source in this repository, `installer/`, with its own check, and it
reads the lock with core's installation contract crate. Each installation owns its copy
and changes it freely: its steps are the first thing an installation customizes. An
installation brings in the template's later improvements by comparing its installer with
the latest template's and taking what applies, as it does with the rest of its files.
