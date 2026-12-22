# veoveo-installer

The operator's command that makes a cluster match this repository: `plan` shows what
differs, `apply` changes exactly that. Its design is in
[Applying An Installation](../DESIGN.md#applying-an-installation); the steps it applies
are [installation.toml](../installation.toml).

## Build and check

```sh
cd installer
cargo build --release            # target/release/veoveo-installer
```

For optional installer QA, Docker provides the check target from the repository root.

```sh
docker build -f installer/Dockerfile --target check .
```

To build the installer binary with Docker, use the binary target from the repository root.

```sh
docker build -f installer/Dockerfile --target binary --output type=local,dest=out .
```

## Inputs

`--repository` is this repository (default `.`, so run it from the repository root).
`--private` (or `VEOVEO_INSTALLER_PRIVATE`) is the operator's private directory, mode
`0700`, holding `private.toml`; [private.example.toml](private.example.toml) shows every
key. Every command but the fixtures needs it.

## plan

```sh
veoveo-installer --private ~/private plan [--step <name>]...
```

Reads every declared piece from its owner and lists, in step order, what differs,
what could not be read and what apply would do. It changes nothing. It exits `0` when
everything was read and matches, `1` when it cannot plan at all, such as with an
unreadable `private.toml`, `2` for actual differences, `3` for unreadable, unusable
or refused comparisons, and `4` for both differences and failed comparisons. What it
deliberately does not compare, such as a seed Job, counts as matching unless an
action remains. `--json` emits the typed action, outcome, step counts and safe codes.

A template's release note is its `release_note` in `installation.toml`, compared like
any other member. A template that differs from what runs but declares the note that runs
is refused, since a new version needs its own note: write what it brings in
`release_note`. A template that declares no note needs none.

## Operator diagnostics

```sh
veoveo-installer --private ~/private doctor
veoveo-installer --private ~/private --json preflight --peak-bytes 53687091200
```

`doctor` checks local tools, protected Kubernetes access, the OpenShell gateway's
health and authenticated caller, and Hub's administrative read when declared.
If the configured local HTTPS OpenShell listener is absent, it uses Kubernetes'
native port-forward stream to the declared OpenShell Service with the same CA,
TLS name and operator identity. A TLS or authorization failure stays a failure.
The port-forward lasts only as long as the installer connection.

`preflight` also checks node readiness and pressure, registry `/v2/` reachability,
BuildKit readiness, and both node and image filesystem capacity from the kubelet's
live thresholds and statistics. `--peak-bytes` adds the estimated peak new space
needed; omitting it checks the current eviction and reclaim margin. Inspect a
failed pressure check on the affected node and restore capacity or readiness; for
a registry or BuildKit failure, inspect the declared Service and its ready workload.
A passing snapshot does not reserve capacity. Both commands make no installation
changes and never start interactive approval. Existing identity clients may perform
their normal credential refresh. Kubernetes diagnostics and redirected or JSON plans
honor the exec credential provider's noninteractive contract in memory. If the
provider requires operator interaction, sign in before retrying diagnostics. Third-party
credential executables must honor that native contract. JSON checks contain safe fixed categories, sorted
node indices and numeric measurements, with no credentials or raw owner responses.
They exit `0` when required checks pass and `1` otherwise.

## apply

```sh
veoveo-installer --private ~/private apply [--step <name>]...
```

Plans, then makes the plan's changes in step order, checks each and plans each changed
step again; it stops at the first failure with its evidence and exits `1`. It changes
nothing unless the plan read every piece and has a change for every difference. Run
again, it finds nothing to change. `--step`, repeatable, limits plan or apply to the
named steps of `installation.toml`.

For a platform sandbox that failed to return after a host outage, first check
`doctor`. It reads the gateway's sandbox phase independently of the application's
Kubernetes pod. Inspect `plan --step <name>` and confirm the workload should run.
If the only proposed actions are starts, use
`apply --step <name> --start-stopped`. This mode keeps the sandbox, services and
claims and refuses any other change. It leaves suspended workloads, pending
retries and recorded process results to OpenShell. A successful repeat has
nothing to change. Check `doctor` again and verify application discovery.

## login

Reading or publishing Hub's control plane needs the operator's own Hub sign-in, as an
installation administrator:

```sh
veoveo-installer --private ~/private login [--no-browser]
```

It prints the sign-in address and opens a browser, and waits up to five minutes for Hub
to send the browser back to `http://127.0.0.1:3211/callback`, where it listens.
`--no-browser` only prints the address. When the installer runs on another machine,
such as over SSH, forward that port from the machine whose browser signs in, run
`login --no-browser` there and open the printed address in that browser:

```sh
ssh -L 3211:127.0.0.1:3211 operator@install-host
```

## identity hub

```sh
veoveo-installer --private ~/private identity hub [--check] [--rotate NAME]...
```

Prepares Hub's trusted files (`hub.env`, `authorization-server.jwks.json`, `hub.json`)
in the private directory's `[identity] directory`, from the identity provider's
registration in `private.toml`. Keys are made once; over existing files it verifies
them and refuses rather than replace one. A secret `[identity.secrets]` newly supplies,
such as another model vendor's key, is appended to `hub.env`, which keeps every line it
held; the `hub-claim` step then writes it into Hub's claim and restarts Hub, which reads
`hub.env` only when it starts. To rotate a supplied secret, replace its file and name
it with `--rotate NAME`: only that line of `hub.env` changes, and `hub-claim` writes and
restarts Hub the same way; Hub gives each Computer a rotated model key when it next
enters or is replaced. A supplied secret whose file differs without being named is
refused, and Hub's own keys, origin and settings cannot be named. `--check` verifies and
says what it would write, and writes nothing.

## Mac fixtures

`fixture keycloak`, `fixture openshell`, `fixture hub` and `fixture public-client`
prepare the Mac development fixtures: local Keycloak, the native OpenShell gateway's
OIDC clients, the fixture Hub's catalog and keys, and a local PKCE client. No Linux
installation uses them.
