# syntax=docker/dockerfile:1.27@sha256:4edf897a3ffa55b89f906fc8cc78afdb3f1834cc9c7083565e611a8a7d5fe99e
# Required named contexts: the reviewed factory image, the matching-platform OpenCode
# package directory (containing bin/opencode) and the n8n image, the `computer` target of
# veoveo-mcp-n8n's Dockerfile. Lore and the Hub SDK CLI come from their own images, which
# the Computer template mounts read-only under /opt/veoveo.
FROM factory
USER root
COPY --from=opencode --chmod=0755 /bin/opencode /usr/local/bin/opencode
# n8n in the person's Computer: Node.js, npm and n8n as the n8n fork's image lays them
# out, veoveo-n8n-computer, which runs them, and the Veoveo nodes. npm installs the
# packages of the workspaces of n8n's Assistant. The factory base is Debian trixie as the
# fork's image is, and installs the one library n8n's native modules add.
COPY --from=n8n /usr/local/bin/node /usr/local/bin/node
COPY --from=n8n /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/npm
COPY --from=n8n /usr/local/lib/node_modules/n8n /usr/local/lib/node_modules/n8n
COPY --from=n8n /usr/local/bin/veoveo-n8n-computer /usr/local/bin/veoveo-n8n-computer
COPY --from=n8n /opt/veoveo/n8n /opt/veoveo/n8n
# uv, Python's package and interpreter manager, from its own image.
COPY --from=ghcr.io/astral-sh/uv:0.13.7@sha256:96f40d3904aad8d0bd010539001d36c8e2188b981e1334471a90c4a1d93bb490 /uv /uvx /usr/local/bin/
COPY --chmod=0644 computer/opencode.json /etc/computer/
# /sandbox is the person's home and the platform writes nothing into it: the
# factory base leaves only the mount point, owned by the sandbox user, and
# OpenCode and Lore create their own directories under HOME. So does cargo, as by
# default: the toolchain's own CARGO_HOME is read-only. Connection
# configuration stays read-only in /etc/computer. n8n's Assistant uses OpenCode's
# model, which VEOVEO_N8N_MODEL names as the provider does.
ENV HOME=/sandbox \
    CARGO_HOME=/sandbox/.cargo \
    PATH=/opt/veoveo/lore/usr/local/bin:/opt/veoveo/hub-sdk-cli/usr/local/bin:${PATH} \
    SSL_CERT_DIR=/etc/ssl/certs \
    OPENCODE_CONFIG=/etc/computer/opencode.json \
    OPENCODE_DISABLE_MODELS_FETCH=1 \
    VEOVEO_N8N_MODEL=XiaomiMiMo/MiMo-V2.6-Pro
RUN test "$(id -u sandbox)" = 10001 \
    && test "$(id -g sandbox)" = 10001 \
    && chmod 0755 /etc/computer \
    && ln -s /opt/veoveo/hub-sdk-cli/usr/local/bin/veoveo /usr/local/bin/veoveo \
    && ln -s /usr/local/lib/node_modules/n8n/bin/n8n /usr/local/bin/n8n \
    && ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx
USER sandbox
# The Computer's user, uid 10001, reads every tree of n8n, lists the Veoveo nodes and runs
# Node.js, npm, n8n and veoveo-n8n-computer, with a scratch HOME so /sandbox stays empty,
# from /, which that user can enter whatever the base image's working directory.
# Verify the CLI link itself because the CLI image is only mounted at runtime.
RUN set -e; cd /; scratch="$(mktemp -d)"; export HOME="$scratch"; \
    test "$(readlink /usr/local/bin/veoveo)" = /opt/veoveo/hub-sdk-cli/usr/local/bin/veoveo; \
    unreadable="$(find /usr/local/lib/node_modules/npm /usr/local/lib/node_modules/n8n /opt/veoveo/n8n \
        \( -type d \( ! -readable -o ! -executable \) \) -o \( -type f ! -readable \) 2>&1 | head -5)"; \
    if [ -n "$unreadable" ]; then echo "uid 10001 cannot read: $unreadable" >&2; exit 1; fi; \
    ls /opt/veoveo/n8n/nodes/n8n-nodes-veoveo; \
    node --version; npm --version; n8n --version; veoveo-n8n-computer --help >/dev/null; \
    rm -rf "$scratch"
WORKDIR /sandbox
# Hub also supplies this fixed command as native Create governance. Native
# templates do not contain command/policy, and callers cannot override it. It starts
# veoveo-n8n-computer in the background, again ten seconds after every exit, and replaces
# itself with OpenCode, so n8n never delays or stops OpenCode; both write to the
# Computer's own output.
CMD ["/bin/sh", "-ec", "umask 077; : \"${PUBLIC_BASE_PATH:?trusted PUBLIC_BASE_PATH is required}\" \"${COMPUTER_HUB_URL:?trusted COMPUTER_HUB_URL is required}\" \"${COMPUTER_HUB_REFERENCE:?OpenShell COMPUTER_HUB_REFERENCE is required}\"; (set +e; while :; do /usr/local/bin/veoveo-n8n-computer; echo \"veoveo-n8n-computer exited with $?; starting it again in 10 s\" >&2; sleep 10; done) </dev/null & exec /usr/local/bin/opencode serve --trusted-local-proxy --hostname 127.0.0.1 --port 4096 --base-path \"$PUBLIC_BASE_PATH\""]
