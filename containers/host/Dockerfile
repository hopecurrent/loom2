# syntax=docker/dockerfile:1

# The image a weave runs in on a Fly.io machine (decision 0029, point 3):
# the laptop host and the weave's tools in one image. The host runs each
# state's command in the image it is itself in, so a command finds the
# same tools here as in the weave's image anywhere else. There is no
# Docker inside the machine.
#
# WEAVE is the weave's image: it holds the tools, the weave, its leaves/
# and the threading the host reads, /work/threading.fly.json. Built from
# the root of this repository, after the weave's image:
#
#   docker build --build-arg WEAVE=stol-issues:local \
#     -f containers/host/Dockerfile -t stol-issues-fly:local .
#
# For the machine's own platform; `--platform linux/amd64`, what Fly.io
# runs, where that is native. scripts/test-fly-image builds all three
# images and runs this one the way Fly.io would.
ARG WEAVE

# ---- builder ---------------------------------------------------------------
# A static `stol` for musl, as the root Dockerfile builds it, so it runs in
# the weave's image whatever libc that has. The builder runs on the
# machine's own platform and builds for the target's with zig as the C
# compiler and linker: compiling the C crates (aws-lc-sys) under emulation
# is slow, and on an Apple chip its `cc` was seen to crash (SIGSEGV).
FROM --platform=$BUILDPLATFORM rust:1-alpine AS builder

ARG TARGETARCH

# zig cross-compiles C for any target; cargo-zigbuild hands it to cargo.
RUN apk add --no-cache build-base zig \
    && cargo install --locked cargo-zigbuild@0.24.1

WORKDIR /app

COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

# --locked: fail instead of silently re-resolving Cargo.lock.
# strip:    drop debug symbols before the binary is copied.
ENV RUSTFLAGS="-C strip=symbols"
RUN case "$TARGETARCH" in \
        amd64) target=x86_64-unknown-linux-musl ;; \
        arm64) target=aarch64-unknown-linux-musl ;; \
        *) echo "no musl target for $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && rustup target add "$target" \
    && cargo zigbuild --release --locked --bin stol --target "$target" \
    && cp "target/$target/release/stol" /stol

# ---- runtime ---------------------------------------------------------------
FROM ${WEAVE}

COPY --from=builder /stol /usr/local/bin/stol

# A path in the threading is read from the directory the host is started
# in: the weave and leaves/ are here.
WORKDIR /work

# The weave's image runs as root, so the volume Fly.io mounts at /data,
# owned by root, can be written.

EXPOSE 8080

# Exec form: PID 1 is the host itself. It replaces the weave's entry,
# stol-command, which is the Worker's.
ENTRYPOINT ["/usr/local/bin/stol", "--host", "/work/threading.fly.json"]
