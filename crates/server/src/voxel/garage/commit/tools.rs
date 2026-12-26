use super::*;

impl VoxelWorld {
    // Archive restoration checks every owner once. Subsequent moves neither
    // mint nor copy a tool. The reservation set is NOT an ownership map.
    pub(super) fn check_vehicle_tools(&self, player: u32, row: Option<&Vehicle>) -> Outcome<()> {
        let roster = self.frontier.roster.as_ref().ok_or(CONFLICT)?;
        let mut seen = BTreeSet::new();
        let bag = self.players[&player]
            .character
            .inventory
            .iter()
            .map(|e| (None, e));
        let cargo = row
            .into_iter()
            .flat_map(|v| v.cargo.iter().flatten().map(move |e| (Some(v.id), e)));
        for (owner, item) in bag.chain(cargo) {
            let Some(tool) = item.instance else { continue };
            let uuid = tool.uuid;
            if !seen.insert(uuid)
                || self.frontier.fleet.tool_owner(&uuid) != owner
                || roster.taken(0, uuid)
                || self.npcs.has_uuid(&uuid)
                || self.saved_players.contains_key(&uuid)
                || self.survival.lives.contains_key(&uuid)
            {
                return Err(CONFLICT);
            }
        }
        if self.players.iter().any(|(&id, p)| {
            id != player
                && p.character
                    .inventory
                    .iter()
                    .filter_map(|e| e.instance)
                    .any(|i| seen.contains(&i.uuid))
        }) {
            return Err(CONFLICT);
        }
        Ok(())
    }

    // New structure loot can predate its first checkpoint. Reserve the exact
    // instance only after Fleet accepts the deposit.
    pub(super) fn pending_vehicle_tool(
        &self,
        item: &InventoryEntry,
    ) -> Outcome<Option<InstanceCheck>> {
        let Some(tool) = item.instance else {
            return Ok(None);
        };
        if self.restored_instances.contains(&tool.uuid) {
            return Ok(None);
        }
        let mut pending = InstanceCheck::default();
        pending
            .check(&item.item_id, item.quantity, item.instance)
            .map_err(|_| CONFLICT)?;
        Ok(Some(pending))
    }
}
