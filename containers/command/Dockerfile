# The base image for a stoe hosted on a Worker.
#
# A Worker has no shell, so it runs each leaf's command in a container
# started for that one effect. This image holds the one thing such a
# container needs of stoe: `stoe-command`, the entry that takes the command
# and the effect's record from the Worker, runs the command, and hands back
# what it wrote.
#
# Your own image starts from this one and adds what your commands need:
#
#     FROM stoe-command:local
#     RUN apt-get update && apt-get install -y --no-install-recommends jq
#     COPY my-command /work/my-command
#     WORKDIR /work
#
# Leave ENTRYPOINT as it is. A command is run with `sh -c` in the image's
# working directory, as the user the image says. containers/runner/Dockerfile
# is a whole example.
#
# scripts/build-command-image builds this as `stoe-command:local`.
FROM debian:bookworm-slim

# All the entry needs: a shell, which is here already, and curl.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/*

COPY stoe-command /usr/local/bin/stoe-command

ENTRYPOINT ["/usr/local/bin/stoe-command"]
