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

# Build production binaries separately to avoid feature unification
build:
    cargo +stable build --locked --jobs 2 -p exa-desktop --features desktop --bin exa
    cargo +stable build --locked --jobs 2 -p exa-server --bin exa-server

# Legacy Godot comparison only
godot-client:
    cargo +nightly -Zscript scripts/godot.rs run

godot-build:
    cargo +nightly -Zscript scripts/godot.rs build

godot-demo:
    cargo +nightly -Zscript scripts/godot.rs demo

# Format all Rust code
fmt:
    cargo fmt --all
    rustfmt --edition 2021 verification/lib.rs
    rustup run nightly rustfmt --edition 2024 scripts/native.rs scripts/godot.rs scripts/godot-mcp.rs scripts/dev.rs scripts/thermo_oracle.rs

# Check Rust formatting without modifying files
fmt-check:
    cargo fmt --all -- --check
    rustfmt --edition 2021 --check verification/lib.rs

desktop_features := if os() =~ "^(windows|linux)$" { "--features exa-desktop/desktop" } else { "" }

# Run strict Clippy on the native workspace
clippy:
    cargo clippy --workspace --exclude exa-godot --all-targets {{desktop_features}} --jobs 2 -- -D warnings

# Check formatting and then run strict Clippy
check: fmt-check clippy scripts-check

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

# Check all Cargo script entry points without starting Godot or the server
scripts-check:
    rustup run nightly rustfmt --check --edition 2024 scripts/native.rs scripts/godot.rs scripts/godot-mcp.rs scripts/dev.rs scripts/thermo_oracle.rs
    cargo +nightly clippy -Zscript --manifest-path scripts/native.rs --all-targets --jobs 2 -- -D warnings
    cargo +nightly clippy -Zscript --manifest-path scripts/godot.rs --all-targets --jobs 2 -- -D warnings
    cargo +nightly clippy -Zscript --manifest-path scripts/godot-mcp.rs --all-targets --jobs 2 -- -D warnings
    cargo +nightly clippy -Zscript --manifest-path scripts/dev.rs --all-targets --jobs 2 -- -D warnings
    cargo +nightly clippy -Zscript --manifest-path scripts/thermo_oracle.rs --all-targets --jobs 2 -- -D warnings

# Test package receipts, notices, build paths, export filters, script copying and DLL comparison
scripts-test:
    cargo +nightly -Zscript test --manifest-path scripts/dev.rs --jobs 2
    cargo +nightly -Zscript test --manifest-path scripts/godot.rs --jobs 2
    cargo +nightly -Zscript test --manifest-path scripts/native.rs --jobs 2 -- --test-threads=1

# Run native workspace tests
test:
    cargo test --workspace --exclude exa-godot {{desktop_features}} --jobs 2

# Run the multi-client QUIC integration tests separately
test-multiplayer:
    cargo test -p exa-client --test multiplayer --jobs 2

# Generate workspace API docs without dependency docs
doc:
    cargo doc --workspace --exclude exa-godot {{desktop_features}} --no-deps --jobs 2

# Clean Cargo build artifacts while retaining Godot caches and installed DLLs
clean:
    cargo clean

# Build the extension and open the project editor
editor:
    cargo +nightly -Zscript scripts/godot.rs editor

# Install or build the optional MCP plugin and start the headless editor
godot-mcp:
    cargo +nightly -Zscript scripts/godot-mcp.rs

# Check Godot import, extension loading and the offline scene
godot-smoke:
    cargo +nightly -Zscript scripts/godot.rs smoke

# Check materials, tiling, normals and antialiasing in a Forward+ offline demo window
godot-visuals:
    cargo +nightly -Zscript scripts/godot.rs visuals

# Check indoor and outdoor lighting, metal reflections and render time at fixed exposure
godot-lighting:
    cargo +nightly -Zscript scripts/godot.rs lighting

# Check fine stone, wood and industrial surface details at two distances under fixed lighting
godot-surface-details:
    cargo +nightly -Zscript scripts/godot.rs surface-details

# Compare stone and wood weathering and atmospheric perspective across biomes
godot-weathering:
    cargo +nightly -Zscript scripts/godot.rs weathering

# Check authoritative distant terrain, near and far transitions and rendered biomes
godot-distant:
    cargo +nightly -Zscript scripts/godot.rs distant

# Test two Godot bridge instances against an isolated server
godot-multiplayer:
    cargo +nightly -Zscript scripts/godot.rs multiplayer

# Check death, reopening, succession and public remains in an isolated survival world
godot-survival:
    cargo +nightly -Zscript scripts/godot.rs survival

# Repeat the survival test in Forward+ and capture death and remains
godot-survival-graphics:
    cargo +nightly -Zscript scripts/godot.rs survival-graphics

# Check container UI, transfers and reopening in an isolated world
godot-containers:
    cargo +nightly -Zscript scripts/godot.rs containers

# Check block removal, placement, UI input isolation and reopening in an isolated world
godot-editing:
    cargo +nightly -Zscript scripts/godot.rs editing

# Check equipment construction, rotation, collision, inspection and reopening in an isolated world
godot-industry:
    cargo +nightly -Zscript scripts/godot.rs industry

# Capture equipment, previews and panels in a Forward+ window
godot-industry-graphics:
    cargo +nightly -Zscript scripts/godot.rs industry-graphics

# Verify all Blender model sizes, ports and shared collision bounds
godot-industry-models:
    cargo +nightly -Zscript scripts/godot.rs industry-models

# Verify models and capture an equipment overview in Forward+
godot-industry-models-graphics:
    cargo +nightly -Zscript scripts/godot.rs industry-models-graphics

# Check the basic industrial circuit, control panel and reopening
godot-industry-flow:
    cargo +nightly -Zscript scripts/godot.rs industry-flow

# Check operating readings and controls in a Forward+ window
godot-industry-flow-graphics:
    cargo +nightly -Zscript scripts/godot.rs industry-flow-graphics

# Verify vapor and liquid phases, two-stream heat exchange, control sync and reopening
godot-industry-thermal:
    cargo +nightly -Zscript scripts/godot.rs industry-thermal

# Check sealed tanks and the two-stream heat exchanger in a Forward+ window
godot-industry-thermal-graphics:
    cargo +nightly -Zscript scripts/godot.rs industry-thermal-graphics

# Check reboiler holdup, condensation, finite cooling water, liquid tee controls and reopening
godot-industry-units:
    cargo +nightly -Zscript scripts/godot.rs industry-units

godot-industry-units-graphics:
    cargo +nightly -Zscript scripts/godot.rs industry-units-graphics

# Verify atomic pipe placement, elbows, racks and circuits spanning elevations
godot-industry-route:
    cargo +nightly -Zscript scripts/godot.rs industry-route

# Check the complete route preview and elbow circuit in a Forward+ window
godot-industry-route-graphics:
    cargo +nightly -Zscript scripts/godot.rs industry-route-graphics

# Parameterized tanks and request-only heat unit inspection.
godot-industry-design:
    cargo +nightly -Zscript scripts/godot.rs industry-design

godot-industry-design-graphics:
    cargo +nightly -Zscript scripts/godot.rs industry-design-graphics

# Binary steady-state column calculator; no material is taken from the world.
godot-distillation:
    cargo +nightly -Zscript scripts/godot.rs distillation

godot-distillation-graphics:
    cargo +nightly -Zscript scripts/godot.rs distillation-graphics

# Check design import, column construction and three external tank connections
godot-column:
    cargo +nightly -Zscript scripts/godot.rs column

# Check configurable columns and the design panel in a graphics window
godot-column-graphics:
    cargo +nightly -Zscript scripts/godot.rs column-graphics

# Physical reflux equipment and process-line assembly; no distillation operation.
godot-column-loop:
    cargo +nightly -Zscript scripts/godot.rs column-loop

godot-column-loop-graphics:
    cargo +nightly -Zscript scripts/godot.rs column-loop-graphics

# Check negative chunk loading, eviction and saving in a window after exploring over QUIC
godot-streaming:
    cargo +nightly -Zscript scripts/godot.rs streaming

# Measure new chunk load times and verify terrain queue cleanup in a window
godot-streaming-perf:
    cargo +nightly -Zscript scripts/godot.rs streaming-perf

# Check six biomes, 128-block height, reopening and chunk eviction in a window
godot-ecology:
    cargo +nightly -Zscript scripts/godot.rs ecology

# Check villages, castles, positive and negative chunks and reopening in a window
godot-structures:
    cargo +nightly -Zscript scripts/godot.rs structures

# Check natural spawn terrain, movement, return to spawn and reopening in a window
godot-natural-spawn:
    cargo +nightly -Zscript scripts/godot.rs natural-spawn

# Check chat commands, teleportation, flight and input isolation in an isolated world
godot-commands:
    cargo +nightly -Zscript scripts/godot.rs commands

# Package the Windows client, server, instructions and notices
export-debug:
    just native-package debug

export-release:
    just native-package release

# Legacy exports for comparison only
godot-export-debug:
    cargo +nightly -Zscript scripts/godot.rs export-debug

# Export the Windows release client
godot-export-release:
    cargo +nightly -Zscript scripts/godot.rs export-release
