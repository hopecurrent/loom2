# The image the issues weave's one command, `validate`, runs in on a Worker.
#
# It starts from the base image, which holds the entry that runs a
# command (containers/command/Dockerfile; build it first, with
# scripts/build-command-image). All `validate` needs beside it is jq.
#
# The weave names `validate` and the threading gives no command for it,
# so the host names the file `leaves/validate`, and the entry runs it from
# the image's working directory: /work/leaves/validate.
#
# examples/issues/wrangler.jsonc names this file; `wrangler dev` builds it
# with this directory as the build context.
#
# It is also what the Fly.io image starts from (containers/host/Dockerfile):
# that image adds the host, which reads the weave and the threading from
# /work. The entry stays stol-command, the Worker's; the Fly.io image
# names its own.
FROM stol-command:local

# jq at a written version (decision 0029, point 1): Debian bookworm's.
# When Debian replaces it, this build fails, and the version is changed
# here on purpose.
RUN apt-get update \
    && apt-get install -y --no-install-recommends jq=1.6-2.1+deb12u3 \
    && rm -rf /var/lib/apt/lists/*

COPY --chmod=755 leaves/validate /work/leaves/validate
COPY issues.stol.json threading.fly.json /work/

WORKDIR /work
