use super::economy::{RuleViolation, check, numbers};
use super::*;
use rusqlite::params;
impl Game {
    pub(super) fn character_changes(&self, ids: &[i64]) -> Result<Vec<Envelope>> {
        let ids: std::collections::BTreeSet<_> = ids.iter().copied().filter(|id| *id > 0).collect();
        let mut out=vec![self.r("SC_NTF_CHARACTER_UPDATE",json!({"characters":self.characters()?.into_iter().filter(|c|ids.contains(&i(c,"inst_id"))).collect::<Vec<_>>()}))?];
        for id in ids {
            let data = self.attributes(&[id])?.remove(0);
            out.push(self.r("SC_OUTSIDE_ATTRIB_NTF", json!({"data":data}))?);
        }
        Ok(out)
    }
    pub(super) fn save_growth(&self, instance: i64, level: i64, exp: i64, tier: i64) -> Result<()> {
        self.db()?.execute(
            "UPDATE qy_character SET level=?1 WHERE role=?2 AND instance=?3",
            params![level, self.role()?, instance],
        )?;
        self.db()?.execute("INSERT INTO qy_character_growth VALUES(?1,?2,?3) ON CONFLICT(instance) DO UPDATE SET exp=excluded.exp,break_level=excluded.break_level",params![instance,exp,tier])?;
        Ok(())
    }
    fn character_constant(&self, key: &str) -> Result<i64> {
        self.content
            .table("catalog", "p_characterconstconfig")
            .iter()
            .find(|r| r["Key"] == key)
            .map(|r| i(r, "Value"))
            .context("Character constant missing")
    }
    pub(super) fn character_growth(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        if !matches!(
            name,
            "CS_REQ_CHARACTER_LEVEL_UP" | "CS_CHARACTER_LEVEL_BREAK"
        ) {
            return Ok(None);
        }
        let response = if name == "CS_REQ_CHARACTER_LEVEL_UP" {
            "SC_RES_CHARACTER_LEVEL_UP"
        } else {
            "SC_CHARACTER_LEVEL_BREAK"
        };
        let id = i(r, "inst_id");
        let result = self.economic_tx(|| {
            let list = self.characters()?;
            let c = list
                .iter()
                .find(|c| i(c, "inst_id") == id)
                .ok_or_else(|| RuleViolation("Character not owned".into()))?;
            let d = self
                .content
                .row("catalog", "p_charactertable", i(c, "character_id"))
                .context("Character definition missing")?;
            let mut level = i(c, "level");
            let tier = i(c, "break_level");
            let mut exp = i(c, "exp");
            let cap = self
                .content
                .table("economy", "p_leveluptemplatetable")
                .iter()
                .filter(|r| i(r, "BreakLevel") == tier)
                .map(|r| i(r, "Level"))
                .max()
                .context("Character level cap missing")?;
            let source = format!(
                "character-{}:{id}",
                if name == "CS_REQ_CHARACTER_LEVEL_UP" {
                    "level"
                } else {
                    "break"
                }
            );
            let mut changes = Vec::new();
            let mut recycle_items = Vec::new();
            if name == "CS_REQ_CHARACTER_LEVEL_UP" {
                let items = rows(r, "items");
                let allowed = (1..=4)
                    .map(|n| self.character_constant(&format!("LevelUpItemID{n}")))
                    .collect::<Result<Vec<_>>>()?;
                check(
                    (1..=4).contains(&items.len())
                        && items
                            .iter()
                            .map(|r| i(r, "item_id"))
                            .collect::<HashSet<_>>()
                            .len()
                            == items.len()
                        && items.iter().all(|r| {
                            allowed.contains(&i(r, "item_id"))
                                && (1..=1_000_000).contains(&i(r, "count"))
                        }),
                    "Invalid character EXP materials",
                )?;
                let world = self
                    .content
                    .row(
                        "economy",
                        "p_worldleveltable",
                        i(&self.level()?, "world_level_max"),
                    )
                    .context("World level missing")?;
                let cap = cap.min(i(world, "max_character_level"));
                check(level < cap, "Character level capped")?;
                for row in items {
                    let d = self
                        .content
                        .item(i(row, "item_id"))
                        .context("Character EXP item missing")?;
                    let p = numbers(d, "Param");
                    check(p.len() == 1, "Invalid character EXP item")?;
                    exp = exp
                        .checked_add(
                            p[0].checked_mul(i(row, "count"))
                                .context("Character EXP multiplication overflow")?,
                        )
                        .context("Character EXP overflow")?;
                }
                let mut money = 0i64;
                while level < cap {
                    let cost = self
                        .content
                        .table("economy", "p_levelupcosttable")
                        .iter()
                        .find(|r| i(r, "Rare") == i(d, "Rare_Type") && i(r, "Level") == level)
                        .context("Character level cost missing")?;
                    check(i(cost, "MaxExp") > 0, "Invalid character EXP threshold")?;
                    if exp < i(cost, "MaxExp") {
                        break;
                    }
                    exp -= i(cost, "MaxExp");
                    money = money
                        .checked_add(i(cost, "Money"))
                        .context("Character cost overflow")?;
                    level += 1;
                }
                // Auto-place rounds book counts up, leaving fractional-book EXP overflow at
                // the level cap. Recycle that overflow into materials like the client expects
                // instead of rejecting the whole request.
                let mut recycle = Vec::new();
                if level == cap && exp > 0 {
                    let mut spill = exp;
                    exp = 0;
                    let mut exp_items = allowed
                        .iter()
                        .map(|&item_id| {
                            let def = self
                                .content
                                .item(item_id)
                                .context("Character EXP item missing")?;
                            let param = numbers(def, "Param");
                            check(
                                param.len() == 1 && param[0] > 0,
                                "Invalid character EXP item",
                            )?;
                            Ok((item_id, param[0]))
                        })
                        .collect::<Result<Vec<_>>>()?;
                    exp_items.sort_by_key(|(_, value)| *value);
                    if spill > exp_items[0].1 {
                        for index in (0..exp_items.len()).rev() {
                            let (item_id, value) = exp_items[index];
                            let count = if index > 0 {
                                spill / value
                            } else {
                                (spill + value - 1) / value
                            };
                            if count > 0 {
                                spill -= value * count;
                                recycle.push((item_id, count));
                            }
                        }
                    }
                }
                let reason = self
                    .content
                    .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_CHARACTER_LEVEL_UP")?;
                for row in items {
                    self.spend(
                        i(row, "item_id"),
                        i(row, "count"),
                        &source,
                        reason,
                        &mut changes,
                    )?;
                }
                if money > 0 {
                    let currency = self
                        .content
                        .row(
                            "economy",
                            "p_moneytable",
                            self.character_constant("CurrencyID")?,
                        )
                        .context("Character currency missing")?;
                    self.spend(i(currency, "ItemID"), money, &source, reason, &mut changes)?;
                }
                for (item_id, count) in recycle {
                    self.grant_core(
                        item_id,
                        count,
                        &source,
                        reason,
                        &mut changes,
                        &mut HashSet::new(),
                        0,
                    )?;
                    recycle_items.push(json!({"item_id": item_id, "count": count}));
                }
                self.save_growth(id, level, exp, tier)?;
            } else {
                let next = tier + 1;
                // Client checks NeedWorldLevel on the current break_level row and caps
                // breakthrough at the maximum BreakLevel in P_BreakLimitTable.
                let limits = self.content.table("economy", "p_breaklimittable");
                let max_tier = limits.iter().map(|r| i(r, "BreakLevel")).max().unwrap_or(0);
                let limit = limits.iter().find(|r| i(r, "BreakLevel") == tier);
                let cost = self
                    .content
                    .table("economy", "p_breaktemplatetable")
                    .iter()
                    .find(|r| {
                        i(r, "Template_Id") == i(d, "Break_Up_TemplateID")
                            && i(r, "BreakLevel") == tier
                    });
                check(
                    next <= max_tier
                        && level == cap
                        && limit.is_some_and(|l| {
                            i(&self.level().unwrap_or(Value::Null), "world_level_max")
                                >= i(l, "NeedWorldLevel")
                        })
                        && cost.is_some(),
                    "Character breakthrough unavailable",
                )?;
                let cost = cost.unwrap();
                let ids = numbers(cost, "CostItemID");
                let counts = numbers(cost, "CostItemCount");
                check(
                    ids.len() == counts.len(),
                    "Character breakthrough cost mismatch",
                )?;
                let reason = self
                    .content
                    .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_CHARACTER_BREAK")?;
                for (id, count) in ids.into_iter().zip(counts) {
                    self.spend(id, count, &source, reason, &mut changes)?;
                }
                if i(cost, "CostCurrency") > 0 {
                    let currency = self
                        .content
                        .row(
                            "economy",
                            "p_moneytable",
                            self.character_constant("CurrencyID")?,
                        )
                        .context("Character currency missing")?;
                    self.spend(
                        i(currency, "ItemID"),
                        i(cost, "CostCurrency"),
                        &source,
                        reason,
                        &mut changes,
                    )?;
                }
                self.save_growth(id, level, exp, next)?;
            }
            changes.extend(self.character_changes(&[id])?);
            let current = self
                .characters()?
                .into_iter()
                .find(|c| i(c, "inst_id") == id)
                .context("Character disappeared")?;
            let mut fields = json!({"result":0,"current_data":current});
            if name == "CS_REQ_CHARACTER_LEVEL_UP" {
                fields["recycle_items"] = json!(recycle_items);
            }
            let mut out = vec![self.r(response, fields)?];
            out.extend(self.batch(changes)?);
            Ok(out)
        });
        Ok(Some(self.economic_result(result, response, json!({}))?))
    }
}
