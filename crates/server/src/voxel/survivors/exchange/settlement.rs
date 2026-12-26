//! One resident request under exclusive world access. A claim has no payment.
//! For a barter, both calculations use the same choice and authoritative facts.
use super::{roster, Character, Outcome, PlayerInventory, Roster, WorldClock, STALE};
use exa_model::{community::TradeError, relief};
use exa_simulation::{barter, crafting::CraftError};

pub(super) enum Settlement {
    Accept(u64),
    Barter(barter::Request),
}

impl Settlement {
    pub(super) fn commit(
        self,
        roster: &mut Roster,
        clock: WorldClock,
        owner: Character,
        expected: roster::Panel,
        bag: &mut PlayerInventory,
    ) -> Outcome {
        let (action, success) = match self {
            Self::Accept(serial) => (roster::Action::Accept(serial), "已接下求援委托"),
            Self::Barter(request) => match request.choice {
                barter::Choice::Trade(offer) => (roster::Action::Trade(offer), "易货成功"),
                barter::Choice::Deliver { serial } => {
                    (roster::Action::Deliver(serial), "交付成功，奖励已入包")
                }
            },
        };

        // Roster errors take precedence over bag errors, including stale revisions.
        let prepared = roster
            .prepare(clock, owner, expected, action)
            .map_err(roster_error)?;
        let inventory = match self {
            Self::Accept(_) => None,
            Self::Barter(request) => Some(checked_inventory(&prepared, request, bag)?),
        };

        // The last fallible step must precede installing the staged inventory.
        roster
            .commit(clock, owner, prepared)
            .map_err(roster_error)?;
        if let Some(inventory) = inventory {
            *bag = inventory;
        }
        Ok(success)
    }
}

fn checked_inventory(
    prepared: &roster::Prepared,
    request: barter::Request,
    bag: &PlayerInventory,
) -> Result<PlayerInventory, &'static str> {
    let source = prepared.source();
    let items = crate::items::registry().map_err(|_| "物品目录不可用")?;
    let candidate = request
        .apply(
            source.ledger.fields().tick,
            source.ledger,
            source.actor,
            bag,
            items,
        )
        .map_err(bag_error)?;
    if prepared.deal() != Some(candidate.deal) || prepared.standing_after() != candidate.standing {
        return Err("结算核对失败");
    }
    Ok(candidate.inventory)
}

fn roster_error(error: roster::Error) -> &'static str {
    match error {
        roster::Error::Stale => STALE,
        roster::Error::InvalidLife => "角色已失效",
        roster::Error::Relief(reason) => relief_error(reason),
        _ => "居民账本暂不可用",
    }
}

fn relief_error(error: relief::Error) -> &'static str {
    use relief::Error;
    match error {
        Error::StaleRequest => "委托已失效",
        Error::AlreadyClaimed => "委托已被接取",
        Error::NotClaimed => "请先接取委托",
        Error::WrongOwner => "该委托由他人接取",
        Error::Reserved => "余货已预留给求援委托",
        Error::Trade(TradeError::TrustRequired) => "信任不足，无法使用优惠",
        Error::Trade(TradeError::Insufficient(_)) => "居民货物不足",
        Error::Trade(TradeError::Full(_)) => "居民无法再收货",
        _ => "委托或报价异常",
    }
}

fn bag_error(error: barter::Error) -> &'static str {
    match error {
        barter::Error::Shortfall { .. } => "随身物资不足",
        barter::Error::Relief(reason) => relief_error(reason),
        barter::Error::Inventory(CraftError::RevisionMismatch) => "背包已变化，请重新确认",
        barter::Error::Inventory(CraftError::NoSpace) => "背包空间不足",
        barter::Error::Inventory(CraftError::RevisionExhausted) => "背包修订已达上限",
        _ => "物品或背包异常",
    }
}
