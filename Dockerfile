# syntax=docker/dockerfile:1

# ---- builder ---------------------------------------------------------------
# Alpine's default target is *-unknown-linux-musl, which links libc statically.
# The resulting binary runs in the glibc-based distroless image below without
# needing glibc or a shell.
FROM rust:1-alpine AS builder

# rust:alpine ships no C linker or musl headers.
RUN apk add --no-cache build-base

WORKDIR /app

# Manifests first, so source-only edits reuse the dependency layer.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates

# --locked: fail instead of silently re-resolving Cargo.lock.
# --bin:    ship the stol executable, not just the library.
# strip:    drop debug symbols before the binary is copied.
ENV RUSTFLAGS="-C strip=symbols"
RUN cargo build --release --locked --bin stol

# ---- runtime ---------------------------------------------------------------
# Distroless: no shell, no package manager, no compiler.
# :nonroot is the same base image, with USER nonroot (uid 65532) preset.
FROM gcr.io/distroless/cc-debian12:nonroot

COPY --from=builder /app/target/release/stol /usr/local/bin/stol

# No host knows a weave by name: a stol is started from a weave
# file. The examples are here, so the image starts one as
# `docker run <image> --weave /examples/weaves/dev.stol.json`; a weave
# of your own is a file you mount.
COPY examples/weaves /examples/weaves

USER nonroot:nonroot

EXPOSE 3000

# Exec form: PID 1 is the server itself, never a shell.
# --listen 0.0.0.0: a container's loopback is not reachable from outside the
# container, and the host listens on loopback unless it is told.
ENTRYPOINT ["/usr/local/bin/stol", "--listen", "0.0.0.0"]
