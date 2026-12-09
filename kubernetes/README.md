# Linux Kubernetes foundation

These are foundation inputs, not an inventory of application sandboxes. The
Linux-only target uses K3s `v1.36.5+k3s1`, Helm `v3.22.1`, Cilium `1.20.3`,
Agent Sandbox `v1.0.6`, PostgreSQL as a plain StatefulSet and the official
SeaweedFS chart `4.48.0` (server `4.48`). K3s runs on the operator's Linux host or a
cloud instance, such as AWS EC2; a managed Kubernetes service such as EKS is not the
reference, since the foundation's K3s pieces (its registry entry, local-path storage,
Cilium as installed here) would need that service's counterparts. Mac remains native development and
component/integration testing; do not create a Mac cluster. Single-node PVCs
provide restart persistence, not multi-host HA or a backup. Development data may be
reset and reseeded.

[veoveo-installer](../installer/README.md) applies these inputs: the steps of
[installation.toml](../installation.toml), from the namespaces to Hub's control plane,
change only through its `plan`, which shows what differs, and `apply`, which changes
exactly that. This guide keeps the reference behind each step and, as manual steps,
only what the installer does not do: K3s and the node's registry entry, image builds,
the Secrets and ConfigMaps of private material, the storage bootstrap, the providers'
credentials and the seed Jobs of the workspace claims other than Hub's. `apply` stops
at the first step whose manual input is still missing, with its evidence; run it again
once that input exists.

The operator's private directory, mode `0700` (`umask 077`), holds `private.toml`
([example](../installer/private.example.toml)), the private Helm values and the private
files the manual steps create Secrets from; plan and apply only read it. Never print
resolved Helm values, connection URIs, Secret data or container environments. Render
the committed `REPLACE_WITH_` markers in the installation's own copy of each file;
they are deliberately not runnable image tags or credentials, and plan does not
compare a file while it holds one. Linux builds every Veoveo image from source and
publishes it to the installation's own [local registry](#logs-image-builder-and-registry);
workloads select immutable `repository@sha256:...` references there. The cluster
pulls from no other private registry and holds no image-pull Secret. Third-party
images stay pinned by digest at their upstream registries.

## Cluster and controllers

Verify the official release artifacts against the recorded upstream checksums.
The reference verified K3s Linux amd64 binary SHA-256 is
`d73847bcd3c5fccef0115b372e2f9a91f3032dc84bbf71518a4617565294d313`;
its [pinned official installer](https://raw.githubusercontent.com/k3s-io/k3s/v1.36.5+k3s1/install.sh)
has SHA-256 `46177d4c99440b4c0311b67233823a8e8a2fc09693f6c89af1a7161e152fbfad`.
Install the verified binary at `/usr/local/bin/k3s`, then install the configuration
before executing that installer with `INSTALL_K3S_SKIP_DOWNLOAD=true` and
`INSTALL_K3S_VERSION=v1.36.5+k3s1`. Confirm the CIDRs do not overlap host routes.
Keep kube-proxy; the configuration disables Flannel, bundled network policy,
Traefik and ServiceLB. Cilium owns policy enforcement.

```sh
sudo install -d -m 0755 /etc/rancher/k3s
sudo install -m 0600 kubernetes/k3s.yaml /etc/rancher/k3s/config.yaml
```

Before K3s's first start, also create its certificate authorities, so that none is on
P-256 ([custom CA certificates](https://docs.k3s.io/cli/certificate)). Use K3s's own
script from the pinned release (SHA-256
`0dcbcb95891ee05fdbd81dc3487753bbcf7f3cd290a01667185a809994954887`), with its leaf
authorities moved to P-384, its signatures to SHA-384 and its service-account key to
RSA-3072. The root and intermediate stay RSA-4096. Keep `root-ca.key` and
`intermediate-ca.key` offline once the files are in place:

```sh
curl -fsSLo generate-custom-ca-certs.sh \
  'https://raw.githubusercontent.com/k3s-io/k3s/v1.36.5%2Bk3s1/contrib/util/generate-custom-ca-certs.sh'
echo '0dcbcb95891ee05fdbd81dc3487753bbcf7f3cd290a01667185a809994954887  generate-custom-ca-certs.sh' | sha256sum -c
sed -i -e 's/prime256v1/secp384r1/g' -e 's/sha256/sha384/g' \
  -e 's/service.key 2048/service.key 3072/' generate-custom-ca-certs.sh
! grep -E 'prime256v1|sha256|service.key 2048' generate-custom-ca-certs.sh
sudo bash generate-custom-ca-certs.sh
```

K3s still generates its own leaf keys on P-256 under those authorities; the platform
records this as an exception until K3s can be told otherwise.

The installer's first steps apply [namespaces.yaml](namespaces.yaml); Cilium `1.20.3`
from its chart, with [cilium.values.yaml](cilium.values.yaml) and the private node
override (`[helm.cilium]` in `private.toml`), which supplies `k8sServiceHost`, the
actual node API address; and the official Agent Sandbox controller and CRDs from
[agent-sandbox](agent-sandbox), whose readiness it waits for. Once Cilium runs, prove
real ingress and egress deny/allow behavior with disposable Pods. The kustomization
selects the reviewed `v1.0.6` core `sandbox.yaml` release manifest
(SHA-256 `b995db5839f2bdca3a24b8bbefdec405df662d6dd223eec8f5dc74098c974231`),
not the separate extensions release. The Linux amd64 controller digest is
`sha256:876f9621e0f0e168bcff13aa377880b75fd37e1c8712f2f249e8878c22d06ffd`;
do not substitute the ARM64 manifest.

## PostgreSQL and native storage identities

PostgreSQL runs as a plain StatefulSet ([postgres.yaml](postgres.yaml)): one
instance, one volume, the `veoveo-postgres-rw` Service every client already names,
and TLS from the installation's own PostgreSQL CA. No operator. Build
[postgres/Dockerfile](../postgres/Dockerfile), publish it to the
[local registry](#logs-image-builder-and-registry) (the installer applies that registry
in an earlier step; the node's entry comes first), and put its digest in the lock as
`postgres`, from which the installer fills `postgres.yaml`'s image. Verify the image's
postgres UID/GID; the sample uses Debian's `999:999`. This image supplies PostgreSQL
`18.6`, vector `0.8.7` and PostGIS `3.6.4`. Do not replace it with a plain image
that omits the application extensions.

The installer's `postgres` step applies `postgres.yaml` with the
`veoveo-postgres-initdb` ConfigMap, which it builds from the three scripts below, and
waits for the StatefulSet's rollout. PostgreSQL reads `pg_hba.conf`, the
`veoveo-postgres-hba` ConfigMap, when it starts, so apply restarts it when that
ConfigMap changes. Its first start runs those scripts:
[owner.sql](../postgres/initdb/owner.sql) creates `veoveo_owner`
(`LOGIN CREATEROLE CREATEDB`, a member of `pg_signal_backend`) and `veoveo`;
[postgres-platform.sql](postgres-platform.sql) creates the gateway's and Lore's
logins, the `openshell_gateway` database, the `lore` schema and
`max_connections = 512`; [zz-extensions.sql](../postgres/initdb/zz-extensions.sql)
enables the extensions. Everything after that is plain SQL: Hub creates server
roles and data-environment databases, and settings change with `ALTER SYSTEM` and a
reload, or a restart for the few settings that need one, such as `max_connections`.
`pg_hba.conf` admits TLS with a password to every database, so databases created at
runtime are reachable, and the `postgres` superuser only from inside the pod.

Budget connections for each Core-backed process (a pool of up to 10 plus its
dedicated instance connection, listeners and singletons), the OpenShell gateway (a
10-connection data pool plus a 4-connection mutation-lock pool per replica), Lore,
rollouts, operators and headroom.

Before the `postgres` step, create `kubernetes.io/basic-auth` Secrets in
`veoveo-system`, each with native `username` and `password` keys, from private files:

| Secret | Username | Responsibility |
| --- | --- | --- |
| `veoveo-owner-db` | `veoveo_owner` | Server roles and data-environment databases |
| `openshell-gateway-role` | `openshell_gateway` | Gateway database only |
| `lore-db` | `server_lore` | Lore schema only |

Generate the password files without leading/trailing whitespace or a terminal
newline, and use the same credential in the Secret and in application input.
URI-encode it when building a database URL:

```sh
(umask 077; openssl rand -base64 48 | tr '+/' '-_' | tr -d '=\n' \
  > "$PRIVATE/lore-db.password")
```

Check each file before creating its Secret: `tail -c1 "$PRIVATE/lore-db.password" | od -An -c`
must not print `\n`. The first start and the Secret both use the file's bytes, so a
trailing newline becomes part of the password and every URI built without it fails
to authenticate. Regenerate such a file rather than editing around it.

Create the installation's PostgreSQL CA and the server certificate for the Service
name, and from them the server's TLS Secret and the CA's ConfigMap, before that step
too. The CA key stays private; only its certificate is a trust input. Every CA and
certificate the installation issues uses P-384 with an expiry, as the platform's
[cryptography profile](https://github.com/VeoveoAI/veoveo-docs/blob/main/ARCHITECTURE.md#cryptography)
requires; reissue a leaf before it expires and the CA before its leaves outlive it:

```sh
host=veoveo-postgres-rw.veoveo-system.svc.cluster.local
openssl req -x509 -new -nodes -newkey ec -pkeyopt ec_paramgen_curve:P-384 -days 3650 -sha384 \
  -subj /CN=veoveo-postgres-ca -keyout "$PRIVATE/postgres-ca.key" -out "$PRIVATE/postgres-ca.crt"
openssl req -new -nodes -newkey ec -pkeyopt ec_paramgen_curve:P-384 -subj "/CN=$host" \
  -keyout "$PRIVATE/postgres-server.key" -out "$PRIVATE/postgres-server.csr"
printf 'subjectAltName=DNS:%s\nextendedKeyUsage=serverAuth\n' "$host" > "$PRIVATE/postgres-server.ext"
openssl x509 -req -in "$PRIVATE/postgres-server.csr" -CA "$PRIVATE/postgres-ca.crt" \
  -CAkey "$PRIVATE/postgres-ca.key" -CAcreateserial -days 825 -sha384 \
  -extfile "$PRIVATE/postgres-server.ext" -out "$PRIVATE/postgres-server.crt"
kubectl -n veoveo-system create secret tls veoveo-postgres-tls \
  --cert "$PRIVATE/postgres-server.crt" --key "$PRIVATE/postgres-server.key"
kubectl -n veoveo-system create configmap postgres-client-ca \
  --from-file=postgres-ca.crt="$PRIVATE/postgres-ca.crt"
```

Use `veoveo-postgres-rw.veoveo-system.svc.cluster.local:5432` with
`sslmode=verify-full`. The gateway, Lore and Hub's own connection name
`postgres-ca.crt` as the root through `sslrootcert`. Servers in sandboxes, factory
instances included, verify against the platform roots instead: the PostgreSQL CA
certificate is part of
[`platform-destination-roots-v1`](#native-openshell-gateway), and the server
database URL Hub hands out has no `sslrootcert`
([WORKLOADS.md](WORKLOADS.md#postgresql-client-trust-shared-within-each-workspace)).
No passwords appear in manifests or argv. Application migrations remain
component-owned; no application shares the gateway role.

## Logs, image builder and registry

Factory sandboxes need three installation services. [logs.yaml](logs.yaml) runs
Vector on every node and single-node VictoriaLogs, so every container's output
outlives its pod for 7 days. [builder.yaml](builder.yaml) runs BuildKit's
user-namespace variant, which Hub reaches at
`tcp://buildkitd.veoveo-system.svc.cluster.local:1234`, and a plain Distribution
registry at `registry.veoveo-system.svc.cluster.local:5000` with the fixed ClusterIP
`10.43.200.10`. The installer's `registry-builder-logs` step applies both, before any
step that runs a Veoveo image.

Build steps run in BuildKit's network, so both files carry network policies, which
Cilium enforces: BuildKit answers only Hub's supervisor and reaches only cluster DNS,
the registry and public addresses, and VictoriaLogs answers only Vector and the
supervisors of `vv-services`, where console reads it. Both name their workspace
namespaces for the gateway ID `openshell`; render them as `openshell-<gateway>-<workspace>`
for another ID. BuildKit's configuration admits only Docker's Dockerfile frontend for a
`# syntax=` line, and Hub keeps each branch's cache mounts apart and prunes them around
every build. BuildKit and Vector read their configuration when they start, so apply
restarts each when its ConfigMap changes. The registry has no
authentication yet: a build step can push to it, which redirects no workload, since
every workload names its image by digest.

Point the node's container runtime at the registry once, by hand, as K3s's own
configuration, then restart K3s. The restart takes the API away for a few seconds and
restarts no container:

```sh
sudo tee /etc/rancher/k3s/registries.yaml >/dev/null <<'YAML'
mirrors:
  "registry.veoveo-system.svc.cluster.local:5000":
    endpoint:
      - "http://10.43.200.10:5000"
YAML
sudo systemctl restart k3s
```

Our own (Veoveo-built) images come only from this registry; public third-party
images stay at their upstream registries, pinned by digest. Every Veoveo image is
rebuilt from source and published under `veoveo/`: the OpenShell gateway, supervisor
and sandbox runtime (`veoveo/openshell/{gateway,supervisor,sandbox}`, all from one
OpenShell revision), Hub, Lore, the Hub SDK CLI (`veoveo/hub-sdk-cli`, the SDK
Dockerfile's `cli` target), `veoveo/file-viewer`, the PostgreSQL extension image, the factory base,
n8n for Computers (`veoveo/n8n-computer`, veoveo-mcp-n8n's Dockerfile's `computer`
target, which the Computer image copies from), Computer, Artifact, Media, the Media
fixture provider, Embedding and its runtime.
Hub pushes environment images under `factory/`; registry cleanup touches only those.
The installer builds no image: build each by hand and push it from the build host
through a port-forward, then put its digest in the lock. The `localhost:5000` push is
the same content-addressed object that workloads and BuildKit name by the Service:

```sh
kubectl -n veoveo-system port-forward svc/registry 5000:5000 &
docker tag "$IMAGE" "localhost:5000/veoveo/$NAME:$REVISION"
docker push "localhost:5000/veoveo/$NAME:$REVISION"   # prints the digest
# workloads use registry.veoveo-system.svc.cluster.local:5000/veoveo/$NAME@sha256:<digest>
```

Local-registry pulls need no credentials, so no image-pull Secret exists in any
namespace. The node entry and the images come before any step that runs a Veoveo
workload, PostgreSQL included: on a first installation, apply the steps up to
`registry-builder-logs`, each named with `--step`, publish the images, then apply
the rest. Hub's
own policy admits BuildKit for `/usr/local/bin/buildctl`,
which builds each branch's environment image from its `openshell/image/` alone, and
Docker Hub's token service (`GET https://auth.docker.io/token`), from which `buildctl`
fetches the pull token BuildKit asks for when it pulls a Docker Hub base it does not
hold. A base from any other registry than Docker Hub or this registry fails the build.

### Naming each image once

Lore's command line and the Hub SDK CLI reach the workloads that use them only from
their own images, mounted read-only as Kubernetes image volumes: the Lore image
(`veoveo/lore`, [Lore.Dockerfile](../factory/Lore.Dockerfile)'s `runtime` target,
which the Lore server also runs) at `/opt/veoveo/lore` in Hub, every Computer and every
factory sandbox, and the SDK CLI image at `/opt/veoveo/hub-sdk-cli` in Computers. Their
binaries are `/opt/veoveo/lore/usr/local/bin/lore` and
`/opt/veoveo/hub-sdk-cli/usr/local/bin/veoveo-hub-sdk-cli`, the paths the policies and
the `vv-lore` and `vv-factory-lore` profiles name.

Hub also mounts the `file-viewer` image ([FileViewer.Dockerfile](../factory/FileViewer.Dockerfile),
target `runtime`, build context [factory/file-viewer](../factory/file-viewer)) at
`/opt/veoveo/file-viewer`, whose files it serves on the content domain. It holds files only
and nothing runs from it, so no other workload mounts it and its name in the lock changes only
Hub's sandbox.

[component-lock.json](../component-lock.json) names each of these images once, by digest
in the local registry, in its `images` member, which the
[component lock format](https://github.com/VeoveoAI/veoveo-core/blob/main/platform/installation/contract/DESIGN.md)
defines: a map from the image's name to `<repository>@sha256:<digest>`, with no tag. The
template has built no image, so its lock names none; once an installation publishes
both images, its lock holds:

```json
"images": {
  "hub-sdk-cli": "registry.veoveo-system.svc.cluster.local:5000/veoveo/hub-sdk-cli@sha256:<digest>",
  "lore": "registry.veoveo-system.svc.cluster.local:5000/veoveo/lore@sha256:<digest>"
}
```

The files that use an image carry its placeholder, `@image:lore@` or
`@image:hub-sdk-cli@`: [lore.yaml](lore.yaml) and the [Hub](hub-driver-config.json),
[Computer](computer-driver-config.json) and [factory](factory-driver-config.json) driver
configurations. The installer fills each placeholder from the lock whenever it reads
the file, and that is the only way a digest enters it. The lock admits only images
pinned by digest, and a placeholder it does not name leaves the file unusable, which
fails plan.

OpenShell's resource admission stays on. It admits an image volume only when its
reference is pinned by digest and its repository is listed, which
[openshell.values.yaml](openshell.values.yaml) does for exactly these three repositories
(`server.drivers.kubernetes.resourceAdmission.imageRepositories`); the gateway also
runs with `allow_driver_config`. Upgrading Lore builds and publishes one image and puts
its digest in the lock; the repository list does not change. `plan` then shows Lore's
Deployment, Hub's sandbox and the Computer and factory templates differing, and `apply`
changes them: Hub uses the new Lore when it restarts, each Computer as a new Computer
version when its owner restarts it, and each factory instance when its next push
recreates its sandbox.

## Factory sandbox policy and providers

Every factory sandbox gets [factory-base.yaml](policies/factory-base.yaml): its
checkout in `/sandbox/src`, Hub's metadata and token endpoints, Hub's route to a repository's
files, the upload URLs Artifact signs and PostgreSQL for the server it builds there, and open
internet access stated as one explicit rule. Each
instance also gets two providers whose profiles carry their own endpoints:
[factory-registration](../openshell/providers/factory-registration.yaml), the
instance's registration token for Hub, and
[factory-lore](../openshell/providers/factory-lore.yaml), Lore read access as the
branch's latest pusher, refreshed by the gateway with the instance's Hub client. Its
endpoint admits only the read methods of `lore clone` and `lore sync --reset`, so the
branch's code cannot write to Lore with its pusher's rights. A runner, the instance that
serves one top-level link of a linked branch, also reads its linked repository into
`/sandbox/link` through the same provider, whose token for that repository Hub issues
as the tracked branch's latest pusher; the parent's program under `/sandbox/src` is
still the only one that reaches Hub's endpoints and PostgreSQL, and Hub refuses a linked
repository's rule that names a program under `/sandbox/link`. Each Computer's Lore
provider uses [lore](../openshell/providers/lore.yaml) instead, with every method, as
the Computer's owner. Replace `veoveo.example.com` with Hub's host in all four. Hub creates each
instance's providers with no profile workspace, which OpenShell resolves only
against global profiles, so the installer's `profiles` step lints all three and
imports them globally; its `workspaces` step creates `vv-factory`.

Hub creates each instance's providers and sandbox from these. Its configuration
names them in the `factory` section (`registrationProfile`, `loreProfile`,
`workspace`); the installer's `hub-claim` step writes the rendered base policy into
Hub's configuration claim ([hub-config-pvc.yaml](hub-config-pvc.yaml)) named by its
content, as `factory-base-<digest>.yaml`, which `factory.policyFile` names (the seed's
`@claim:factory-base@`; see the [design](../DESIGN.md#applying-an-installation)). Hub
reads it at startup and exits if it is invalid.

Every factory sandbox's size and mounts come from the factory template, `factory-v1`
in workspace `installation`, which `factory.template` names. The installer's
`templates` step creates it as it does the Computer template, with the
[filled](#naming-each-image-once) factory driver configuration and no image. That
configuration sizes each instance at 4 CPUs and 8 GiB, as limits with zero requests, so
an instance reserves nothing ([design](../DESIGN.md#configuration-ownership)). It names the
`nvidia` runtime class, which exposes no device by itself: a repository that wants the GPU
asks in its own `openshell/image/Dockerfile`, with `ENV NVIDIA_VISIBLE_DEVICES=all` and
`ENV NVIDIA_DRIVER_CAPABILITIES=all` and the driver's libraries. The base policy admits the device
nodes, which exist only then.

Hub reads it on every push and creates each instance inline with the branch's own
image and the template's driver configuration; a
template that names an image, environment or a GPU is refused. OpenShell has no
template update, so apply deletes a changed template and creates it again under the
same name, and each instance takes it at its next push, which recreates its sandbox.
The template may come before or after Hub starts; until it exists, every push fails
at `create` and names it. The soft caps and base branch are Hub control-plane values
(`factory.caps`, `execution.baseBranch`), seeded from [hub.example.json](hub.example.json)
and changed live through Hub's control-plane route. So are the installation's providers
an instance may request, each with the repositories granted it (`factory.providers`):
Hub reads them at each push, so publishing a grant or withdrawing one restarts nothing
and an instance takes the change at its next push, while apply restarts Hub when any
other member of `factory` changes. No installation-wide factory
client or secret exists: each instance's Lore access comes from its own Hub client.

## SeaweedFS

The installer's `seaweedfs` step installs the official chart `4.48.0` with
[seaweedfs.values.yaml](seaweedfs.values.yaml). Before that step provide the chart's
native external certificate Secrets in
`veoveo-system`: `seaweedfs-ca-cert`, `seaweedfs-master-cert`,
`seaweedfs-volume-cert`, `seaweedfs-filer-cert`, `seaweedfs-client-cert`, and
`seaweedfs-s3-cert`. The CA Secret **must contain the public certificate under
`tls.crt`, not `ca.crt`**: the chart's `[grpc].ca` is
`/usr/local/share/ca-certificates/ca/tls.crt`. Do not include the CA private key.
The leaf Secrets contain `tls.crt` and `tls.key`. For example:

```sh
kubectl -n veoveo-system create secret generic seaweedfs-ca-cert \
  --from-file=tls.crt="$PRIVATE/storage-ca.crt"
```

Issue the component/service SANs required by the selected chart from the
trusted installation CA using the existing TLS recipe; inspect the rendered
commands/volumes before selection. The S3 leaf additionally covers its private
Service DNS name, the origin server name the tunnel's S3 route verifies. No cert-manager is
required; private signing keys remain trusted operator inputs.

`seaweedfs-s3-identities` has the native key `seaweedfs_s3_config` containing
reviewed native identity JSON. Bootstrap with the existing native Seaweed IAM
administration, create the `artifacts` and `lore` buckets, and retain separate
Artifact/Lore identities and their existing
[Artifact](../openshell/artifact-storage-policy.json) and
[Lore](../openshell/lore-storage-policy.json) policies. Do not use a shared admin
key in applications or replace bucket grants with global permission. Store the
resulting application credentials only in their own trusted Secret inputs.

For identities configured with Seaweed's native `actions` field, the scoped
examples include bucket-root read as well as object operations:

```text
Lore:     ["Read:lore", "Read:lore/*", "Write:lore/*", "List:lore"]
Artifact: ["Admin:artifacts", "Read:artifacts", "Read:artifacts/*", "Write:artifacts/*", "List:artifacts", "Tagging:artifacts/*"]
```

Seaweed `4.48` routes authenticated `HEAD /<bucket>` through
[native `ACTION_READ`](https://github.com/seaweedfs/seaweedfs/blob/4.48/weed/s3api/s3api_server.go#L1041-L1045).
Object-only `Read:<bucket>/*` does not match that bucket-root request, and
`List:<bucket>` is a different action. Lore and Artifact check bucket availability
with HeadBucket; successful object PUT/GET/DELETE alone does not prove this check.
Keep the exact own-bucket read action in the existing identity, without global
`Read` or `Admin`. Artifact also unconditionally calls CreateBucket at startup,
then configures CORS/lifecycle. Seaweed4.48 routes CreateBucket through
[native `ACTION_ADMIN`](https://github.com/seaweedfs/seaweedfs/blob/4.48/weed/s3api/s3api_server.go#L1047-L1048)
before checking bucket existence. The native actions format therefore requires
exact `Admin:artifacts`; an already-created bucket or object-scoped Write alone
is insufficient. This permits administration of that bucket, including its bucket
operations, not IAM administration or access to other buckets. Do not add global
`Admin` or give this action to Lore. These are native action examples, not AWS IAM
statement syntax; retain the separate reviewed fine-grained policies when using
the attached-policy path.

After creating those existing IAM identities and before application use, bootstrap
each bucket once through the native TLS-enabled operator shell. Run inside the
trusted filer Pod so the chart's mounted `/etc/seaweedfs/security.toml` supplies
`[grpc].ca` and `[grpc.client].cert`/`.key`; do not disable TLS or print that file
(it also contains signing material):

```sh
kubectl -n veoveo-system exec -it seaweedfs-filer-0 -- weed shell \
  -master=seaweedfs-master.veoveo-system.svc.cluster.local:9333 \
  -filer=seaweedfs-filer.veoveo-system.svc.cluster.local:8888
```

At the native shell prompt, substitute the **existing configured IAM identity
names**, not access-key IDs or newly invented identities:

```text
s3.bucket.create -name artifacts -owner <existing_artifact_identity_name>
s3.bucket.create -name lore -owner <existing_lore_identity_name>
```

The owner must match the identity name in native S3 IAM configuration. This is
trusted installation bootstrap, not a startup Job or global application `Admin`
grant. It does not replace Artifact's own scoped startup authorization above.
The command leaves an already-existing bucket unchanged; rerunning it does not
reassign ownership. Keep the existing separate bucket policies and credentials.

S3 clients use HTTPS on `seaweedfs-s3.veoveo-system.svc.cluster.local:9000`.
Internal master/volume/filer data and metadata use their explicit local-path PVCs;
there is no hostPath. The chart's native network policies admit its peers and the
S3 port from foundation Pods/native supervisors; actual egress still requires
the workload's native policy. Signed object URLs are `/artifacts/` paths on the
public host; preserve their SigV4 Host/method/path/query/headers through the
tunnel, and never rewrite the public host to Service DNS.

## Native OpenShell gateway

Build the chart's gateway, supervisor and sandbox runtime from maintained OpenShell source `5f630f42ccf26336419a90ce01cccba40dfbf6c1`,
upstream v0.1.9 with the fork's changes, among them strict credential binding and HTTP/2 upstream only when the
upstream selects it (the chart is the same revision's), with OpenShell's own image workflow
and publish all three to the [local registry](#logs-image-builder-and-registry) as
`veoveo/openshell/gateway`, `veoveo/openshell/supervisor` and
`veoveo/openshell/sandbox`. That revision mounts digest-pinned images from listed
repositories as read-only image volumes, which the Lore and Hub SDK CLI mounts need;
records each sandbox's last network activity, which Computer collection reads; keeps
a deleted sandbox's workspace for the next sandbox of its name and gives its root to
the sandbox user; installs a credential refresh in place, which the gateway starts on the last sweep before the credential's refresh time, and in place too when it lands between a settings poll and its fetch; gives connections into a sandbox, such as the requests a service it exposes serves, 896 boundary streams of their own; and keeps the earlier
Kubernetes destination-CA, admitted GPU propagation, terminal-runtime recovery and
supervisor fixes and gRPC on sandbox service routes.
[openshell.values.yaml](openshell.values.yaml) selects the registry and takes the three
digests from the lock's `openshell-gateway`, `openshell-supervisor` and
`openshell-sandbox` (`@digest:<name>@`); private values supply only the identity
provider. Do not select stock images with the same tag. Publishing a new supervisor
does not move a running sandbox to it; each sandbox takes it at its next start.

The supervisor retains the Kubernetes driver's declared ServiceAccount source.
When either credential in the immutable launch bundle has expired, it uses native
`IssueSandboxToken` followed by `RefreshSandboxToken`, validates the paired
credentials and matching runtime generation, then installs them before log clients
or policy discovery. Fresh bundles skip this exchange: their first launch can
precede persistence of the compute runtime binding required by issuance. Static
Docker/standalone credentials keep their existing path. This changes neither
native Lore authentication nor its Hub-issued grants.

The earlier reboot attempts exposed driver-written suspension of running workloads.
Temporarily Pending
Pods preserve running intent; a terminal supervisor with admitted Pod identities
and enforcement fences intact enters native `always`/`on-failure` replacement.
Before loss publication, stale v1beta1 `Suspended` status projects as unavailable
readiness rather than operator Stop. Missing/deleting Pods, identity/fence failures,
explicit Stop/Delete, `never` and canonical terminal results retain their boundaries.

Both native Pods deliberately use `Never`. Host recovery creates fresh runtime
and Pod identities, retaining PVC-backed files, sessions and durable Tasks; it is
not a same-Pod expired-bundle bootstrap test. In a scoped deployed check, an
unexpected supervisor SIGKILL moved `media-live-qa` from Starting at 12:03:56 UTC
to Ready at 12:04:09 UTC (13 seconds), with restart count 1, no inferred exit code,
a fresh runtime generation and Pods, and successful native exec. Explicit Stop
then stayed Stopped without Pods for 30.23 seconds before an explicit QA-only
Start returned Ready. The foreign GPU workload was unchanged.

The third Linux host reboot on 2026-10-20 was issued at 12:13:32 UTC. SSH returned
at 12:15:34; the 12:17:04 inventory found Hub, Time, Artifact, Media, its synthetic
provider, both Computers and both owned `always` QA runners Ready with restart
count 1, no inferred command exit and fresh runtime generations. No manual native
Start preceded that inventory; the `never` Time QA runner stayed Stopped. All 25
PVC identities and volume bindings matched the preboot inventory. The saved
browser session and authoritative control revision survived; a fresh terminal
WebSocket returned its marker in 941 ms (66 output bytes). This proves native
host recovery and these retained-state checks, not OS PTY-process persistence or
final model acceptance. The retained postboot inventory is
`/home/rozgo/.config/veoveo/k3s/evidence/openshell-gateway-53e-recovery-20261020/postboot.json`,
SHA-256 `7ff98cfe7ec82dab116615cd920fbb117e268c33f999e5858b1f7ef10212b128`.

No image-pull Secret is created: the gateway, every sandbox, PostgreSQL and Lore pull
Veoveo images from the local registry, and third-party images from their public
upstream registries.

Before the `openshell` step, create `openshell-gateway-db` in `openshell`, key `uri`,
with the gateway-only PostgreSQL URI using `sslmode=verify-full` and
`sslrootcert=/etc/openshell/database-ca/postgres-ca.crt`. Copy only the public
PostgreSQL CA certificate into `postgres-client-ca` ConfigMap key `postgres-ca.crt`
in `openshell`; native chart extraVolumes mount it read-only. Private
values select the actual management OIDC issuer/audience/claim mappings. Keep
TLS and mTLS enabled; the chart's idempotent native PKI hook owns gateway/client
certificates and sandbox signing keys. Keep the gateway ID stable across restarts.
Do not export private gateway/bootstrap keys into application workloads.

The supervisor requires the Service-DNS fix through `b849a25c`. Create the public-only
`platform-destination-roots-v1` ConfigMap in `openshell`, key `ca.crt`, from a
reviewed PEM bundle containing the retained chart gateway CA, the current Lore and
Seaweed destination roots and the installation's PostgreSQL CA certificate. Do not
include private keys or unrelated certificates. The example names it in the chart's
`supervisor.network.additionalCaConfigMapName`: the chart mounts it in the gateway, and
the Kubernetes driver copies it into each sandbox namespace and mounts it only in that
sandbox's supervisor, which adds it to the system roots. A changed bundle takes effect
after a gateway restart, for sandboxes created or restarted afterwards:

```sh
kubectl -n openshell create configmap platform-destination-roots-v1 \
  --from-file=ca.crt="$PRIVATE/destination-roots.pem"
```

The PostgreSQL root (`$PRIVATE/postgres-ca.crt`, appended to the reviewed bundle) is
there for servers in sandboxes. Factory sandboxes mount no
CA claim, so the server database URL Hub hands out omits `sslrootcert` and keeps
`sslmode=verify-full`; Core's sqlx client (`tls-rustls-ring-native-roots`) then
verifies against the native roots, which include the bundle the supervisor injects as
`SSL_CERT_FILE`. That reading of the client is an inference from source until a
factory instance's first connection proves it. Create this ConfigMap after the
PostgreSQL CA and before the gateway starts; recreate it, and the affected runtimes,
whenever one of these roots changes.

The separately scheduled supervisor does not inherit CAs installed only in a
workload image or mounted only in its filesystem. The driver validates this
bounded PEM input, stages it in the existing immutable supervisor bootstrap
Secret for each generation, and passes its existing `--additional-ca-bundle`
flag. Supervisor upstream TLS and workload trust receive these roots; exact
network policy and hostname verification still apply. No proxy or TLS bypass
is configured. A running generation retains its original roots; recreate only
an affected runtime to select changed roots. When adding private Helm overrides,
retain **both** database-CA and destination-CA mounts: Helm replaces volume lists
rather than appending them. These inputs are not deployed TLS acceptance.

The installer's `openshell` step installs the chart from OpenShell's source at
`5f630f42ccf26336419a90ce01cccba40dfbf6c1`, the revision the images are built from, from the checkout `private.toml` names
(`[helm.openshell] source`), with
openshell.values.yaml and the private identity values (`[helm.openshell] values`).
The service endpoint is `https://openshell.openshell.svc.cluster.local:8080`.
The gateway uses its distinct PostgreSQL database, outside this Helm release.
Its own authentication bootstrap may require the external issuer online. Local
Mac Keycloak remains external; no authentication bypass or startup-order engine.
Only normal Kubernetes/OpenShell controllers, application retry/reconnect and
restarts recover dependency failures. Test late and interrupted dependencies;
do not infer complete healing from a Ready Pod.

## Runtime ownership and trusted configuration

The installer creates the workspaces, provider profiles, versioned templates and
Hub/MCP sandboxes through OpenShell's API as the operator's OpenShell identity; Hub
creates Computer and factory workloads through the same APIs. No per-workspace Helm
release or static workload inventory belongs here. A trusted service config PVC
lives in its workspace's managed namespace, which exists only once the workspace's
first provider custody is prepared: native credential mint/store invokes
`ensure_workspace`, creating it; `CreateWorkspace` alone only persists the workspace
object. The installer's `workspace-storage` step therefore needs each workspace's
providers, which the operator creates with their credentials once the `profiles` step
imported their profiles: on a first installation, apply `workspaces` and `profiles`
with `--step`, create the providers, verify the actual namespaces, then apply the
rest. Do not create the namespace yourself or add a dummy provider. PVCs cannot be
mounted across namespaces. A claim's seed Job copies only approved private config from
a temporary native Secret, sets the approved component file owner, and exits. The
installer runs the seed Job of Hub's claim, with a Secret it creates and removes; the
operator runs the others
([WORKLOADS.md](WORKLOADS.md#workspace-local-trusted-service-configuration)).
Mount that admitted PVC read-only outside `/sandbox`; remove the temporary Secret/Job
after successful copy. Do not mount caller-selected Secrets, ConfigMaps, host paths
or protected `/run` paths through driver configuration, and do not introduce a copy
controller.

Computers use the driver's automatic per-sandbox workspace PVC at `/sandbox`.
No explicit shared `/sandbox` claim, interpolation, second copy-up or Helm-owned
Computer PVC is needed. Workload defaults use immutable versioned template/policy
references. Live Hub publication changes future provisioning without replacing
existing Computers. MCP request destinations and repository assignments remain
live typed Hub control-plane data; installation files seed only an empty catalog.
Restarting infrastructure must never overwrite the authoritative active catalog.

Continue with [native workload/bootstrap inputs](WORKLOADS.md) for Lore, tunnel,
workspace-local config/public-CA PVCs and Kubernetes Computer defaults.

## Validation boundary

`plan` compares each existing object as a server-side dry-run apply would leave it;
render and lint the exact upstream charts and admit new resources before deployment.
For an offline OpenShell render only, disable its live
`agentSandbox.preflight.enabled` check; never disable the deployed preflight.
Builder owns chart rendering, schema checks, immutable image verification and
deployed probes. These source inputs alone do not prove PostgreSQL extension-image
compatibility, Seaweed TLS/IAM, signed bytes, service recovery or a Kubernetes
Computer. Keep deterministic checks, deployed checks and final exact MiMo
acceptance separate. Compose recipes serve only the Mac fixtures; no Linux step uses
them.


## Reference qualification checkpoint — 2026-10-20

This dated checkpoint records the Linux reference installation, not an automatic
acceptance claim for these generic inputs. Exact selected registry image digests
belong in the installation's own record. The maintained source pins are:

| Component | Reviewed source revision |
| --- | --- |
| Hub | `9b83c26e9bdc926b054d089fd87ca26e3cba6f31` |
| Time | `d70ac8e2f9bdfb1c012ee744e5cd119ce4bca1dd` |
| Artifact server | `00c8e93f5ca3ffe9137773754a4945c6d349b3bf` |
| Media | `f01cdb0b772a87e20835f5b88be18910a7785e54` |
| Synthetic Media provider fixture | `4e8504b2c9bc72b0b249a8cf122e29983634d2e8` |
| Native Lore | `6b7a0e598b8fbbaed82c777109135ddb25873bbf` |
| OpenCode | `ed62aad52c80ecdf4297310ce84305aff5717b7d` |
| OpenShell gateway/driver | `53e3665811a72dd1555edb18aeb4fedef4158dbd` |
| OpenShell supervisor | `d7a990083214e8a618f05b1b471aeeac6d9aa82a` |
| OpenShell sandbox runtime | `846de5fa01234a22827915b3f4e5b9092367078b` |

The replacement Computer image digest was
`sha256:12c2ba83bd6f3dea715d1f8ab25ee20dd81dfb8145868f9a193f73cb4ce695d4`,
built from OpenCode `ed62aad52c80ecdf4297310ce84305aff5717b7d`. Both fresh owner
homepages render. Direct mounted Settings and Back to app, adding
`/sandbox/projects`, New session, and browser Back/Forward all retain the Computer
prefix. The final bounded exact-model acceptance also passed, as recorded below.

These are maintained-fork source revisions, not upstream release versions or
reproducible-build claims. The corrected Factory/Computer build uses the UID/GID
10001 installation inputs; an earlier UID-1000 image is not accepted.

The qualified Media runtime digest is
`sha256:2da66a129757e3d54e379bb8a34c2b15da8b768681cd00702229ec44d838a920`;
its matching QA image digest is
`sha256:a6ba2faddd3b3c6320538bbc64d0a37e0e01b001bd7f4e2201685b32428b0c0f`.
Media uses Artifact client revision `58f9fbd2ceab7f267144676284b62bf756945427`,
included in Artifact main `9a535440d989e24021ae172f71f3f5c08aa2703b`.
The deployed Artifact server remains at the separately recorded revision; the
synthetic provider image remains `sha256:398f86bbda316b6cd40b2a88c332fadc6fcc809ca53f91b713fb6322227080d4`.

Deterministic/component evidence includes both Hub Docker check gates (231 passed,
one skipped per platform), focused native CA/DNS tests and strict Clippy,
upstream chart render/lint/admission, and the final OpenShell driver suite
(306 passed), strict driver Clippy (20.04 seconds), and `mise run docs`
(zero errors, three warnings, 8.58 seconds). Existing server infrastructure/restart
filters also passed before the final driver-only projection correction. Runtime
checks separately proved Cilium ingress/egress denial and allowance, CNPG extension/TLS access, private/public
scoped S3 byte round trips and cross-bucket denial. Successful render, image pull
or Pod Ready alone is not application acceptance.

The d7 supervisor source passed 16 Core authentication tests and two existing
server identity-rejection tests. Strict default-feature, all-target Clippy for
Core and the supervisor passed in 26.09 seconds; the Linux release build took
81 seconds. These are source/build gates, separate from live credential renewal
and fresh-generation host recovery. The supervisor's `telemetry` and
`defaults-without-telemetry` features are mutually exclusive, so its valid strict Clippy invocation does not use
`--all-features`.

Deployed Computer checks used two real owners, distinct automatic workspace PVCs,
web navigation, owner isolation and native Stop/Start persistence. Live template
selection affected a new Computer while the existing Computer retained its admitted
specification. Invalid configuration preserved the active revision; an interrupted
replica notification listener reconciled the missed revision without process
replacement. A real Time event subscription delivered its later notification
across a live publication (9.75-second case; 12.381-second operator sequence).
These are measured cases, not a general zero-downtime or arbitrary hot-reload claim.

Native Lore checks used real user login, explicit repository assignments,
allowed/denied clones, withdrawal beyond token expiry and ordinary refresh. An
isolated Factory cloned the immutable published revision and built a dependency-free
synthetic Rust fixture with Cargo `--offline --frozen --release` in 387 ms. Its
native provider renewed automatically; a fresh clone beyond the original expiry
plus JWT leeway passed in 107 ms. The factory had no OpenCode/model provider;
its sandbox, template, provider/profile and workspace were deleted natively while
pre-existing unrelated Pod identities remained unchanged. This proves the stated
synthetic fixture scenario, not model inference or general reproducible builds.

Time's seven routed cases passed in 10.21 seconds; Artifact's six passed in
223.15 seconds, including the 1-GiB multipart/range/release case. Media's six
synthetic deployed cases passed serially in 49.06 seconds. A separate in-flight
Task continued across scoped Hub and Media restarts in 112.42 seconds and returned
65,536 bytes, SHA-256 `c6ee57f09dbd4b0e5c6072ec59f2bbce2decf3ef9b1c695af802f26ae28931ce`.
The initial Media attempt failed two cases: a concurrent run-insert conflict and
an aborted Artifact upload reported as success on an idempotent client retry.
The fixes preserve tenant isolation and reject terminal failed uploads. Media's
policy also lacked its public signed-upload authority; that exact authority is
now admitted with TLS passthrough. The original transfer error was not retained,
so its historical cause is not proved. These are synthetic byte/Task checks,
not inference or valid media encoding. Native host recovery now passes as
recorded above. Postboot terminal verifiers passed for Time (0.94 seconds),
Artifact (1.80 seconds) and Media (1.89 seconds); the synthetic Media output retained the exact byte hash
above. The observed OpenCode Back-navigation escape from the Computer mount is
corrected in the published source pin above: titlebar history records route-relative
paths and lets the mounted router resolve destinations. Image publication, both
owner homepages and actual mounted Settings/Back/New session/browser Back/Forward
acceptance pass. A source commit alone does not replace an existing Computer's frozen
template. Do not carry historical Docker or signed-provider evidence forward as
proof of pending Kubernetes cases.

The final Computer scenario explicitly used
`deepinfra/XiaomiMiMo/MiMo-V2.6-Pro`, with an eight-step/240-second bound and no
model substitution. Session `ses_ea69c1ad3ffeKqVD2BVH1CSrMt` reached terminal idle
with succeeded status in seven recorded model steps, 81.283 seconds
(12:58:23.007–12:59:44.290 UTC). Its authenticated native shell remote repository
metadata command exited 0 and verified repository
`01a1586c89057ea3adcfc848da54077b`. Reads of the existing local checkout matched
published revision `6f6e421befee367e83606f2e0f35b2fdd09b1daab2861fce1263cab31ae11c9f`
and source SHA-256 `6a542b5339909414f1dbdc904b14b6e60e29cadfdf8d61e097fa35d52fd0b110`;
this was not a fresh model-driven remote fetch.
Two routed `resolve_time` calls and `expand_schedule` returned the expected single
09:00–10:00 UTC occurrence with `truncated=false`.

The trace was not error-free: the model first tried `tools.shell` inside CodeMode,
received `Unknown tool`, made two discovery turns, then used the native shell
correctly. The earlier attempt's remote Lore exit 16 came from operator login
using the native exec default auth path instead of the image workload's path;
repeating the native login with the explicit image paths corrected qualification
setup without an application or authorization change. Lore's secure-storage
warning remained nonfatal. These observations are distinct from the deterministic
checks, synthetic Media byte proofs and host-recovery evidence above; they do not
qualify real Media inference, general publication or the separate CUDA work.

Evidence is retained outside Git: `/tmp/k3s-foundation-20261019/` on Linux,
`/tmp/k3s-native-factory-qualification-20261020/` on Linux and
`/tmp/k3s-live-admin-20261020/` on the operator Mac. These paths identify receipts,
not portable bootstrap inputs; private artifacts must not be copied into source.
The canonical execution plan owns subsequent acceptance and closeout status.
