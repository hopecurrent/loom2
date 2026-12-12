# The image the issues weave's one command, `validate`, runs in, on a
# laptop (threading.json's `image`) and on Fly.io.
#
# It starts from the base image, stol-command:local
# (containers/command/Dockerfile; build it first, with
# scripts/build-command-image), Debian with curl. All `validate` needs
# beside it is jq. The base's entry was a Worker's, which runs no command
# since decision 0045 (finding 148): a laptop runs the command with its
# own entry, and the Fly.io image names its own.
#
# The weave names `validate` and the threading gives no command for it,
# so the host runs the file `leaves/validate` from the image's working
# directory: /work/leaves/validate.
#
# It is what the Fly.io image starts from (containers/host/Dockerfile):
# that image adds the host, which reads the weave and the threading from
# /work.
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
