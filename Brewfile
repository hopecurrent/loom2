# What a Mac needs to build, check and run stol, from Homebrew.
# scripts/setup runs `brew bundle` on this file, then installs the Rust
# toolchain rust-toolchain.toml names (through rustup), wrangler (from
# npm, at the version scripts/setup pins) and flyctl (from its own release,
# at the version and SHA-256 scripts/setup pins; not Homebrew's, which is
# the newest). Homebrew installs the newest of each; scripts/setup says
# which version each is, and refuses a cue that is not v0.18.

brew "rustup"          # keg-only: cargo is in $(brew --prefix rustup)/bin
brew "cargo-nextest"   # the inner loop in AGENTS.md
brew "cargo-llvm-cov"  # ./check's tests and coverage
brew "cue"             # cue/check
brew "jq"              # scripts/work and scripts/check, the dev stol's commands
brew "node"            # wrangler runs on it
brew "docker"          # the docker client, for scripts/build-command-image and wrangler dev
brew "docker-buildx"   # docker build --platform linux/amd64
brew "colima"          # the docker daemon on a Mac: `colima start`
