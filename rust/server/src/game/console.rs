use super::economy::check;
use super::quest_actions::{nonnegative, positive};
use super::*;
use anyhow::bail;
use rusqlite::params;

impl Game {
    fn instance_inventory_count(&self, equipment: bool) -> Result<i64> {
        let table = if equipment {
            "qy_equipment"
        } else {
            "qy_motive"
        };
        Ok(self.db()?.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE role=?1"),
            [self.role()?],
            |r| r.get(0),
        )?)
    }

    fn insert_equipment_instance(
        &self,
        id: i64,
        refine: i64,
        enchants: &[(i64, i64)],
    ) -> Result<Value> {
        let main = self
            .content
            .row("economy", "p_mainequipmenttable", id)
            .is_some();
        let mut data =
            json!({"tid":id,"refine_level_array":if refine>0||main{vec![refine;5]}else{vec![]}});
        if main {
            let slots = (0..4)
                .map(|index| {
                    enchants.get(index).map_or(
                        json!({"id":0,"level":0}),
                        |(eid, lvl)| json!({"id":eid,"level":lvl}),
                    )
                })
                .collect::<Vec<_>>();
            data["enchant_data"] = json!({"slots":slots});
        }
        let bytes = self.catalog().encode("msg.CmdEquipmentData", &data)?;
        self.db()?.execute(
            "INSERT INTO qy_equipment(role,template,data) VALUES(?1,?2,?3)",
            params![self.role()?, id, bytes],
        )?;
        data["uid"] = json!(self.db()?.last_insert_rowid());
        Ok(data)
    }

    fn insert_motive_instance(&self, id: i64, level: i64, tier: i64, refine: i64) -> Result<Value> {
        let data = json!({"motive_id":id,"level":level,"refine":refine,"break_level":tier,"claim_time":crate::now()*1000});
        let bytes = self.catalog().encode("msg.CmdMotiveData", &data)?;
        self.db()?.execute(
            "INSERT INTO qy_motive(role,template,data) VALUES(?1,?2,?3)",
            params![self.role()?, id, bytes],
        )?;
        let mut data = data;
        data["motive_uniq_id"] = json!(self.db()?.last_insert_rowid());
        Ok(data)
    }

    /// `/charset <character_id> level <n> | talents | constellation`
    pub(super) fn console_charset(&self, args: &[&str]) -> Result<(String, Vec<Envelope>)> {
        check(
            args.len() >= 2,
            "Use /charset <character_id> level <1..cap> | talents | constellation",
        )?;
        let char_id = positive(args[0])?;
        let roster = self.characters()?;
        let instance = roster
            .iter()
            .find(|c| i(c, "character_id") == char_id)
            .map(|c| i(c, "inst_id"))
            .with_context(|| format!("Character {char_id} is not owned; grant it first"))?;
        match args[1] {
            "level" => {
                check(
                    args.len() == 3,
                    "Use /charset <character_id> level <1..cap>",
                )?;
                let target = positive(args[2])?;
                let cap = i(
                    self.content
                        .row(
                            "economy",
                            "p_worldleveltable",
                            i(&self.level()?, "world_level_max"),
                        )
                        .context("World cap missing")?,
                    "max_character_level",
                );
                ensure!(target <= cap, "Level target exceeds authored cap {cap}");
                let (level, tier) = self
                    .content
                    .attributes
                    .character_profile_at(char_id, target)
                    .with_context(|| {
                        format!(
                            "Character {char_id} lacks an authored growth profile at level {target}"
                        )
                    })?;
                self.economic_tx(|| {
                    self.save_growth(instance, level, 0, tier)?;
                    let changes = self.character_changes(&[instance])?;
                    Ok((format!("Character {char_id} (instance {instance}) set to level {level}, break {tier}. Quest progress preserved."), self.batch(changes)?))
                })
            }
            "talents" => self.maximize("talents", Some(instance)),
            "constellation" => self.maximize("constellations", Some(instance)),
            _ => bail!(
                "Unknown /charset field {}; use level, talents or constellation",
                args[1]
            ),
        }
    }

    /// `/motive <motive_id> [level] [break] [refine]`
    pub(super) fn console_motive(&self, args: &[&str]) -> Result<(String, Vec<Envelope>)> {
        check(
            !args.is_empty() && args.len() <= 4,
            "Use /motive <motive_id> [level] [break] [refine]",
        )?;
        let id = positive(args[0])?;
        let level = args.get(1).map(|v| positive(v)).transpose()?.unwrap_or(1);
        let tier = args.get(2).map(|v| positive(v)).transpose()?.unwrap_or(0);
        let refine = args.get(3).map(|v| positive(v)).transpose()?.unwrap_or(1);
        let reason = self
            .content
            .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_GM")?;
        self.economic_tx(|| {
            let d = self
                .content
                .row("economy", "p_motivetable", id)
                .with_context(|| format!("Motive {id} does not exist"))?;
            check(
                tier <= self.content.motive_break_cap(d)?,
                "Motive break exceeds the authored cap",
            )?;
            check(
                level <= self.content.motive_cap(tier)?,
                "Motive level exceeds the cap for its break stage",
            )?;
            check(
                refine >= 1 && refine <= self.content.motive_refine_cap(d)?,
                "Motive refine exceeds the authored cap",
            )?;
            ensure!(
                self.content
                    .motive_profile(id, level, tier, refine)
                    .is_some(),
                "Motive state lacks an authored attribute profile"
            );
            check(
                self.instance_inventory_count(false)? < 20000,
                "Instance inventory limit exceeded",
            )?;
            let data = self.insert_motive_instance(id, level, tier, refine)?;
            let reply = format!(
                "Granted motive {id} level {level}, break {tier}, refine {refine} as uid {}.",
                data["motive_uniq_id"]
            );
            Ok((
                reply,
                self.batch(vec![self.r(
                    "SC_MOTIVE_ADD_NTF",
                    json!({"reason":reason,"motive_elems":[data]}),
                )?])?,
            ))
        })
    }

    /// `/epiphany <main_equipment_id> [refine <0-5>] [enchant <id> <0-4>]...`
    pub(super) fn console_epiphany(&self, args: &[&str]) -> Result<(String, Vec<Envelope>)> {
        check(
            !args.is_empty(),
            "Use /epiphany <id> [refine <0-5>] [enchant <id> <0-4>]... (at most 4 ending effects)",
        )?;
        let id = positive(args[0])?;
        ensure!(
            self.content
                .row("economy", "p_mainequipmenttable", id)
                .is_some(),
            "ID {id} is not an epiphany (main equipment) template"
        );
        let mut refine = 0;
        let mut enchants = Vec::new();
        let mut index = 1;
        while index < args.len() {
            match args[index] {
                "refine" => {
                    refine = positive(args.get(index + 1).context("refine needs a value")?)?;
                    index += 2;
                }
                "enchant" => {
                    let enchant = positive(args.get(index + 1).context("enchant needs an id")?)?;
                    let level = nonnegative(args.get(index + 2).context("enchant needs a level")?)?;
                    check(level <= 4, "Enchant level is bounded 0..4")?;
                    enchants.push((enchant, level));
                    index += 3;
                }
                _ => bail!(
                    "Unknown /epiphany field {}; use refine or enchant",
                    args[index]
                ),
            }
        }
        check(
            refine <= 5 && enchants.len() <= 4,
            "Refine is bounded 0..5 and an epiphany holds at most 4 ending effects",
        )?;
        self.economic_tx(|| {
            check(
                self.instance_inventory_count(true)? < 20000,
                "Instance inventory limit exceeded",
            )?;
            let data = self.insert_equipment_instance(id, refine, &enchants)?;
            let reply = format!(
                "Granted epiphany {id} refine {refine} with {} ending effects as uid {}.",
                enchants.len(),
                data["uid"]
            );
            Ok((
                reply,
                self.batch(vec![
                    self.r("SC_EQUIPMENT_ADD_NTF", json!({"data":[data]}))?,
                ])?,
            ))
        })
    }

    /// `/implement <sub_equipment_id> [refine <0-5>]`
    pub(super) fn console_implement(&self, args: &[&str]) -> Result<(String, Vec<Envelope>)> {
        check(
            !args.is_empty() && args.len() <= 3,
            "Use /implement <id> [refine <0-5>]",
        )?;
        let id = positive(args[0])?;
        let mut refine = 0;
        let mut index = 1;
        while index < args.len() {
            match args[index] {
                "refine" => {
                    refine = positive(args.get(index + 1).context("refine needs a value")?)?;
                    index += 2;
                }
                _ => bail!("Unknown /implement field {}; use refine", args[index]),
            }
        }
        ensure!(
            self.content
                .row("economy", "p_subequipmenttable", id)
                .is_some(),
            "ID {id} is not an implement (sub equipment) template"
        );
        check(refine <= 5, "Implement refine is bounded 0..5")?;
        self.economic_tx(|| {
            check(
                self.instance_inventory_count(true)? < 20000,
                "Instance inventory limit exceeded",
            )?;
            let data = self.insert_equipment_instance(id, refine, &[])?;
            let reply = format!(
                "Granted implement {id} refine {refine} as uid {}.",
                data["uid"]
            );
            Ok((
                reply,
                self.batch(vec![
                    self.r("SC_EQUIPMENT_ADD_NTF", json!({"data":[data]}))?,
                ])?,
            ))
        })
    }

    /// `/suit <suit_id> [max|all]` — default grants the highest-tier piece per slot.
    pub(super) fn console_suit(&self, args: &[&str]) -> Result<(String, Vec<Envelope>)> {
        check(
            !args.is_empty() && args.len() <= 2,
            "Use /suit <suit_id> [max|all]",
        )?;
        let suit = positive(args[0])?;
        let mode = args.get(1).copied().unwrap_or("max");
        check(
            mode == "max" || mode == "all",
            "Suit mode must be max or all",
        )?;
        let rows = self
            .content
            .table("economy", "p_subequipmenttable")
            .iter()
            .filter(|r| i(r, "SuitID") == suit)
            .collect::<Vec<_>>();
        check(!rows.is_empty(), "Suit {suit} has no authored pieces")?;
        let pieces = if mode == "max" {
            let mut best = std::collections::BTreeMap::new();
            for r in rows {
                let slot = i(r, "Slot");
                let id = i(r, "ID");
                if best.get(&slot).is_none_or(|v| id > *v) {
                    best.insert(slot, id);
                }
            }
            best.into_values().collect::<Vec<_>>()
        } else {
            rows.iter().map(|r| i(r, "ID")).collect()
        };
        check(pieces.len() <= 128, "Suit grant exceeds bound")?;
        self.economic_tx(|| {
            let held = self.instance_inventory_count(true)?;
            check(
                held + pieces.len() as i64 <= 20000,
                "Instance inventory limit exceeded",
            )?;
            let mut added = Vec::new();
            for &id in &pieces {
                added.push(self.insert_equipment_instance(id, 0, &[])?);
            }
            let reply = format!(
                "Granted suit {suit} ({mode}): {} implement pieces {}.",
                pieces.len(),
                added
                    .iter()
                    .map(|d| d["uid"].to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            Ok((
                reply,
                self.batch(vec![self.r("SC_EQUIPMENT_ADD_NTF", json!({"data":added}))?])?,
            ))
        })
    }

    /// Profile summary for the web GM console overview page.
    pub(super) fn console_overview(&self) -> Result<Value> {
        let characters = self.characters()?.iter().map(|c| json!({"inst":i(c,"inst_id"),"id":i(c,"character_id"),"level":i(c,"level"),"break":i(c,"break_level")})).collect::<Vec<_>>();
        let wallet = query(
            self.db()?,
            "SELECT type,amount FROM qy_wallet WHERE role=?1 ORDER BY type",
            [self.role()?],
        )?
        .iter()
        .map(|r| json!({"type":i(r,"type"),"amount":i(r,"amount")}))
        .collect::<Vec<_>>();
        let inventory = query(self.db()?, "SELECT item,count FROM offline_inventory WHERE role=?1 AND count>0 ORDER BY count DESC LIMIT 500", [self.role()?])?.iter().map(|r| json!({"item":i(r,"item"),"count":i(r,"count")})).collect::<Vec<_>>();
        let progress = query(
            self.db()?,
            "SELECT level,exp,world FROM qy_progression WHERE role=?1",
            [self.role()?],
        )?
        .first()
        .cloned()
        .unwrap_or(json!({}));
        Ok(json!({
            "username": self.account.as_ref().map(|a|a.username.clone()).unwrap_or_default(),
            "progress": progress,
            "characters": characters,
            "wallet": wallet,
            "inventory": inventory,
            "equipment_instances": self.instances(true)?.len(),
            "motive_instances": self.instances(false)?.len(),
            "gacha_reserve": self.overflow()?.len(),
        }))
    }
}

/// Runs a GM console overview read against an offline profile.
pub fn console_overview(
    accounts: Arc<Accounts>,
    content: Arc<Content>,
    account: Account,
) -> Result<Value> {
    let mut game = Game::new(
        accounts.clone(),
        content,
        Arc::new(tokio::sync::Semaphore::new(1)),
    );
    game.db = Some(accounts.profile(&account)?);
    game.account = Some(account);
    game.phase = Phase::Account;
    game.initialize_economy()?;
    game.console_overview()
}
