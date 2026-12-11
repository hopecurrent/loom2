# A worked example: the image the dev loom on a Worker runs its commands in.
#
# It starts from the base image, which holds the entry that runs a leaf's
# command (containers/command/Dockerfile; build it first, with
# scripts/build-command-image). Everything below is the dev loom's own:
# what its commands, `scripts/work` and `scripts/check`, need to do a piece
# of work and check it. Nothing below is loom's.
#
# The host document binds `work` to the command `scripts/work` and `check`
# to `scripts/check`. A command runs in the working directory, /work, so
# that is where the scripts are put.
#
# crates/worker/wrangler.jsonc names this file, and `wrangler dev`
# and `wrangler deploy` build it. The build context is the repository;
# Dockerfile.dockerignore, beside this file, hands the build only the files
# copied below.
#
# No secret belongs in here. The container is started with the internet
# off, and the Worker adds the model key and the repository token to what
# it lets through.
# Pinned: Node 24.24.0, from Docker Hub's official `node` image.
ARG NODE_VERSION=24.24.0
FROM node:${NODE_VERSION}-bookworm-slim AS node

FROM loom-command:local

# What scripts/work and scripts/work-inside need: git and jq. What the tests
# of a typical repository need: a C toolchain. ripgrep is for the agent.
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
        build-essential git jq ripgrep \
    && rm -rf /var/lib/apt/lists/*

# Node, for the agent.
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
    && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx

# The agent: pi. Another agent goes here in its place. The npm cache is
# removed with rm, not `npm cache clean`: on an Apple-silicon machine this
# image is built under emulation, where that npm command crashes.
ARG PI_VERSION=1.8.0
RUN npm install -g --ignore-scripts "@earendil-works/pi-coding-agent@${PI_VERSION}" \
    && rm -rf /root/.npm

# Rust, for repositories whose tests are `cargo`. Leave it out if yours are
# not: it is most of the image.
# Pinned: Rust 1.100.1, from rustup's own installer (sh.rustup.rs). The
# Debian packages above are pinned by the release, bookworm.
ARG RUST_TOOLCHAIN=1.100.1
ENV RUSTUP_HOME=/usr/local/rustup \
    PATH=/usr/local/cargo/bin:$PATH
RUN curl -fsSL https://sh.rustup.rs \
    | CARGO_HOME=/usr/local/cargo sh -s -- -y --no-modify-path --profile minimal \
        --default-toolchain "${RUST_TOOLCHAIN}" --component clippy,rustfmt

# The work is not done as root.
RUN useradd --create-home --uid 1000 agent \
    && mkdir -p /home/agent/.pi/agent \
    && chown -R agent:agent /home/agent
ENV HOME=/home/agent \
    CARGO_HOME=/home/agent/.cargo
COPY --chown=agent:agent containers/agent/models.json /home/agent/.pi/agent/models.json

# The commands, where the host document says they are, and the part of
# `work` that runs the agent and the tests.
COPY scripts/work scripts/work-inside scripts/check /work/scripts/

# With no docker in here, scripts/work does the whole of the work itself.
# The agent it runs, unless the deployment sets LOOM_AGENT, is pi with a
# small model, given the brief as its prompt.
ENV LOOM_WORK_IN=host \
    LOOM_AGENT='pi -p --no-session --no-approve --model openrouter/deepseek/deepseek-v4.1-flash-1017 "$(cat)"'

USER agent
WORKDIR /work
