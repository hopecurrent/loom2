# The image the work is done in, on your machine and on Cloudflare alike.
#
# On your machine scripts/work runs one container of it for each lease, and
# the container runs scripts/work-inside. For a runner loom hosted on a
# Worker (crates/worker/wrangler.runner.jsonc) the whole of the leaf's
# command, scripts/work, runs in one: all that takes of the image is
# `loom-command` on the PATH and the command's own files in the working
# directory.
#
# The build context is the repository: the paths below are read from its
# top. scripts/build-agent-image hands the build only the files named here,
# and Dockerfile.dockerignore, beside this file, does the same for a build
# that is handed the whole repository.
#
# What is in it: git, jq, curl, a C toolchain, Node, the pi coding agent,
# and Rust (stable, with clippy and rustfmt). Nothing of yours: no key, no
# repository, no configuration.

ARG NODE_VERSION=24
FROM node:${NODE_VERSION}-bookworm-slim AS node

FROM debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl git jq ripgrep \
    && rm -rf /var/lib/apt/lists/*

# Node, as the official image has it.
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx

# The pi coding agent.
ARG PI_VERSION=1.8.0
RUN npm install -g --ignore-scripts "@earendil-works/pi-coding-agent@${PI_VERSION}" \
    && npm cache clean --force

# Rust, for everyone in the container: the toolchain is under /usr/local,
# and what a build downloads goes under the home directory.
ARG RUST_TOOLCHAIN=stable
ENV RUSTUP_HOME=/usr/local/rustup \
    PATH=/usr/local/cargo/bin:$PATH
RUN curl -fsSL https://sh.rustup.rs \
    | CARGO_HOME=/usr/local/cargo sh -s -- -y --no-modify-path --profile minimal \
        --default-toolchain "${RUST_TOOLCHAIN}" --component clippy,rustfmt

# The work is done as whoever runs the container, never as root, so the
# home directory is anyone's to write, and git trusts the mounted checkout
# whoever owns it.
RUN useradd --create-home --uid 1000 agent \
    && mkdir -p /home/agent/.pi/agent \
    && chmod 1777 /home/agent /home/agent/.pi /home/agent/.pi/agent \
    && git config --system --add safe.directory /work
ENV HOME=/home/agent \
    CARGO_HOME=/home/agent/.cargo

# pi asks the default model for no more than 16k tokens in one reply: a
# request for more is refused by an account with little credit.
COPY containers/agent/models.json /home/agent/.pi/agent/models.json

COPY scripts/work-inside containers/agent/entry /usr/local/bin/

# For a host on a Worker: what runs a leaf's command, and the runner's
# command where its host document says it is, `scripts/work`. On your
# machine the checkout is mounted over /work, and these are not seen.
COPY containers/command/loom-command /usr/local/bin/
COPY scripts/work scripts/work-inside /work/scripts/

# The agent, unless scripts/work is told another: pi, with the brief as its
# prompt. It reads its model key from the environment.
ENV LOOM_AGENT='pi -p --no-session --no-approve --model openrouter/deepseek/deepseek-v4.1-flash-1017 "$(cat)"'

USER agent
WORKDIR /work
ENTRYPOINT ["/usr/local/bin/entry"]
