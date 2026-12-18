# Native workload bootstrap and live operations

These are the platform workloads' inputs, not a launcher or runtime inventory.
[veoveo-installer](../installer/README.md) applies them from
[installation.toml](../installation.toml); the commands here are the trusted bootstrap
it does not do: Secrets and ConfigMaps of private material, the providers'
credentials, the seed Jobs of the service claims and the probes. Use the authenticated
maintained-fork CLI pointed at the selected Kubernetes gateway for those. Select
individually reviewed, compatible source and image pins for the gateway, supervisor
and sandbox runtime; a shared tag alone does not prove that compatibility. Keep
existing native roles/scopes and mediation: Kubernetes placement does not add a new
authentication or Lore permission system.

## Private service names and trust

| Input | Kubernetes value |
| --- | --- |
| Gateway | `https://openshell.openshell.svc.cluster.local:8080` |
| PostgreSQL | `veoveo-postgres-rw.veoveo-system.svc.cluster.local:5432` |
| Private S3 | `https://seaweedfs-s3.veoveo-system.svc.cluster.local:9000` |
| Native Lore | `grpcs://lore.veoveo-system.svc.cluster.local:41337` |
| Lore's HTTP endpoint (Hub only) | `https://lore.veoveo-system.svc.cluster.local:41339` |
| Log store (console only) | `http://victorialogs.veoveo-system.svc.cluster.local:9428` |
| Image builder (Hub only) | `tcp://buildkitd.veoveo-system.svc.cluster.local:1234` |
| Local registry, every Veoveo image | `registry.veoveo-system.svc.cluster.local:5000` |
| Hub public origin / registered-server issuer | `https://veoveo.example.com` |
| Browser and native Lore authorization-server issuer | `https://veoveo.example.com/oauth` |
| Public signed objects | `https://veoveo.example.com/artifacts/` |

Render public origins to the actual installation. Service DNS replaces old host
loopback/Docker aliases only for this Linux placement. Keep every endpoint's
exact binary/port/method/path/provider rule. The `policies/` files use native
policy schema and complete canonicalization, not a second policy language.
Computers reach Lore through the `vv-lore` profile's credential-bound endpoint and
factory sandboxes through `vv-factory-lore`'s, which admits reads only; no policy has a passthrough Lore rule. Do not add aliases
or disable TLS to make trust pass.

The private Lore leaf must cover `lore.veoveo-system.svc.cluster.local` and its
native Hub deployment endpoint must use that same recipient. The S3 leaf must
cover its private Service DNS, which the tunnel verifies. Build
the maintained [Lore image](../factory/Lore.Dockerfile) with reviewed **public**
CA files only in its existing `ca` context; include storage and database public
roots needed by its selected clients. Build Factory/Computer with the necessary
public Lore root. Private CA keys never enter images or user workloads. The
gateway's chart-generated workload trust remains native supervisor material.

## Lore and tunnel foundation workloads

Render `lore.toml` with the actual Hub issuer/audience/client; Lore runs no hook.
The installer's `lore` step makes `lore-settings` from that native TOML and applies
[lore.yaml](lore.yaml). Before that step, create `lore-server-tls` as a TLS Secret and
`lore-storage` from a private env file with
exact keys `LORE_POSTGRES_URL`, `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`.
This `--from-env-file` input uses raw `KEY=value` lines without shell quotes;
URL-encode the PostgreSQL password inside the single-line URI, using the
[no-whitespace credential](README.md#postgresql-and-native-storage-identities).
Hub/Artifact env
files sourced by their shell entrypoints retain ordinary shell quoting.
Use `server_lore`, schema/bucket `lore`, and the dedicated native S3 identity.
Create that bucket once with its existing IAM identity name using the
[native TLS operator bootstrap](README.md#seaweedfs) before application use; do
not grant global `Admin` permission. With Seaweed's native actions format,
Artifact alone needs exact `Admin:artifacts` for its startup CreateBucket and
bucket configuration; Lore does not. See the [scoped identity inputs](README.md#seaweedfs).
Its PostgreSQL URI uses the Service DNS with `sslmode=verify-full` and
`sslrootcert=/etc/lore/postgres-ca/postgres-ca.crt`. Create `postgres-client-ca`
ConfigMap key `postgres-ca.crt` in `veoveo-system` from only the PostgreSQL CA certificate;
the ordinary Lore Deployment mounts it read-only. Native SQLx parses these URI
options without a Lore source change.
No source grants are inferred from the storage credential or Hub administrator.

```sh
kubectl -n veoveo-system create secret tls lore-server-tls \
  --cert="$PRIVATE/lore.crt" --key="$PRIVATE/lore.key"
kubectl -n veoveo-system create secret generic lore-storage \
  --from-env-file="$PRIVATE/lore-storage.env"
```

`lore.yaml`'s image is [filled](README.md#naming-each-image-once) from the lock: the
same Lore image that Hub, Computers and factory sandboxes mount. Lore reads its
settings when it starts, so apply restarts it when `lore-settings` changes. A single
Lore process owns its native local locks; the small
PVC holds its HOME/temp/local lock paths. Repository storage stays in native
S3/PostgreSQL. A TCP readiness probe proves only a listening socket.

Lore reads Hub's OIDC discovery document at startup, so it cannot become Ready
before Hub serves its public issuer: until then it exits with `OIDC discovery
endpoint returned error` and its Deployment restarts it. So apply does not wait for
Lore in its step; it checks Lore's readiness after its last step, once Hub serves. The
ordinary Deployment restart picks Hub up, and deleting the crash-looping Pod skips
the remaining back-off (measured 2026-10-22: Ready 1 s after the Pod's deletion once
Hub served). Test real native operations and late or interrupted issuer/storage
dependencies separately. No service-order init Job.

Lore's repository listing asks Hub at Hub's `http` service route through the gateway
([design](../DESIGN.md#identity)). Render one address in `openshell.values.yaml`'s
`service.clusterIP` and in `lore.yaml`'s host alias: an unused address of the Service
CIDR for a new gateway, or the address an existing gateway Service has
(`kubectl -n openshell get service openshell -o jsonpath='{.spec.clusterIP}'`), which
Kubernetes keeps. Lore mounts the
`gateway.crt` of the `public-tunnel-ca` ConfigMap described below, so create that
ConfigMap before the `lore` step. Listing alone depends on these: Lore authorizes from
the token and serves every other request without Hub.

The existing tunnel is remotely managed: cloudflared runs with `--token-file` and
reads its routes from Cloudflare. [tunnel-routes.yaml](tunnel-routes.yaml) records
those routes, in order, as the dashboard holds them; enter them under the tunnel's
routes, rendered to the public host. The first route whose host and path match
serves a request, so `/artifacts/` comes before Hub's route for the same host.
Create the `public-tunnel` Secret with the tunnel token as its `token` key, which
`tunnel.yaml` mounts at `/etc/cloudflared-credentials`, and the `public-tunnel-ca`
ConfigMap with **public** `gateway.crt` and `storage.crt`, mounted at
`/etc/cloudflared-ca`, the files the routes' CA pools name. The gateway public CA comes from the chart's
retained native PKI output; only its public certificate is copied. `tunnel.yaml`
pins the official cloudflared `2026.10.3` multi-arch index digest; the installer's
`tunnel` step applies it. Never use `noTLSVerify`. Hub routing intentionally sets its
native exposure Host; S3 routing must **not** set `httpHostHeader`, since SigV4
binds the public Host.

### Static pages at the edge

An installation can publish static pages, such as its architecture diagram, on its public
host without Hub serving them ([design](../DESIGN.md#public-ingress)). A Cloudflare Worker
with static assets answers one path of the host at Cloudflare's edge; everything else still
goes through the tunnel. This is optional, and `veoveo-installer` does not apply it.

1. Choose a path, such as `/docs/`, that neither the tunnel's routes nor Hub serves. Hub
   serves its root page, `/.well-known/`, `/oauth/`, `/mcp/`, `/computer/`, `/apps/`,
   `/lore/`, `/factory/`, `/selection/`, `/admin/`, `/instances/`, `/livez` and `/readyz`;
   check the path against [Hub's design](https://github.com/VeoveoAI/veoveo-hub/blob/main/crates/veoveo-hub/DESIGN.md)
   when Hub changes.
2. Build the Worker. Static assets are matched by the full request path, so lay the files
   out under the chosen path, for example `docs/architecture/index.html`. Turn off the
   `workers.dev` address (`workers_dev = false`) so the pages are reachable only on the
   installation's host. A Worker that serves another repository's files, such as
   veoveo-docs, deploys from that repository.
3. Decide whether the pages are public. If not, add a self-hosted Access application for
   `{host}/{path}/*` in Cloudflare Zero Trust whose policy admits the installation's
   people, signing in with the installation's identity provider, before the route.
4. On the host's zone, add the Workers routes `{host}/{path}` and `{host}/{path}/*` for the
   Worker; the second alone does not match the path without its trailing slash.
5. Record the route and the Access application in [edge-routes.yaml](edge-routes.yaml),
   rendered to the public host.
6. Check: a page under the path asks for sign-in and then loads; `/artifacts/`, `/computer/`
   and an App's `/apps/{slug}/{page}` still reach their services.

## Workspace-local trusted service configuration

The installer's `workspaces` step creates `vv-control`, `vv-services`, `installation`
and `vv-factory`, and its `profiles` step imports the provider profiles. Native
`CreateWorkspace` persists the workspace, but does not itself instantiate the
Kubernetes namespace. Prepare the **required** provider custody using
[native control](../computer/NATIVE_CONTROL.md#trusted-preparation-and-attachment)
and the existing registration-provider instructions. The initial native credential
mint/store calls `ensure_workspace`, which creates the managed namespace. Verify
the actual resulting namespace before PVC/Job admission; do not create it yourself
or add a dummy provider merely to trigger it. With gateway ID `openshell` and
workspace `vv-control`, the native name is `openshell-openshell-vv-control`.
The namespace is OpenShell-owned; no per-workspace Helm release. These example
values select gateway ID `openshell`; it is installation data, not a fixed namespace
contract. Native namespaces follow `openshell-<gateway_id>-<workspace>`. The chart
uses explicit `gatewayConfig["openshell.drivers.kubernetes"].gateway_id` when set,
otherwise `server.sandboxJwt.gatewayId`, otherwise its fullname. Render the PVC/Job
namespaces to the actual selected ID and verify the native namespace before use.
Changing these examples does not rename or restart an existing gateway.

Hub's platform-admin service identity needs the existing six workspace/sandbox/
provider permissions plus **`config:read`** for native `GetGatewayInfo` backend
discovery. Both Computer-enabled Hub policy examples now allow that exact POST.
Factory sandboxes add `DeleteSandbox` and `DeleteProvider` under the same sandbox and
provider permissions; Hub recreates a sandbox whose policy changed instead of
updating it, so it needs no `config:write`
([NATIVE_CONTROL.md](../computer/NATIVE_CONTROL.md#exact-network-boundary-and-qualification)).
No broader native role, wildcard RPC, credential export or new token worker.

The installer's `hub-claim` step writes Hub's trusted files into the claim of
[hub-config-pvc.yaml](hub-config-pvc.yaml): the Computer and factory base policies,
named by their content, and the private `hub.json`, `hub.env` and public
`authorization-server.jwks.json` that `veoveo-installer identity hub` prepares in the
private directory. It creates the temporary `hub-config-bootstrap` Secret in that
actual namespace, runs the claim's seed Job, which copies every key of the Secret,
and deletes both once the Job succeeds. The JWKS file preserves the file-backed JWKS
path in `identity/entra.example.json`; it contains public verification keys, never
signing keys. Render the seed Job's copy-image marker with the verified immutable
Linux utility image. Hub and MCP runtime images use UID `10001`; the config
seed Job uses that UID so mode `0600` files remain readable to the component.
The Job's group `10001` does not require the image's primary GID to match: Time
and Artifact images can use GID `999`, while the measured native Hub uses GID
`10001`. Owner UID controls these private files. Factory and Computer images also
use UID/GID `10001`, matching `server.sandboxUid`/`sandboxGid`. Native workspace
seeding runs as that identity and must be able to read the image's private
`/sandbox` directories. Confirm actual identities against the selected runtime.
The Job copies only those files without output, each to a hidden temporary name in
the claim, and renames them into place once every copy succeeded. A rerun therefore
replaces the files of the existing claim, which keeps the claim and the UID OpenShell
pinned when it admitted the Hub sandbox. A changed policy is a new file, which the
control plane then names; the private files are written when the claim lacks them,
and a changed seed too, while a changed key is refused
([design](../DESIGN.md#applying-an-installation)). `hub.json` seeds only an empty
installation; a live control plane changes through Hub's control-plane route. The
PVC labels match native default resource admission for workspace `vv-control`.

`hub-driver-config.json` mounts this exact admitted claim read-only at
`/etc/veoveo/hub`; do not mount the foundation namespace's PVC. Use separate
workspace-local config claims and exact file lists for console/Artifact/Media if
needed. No config-copy controller, hostPath, protected `/run` mount, caller
Secret/ConfigMap reference or shared user workspace. Server native config files
may hold their own trusted storage secrets; user workloads receive mediated
provider references instead.

`service-storage.yaml` and `seed-service-configs.yaml` provide the same initial
native `vv-services` bootstrap for console/Artifact/Media. The installer's
`workspace-storage` step applies the claims; it runs no seed Job but Hub's, and plan
does not compare them, so the operator runs these once their temporary Secrets exist,
with `kubectl apply -f kubernetes/seed-service-configs.yaml`. Use only Artifact's
`storage.env` and Media's `provider.env` in their separate temporary Secrets;
the config Jobs run as UID `10001` with seed group `10001`, copy exact files as
mode `0600`, replace them in an existing claim as Hub's seed does, and never copy
operator directories. The component's owner UID must
match; its primary GID need not match for these owner-only files. Confirm actual
identities against the selected Artifact/Media runtime images. Their `*-driver-config.json`
inputs mount each service's own writable state and read-only configuration.
Delete completed seed Jobs and their temporary Secrets. This is trusted storage
preparation, never a Helm inventory or runtime reconciliation process.

Artifact's existing native `storage.env` separates its private backend from signed
client URLs (actual access/secret keys remain only in that private file):

```text
VEOVEO_STORAGE_ENDPOINT=https://seaweedfs-s3.veoveo-system.svc.cluster.local:9000
VEOVEO_STORAGE_SIGNING_ENDPOINT=https://veoveo.example.com
VEOVEO_STORAGE_REGION=us-east-1
VEOVEO_STORAGE_BUCKET=artifacts
```

Artifact addresses the bucket by path, so it signs
`https://veoveo.example.com/artifacts/<key>` and SigV4 binds that host and path;
the tunnel's `/artifacts/` route carries them to the private S3 unchanged. Computer
curl and Media's Artifact client send signed requests to the public host through
OpenShell's inspected `artifact_bytes` endpoint for `/artifacts/**`, which allows
only their methods and forwards Host, path, query, headers and body as signed, with
no credential binding. That host's other endpoints in the same policies are
inspected too, so a passthrough rule for it would be ambiguous. The embedding
runtime passes TLS through to the host instead (see [EMBEDDING.md](EMBEDDING.md)).
Never substitute the private Service authority into a signed URL.

### PostgreSQL client trust shared within each workspace

Create `postgres-client-ca` ConfigMap in each actual native workspace namespace
with `postgres-ca.crt` (PostgreSQL CA certificate), `storage-ca.crt` (Seaweed public CA)
and `lore-ca.crt` (the selected native Lore service public CA),
never their keys. Use the public Seaweed CA certificate from the
`seaweedfs-ca-cert` Secret's **`tls.crt`** key. That chart input key is distinct
from the copied `storage-ca.crt` filename; a Secret containing only `ca.crt` does
not satisfy the chart's native `[grpc].ca` path. Render the utility image in
`postgres-client-ca.yaml`. The installer applies its workspace-local PVCs; apply the
file by hand for its seed Jobs, which replace the CA files of an existing claim in
place, wait for completion, then delete those Jobs and temporary source ConfigMaps.
The native driver-config examples mount these approved CA-only claims read-only at
`/etc/veoveo/tls`. They contain no Hub signing/configuration secret and are reused
only inside their named workspace.

Hub's own DB URI must retain:

```text
host=veoveo-postgres-rw.veoveo-system.svc.cluster.local
sslmode=verify-full
sslrootcert=/etc/veoveo/tls/postgres-ca.crt
```

Its `--server-database-url` / `VEOVEO_SERVER_DATABASE_URL`, which Hub copies into
every registration grant, keeps the same host and `sslmode=verify-full` but has **no
`sslrootcert`**. Factory sandboxes mount no CA claim; every server instead verifies
against the PostgreSQL CA in [`platform-destination-roots-v1`](README.md#native-openshell-gateway),
which the supervisor injects as `SSL_CERT_FILE`. Core's sqlx client uses native roots
(`tls-rustls-ring-native-roots`), which read that file: an inference from source that a
factory instance's first database connection must prove.

`veoveo-installer identity hub` writes Hub's `hub.env` from `private.toml`'s
`[identity]` ([example](../installer/private.example.toml)). Set `VEOVEO_DATABASE_URL`
there with the actual owner username but **no password**; supply the matching
[no-whitespace managed-role password](README.md#postgresql-and-native-storage-identities)
separately as `VEOVEO_DATABASE_PASSWORD`, from its own file in `[identity.secrets]`.
Set `VEOVEO_SERVER_DATABASE_URL` with **neither username nor password**. Hub supplies
the narrowed application role and password through its existing registration grant
contract. Keep secrets in private configuration, not argv. Both configured URLs
must retain the Service DNS and `sslmode=verify-full`, so fixing only Hub's own URI
is insufficient. The `database` policy's `tls: skip` means OpenShell
passes PostgreSQL's native TLS through; the PostgreSQL client still verifies the
chain **and Service hostname** with `verify-full`. It does not disable TLS checks.

For Hub native workspace provisioning and Artifact, set native nonsecret
`--env SSL_CERT_DIR=/etc/veoveo/tls` (or the same literal in Hub's trusted shell-sourced env). The native gRPC and existing
AWS rustls clients load that public CA directory **alongside** the injected
`SSL_CERT_FILE` system/supervisor bundle. Keep the injected file intact. The
CA-only claim therefore supplies Seaweed trust without a derivative image or
weaker certificate validation. Prove the deployed S3 handshake/operations; the
mount/environment configuration alone is not transport acceptance.

## Hub and automatic private Computers

`hub.example.json` is the existing typed Hub input with Kubernetes gateway/Lore
addresses, versioned Computer template/policy, the private bindings of Artifact, Media,
Embedding and console, empty repository/assignment lists and the `execution` and
`factory` sections. Merged by typed keys with
[identity/entra.example.json](../identity/entra.example.json), it is a complete seed
catalog that `veoveo-hub validate` admits, with the names the
[installation design](../DESIGN.md#identity) lists. Both use one set of example
identifiers, which an installation replaces with its own: Entra tenant
`11111111-1111-4111-8111-111111111111`, the OpenShell resource application
`22222222-2222-4222-8222-222222222222` (the gateway's audience), Hub's broker
application `33333333-3333-4333-8333-333333333333` (the `entra` client) and the example
people `44444444-…` (member), `55555555-…` (administrator) and `66666666-…` (billed).
`execution.baseBranch` (`main`) is the branch whose instance serves a server a user's selection does not name. `factory` names the
same gateway as `nativeUpstreams`, the `vv-factory` workspace, the base policy
(`@claim:factory-base@`, the claim file named by its content), the
[factory template](README.md#factory-sandbox-policy-and-providers) `factory-v1` in
workspace `installation`, which sizes every factory sandbox and mounts Lore, the
loopback port, Hub's issuer, the Lore server, the two global provider profiles, the
image builder (BuildKit and the local registry) and soft caps (`instancesPerUser: 4`,
`enforce: false`: exceeding the cap warns in the instance's status). These are Hub
control-plane values: the file seeds them and the live route below changes them.
Its `oauthClients` also register `veoveo-hub-sdk-cli`, the public client whose
`login` signs a person in from a terminal: the authorization code grant with PKCE and
refresh-token rotation, no client secret, the person's `local` MCP profile and the
loopback redirect `http://127.0.0.1:3211/callback`. Hub matches a redirect URI
exactly, port included, so the CLI listens on that port; 3211 stays clear of
OpenCode's `http://127.0.0.1:3210/callback`. The client grants nothing by itself:
the person's own memberships and grants decide what the CLI may do.
The installer merges installation identity/settings/signing/services by their typed
keys; it never concatenates duplicate IDs or replaces an existing active catalog with
this bootstrap sample. `identity hub` prepares the complete private seed, and plan has
Hub validate the **actual complete document**, not a partial JSON subtree. Initial
files seed only an empty installation; the installer's `hub-control-plane` step
publishes every later change through the authenticated live
`GET`/`PUT /admin/{profile}/control-plane` path and its current revision, as the
operator signed in with `veoveo-installer login`. That route
needs an explicit rule in the complete input's `policies[].rules`, naming the route's
`{profile}` and the Entra `administrator` app role, which Hub carries in the token's
`roles` claim. The identity example's `reference-policy` holds it:

```json
{"id": "installation-administration", "effect": "allow",
 "actions": ["admin_read", "admin_write"], "profiles": ["local"],
 "roles": ["administrator"], "tenantIds": ["reference"]}
```

Making someone an administrator is assigning them that Entra app role; Hub's `admin`
installation role, with its risks, governs only server tool permissions.

There are no named environments and no enrollment step: a service that registers
serves. The installer starts Hub from the trusted config claim, then the services;
each registration routes its slug. When a new deployment of a slug registers beside an
older one, the newest registration serves and Hub logs one WARN naming the deployment
it set aside, so moving a service to a new deployment needs no gap. A redeploy that
keeps its `VEOVEO_DEPLOYMENT_ID` stays the one deployment.

The installer's `profiles` step lints [computer/providers](../computer/providers) and
imports them globally, and its `templates` step creates `computer-v1` in workspace
`installation` as `installation.toml` declares it: the lock's `computer` image, the
Computer driver configuration, whose limits of 2 CPUs and 6 GiB with zero requests size
it without reserving anything, room for n8n beside OpenCode and a build, and the environment
`SSL_CERT_DIR=/etc/ssl/certs`,
`VEOVEO_LORE_REMOTE=grpcs://lore.veoveo-system.svc.cluster.local:41337`,
`VEOVEO_CLI_HUB`, `VEOVEO_CLI_PROFILE=computer` and
`VEOVEO_CLI_BEARER_ENV=COMPUTER_HUB_REFERENCE`.

The template's driver configuration, [filled](README.md#naming-each-image-once) from
the lock, mounts the Lore and Hub SDK CLI images read-only at `/opt/veoveo/lore` and
`/opt/veoveo/hub-sdk-cli`, whose binary directories the Computer image puts on `PATH`.
`VEOVEO_CLI_HUB` is `HUB_ORIGIN`, the Hub's public origin, such as
`https://veoveo.example.com`. The three `VEOVEO_CLI_*` variables make
`veoveo tools` and `veoveo call` act as the Computer's owner with no flags,
exactly as OpenCode does: each request goes to `$HUB_ORIGIN/mcp/computer` with the
`COMPUTER_HUB_REFERENCE` placeholder, which the proxy replaces with the owner's Hub
token, and the [Computer policy](policies/computer-v1.yaml)'s `hub` rule admits that
endpoint for the CLI's mounted binary. `veoveo lore repositories` uses the same
MCP profile. Native Lore requests from `veoveo lore clone`, `sync` and `push` use
the `vv-lore` provider, which admits that exact binary path and substitutes the
owner's repository-scoped token. Hub's `computers.apps` names `n8n` on port 5680:
the Computer's fixed command starts `veoveo-n8n-computer` there in the background and
OpenCode in the foreground, and the `hub` and `model` rules admit
`/usr/local/bin/veoveo-n8n-computer`, the one program that calls the Hub and the model
for n8n. n8n's Assistant reaches the model through it, and its sandbox commands run as
the person under `$HOME/n8n/.sandboxes`, where npm installs packages through
the `npm_registry` rule, which admits Node.js to `registry.npmjs.org`. The CLI's `login` verifies the existing Hub session. Its `logout` and `ask` require
a standalone CLI session. Native Lore device sign-in can use the exact public issuer
paths in the Computer policy without either managed credential. The approval URL is
opened in the person's browser.
The profiles and the template may come before or after Hub starts: Hub reads the
template when a Computer is entered, and until it and the profiles exist, `/computer`
says that Computers are unavailable and why. The template, the
[policy](policies/computer-v1.yaml) and Hub's `computers` settings make the Computer
version, a twelve-digit digest that `/computer/status`, the console's `computer` tool
and each sandbox's `COMPUTER_VERSION` name. `GET /computer/status`, `POST
/computer/restart`, `POST /computer/previous`, `POST /computer/keep-on` and `POST
/computer/stop` serve the owner's browser session and a bearer of Hub's Computers
profile: the [Computer policy](policies/computer-v1.yaml) lets any program in a
Computer call them with the owner's Hub token, so its own programs and the Hub CLI keep
it on while the owner is away or stop it, and
[console's policy](policies/console.yaml) lets console call status and restart for its
caller and read the public `GET /computer/version`. The template's `release_note` in
`installation.toml`, its `veoveo.ai/release-note` annotation, is the version's release
note; its first line is the summary agents tell the person. To publish a new version,
change the template's image, environment or mounts in this repository with a new
`release_note` and apply, which deletes the template and creates it again under the same
name (OpenShell has no template update), or publish a new policy file or template name
through the live control plane. Running
Computers keep their version until their owners restart them; a new sandbox, such as
the first one, starts at the current version.

`computers.collectAfterSeconds` (the example: 7200, two hours) collects idle
Computers: Hub deletes the sandbox of a Computer with no browser request through Hub
and no network traffic from its sandbox for that long, keeping `~`, and the next entry
creates it at the current version, telling of the update when the version changed.
Collection uses the `GetSandbox` and `DeleteSandbox` rights a restart already needs,
and OpenShell's recorded `last_activity_time`, so the gateway must run a release that
records it. A job that makes no network traffic for that long is collected; omit the
setting to never collect. Hub counts both from its own start, so restarting Hub delays
collection by up to that long.

Each Computer's `computer-lore` provider uses the global `vv-lore` profile that
`computers.loreProvider` names, imported with the
[factory profiles](README.md#factory-sandbox-policy-and-providers). Hub sets
`LORE_IDENTITY` in each owner's template clone; the template sets no Lore variable.

**No Docker `persistent_workspace` flag or explicit `/sandbox` volume is passed.**
The selected Kubernetes driver creates and seeds the private workspace PVC for
each clone with native ownership. Hub checks the actual selected driver through
`GetGatewayInfo`; it rejects reusable static mounts at/below `/sandbox`. Versioned
read-only config claims outside `/sandbox` remain supported.

The installer's `hub` step starts Hub with the reviewed Hub image, policy and provider
`vv-hub-native-control` and the [filled](README.md#naming-each-image-once)
`hub-driver-config.json`, which also mounts the Lore image Hub reads pushed revisions
with, retaining the existing trusted native command that loads
`/etc/veoveo/hub/hub.env` and execs the Hub binary. Long-running Hub/MCP sandboxes
explicitly select restart policy `always`; native default `Never` is unsuitable. It
exposes Hub's `http` service on `8080` with native `bearer_passthrough` and waits
until Hub serves its issuer and the Computer version. No Helm inventory owns it. Once
Hub serves at its public issuer, Lore becomes Ready, which apply checks after its last
step. Console/Artifact/Media retain their actual native commands/configs, using
their own trusted claims, Kubernetes policies and distinct native registration
providers; do not share Hub's control identity. Time and every other server built
from a pushed Lore branch run as factory sandboxes that Hub creates; the
installation has no Time sandbox.

Console, the Hub MCP server, is a platform sandbox in `vv-services` on this
namespace registration path, not a factory instance: it reads instance output from
the log store, which the factory base policy withholds from branches. Its inputs are
[its policy](policies/console.yaml), the
[registration profile](../openshell/providers/console-registration.yaml), the
`console-state-v1` claim in `service-storage.yaml` for its saved registration key
and the [driver config](console-driver-config.json). It needs no CA claim: its
database grant verifies against the platform roots like every server's. Choose a
UUIDv7 deployment ID for console, as for each registering server, and keep it in
`private.toml` (`[sandbox."vv-services/console".environment] VEOVEO_DEPLOYMENT_ID`).

An installation administrator with `console.logs.read` can open
`/apps/console/logs` on the Hub. Its registered app origin serves VictoriaLogs' UI
and read-only APIs through Console. The same policy still allows the Factory
App's repository-scoped log query. The log store stays private and the existing
Apps wildcard handles the UI's browser traffic.

Overview, Actors, Tasks and Usage open from Home or at
`/apps/console/overview`, `/apps/console/actors`, `/apps/console/tasks`
and `/apps/console/usage`. The [installation design](../DESIGN.md)
lists the four App settings and permissions. Use the matching Console
policy when updating the Hub environment and Console image. A browser
reader can follow links between Apps they are permitted to open. Verify
individual and tenant scope separately. Keep current assignments intact
when applying the service changes.

For a role limited to these four Apps, specify the individual permissions
in the trusted catalog. This example grants the personal views. For a
tenant view the reader also needs the identity provider's `administrator`
role. One installation role must cover the same permission with both the
Sensitive and Administer risks and all overrides. Keep the general
`admin_read` and `admin_write` rules on the administration profile.

```json
{"name":"console-reader","access":["read"],"risks":["sensitive"],"permissions":["console.overview.read","console.actors.read","console.tasks.read","console.usage.read"]}
```

The Audit App at `/apps/console/audit` reads the Hub's audit ledger. The Hub
binds it to the browser through `VEOVEO_AUDIT_VIEWER_APP`. The Console policy
permits partition discovery, opening a view and paging records on the
Computer profile. Admission requires the Hub permission `console.audit.read`
and the identity provider's `administrator` or `auditor` app role. To give a person
only Audit access, define an installation role with Read access, the Sensitive
and Administer risks, and the exact permitted name:

```json
{"name":"audit-reader","access":["read"],"risks":["sensitive","administer"],"permissions":["console.audit.read"]}
```

Assign this role explicitly to the intended principals or their group in the
trusted catalog, and assign the corresponding identity provider's app role.
That permission list grants Audit alone. Grant `console.logs.read` separately
when installation-wide operational logs are needed. Keep broader `admin` and
tenant-wide grants for their own intended roles.


The installer imports console's registration profile in `vv-services` and creates
its sandbox from `installation.toml`, but a provider holds a credential, so the
operator creates each provider a platform sandbox attaches, after the `profiles` step
and before that sandbox's step (Hub's in
[native control](../computer/NATIVE_CONTROL.md#trusted-preparation-and-attachment));
for console:

```sh
openshell provider create --workspace vv-services --name vv-console-registration \
  --type vv-console-registration --credential VEOVEO_REGISTRATION_SECRET
```

`provider create --credential VEOVEO_REGISTRATION_SECRET` reads the namespace
registration secret from the operator's environment, never from argv. Console serves
once it registers, like the other services, which apply checks in Hub's server health.

`HUB_ORIGIN` is the Hub's actual public origin, such as
`https://veoveo.example.com`. Console, Artifact and Media use that origin for
`VEOVEO_HUB_ISSUER` in `installation.toml`: the native registered-server/forwarded-token issuer publishes
`/.well-known/oauth-authorization-server`, `/jwks.json` and `/oauth/register`.
The SDK verifies that discovery returns the same issuer before registration.
The Kubernetes policies admit those exact public-origin routes.

Do not append `/oauth` to this service setting. The separate browser/native Lore
authorization-server issuer is `https://veoveo.example.com/oauth`; its metadata
at `/.well-known/oauth-authorization-server/oauth` does not advertise server
registration. Preserve that issuer for human/Lore clients. Do not replace either
issuer with a native exposure alias. Artifact/Media use their corresponding
policies/driver-config files and existing native trusted shell commands loading
only their own config file. Verify discovery, registration and JWKS before
claiming MCP readiness.

Computer creation remains browser admission → native per-owner clone/providers →
ForwardTcp. Hub injects `COMPUTER_HUB_URL` from the selected profile's protected
resource; the image does not hardcode an installation origin. Native provider
custody supplies the user's Hub refresh grant and the approved model credential.
Explicit native Lore login remains user-owned. After native `repository create`
emits a canonical ID, publish that ID and only the acting principal's intended
assignment through Hub's existing typed live control plane; no automatic grants.
A factory sandbox reads its repository as the branch's latest pusher through its own
per-instance Lore provider.

Change templates/defaults in this repository, which apply makes by native template
replacement and live Hub publication, or by versioned references. Existing
Computers keep their recorded version until their owner restarts them;
adding/removing/registering services or changing grants does not restart Hub or
unrelated workloads. Drain/reconnect active operations explicitly. Never replay a
non-idempotent mutation automatically or promise zero downtime.

### Replacing one service image

The current native API has no in-place sandbox image update. Stop/Start reuses
the admitted image. To replace Media's image, first drain or explicitly qualify
its active Tasks, then put the replacement digest in the lock. `plan` shows the
`media` sandbox differing, and `apply` stops and deletes it and creates it again from
`installation.toml`, with the same workspace, logical name, provider attachments,
environment, command, resources, restart policy, network policy and supplied PVC
configuration, then exposes its services again if it has any and waits until Hub
reports it healthy. Keep `media-state-v1`, `media-config-v1` and `postgres-client-ca-v1`; do
not reseed or delete these claims, their providers or the workspace. The supplied
state claim retains Media's registration key; this is not a promise that Delete
preserves the automatically owned `/sandbox` PVC. Gate requests on fresh Hub
registration and application listener/readiness, not merely native phase Ready. The
same logical destination and registration key do not require a Hub or unrelated
workload restart. Never automatically replay a non-idempotent request across
replacement.

## Isolated synthetic Media provider

The existing testing-only fixture image needs `MEDIA_PROVIDER_WEBHOOK_SECRET`
even for status-check operation. Its native CLI accepts an environment value,
not a config-file flag. Do not put that secret in native `--env` arguments or
mount Media's service configuration into the fixture. Prepare a separate private
shell env file `$PRIVATE/media-provider.env` containing only the fake webhook
HMAC value agreed with the synthetic Media service. Never copy real provider
credentials or real webhook keys into this fixture.

The fixture's separate claim and seed Job are in `media-provider-config-pvc.yaml`; the
installer applies the claim. Create `media-provider-config-bootstrap` from that exact
file in the actual `vv-services` namespace, then run the seed Job by hand, before
the `platform-servers` step starts the fixture. The Job runs as UID 10001 and copies
only `provider.env` as mode 0600, replacing an existing one in place. Replace only
its copy-image marker with the reviewed utility digest. Remove the completed Job and
bootstrap Secret after seeding. `media-provider-driver-config.json` mounts only that
claim, read-only at `/etc/veoveo/media`; no service state, database/storage
credentials, or service configuration are shared.

```sh
kubectl -n openshell-openshell-vv-services create secret generic media-provider-config-bootstrap \
  --from-file=provider.env="$PRIVATE/media-provider.env"
kubectl apply -f kubernetes/media-provider-config-pvc.yaml
kubectl -n openshell-openshell-vv-services wait job/seed-media-provider-config-v1 \
  --for=condition=Complete --timeout=120s
kubectl -n openshell-openshell-vv-services delete job seed-media-provider-config-v1
kubectl -n openshell-openshell-vv-services delete secret media-provider-config-bootstrap
```

The installer's `platform-servers` step creates the `media-provider` sandbox from
`installation.toml`, with no provider, its policy and driver configuration, the
`MEDIA_FAKE_PROVIDER_*` environment and the command that loads
`/etc/veoveo/media/provider.env`, and exposes its `http` service on `8803` with
native `bearer_passthrough`.

Use the native workload alias with the configured gateway Service port (`8080`
in this example) for both the fixture's advertised HTTPS origin and Media's
`MEDIA_PROVIDER_URL`. The CLI formats exposure URLs using its operator gateway
connection port: an operator port-forward at `https://localhost:18443` therefore
prints `:18443`. That operator-local display port is not the in-sandbox origin;
keep the workload alias and exact policy port aligned with the gateway Service. The fixture's workload policy grants no outgoing
callbacks. Use `MEDIA_COMPLETION=status-checks` for the fixture.
This fixture produces synthetic data, not model inference or valid media proof.
Its native process readiness does not prove Media registration or a Task result.
No fixture image rebuild is required for these configuration inputs.

Media with a real provider may complete its runs by signed webhooks. Set
`MEDIA_COMPLETION=webhook` and configure the provider's webhook secret in trusted
configuration. Media uses its HTTPS public base from Hub registration. Each callback
goes through the existing Hub ingress under
`/instances/{deployment}/media/operations/{operation_id}/{token}`. The installation
needs no additional public route or Media service exposure.

With an existing native Hub bearer/reference, verify registration and actual MCP
routing without invoking a model:

```sh
veoveo --hub "$HUB_ORIGIN" --profile local \
  --bearer-env HUB_MEMBER_REFERENCE --json tools
veoveo --hub "$HUB_ORIGIN" --profile local \
  --bearer-env HUB_MEMBER_REFERENCE --json resources
```

The CLI owns discovery and MCP requests; keep its credential in the named env or
native provider, never an argv token. Inspect both items and reported per-server
degradation: an empty/partial listing is not all-server readiness. For registration
health, the existing authenticated `GET /admin/local/server-health` reports the
registered slug and live kernel-instance state. It requires the existing Hub
`admin_read` policy; the non-MCP fixture does not register as an MCP server.
