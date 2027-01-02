use super::economy::{check, numbers};
use super::*;
use rusqlite::params;

// Numeric semantics recovered from the client `DataEnumTypeConfig` table in the
// matching build's decompiled Lua (not local server enum names):
//   DungeonLimitType: None = 1, Week = 2, Day = 3
//   DungeonRewardMethod: Direct = 1, Interact = 2
//   DungeonType.Week = 2 (disables continuous runs)
//   EnmDungeonsGroupState: EDGS_DEFAULT = 0, EDGS_ACTIVATE = 1, EDGS_UNLOCK = 2
const LIMIT_WEEK: i64 = 2;
const LIMIT_DAY: i64 = 3;
const TYPE_WEEK: i64 = 2;

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}
pub(super) fn week_start(day: &str) -> Result<String> {
    let y: i64 = day[0..4].parse()?;
    let m: i64 = day[4..6].parse()?;
    let d: i64 = day[6..8].parse()?;
    let days = days_from_civil(y, m, d);
    // 1970-01-01 (day 0) was a Thursday; Monday-start week begins 3 days earlier.
    let monday = days - (days + 3).rem_euclid(7);
    let (y, m, d) = civil_from_days(monday);
    Ok(format!("{y:04}{m:02}{d:02}"))
}

impl Game {
    fn dungeon_row(&self, id: i64) -> Option<&Value> {
        self.content
            .row("dungeons", "p_repeatabledungeonstable", id)
    }
    fn dungeon_type(&self, id: i64) -> Option<&Value> {
        self.content.row("dungeons", "p_dungeonstypetable", id)
    }
    fn dungeon_group(&self, id: i64) -> Option<&Value> {
        self.content
            .row("dungeons", "p_repeatabledungeonsgrouptable", id)
    }
    fn dungeon_hidden_group(&self, id: i64) -> bool {
        self.content
            .table("dungeons", "c_repeatabledungeonsgrouptable")
            .iter()
            .any(|r| i(r, "ID") == id && flag(r, "bHidden"))
    }
    fn dungeon_day(&self) -> Result<String> {
        let offset = i(self.content.domain("events_policy"), "reset_offset_minutes");
        Ok(super::gacha::day(crate::now() as i64, offset))
    }
    fn dungeon_period(&self, limit_type: i64) -> Result<String> {
        let day = self.dungeon_day()?;
        if limit_type == LIMIT_WEEK {
            week_start(&day)
        } else {
            Ok(day)
        }
    }
    fn dungeon_limit_period(&self, type_row: &Value) -> Result<Option<(i64, i64)>> {
        let limit_type = i(type_row, "LimitType");
        if limit_type == LIMIT_WEEK || limit_type == LIMIT_DAY {
            Ok(Some((limit_type, i(type_row, "LimitParam"))))
        } else {
            Ok(None)
        }
    }
    fn dungeon_used(&self, type_id: i64, limit_type: i64) -> Result<i64> {
        let period = self.dungeon_period(limit_type)?;
        Ok(query(
            self.db()?,
            "SELECT count FROM qy_dungeon_type_count WHERE role=?1 AND type=?2 AND period=?3",
            params![self.role()?, type_id, period],
        )?
        .first()
        .map_or(0, |r| i(r, "count")))
    }
    fn dungeon_remaining_for(&self, type_id: i64, type_row: &Value) -> Result<i64> {
        let Some((limit_type, limit)) = self.dungeon_limit_period(type_row)? else {
            return Ok(0);
        };
        Ok((limit - self.dungeon_used(type_id, limit_type)?).max(0))
    }
    fn dungeon_max_continuous(&self, type_row: &Value, remaining: i64) -> Result<i64> {
        if i(type_row, "Type") == TYPE_WEEK {
            return Ok(1);
        }
        let limit_type = i(type_row, "LimitType");
        if limit_type == LIMIT_WEEK || limit_type == LIMIT_DAY {
            return Ok(remaining.clamp(1, 100));
        }
        let configured = i(type_row, "MaxContinuousTimes");
        Ok(if configured > 0 {
            configured.min(100)
        } else {
            1
        })
    }
    pub(super) fn dungeon_finish_count(&self, dungeon: i64) -> Result<i64> {
        Ok(query(
            self.db()?,
            "SELECT count FROM qy_dungeon_finish WHERE role=?1 AND dungeon=?2",
            params![self.role()?, dungeon],
        )?
        .first()
        .map_or(0, |r| i(r, "count")))
    }
    fn dungeon_group_state(&self, group_id: i64) -> Result<i64> {
        if let Some(row) = query(
            self.db()?,
            "SELECT state FROM qy_dungeon_group WHERE role=?1 AND group_id=?2",
            params![self.role()?, group_id],
        )?
        .first()
        {
            return Ok(i(row, "state"));
        }
        let Some(group) = self.dungeon_group(group_id) else {
            return Ok(0);
        };
        if flag(group, "bAutoUnlock") {
            return Ok(2);
        }
        // Hidden world dungeon groups without an authored unlock condition
        // (the world-level boss list) are treated as open by this local policy.
        if self.dungeon_hidden_group(group_id) && i(group, "UnlockCondition") == 0 {
            return Ok(2);
        }
        Ok(0)
    }
    fn dungeon_group_unlocked(&self, group_id: i64) -> Result<bool> {
        if self.dungeon_group(group_id).is_none() {
            return Ok(true);
        }
        Ok(self.dungeon_group_state(group_id)? == 2)
    }
    fn dungeon_drops(&self, row: &Value) -> Vec<i64> {
        numbers(row, "RewardDrop")
    }
    fn dungeon_reward_selection(&self, row: &Value, requested: i64) -> Result<Option<i64>> {
        let drops = self.dungeon_drops(row);
        if requested == 0 {
            return Ok(drops.first().copied());
        }
        check(
            drops.contains(&requested),
            "Unknown dungeon reward selection",
        )?;
        Ok(Some(requested))
    }
    fn charge_stamina(&self, cost: i64, out: &mut Vec<Envelope>) -> Result<()> {
        if cost <= 0 {
            return Ok(());
        }
        self.energy()?;
        let role = self.role()?;
        let capacity = self.energy_constant("StaminaRegenMax")?;
        let current: i64 =
            self.db()?
                .query_row("SELECT stamina FROM qy_energy WHERE role=?1", [role], |r| {
                    r.get(0)
                })?;
        check(current >= cost, "Not enough stamina")?;
        let now = i64::try_from(crate::now())?;
        self.db()?.execute(
            "UPDATE qy_energy SET stamina=stamina-?1,anchor=CASE WHEN stamina>=?2 THEN ?3 ELSE anchor END WHERE role=?4",
            params![cost, capacity, now, role],
        )?;
        out.push(self.r(
            "SC_PLAYER_ATTR_UPDATE_NTF",
            json!({"update_attrs":self.energy()?.1}),
        )?);
        Ok(())
    }
    fn dungeon_start(
        &self,
        dungeon_id: i64,
        requested_drop: i64,
        requested_times: i64,
        out: &mut Vec<Envelope>,
    ) -> Result<i32> {
        let Some(row) = self.dungeon_row(dungeon_id) else {
            return self.catalog().code("ENM_TEXT_DUNGEONS_TYPE_WRONG");
        };
        let type_id = i(row, "DungeonTypeID");
        let Some(type_row) = self.dungeon_type(type_id) else {
            return self.catalog().code("ENM_TEXT_DUNGEONS_TYPE_WRONG");
        };
        if !self.dungeon_group_unlocked(i(row, "DungeonGroupID"))? {
            return self.catalog().code("ENM_TEXT_DUNGEONS_GROUP_INVALID");
        }
        let drop = match self.dungeon_reward_selection(row, requested_drop) {
            Ok(v) => v.unwrap_or(0),
            Err(_) => {
                return self
                    .catalog()
                    .code("ENM_TEXT_DUNGEONS_SELECT_REWARD_INVALID");
            }
        };
        if let Some(active) = query(
            self.db()?,
            "SELECT dungeon FROM qy_dungeon_active WHERE role=?1",
            [self.role()?],
        )?
        .first()
        {
            if i(active, "dungeon") == dungeon_id {
                return Ok(0);
            }
            return self.catalog().code("ENM_TEXT_DUNGEONS_IN");
        }
        let remaining = self.dungeon_remaining_for(type_id, type_row)?;
        let max_times = self.dungeon_max_continuous(type_row, remaining)?;
        let continuous = requested_times.max(1).min(max_times);
        if continuous > remaining && self.dungeon_limit_period(type_row)?.is_some() {
            return self.catalog().code("ENM_TEXT_DUNGEONS_COUNT_MAX");
        }
        let cost = i(type_row, "VitalityCost")
            .checked_mul(continuous)
            .context("Dungeon stamina cost overflow")?;
        if let Err(e) = self.charge_stamina(cost, out) {
            if e.downcast_ref::<super::economy::RuleViolation>().is_some() {
                return self.catalog().code("ENM_TEXT_STAMINA_NOT_ENOUGH");
            }
            return Err(e);
        }
        let play_id = ((crate::now() as i64 % 4_000_000_000) * 1000 + self.role()? % 1000)
            .clamp(1, 4_294_967_295);
        self.db()?.execute(
            "INSERT INTO qy_dungeon_active VALUES(?1,?2,?3,?4,0,?5,?6)",
            params![
                self.role()?,
                dungeon_id,
                drop,
                continuous,
                play_id,
                crate::now() as i64
            ],
        )?;
        self.db()?.execute(
            "INSERT INTO qy_dungeon_select VALUES(?1,?2,?3,?4) ON CONFLICT(role,dungeon) DO UPDATE SET drop_id=excluded.drop_id,continuous=excluded.continuous",
            params![self.role()?, dungeon_id, drop, continuous],
        )?;
        Ok(0)
    }
    fn dungeon_roll(&self, role: i64, drop: i64, group: i64, span: i64) -> i64 {
        if span <= 1 {
            return 0;
        }
        let mut x = (role as u64)
            ^ ((drop as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
            ^ ((group as u64) << 21)
            ^ (crate::now() << 13);
        x ^= x >> 33;
        x = x.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
        x ^= x >> 33;
        (x % span as u64) as i64
    }
    // FixedDrop rows in P_DropTable_System take precedence. Dungeons whose
    // reward lives only in the authored legacy S_DropTable reference resolve
    // Odds/Weight rows there; drops without any authored reward rows are
    // reported as unavailable instead of inventing items.
    fn dungeon_reward_pairs(&self, drop: i64) -> Result<Vec<(i64, i64)>> {
        if drop <= 0 {
            return Ok(vec![]);
        }
        let system = self.content.row("economy", "p_droptable_system", drop);
        if system
            .is_some_and(|r| !rows(r, "FixedDrop").is_empty() && rows(r, "SubDrops").is_empty())
        {
            return self.fixed_drop(drop);
        }
        let source_rows: Vec<&Value> = self
            .content
            .table("dungeons", "s_droptable")
            .iter()
            .filter(|r| i(r, "DropID") == drop)
            .collect();
        if source_rows.is_empty() {
            tracing::warn!(event = "DUNGEON_REWARD_UNAVAILABLE", drop);
            return Ok(vec![]);
        }
        let role = self.role()?;
        let mut totals = std::collections::BTreeMap::<i64, i64>::new();
        let mut weighted = std::collections::BTreeMap::<i64, Vec<&Value>>::new();
        for row in source_rows {
            let weight = row.get("Weight").and_then(Value::as_i64).unwrap_or(0);
            let odds = row.get("Odds").and_then(Value::as_i64).unwrap_or(0);
            if weight > 0 {
                weighted.entry(i(row, "GroupID")).or_default().push(row);
                continue;
            }
            let item = i(row, "ItemID");
            let count = i(row, "ItemCount");
            if item <= 0 || count <= 0 {
                continue;
            }
            let granted = if odds >= 10_000 {
                true
            } else if odds > 0 {
                self.dungeon_roll(role, drop, i(row, "GroupID"), 10_000) < odds
            } else {
                false
            };
            if granted {
                *totals.entry(item).or_default() += count;
            }
        }
        for (group, list) in weighted {
            let total: i64 = list
                .iter()
                .map(|r| r.get("Weight").and_then(Value::as_i64).unwrap_or(0))
                .sum();
            if total <= 0 {
                continue;
            }
            let mut ticket = self.dungeon_roll(role, drop, group, total);
            for row in list {
                let weight = row.get("Weight").and_then(Value::as_i64).unwrap_or(0);
                let item = i(row, "ItemID");
                let count = i(row, "ItemCount");
                if ticket < weight {
                    if item > 0 && count > 0 {
                        *totals.entry(item).or_default() += count;
                    }
                    break;
                }
                ticket -= weight;
            }
        }
        Ok(totals.into_iter().collect())
    }
    fn dungeon_rewards(
        &self,
        source: &str,
        drop: i64,
        multiplier: i64,
        reason: i32,
        out: &mut Vec<Envelope>,
    ) -> Result<Vec<Value>> {
        if drop <= 0 {
            return Ok(vec![]);
        }
        let mut pairs = self
            .dungeon_reward_pairs(drop)?
            .into_iter()
            .map(|(item, count)| {
                Ok((
                    item,
                    count
                        .checked_mul(multiplier)
                        .context("Dungeon reward overflow")?,
                ))
            })
            .collect::<Result<Vec<(i64, i64)>>>()?;
        for pair in &mut pairs {
            let definition = self
                .content
                .item(pair.0)
                .context("Dungeon reward item is unavailable")?;
            // Unique non-auto-use items at their holding limit are skipped on
            // repeat clears instead of failing the whole settlement.
            if !flag(definition, "AutoUse") && i(definition, "UseType") == 0 {
                let limit = i(definition, "HoldLimit");
                let room = (limit - self.stack(pair.0)?).max(0);
                pair.1 = pair.1.min(room);
            }
            check(
                (0..=1_000_000).contains(&pair.1),
                "Dungeon reward quantity outside bound",
            )?;
        }
        pairs.retain(|(_, count)| *count > 0);
        out.extend(self.grant_assets(&pairs, source, reason)?);
        Ok(pairs
            .into_iter()
            .map(|(item_id, item_num)| {
                json!({"item_id":item_id,"item_num":item_num,"is_new":false,"expire_time":0})
            })
            .collect())
    }
    fn dungeon_type_counts(&self, type_id: i64, type_row: &Value) -> Result<Value> {
        let mut v = json!({"type_instance":type_id});
        match self.dungeon_limit_period(type_row)? {
            Some((LIMIT_DAY, _)) => {
                v["count_day"] = json!(self.dungeon_used(type_id, LIMIT_DAY)?);
            }
            Some((LIMIT_WEEK, _)) => {
                v["count_week"] = json!(self.dungeon_used(type_id, LIMIT_WEEK)?);
            }
            _ => {}
        }
        Ok(v)
    }
    fn dungeon_full_data(&self) -> Result<Value> {
        let role = self.role()?;
        let dungeons_list: Vec<_> = query(
            self.db()?,
            "SELECT dungeon,count FROM qy_dungeon_finish WHERE role=?1 AND count>0 ORDER BY dungeon",
            [role],
        )?
        .into_iter()
        .map(|r| json!({"id":i(&r,"dungeon"),"count":i(&r,"count")}))
        .collect();
        let mut type_instance_data = Vec::new();
        for row in self.content.table("dungeons", "p_dungeonstypetable") {
            if self.dungeon_limit_period(row)?.is_some() {
                type_instance_data.push(self.dungeon_type_counts(i(row, "ID"), row)?);
            }
        }
        let mut group_state_data = Vec::new();
        for row in self
            .content
            .table("dungeons", "p_repeatabledungeonsgrouptable")
        {
            let id = i(row, "ID");
            group_state_data
                .push(json!({"dungeons_group_id":id,"state":self.dungeon_group_state(id)?}));
        }
        let select_reward_data: Vec<_> = query(
            self.db()?,
            "SELECT dungeon,drop_id,continuous FROM qy_dungeon_select WHERE role=?1 ORDER BY dungeon",
            [role],
        )?
        .into_iter()
        .map(|r| {
            json!({"dungeons_id":i(&r,"dungeon"),"select_drop_id":i(&r,"drop_id"),"continuous_times":i(&r,"continuous")})
        })
        .collect();
        Ok(json!({
            "common_data":{"type_instance_data":type_instance_data,"dungeons_list":dungeons_list},
            "horde_data":{"horde_list":[]},
            "wait_reward_data":{"list":[]},
            "group_state_data":{"list":group_state_data},
            "select_reward_data":{"list":select_reward_data}
        }))
    }
    pub(super) fn dungeons(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let id = i(r, "dungeons_id");
        let out = match name {
            "CS_DUNGEONS_FULL_DATA" => {
                vec![self.r(
                    "SC_DUNGEONS_FULL_DATA",
                    json!({"result":0,"data":self.dungeon_full_data()?}),
                )?]
            }
            "CS_DUNGEONS_ENTER" => {
                let mut out = Vec::new();
                let result = self.economic_tx(|| {
                    let result =
                        self.dungeon_start(id, i(r, "reward_select_drop_id"), i(r, "continuous_times"), &mut out)?;
                    Ok(result)
                })?;
                let continuous = if result == 0 {
                    query(
                        self.db()?,
                        "SELECT continuous FROM qy_dungeon_active WHERE role=?1 AND dungeon=?2",
                        params![self.role()?, id],
                    )?
                    .first()
                    .map_or(1, |a| i(a, "continuous"))
                } else if i(r, "continuous_times") > 0 {
                    i(r, "continuous_times")
                } else {
                    1
                };
                let mut replies = out;
                replies.insert(
                    0,
                    self.r(
                        "SC_DUNGEONS_ENTER",
                        json!({"result":result,"dungeons_id":id,"continuous_times":continuous}),
                    )?,
                );
                replies
            }
            "CS_DUNGEONS_FINISH" => {
                let victory = flag(r, "victory");
                let active = query(
                    self.db()?,
                    "SELECT dungeon,drop_id,continuous,play_id FROM qy_dungeon_active WHERE role=?1",
                    [self.role()?],
                )?
                .into_iter()
                .next();
                let Some(active) = active else {
                    return Ok(Some(vec![self.r(
                        "SC_DUNGEONS_FINISH",
                        json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_NOT_IN")?}),
                    )?]));
                };
                if i(&active, "dungeon") != id {
                    return Ok(Some(vec![self.r(
                        "SC_DUNGEONS_FINISH",
                        json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_NOT_IN")?}),
                    )?]));
                }
                let Some(row) = self.dungeon_row(id) else {
                    return Ok(Some(vec![self.r(
                        "SC_DUNGEONS_FINISH",
                        json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_TYPE_WRONG")?}),
                    )?]));
                };
                let type_id = i(row, "DungeonTypeID");
                let Some(type_row) = self.dungeon_type(type_id) else {
                    return Ok(Some(vec![self.r(
                        "SC_DUNGEONS_FINISH",
                        json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_TYPE_WRONG")?}),
                    )?]));
                };
                let continuous = i(&active, "continuous");
                let before = i(&self.level()?, "team_level");
                if !victory {
                    self.db()?.execute(
                        "DELETE FROM qy_dungeon_active WHERE role=?1",
                        [self.role()?],
                    )?;
                    let remaining = self.dungeon_remaining_for(type_id, type_row)?;
                    return Ok(Some(vec![self.r(
                        "SC_DUNGEONS_FINISH",
                        json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_FAIL")?,"reward_list":[],"team_lv_before":before,"team_lv_after":before,"continuous_times":continuous,"remain_count":remaining}),
                    )?]));
                }
                let result = self.economic_tx(|| {
                    let prior = self.dungeon_finish_count(id)?;
                    let mut rewards = Vec::new();
                    let mut changes = Vec::new();
                    let reason =
                        self.content.enum_value("EnmItemReason", "ENM_ITEM_CHANGE_DUNGEONS_END")?;
                    let drop = if i(&active, "drop_id") > 0 {
                        i(&active, "drop_id")
                    } else {
                        self.dungeon_drops(row).first().copied().unwrap_or(0)
                    };
                    let source = format!("dungeon:{id}:{}", i(&active, "play_id"));
                    rewards.extend(self.dungeon_rewards(
                        &source,
                        drop,
                        continuous,
                        reason,
                        &mut changes,
                    )?);
                    let first_pass = i(row, "FirstPassRewardDrop");
                    if prior == 0 && first_pass > 0 {
                        rewards.extend(self.dungeon_rewards(
                            &format!("{source}:first-pass"),
                            first_pass,
                            1,
                            reason,
                            &mut changes,
                        )?);
                    }
                    self.db()?.execute(
                        "INSERT INTO qy_dungeon_finish VALUES(?1,?2,?3) ON CONFLICT(role,dungeon) DO UPDATE SET count=count+excluded.count",
                        params![self.role()?, id, continuous],
                    )?;
                    if let Some((limit_type, _)) = self.dungeon_limit_period(type_row)? {
                        let period = self.dungeon_period(limit_type)?;
                        self.db()?.execute(
                            "INSERT INTO qy_dungeon_type_count VALUES(?1,?2,?3,?4) ON CONFLICT(role,type,period) DO UPDATE SET count=count+excluded.count",
                            params![self.role()?, type_id, period, continuous],
                        )?;
                    }
                    self.db()?.execute(
                        "DELETE FROM qy_dungeon_active WHERE role=?1",
                        [self.role()?],
                    )?;
                    Ok((rewards, changes))
                });
                match result {
                    Ok((rewards, changes)) => {
                        let after = i(&self.level()?, "team_level");
                        let remaining = self.dungeon_remaining_for(type_id, type_row)?;
                        let new_count = self.dungeon_finish_count(id)?;
                        let mut replies = vec![self.r(
                            "SC_DUNGEONS_FINISH",
                            json!({"result":0,"reward_list":rewards,"team_lv_before":before,"team_lv_after":after,"continuous_times":continuous,"remain_count":remaining}),
                        )?];
                        replies.extend(changes);
                        let mut ntf = json!({"info":[],"finish_count":[{"id":id,"count":new_count}]});
                        if self.dungeon_limit_period(type_row)?.is_some() {
                            ntf["info"] = json!([self.dungeon_type_counts(type_id, type_row)?]);
                        }
                        replies.push(self.r("SC_DUNGEONS_DATA_NTF", ntf)?);
                        replies
                    }
                    Err(e) if e.downcast_ref::<super::economy::RuleViolation>().is_some() => {
                        vec![self.r(
                            "SC_DUNGEONS_FINISH",
                            json!({"result":self.invalid()?}),
                        )?]
                    }
                    Err(e) => return Err(e),
                }
            }
            "CS_DUNGEONS_ENTER_ALREADY" => {
                if let Some(active) = query(
                    self.db()?,
                    "SELECT dungeon,battle_progress,play_id,continuous FROM qy_dungeon_active WHERE role=?1",
                    [self.role()?],
                )?
                .first()
                {
                    vec![self.r(
                        "SC_DUNGEONS_ENTER_ALREADY",
                        json!({"result":0,"cur_system":self.content.enum_value("EnmDungeonsSystemType","EST_DUNGEONS")?,"dungeons_info":{"dungeons_id":i(active,"dungeon"),"battle_id":i(active,"battle_progress"),"play_id":i(active,"play_id"),"continuous_times":i(active,"continuous")}}),
                    )?]
                } else if let Some(active) = query(
                    self.db()?,
                    "SELECT abyss,layer,room,play_id FROM qy_abyss_active WHERE role=?1",
                    [self.role()?],
                )?
                .first()
                {
                    let finish: Vec<_> = query(
                        self.db()?,
                        "SELECT finish_time FROM qy_abyss_room WHERE role=?1 AND abyss=?2 AND layer=?3 ORDER BY room_index",
                        params![self.role()?,i(active,"abyss"),i(active,"layer")],
                    )?
                    .iter()
                    .map(|r| json!(i(r, "finish_time")))
                    .collect();
                    vec![self.r(
                        "SC_DUNGEONS_ENTER_ALREADY",
                        json!({"result":0,"cur_system":self.content.enum_value("EnmDungeonsSystemType","EST_ABYSS")?,"abyss_info":{"abyss_id":i(active,"abyss"),"layer":i(active,"layer"),"room":i(active,"room"),"finish_time":finish,"play_id":i(active,"play_id")}}),
                    )?]
                } else {
                    vec![self.r(
                        "SC_DUNGEONS_ENTER_ALREADY",
                        json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_NOT_IN")?,"cur_system":self.content.enum_value("EnmDungeonsSystemType","EST_INVALID")?}),
                    )?]
                }
            }
            "CS_DUNGEONS_CURRENT_DATA" => {
                let info = &r["info"];
                let dungeon_id = i(info, "dungeons_id");
                let battle = i(info, "battle_id");
                let active = query(
                    self.db()?,
                    "SELECT dungeon,continuous,play_id FROM qy_dungeon_active WHERE role=?1",
                    [self.role()?],
                )?
                .into_iter()
                .next();
                let response = match active {
                    Some(active) if i(&active, "dungeon") == dungeon_id => {
                        let Some(row) = self.dungeon_row(dungeon_id) else {
                            return Ok(Some(vec![self.r(
                                "SC_DUNGEONS_CURRENT_DATA",
                                json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_TYPE_WRONG")?}),
                            )?]));
                        };
                        let battles = numbers(row, "BattleID").len() as i64;
                        if battle < 0 || battle > battles {
                            json!({"result":self.invalid()?})
                        } else {
                            self.db()?.execute(
                                "UPDATE qy_dungeon_active SET battle_progress=?1 WHERE role=?2",
                                params![battle, self.role()?],
                            )?;
                            json!({"result":0,"info":{"dungeons_id":dungeon_id,"battle_id":battle,"play_id":i(&active,"play_id"),"continuous_times":i(&active,"continuous")}})
                        }
                    }
                    _ => json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_NOT_IN")?}),
                };
                vec![self.r("SC_DUNGEONS_CURRENT_DATA", response)?]
            }
            "CS_DUNGEONS_SELECT_REWARD_REQ" => {
                let Some(row) = self.dungeon_row(id) else {
                    return Ok(Some(vec![self.r(
                        "SC_DUNGEONS_SELECT_REWARD_RSP",
                        json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_TYPE_WRONG")?}),
                    )?]));
                };
                let drop = i(r, "select_drop_id");
                if drop != 0 && !self.dungeon_drops(row).contains(&drop) {
                    return Ok(Some(vec![self.r(
                        "SC_DUNGEONS_SELECT_REWARD_RSP",
                        json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_SELECT_REWARD_INVALID")?}),
                    )?]));
                }
                let continuous = i(r, "continuous_times").clamp(1, 100);
                self.db()?.execute(
                    "INSERT INTO qy_dungeon_select VALUES(?1,?2,?3,?4) ON CONFLICT(role,dungeon) DO UPDATE SET drop_id=excluded.drop_id,continuous=excluded.continuous",
                    params![self.role()?, id, drop, continuous],
                )?;
                vec![self.r(
                    "SC_DUNGEONS_SELECT_REWARD_RSP",
                    json!({"result":0,"dungeons_id":id,"select_drop_id":drop,"continuous_times":continuous}),
                )?]
            }
            "CS_DUNGEONS_SWEEP_REQ" => {
                let count = i(r, "count");
                let mut out = Vec::new();
                let result = self.economic_tx(|| {
                    if !(1..=100).contains(&count) {
                        return Ok(json!({"result":self.invalid()?,"dungeons_id":id,"reward_list":[]}));
                    }
                    let Some(row) = self.dungeon_row(id) else {
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_TYPE_WRONG")?,"dungeons_id":id,"reward_list":[]}));
                    };
                    if self.dungeon_finish_count(id)? <= 0 {
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_SWEEP_NOT_FIRST_PASS")?,"dungeons_id":id,"reward_list":[]}));
                    }
                    let type_id = i(row, "DungeonTypeID");
                    let Some(type_row) = self.dungeon_type(type_id) else {
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_TYPE_WRONG")?,"dungeons_id":id,"reward_list":[]}));
                    };
                    let remaining = self.dungeon_remaining_for(type_id, type_row)?;
                    if self.dungeon_limit_period(type_row)?.is_some() && count > remaining {
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_SWEEP_COUNT_NOT_ENOUGH")?,"dungeons_id":id,"reward_list":[]}));
                    }
                    let cost = i(type_row, "VitalityCost")
                        .checked_mul(count)
                        .context("Sweep stamina overflow")?;
                    if self.charge_stamina(cost, &mut out).is_err() {
                        out.clear();
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_STAMINA_NOT_ENOUGH")?,"dungeons_id":id,"reward_list":[]}));
                    }
                    let mut changes = Vec::new();
                    let reason =
                        self.content.enum_value("EnmItemReason", "ENM_ITEM_CHANGE_DUNGEONS_END")?;
                    let source = format!("dungeon-sweep:{id}:{}", crate::now());
                    let drop = self.dungeon_drops(row).first().copied().unwrap_or(0);
                    let rewards = self.dungeon_rewards(&source, drop, count, reason, &mut changes)?;
                    self.db()?.execute(
                        "INSERT INTO qy_dungeon_finish VALUES(?1,?2,?3) ON CONFLICT(role,dungeon) DO UPDATE SET count=count+excluded.count",
                        params![self.role()?, id, count],
                    )?;
                    if let Some((limit_type, _)) = self.dungeon_limit_period(type_row)? {
                        let period = self.dungeon_period(limit_type)?;
                        self.db()?.execute(
                            "INSERT INTO qy_dungeon_type_count VALUES(?1,?2,?3,?4) ON CONFLICT(role,type,period) DO UPDATE SET count=count+excluded.count",
                            params![self.role()?, type_id, period, count],
                        )?;
                    }
                    let remaining = self.dungeon_remaining_for(type_id, type_row)?;
                    out.extend(changes);
                    Ok(json!({"result":0,"dungeons_id":id,"remain_count":remaining,"reward_list":rewards}))
                });
                match result {
                    Ok(v) => {
                        let mut replies = vec![self.r("SC_DUNGEONS_SWEEP_RSP", v)?];
                        replies.extend(out);
                        replies
                    }
                    Err(e) if e.downcast_ref::<super::economy::RuleViolation>().is_some() => {
                        vec![self.r(
                            "SC_DUNGEONS_SWEEP_RSP",
                            json!({"result":self.invalid()?,"dungeons_id":id,"reward_list":[]}),
                        )?]
                    }
                    Err(e) => return Err(e),
                }
            }
            "CS_DUNGEONS_REPLAY" => {
                let row = self.dungeon_row(id);
                let Some(row) = row else {
                    return Ok(Some(vec![self.r(
                        "SC_DUNGEONS_REPLAY",
                        json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_TYPE_WRONG")?,"dungeons_id":id}),
                    )?]));
                };
                let previous = query(
                    self.db()?,
                    "SELECT drop_id,continuous FROM qy_dungeon_select WHERE role=?1 AND dungeon=?2",
                    params![self.role()?, id],
                )?
                .into_iter()
                .next();
                let (drop, continuous) = previous
                    .map(|v| (i(&v, "drop_id"), i(&v, "continuous")))
                    .unwrap_or((self.dungeon_drops(row).first().copied().unwrap_or(0), 1));
                let mut out = Vec::new();
                let result = self.economic_tx(|| self.dungeon_start(id, drop, continuous, &mut out))?;
                let play_id = if result == 0 {
                    query(
                        self.db()?,
                        "SELECT play_id FROM qy_dungeon_active WHERE role=?1 AND dungeon=?2",
                        params![self.role()?, id],
                    )?
                    .first()
                    .map_or(0, |a| i(a, "play_id"))
                } else {
                    0
                };
                let mut replies = out;
                replies.insert(
                    0,
                    self.r(
                        "SC_DUNGEONS_REPLAY",
                        json!({"result":result,"dungeons_id":id,"play_id":play_id}),
                    )?,
                );
                replies
            }
            "CS_DUNGEONS_GROUP_UNLOCK_REQ" => {
                let group = i(r, "dungeons_group_id");
                let reply = if self.dungeon_group(group).is_none() {
                    json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_GROUP_INVALID")?,"dungeons_group_id":group})
                } else if self.dungeon_group_state(group)? == 2 {
                    json!({"result":self.catalog().code("ENM_TEXT_DUNGEONS_GROUP_ALREADY_UNLOCK")?,"dungeons_group_id":group})
                } else {
                    self.db()?.execute(
                        "INSERT INTO qy_dungeon_group VALUES(?1,?2,2) ON CONFLICT(role,group_id) DO UPDATE SET state=2",
                        params![self.role()?, group],
                    )?;
                    json!({"result":0,"dungeons_group_id":group})
                };
                vec![self.r("SC_DUNGEONS_GROUP_UNLOCK_RSP", reply)?]
            }
            _ => return Ok(None),
        };
        Ok(Some(out))
    }
}
