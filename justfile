set windows-shell := ["powershell.exe", "-NoLogo", "-NoProfile", "-Command"]
export CARGO_BUILD_JOBS := "2"

# List common commands
default:
    @just --list

# Start the standalone Rust server
server:
    cargo run -p exa-server --jobs 2

# Start the Windows or Linux Rust + wgpu client
client:
    cargo +stable run --locked --jobs 2 -p exa-desktop --features desktop --bin exa

# Start the standalone server and connect the native client
dev:
    cargo +nightly -Zscript scripts/dev.rs

# Start offline exploration
demo:
    cargo +stable run --locked --jobs 2 -p exa-desktop --features desktop --bin exa -- --demo

# Drive the real client over stdio on an isolated Linux Xvfb (smoke or multi)
mcp-test mode="smoke":
    cargo +stable build --locked --jobs 2 -p exa-desktop --features mcp --bin exa
    cargo +stable build --locked --jobs 2 -p exa-server --bin exa-server
    cargo +nightly -Zscript scripts/acceptance.rs {{quote(mode)}}

# Build production binaries separately to avoid feature unification
build:
    cargo +stable build --locked --jobs 2 -p exa-desktop --features desktop --bin exa
    cargo +stable build --locked --jobs 2 -p exa-server --bin exa-server

# Format all Rust code
fmt:
    cargo fmt --all
    rustfmt --edition 2021 verification/lib.rs
    rustup run nightly rustfmt --edition 2024 scripts/native.rs scripts/dev.rs scripts/thermo_oracle.rs scripts/check_layers.rs scripts/acceptance.rs

# Check Rust formatting without modifying files
fmt-check:
    cargo fmt --all -- --check
    rustfmt --edition 2021 --check verification/lib.rs

desktop_features := if os() =~ "^(windows|linux)$" { "--features exa-desktop/desktop" } else { "" }
check_features := if os() =~ "^(windows|linux)$" { "--features exa-desktop/window-check,exa-desktop/acceptance" } else { "" }

# Run strict Clippy on the workspace
clippy:
    cargo clippy --workspace --all-targets {{desktop_features}} --jobs 2 -- -D warnings
    cargo clippy --locked -p exa-desktop --all-targets {{check_features}} --jobs 2 -- -D warnings

# Check workspace dependencies and test-only boundaries, optionally against a Git revision
layers *args:
    cargo +nightly -Zscript scripts/check_layers.rs {{args}}

# Check architecture before compiling the workspace
check: fmt-check layers clippy scripts-check

# Existing Windows terminals can retain an old PATH. CI reads the version here too.
verus_version := "0.2026.11.22.1ce6a59"
verus_windows := env("LOCALAPPDATA", "") / "Programs" / "Verus" / verus_version / "verus-x86-win"
verus_env := if os() != "windows" {
    ""
} else if path_exists(verus_windows / "verus.exe") == "true" {
    '$env:Path = ' + quote(verus_windows + ";") + ' + $env:Path; '
} else {
    ""
}

# Verify formal specifications for production Rust code separately from the stable build
verus:
    {{verus_env}}verus --crate-type lib --edition 2021 --no-cheating verification/lib.rs

# Verify production codecs and dependencies, passing strict flags only to the root package
vest:
    {{verus_env}}cargo +1.100.0 verus verify --locked -p exa-codec --target-dir target/vest-{{verus_version}} --check-toolchain --fwd-verus-args-to roots --jobs 2 -- --no-cheating

# Package Windows binaries and their Cargo notices from the configured local target
native-package profile="debug":
    cargo +nightly -Zscript scripts/native.rs {{quote(profile)}}

# Cross-build isolated Windows GNU candidates without changing the native Windows release path
native-package-gnu profile="debug":
    cargo +nightly -Zscript scripts/native.rs {{quote(profile)}} --cross-windows-gnu

# Check all Cargo script entry points without starting the server
scripts-check:
    rustup run nightly rustfmt --check --edition 2024 scripts/native.rs scripts/dev.rs scripts/thermo_oracle.rs scripts/check_layers.rs scripts/acceptance.rs
    cargo +nightly clippy -Zscript --manifest-path scripts/acceptance.rs --all-targets --jobs 2 -- -D warnings
    cargo +nightly clippy -Zscript --manifest-path scripts/check_layers.rs --all-targets --jobs 2 -- -D warnings
    cargo +nightly clippy -Zscript --manifest-path scripts/native.rs --all-targets --jobs 2 -- -D warnings
    cargo +nightly clippy -Zscript --manifest-path scripts/dev.rs --all-targets --jobs 2 -- -D warnings
    cargo +nightly clippy -Zscript --manifest-path scripts/thermo_oracle.rs --all-targets --jobs 2 -- -D warnings

# Test dependency boundaries, package receipts, notices, build paths and launcher helpers
scripts-test:
    cargo +nightly -Zscript test --manifest-path scripts/acceptance.rs --jobs 2
    cargo +nightly -Zscript test --manifest-path scripts/check_layers.rs --jobs 2
    cargo +nightly -Zscript test --manifest-path scripts/dev.rs --jobs 2
    cargo +nightly -Zscript test --manifest-path scripts/native.rs --jobs 2 -- --test-threads=1

# Run workspace tests
test:
    cargo test --workspace {{check_features}} --jobs 2

# Run the multi-client QUIC integration tests separately
test-multiplayer:
    cargo test -p exa-client-session --test multiplayer --jobs 2

# Generate workspace API docs without dependency docs
doc:
    cargo doc --workspace {{desktop_features}} --no-deps --jobs 2

# Clean Cargo build artifacts
clean:
    cargo clean

# Package the Windows client, server, instructions and notices
export-debug:
    just native-package debug

export-release:
    just native-package release
