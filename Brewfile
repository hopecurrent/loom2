# What a Mac needs to build, check and run Stoe, from Homebrew.
# scripts/setup runs `brew bundle` on this file, then installs the Rust
# toolchain rust-toolchain.toml names (through rustup) and wrangler (from
# npm, at the version scripts/setup pins). Homebrew installs the newest of
# each; scripts/setup says which version each is, and refuses a cue that is
# not v0.18.

brew "rustup"          # keg-only: cargo is in $(brew --prefix rustup)/bin
brew "cargo-nextest"   # the inner loop in AGENTS.md
brew "cargo-llvm-cov"  # ./check's tests and coverage
brew "cue"             # cue/check
brew "jq"              # the issues example's validate, scripts/work, scripts/check
brew "node"            # wrangler runs on it
brew "docker"          # the docker client, for scripts/build-command-image and wrangler dev
brew "docker-buildx"   # docker build --platform linux/amd64
brew "colima"          # the docker daemon on a Mac: `colima start`
