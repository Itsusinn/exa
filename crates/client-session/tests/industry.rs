//! Real QUIC coverage for equipment identity, streaming and atomic inventory edits.

#[path = "support/circuit.rs"]
mod circuit;
#[path = "support/loopback.rs"]
mod loopback;
#[path = "support/online.rs"]
mod online;

#[path = "industry/checkpoint.rs"]
mod checkpoint;
#[path = "industry/equipment.rs"]
mod equipment;
#[path = "industry/geometry.rs"]
mod geometry;
#[path = "industry/peer.rs"]
mod peer;

#[path = "industry/assembly.rs"]
mod assembly;
#[path = "industry/column.rs"]
mod column;
#[path = "industry/pipe.rs"]
mod pipe;
#[path = "industry/reflux.rs"]
mod reflux;
#[path = "industry/streaming.rs"]
mod streaming;
#[path = "industry/thermal_commands.rs"]
mod thermal_commands;
#[path = "industry/thermal_flow.rs"]
mod thermal_flow;
#[path = "industry/units.rs"]
mod units;
#[path = "industry/valve.rs"]
mod valve;

// Keep the original test filters while sharing each build with its native fixture.
#[tokio::test]
async fn parameterized_tanks_and_assembly_survive_restart() {
    assembly::scenario(None).await;
}

#[tokio::test]
async fn industrial_pipe_routes_are_atomic() {
    pipe::scenario(None).await;
}

#[tokio::test]
async fn industrial_equipment_streams_to_two_clients_and_survives_reopen() {
    streaming::scenario().await;
}

#[tokio::test]
async fn industrial_flow_controls_conserve() {
    valve::scenario(None).await;
}

#[tokio::test]
async fn industrial_thermal_controls_sync() {
    thermal_flow::scenario(None).await;
}
