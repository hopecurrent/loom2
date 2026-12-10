# The image the issues draft's one command, `validate`, runs in on a Worker.
#
# It starts from the base image, which holds the entry that runs a
# command (containers/command/Dockerfile; build it first, with
# scripts/build-command-image). All `validate` needs beside it is jq.
#
# The draft names `validate` and the threading gives no command for it,
# so the host names the file `leaves/validate`, and the entry runs it from
# the image's working directory: /work/leaves/validate.
#
# examples/issues/wrangler.jsonc names this file; `wrangler dev` builds it
# with this directory as the build context.
FROM loom-command:local

RUN apt-get update \
    && apt-get install -y --no-install-recommends jq \
    && rm -rf /var/lib/apt/lists/*

COPY --chmod=755 leaves/validate /work/leaves/validate

WORKDIR /work
