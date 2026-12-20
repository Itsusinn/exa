//! Single rows for nearby residents and recipient-only interaction.
//! Resident and Notice are public world data. Validate outgoing rows too. Neither a
//! decoded message nor a successful local preview grants access or commits facts.
//! All u64 values exposed to the UI must fit a Godot int (never use a float).

use crate::{column_at, valid_position, PlayerInput, CHUNK_EDGE, WORLD_LIMIT};
use exa_model::{
    community::{Faction, Offer, Reputation, Stock, StockFields},
    relief::{self, Character, Relief, Standing},
};
use serde::{Deserialize, Serialize};

const MAX: u64 = i64::MAX as u64;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    Resident,
    Pose,
    Generation,
    Scores,
    PanelKey,
    Stock,
    Ledger,
    Time,
    Serial,
    Envelope,
    InventoryRevision,
    Message,
}

// Keep one definition of each row's fields. Apply the same cross-field
// validation to MessagePack input as to locally constructed rows.
macro_rules! checked_row {
    ($(#[$attr:meta])* pub struct $name:ident { $($(#[$field_attr:meta])* pub $field:ident: $ty:ty,)* }) => {
        $(#[$attr])*
        #[derive(Clone, Debug, PartialEq, Serialize)]
        pub struct $name { $($(#[$field_attr])* pub $field: $ty,)* }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Raw { $($field: $ty,)* }
                let Raw { $($field,)* } = Raw::deserialize(d)?;
                let row = Self { $($field,)* };
                row.validate().map_err(|e| <D::Error as serde::de::Error>::custom(
                    format_args!("invalid {}: {:?}", stringify!($name), e)
                ))?;
                Ok(row)
            }
        }
    }
}

mod ledger;
mod notice;
pub use ledger::{Holder, Panel, Phase, Supplies, Tracking};
pub use notice::{Notice, NoticeState};
#[cfg(test)]
mod tests;

fn resident_faction(id: u32) -> Result<Faction, Error> {
    match id >> 24 {
        0x82 => Ok(Faction::ValleyAid),
        0x83 => Ok(Faction::RoadCrew),
        _ => Err(Error::Resident),
    }
}

fn check_location(id: u32, faction: u8, position: [f32; 3]) -> Result<(), Error> {
    if resident_faction(id)? as u8 != faction {
        return Err(Error::Resident);
    }
    // B3a packs the immutable home column into the lower 24 bits.
    // B3b patrols never leave that column.
    const HALF: i32 = WORLD_LIMIT / CHUNK_EDGE;
    const { assert!(HALF == 2048) };
    let home = [id >> 12, id].map(|v| (v & 0xfff) as i32 - HALF);
    if !valid_position(position) || column_at(position) != home {
        return Err(Error::Pose);
    }
    Ok(())
}

checked_row! {
    /// E1c derives gait from consecutive foot positions. No target or player state.
    #[derive(Copy)]
    pub struct Resident {
        pub id: u32,
        pub faction: u8,
        pub position: [f32; 3],
        pub yaw: f32,
        pub greeting: bool,
    }
}

impl Resident {
    pub fn validate(&self) -> Result<(), Error> {
        check_location(self.id, self.faction, self.position)?;
        if !(-std::f32::consts::PI..=std::f32::consts::PI).contains(&self.yaw) {
            return Err(Error::Pose);
        }
        Ok(())
    }
}

checked_row! {
    /// Also available when no resident panel is open.
    #[derive(Copy, Eq)]
    pub struct Scores {
        pub generation: u32,
        pub valley_aid: i8,
        pub road_crew: i8,
    }
}

impl From<Standing> for Scores {
    fn from(actor: Standing) -> Self {
        Self {
            generation: actor.owner.generation(),
            valley_aid: actor.reputation.score(Faction::ValleyAid),
            road_crew: actor.reputation.score(Faction::RoadCrew),
        }
    }
}

impl Scores {
    pub fn reputation(self) -> Result<Reputation, Error> {
        if self.generation == 0 {
            return Err(Error::Generation);
        }
        Reputation::from_scores(self.valley_aid, self.road_crew).ok_or(Error::Scores)
    }

    pub fn validate(&self) -> Result<(), Error> {
        self.reputation().map(|_| ())
    }
}

checked_row! {
    /// Server-issued token unique per displayed panel in this session/life.
    /// Keep the corresponding real roster Panel on the server. Revision alone
    /// cannot identify the displayed standing after another resident settles.
    #[derive(Copy, Eq)]
    pub struct PanelKey {
        pub id: u32,
        pub token: u64,
        pub revision: u64,
    }
}

impl PanelKey {
    pub fn validate(&self) -> Result<(), Error> {
        resident_faction(self.id)?;
        if !(1..=MAX).contains(&self.token) || !(1..=MAX).contains(&self.revision) {
            return Err(Error::PanelKey);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trade {
    Basic,
    Trusted,
}

impl From<Trade> for Offer {
    fn from(value: Trade) -> Self {
        match value {
            Trade::Basic => Self::Basic,
            Trade::Trusted => Self::Trusted,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Action {
    View {
        id: u32,
    },
    Close {
        panel: PanelKey,
    },
    Trade {
        panel: PanelKey,
        offer: Trade,
        expected_inventory_revision: u64,
    },
    Accept {
        panel: PanelKey,
        serial: u64,
    },
    Deliver {
        panel: PanelKey,
        serial: u64,
        expected_inventory_revision: u64,
    },
}

impl Action {
    pub fn expected_panel(self) -> Option<PanelKey> {
        match self {
            Self::View { .. } => None,
            Self::Close { panel }
            | Self::Trade { panel, .. }
            | Self::Accept { panel, .. }
            | Self::Deliver { panel, .. } => Some(panel),
        }
    }

    pub fn id(self) -> u32 {
        match self {
            Self::View { id } => id,
            Self::Close { panel }
            | Self::Trade { panel, .. }
            | Self::Accept { panel, .. }
            | Self::Deliver { panel, .. } => panel.id,
        }
    }

    fn validate(self) -> Result<(), Error> {
        if let Some(key) = self.expected_panel() {
            key.validate()?;
        } else {
            resident_faction(self.id())?;
        }
        match self {
            Self::Accept { serial, .. } | Self::Deliver { serial, .. }
                if !(1..=MAX).contains(&serial) =>
            {
                Err(Error::Serial)
            }
            Self::Trade {
                expected_inventory_revision,
                ..
            }
            | Self::Deliver {
                expected_inventory_revision,
                ..
            } if expected_inventory_revision > MAX => Err(Error::InventoryRevision),
            _ => Ok(()),
        }
    }
}

fn check_envelope(player: u32, generation: u32, request: u64) -> Result<(), Error> {
    if !(1..=i32::MAX as u32).contains(&player) || generation == 0 || !(1..=MAX).contains(&request)
    {
        return Err(Error::Envelope);
    }
    Ok(())
}

checked_row! {
    /// Independent monotonically increasing request stream per connection/life.
    #[derive(Copy)]
    pub struct Request {
        pub player_id: u32,
        pub generation: u32,
        pub request_id: u64,
        pub yaw: f32,
        pub pitch: f32,
        pub action: Action,
    }
}

impl Request {
    pub fn validate(&self) -> Result<(), Error> {
        check_envelope(self.player_id, self.generation, self.request_id)?;
        let view = PlayerInput {
            yaw: self.yaw,
            pitch: self.pitch,
            ..Default::default()
        };
        if !view.valid() {
            return Err(Error::Pose);
        }
        self.action.validate()
    }
}

pub const MESSAGE_BYTES: usize = 128;

fn valid_message(text: &str) -> bool {
    text.len() <= MESSAGE_BYTES
        && !text
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

fn serialize_message<S: serde::Serializer>(text: &str, serializer: S) -> Result<S::Ok, S::Error> {
    if !valid_message(text) {
        return Err(serde::ser::Error::custom("invalid community message"));
    }
    serializer.serialize_str(text)
}

checked_row! {
    /// Success or failure for a processed request. Use fixed, player-safe text.
    #[derive(Eq)]
    pub struct Receipt {
        pub player_id: u32,
        pub generation: u32,
        pub request_id: u64,
        pub id: u32,
        pub success: bool,
        #[serde(serialize_with = "serialize_message")]
        pub message: String,
    }
}

impl Receipt {
    pub fn validate(&self) -> Result<(), Error> {
        check_envelope(self.player_id, self.generation, self.request_id)?;
        resident_faction(self.id)?;
        if !valid_message(&self.message) {
            return Err(Error::Message);
        }
        Ok(())
    }

    pub fn matches(&self, request: &Request) -> bool {
        self.player_id == request.player_id
            && self.generation == request.generation
            && self.request_id == request.request_id
            && self.id == request.action.id()
    }
}
