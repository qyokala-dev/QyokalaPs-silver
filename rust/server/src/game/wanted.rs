use super::economy::{check, numbers};
use super::*;
use rusqlite::params;

impl Game {
    fn wanted_entry(&self, id: i64) -> Option<&Value> {
        self.content.row("wanted", "p_wantedposterentrytable", id)
    }
    fn wanted_poster(&self, id: i64) -> Option<&Value> {
        self.content.row("wanted", "p_wantedpostertable", id)
    }
    fn wanted_config_int(&self, key: &str) -> Option<i64> {
        self.content
            .table("wanted", "p_wantedposterconfig")
            .iter()
            .find(|r| r["Key"].as_str() == Some(key))
            .and_then(|r| {
                r["Value"]
                    .as_i64()
                    .or_else(|| r["Value"].as_str()?.parse().ok())
            })
    }
    fn wanted_day(&self) -> Result<String> {
        let offset = i(self.content.domain("events_policy"), "reset_offset_minutes");
        Ok(super::gacha::day(crate::now() as i64, offset))
    }
    fn wanted_week(&self) -> Result<String> {
        super::dungeons::week_start(&self.wanted_day()?)
    }
    fn wanted_code(&self, outcome: Result<()>) -> Result<i32> {
        match outcome {
            Ok(()) => Ok(0),
            Err(e) if e.downcast_ref::<super::economy::RuleViolation>().is_some() => self.invalid(),
            Err(e) => Err(e),
        }
    }
    pub(super) fn wanted_mode_two_entered(&self) -> Result<bool> {
        Ok(query(
            self.db()?,
            "SELECT entry,poster FROM qy_wanted_entry WHERE role=?1",
            [self.role()?],
        )?
        .iter()
        .any(|r| {
            self.wanted_poster(i(r, "poster"))
                .is_some_and(|p| i(p, "WantedMode") == 2)
        }))
    }
    fn wanted_play_id(&self) -> Result<i64> {
        Ok(
            ((crate::now() as i64 % 4_000_000_000) * 1000 + self.role()? % 1000)
                .clamp(1, 4_294_967_295),
        )
    }
    fn wanted_run(&self) -> Result<Option<Value>> {
        Ok(query(
            self.db()?,
            "SELECT * FROM qy_wanted_run WHERE role=?1",
            [self.role()?],
        )?
        .into_iter()
        .next())
    }
    fn wanted_switches(&self) -> Result<Vec<Value>> {
        let stored: std::collections::HashMap<i64, i64> = query(
            self.db()?,
            "SELECT id,value FROM qy_wanted_switch WHERE role=?1",
            [self.role()?],
        )?
        .into_iter()
        .map(|r| (i(&r, "id"), i(&r, "value")))
        .collect();
        let mut switches: Vec<Value> = self
            .content
            .table("wanted", "p_wpswitch")
            .iter()
            .map(|r| {
                let id = i(r, "ID");
                json!({"id":id,"value":stored.get(&id).copied().unwrap_or(0)})
            })
            .collect();
        switches.sort_by_key(|v| v["id"].as_i64().unwrap_or(0));
        Ok(switches)
    }
    fn wanted_choose_drops(&self, only: Option<i64>) -> Result<Vec<Value>> {
        let found = match only {
            Some(entry) => query(
                self.db()?,
                "SELECT entry,indexes FROM qy_wanted_choose_drop WHERE role=?1 AND entry=?2 ORDER BY entry",
                params![self.role()?, entry],
            )?,
            None => query(
                self.db()?,
                "SELECT entry,indexes FROM qy_wanted_choose_drop WHERE role=?1 ORDER BY entry",
                [self.role()?],
            )?,
        };
        found
            .iter()
            .map(|r| {
                let indexes: Vec<i64> = serde_json::from_str(
                    r["indexes"]
                        .as_str()
                        .context("Stored choose drop indexes invalid")?,
                )
                .context("Stored choose drop indexes invalid")?;
                Ok(json!({"entry_id":i(r, "entry"), "indexes":indexes}))
            })
            .collect()
    }
    fn wanted_credit_group(&self) -> Result<(i64, i64)> {
        let level = self.level()?;
        let world = i(&level, "world_level_cur").max(1);
        let rows = self.content.table("wanted", "p_wpcredittable");
        let selected = rows
            .iter()
            .filter(|r| i(r, "WorldLevel") <= world)
            .max_by_key(|r| i(r, "WorldLevel"))
            .or_else(|| rows.iter().max_by_key(|r| i(r, "WorldLevel")))
            .context("Wanted credit table is empty")?;
        Ok((i(selected, "ID"), i(selected, "CreditMaxWeek")))
    }
    fn wanted_credit_snapshot(&self) -> Result<(i64, i64, Vec<i64>, i64)> {
        let (group, max) = self.wanted_credit_group()?;
        let week = self.wanted_week()?;
        let credit = query(
            self.db()?,
            "SELECT credit FROM qy_wanted_credit WHERE role=?1 AND week=?2",
            params![self.role()?, week],
        )?
        .first()
        .map_or(0, |r| i(r, "credit"))
        .clamp(0, max);
        let claimed: Vec<i64> = query(
            self.db()?,
            "SELECT award FROM qy_wanted_credit_claim WHERE role=?1 AND week=?2 ORDER BY award",
            params![self.role()?, week],
        )?
        .iter()
        .map(|r| i(r, "award"))
        .collect();
        Ok((credit, max, claimed, group))
    }
    /// Adds earned weekly credit (capped to the current world-level weekly max)
    /// and pushes the authored `SC_WANTED_CREDIT_UPDATE_NTF`.
    pub(super) fn wanted_add_credit(
        &self,
        amount: i64,
        changes: &mut Vec<Envelope>,
    ) -> Result<i64> {
        let (credit, max, claimed, group) = self.wanted_credit_snapshot()?;
        let updated = credit
            .checked_add(amount.max(0))
            .context("Wanted credit overflow")?
            .min(max);
        let week = self.wanted_week()?;
        self.db()?.execute(
            "INSERT INTO qy_wanted_credit VALUES(?1,?2,?3) ON CONFLICT(role,week) DO UPDATE SET credit=excluded.credit",
            params![self.role()?, week, updated],
        )?;
        changes.push(self.r(
            "SC_WANTED_CREDIT_UPDATE_NTF",
            json!({"weekly_credit":updated,"credit_max_week":max,"credit_claimed":claimed,"credit_group_id":group}),
        )?);
        Ok(updated)
    }
    /// Adds membership-stamp talent points to every authored talent tree.
    pub(super) fn wanted_add_talent_points(
        &self,
        amount: i64,
        changes: &mut Vec<Envelope>,
    ) -> Result<i64> {
        let role = self.role()?;
        let mut total_remaining: i64 = 0;
        for tree in self.content.table("wanted", "p_wptalenttable") {
            let tree_id = i(tree, "ID");
            let (earned, used) = self.wanted_talent_state(tree_id)?;
            let updated = earned
                .checked_add(amount.max(0))
                .context("Talent point overflow")?;
            self.db()?.execute(
                "INSERT INTO qy_wanted_talent(role,tree,earned,used) VALUES(?1,?2,?3,0) ON CONFLICT(role,tree) DO UPDATE SET earned=excluded.earned",
                params![role, tree_id, updated],
            )?;
            let remaining = updated.saturating_sub(used);
            total_remaining = total_remaining
                .checked_add(remaining)
                .context("Talent point overflow")?;
            changes.push(self.r(
                "SC_WANTED_TALENT_POINT_NTF",
                json!({"talent_id":tree_id,"points":remaining,"points_used":used}),
            )?);
        }
        Ok(total_remaining)
    }
    pub(super) fn wanted_add_battle_pass(&self, season: i64, score: i64) -> Result<()> {
        if self
            .content
            .row("wanted", "p_wantedposterseasontable", season)
            .is_none()
        {
            return Ok(());
        }
        let role = self.role()?;
        let current = query(
            self.db()?,
            "SELECT score FROM qy_wanted_bp WHERE role=?1 AND season=?2",
            params![role, season],
        )?
        .first()
        .map_or(0, |r| i(r, "score"));
        let updated = current
            .checked_add(score.max(0))
            .context("Battle pass score overflow")?;
        self.db()?.execute(
            "INSERT INTO qy_wanted_bp VALUES(?1,?2,?3) ON CONFLICT(role,season) DO UPDATE SET score=excluded.score",
            params![role, season, updated],
        )?;
        Ok(())
    }
    fn wanted_talent_state(&self, tree: i64) -> Result<(i64, i64)> {
        Ok(query(
            self.db()?,
            "SELECT earned,used FROM qy_wanted_talent WHERE role=?1 AND tree=?2",
            params![self.role()?, tree],
        )?
        .first()
        .map_or((0, 0), |r| (i(r, "earned"), i(r, "used"))))
    }
    fn wanted_talent_nodes(&self, tree: i64) -> Result<Vec<i64>> {
        Ok(query(
            self.db()?,
            "SELECT node FROM qy_wanted_talent_node WHERE role=?1 AND tree=?2 ORDER BY node",
            params![self.role()?, tree],
        )?
        .iter()
        .map(|r| i(r, "node"))
        .collect())
    }
    fn wanted_talent_points(&self) -> Result<i64> {
        let mut total = 0;
        for tree in self.content.table("wanted", "p_wptalenttable") {
            let (earned, used) = self.wanted_talent_state(i(tree, "ID"))?;
            total += earned.saturating_sub(used);
        }
        Ok(total)
    }
    fn wanted_max_step(&self, route: i64) -> i64 {
        self.content
            .table("wanted", "p_wantedposterprocesstable")
            .iter()
            .filter(|r| i(r, "RouteID") == route)
            .map(|r| i(r, "StepCount"))
            .max()
            .unwrap_or(0)
    }
    fn wanted_process(&self, route: i64, step: i64) -> Option<&Value> {
        self.content
            .table("wanted", "p_wantedposterprocesstable")
            .iter()
            .find(|r| i(r, "RouteID") == route && i(r, "StepCount") == step)
    }
    /// Deterministically maps an authored step to one of the authored events of
    /// its `WantedEventType` group (the client tables do not carry the official
    /// per-step event roll; this local mapping uses the persisted play id).
    fn wanted_pick_event(&self, route: i64, step: i64, play_id: i64) -> Option<i64> {
        let process = self.wanted_process(route, step)?;
        let kind = i(process, "WantedEventType");
        let mut candidates: Vec<i64> = self
            .content
            .table("wanted", "p_wantedpostereventtable")
            .iter()
            .filter(|e| i(e, "WantedEventType") == kind)
            .map(|e| i(e, "ID"))
            .collect();
        candidates.sort_unstable();
        if candidates.is_empty() {
            return None;
        }
        let seed = (play_id as u64)
            .wrapping_mul(6364136223846793005)
            .wrapping_add((step as u64).wrapping_mul(1442695040888963407))
            .wrapping_add(kind as u64);
        let index = (seed >> 33) as usize % candidates.len();
        Some(candidates[index])
    }
    fn wanted_npc(&self, id: i64) -> Option<&Value> {
        self.content.row("wanted", "p_wantedposternpc", id)
    }
    fn wanted_event(&self, id: i64) -> Option<&Value> {
        self.content.row("wanted", "p_wantedpostereventtable", id)
    }
    fn wanted_build_npcs(
        &self,
        route: i64,
        step: i64,
        play_id: i64,
        event_id: i64,
        status: i64,
    ) -> Result<Vec<Value>> {
        let Some(event) = self.wanted_event(event_id) else {
            return Ok(Vec::new());
        };
        let door = i(event, "DoorNpcId");
        let mut ids: Vec<i64> = Vec::new();
        if status == 0 {
            for id in numbers(event, "StepStartAdd") {
                if self.wanted_npc(id).is_some() && !ids.contains(&id) {
                    ids.push(id);
                }
            }
        } else {
            for id in numbers(event, "EventFinishAward") {
                if self.wanted_npc(id).is_some() && !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        if door > 0 && self.wanted_npc(door).is_some() && !ids.contains(&door) {
            ids.push(door);
        }
        let next_event = self
            .wanted_pick_event(route, step + 1, play_id)
            .unwrap_or(event_id);
        Ok(ids
            .into_iter()
            .map(|id| {
                json!({
                    "id": id,
                    "event_to": if id == door { next_event } else { 0 },
                    "is_finish": false,
                    "narrative_id": 0
                })
            })
            .collect())
    }
    fn wanted_step_payload(&self, run: &Value, awards: Vec<Value>) -> Value {
        json!({
            "step": i(run, "step"),
            "status": i(run, "status"),
            "event_id": i(run, "event_id"),
            "award_list": awards,
            "unlimited_num": i(run, "unlimited")
        })
    }
    fn wanted_step_awards(&self, entry: i64, step: i64) -> Vec<(i64, i64)> {
        let Some(row) = self
            .content
            .table("wanted", "p_wantedposterstepcounttable")
            .iter()
            .find(|r| i(r, "EntryID") == entry && i(r, "StepCount") == step)
        else {
            return Vec::new();
        };
        Self::wanted_award_pairs(row)
    }
    fn wanted_award_pairs(row: &Value) -> Vec<(i64, i64)> {
        rows(row, "Award")
            .iter()
            .filter_map(|v| {
                let text = v.as_str()?;
                let (item, count) = text.split_once('=')?;
                Some((item.parse::<i64>().ok()?, count.parse::<i64>().ok()?))
            })
            .filter(|(item, count)| *item > 0 && *count > 0)
            .collect()
    }
    fn wanted_shop_goods(&self, shop_id: i64) -> Result<Option<Vec<(i64, i64, i64)>>> {
        let Some(shop) = self.content.row("wanted", "p_wantedpostershop", shop_id) else {
            return Ok(None);
        };
        let kind = i(shop, "Type");
        let mut goods = Vec::new();
        for param in rows(shop, "Param") {
            let Some(text) = param.as_str() else {
                continue;
            };
            let Some((group, take)) = text.split_once('=') else {
                continue;
            };
            let (Ok(group), Ok(take)) = (group.parse::<i64>(), take.parse::<i64>()) else {
                continue;
            };
            let mut group_rows: Vec<&Value> = self
                .content
                .table("wanted", "p_wpshop")
                .iter()
                .filter(|r| i(r, "ShopType") == kind && i(r, "Group") == group)
                .collect();
            group_rows.sort_by_key(|r| i(r, "ID"));
            for row in group_rows.into_iter().take(take.max(0) as usize) {
                goods.push((i(row, "ID"), i(row, "LimitNum"), i(row, "CostNum")));
            }
        }
        Ok(Some(goods))
    }
    fn wanted_shop_reply(&self, shop_id: i64) -> Result<Value> {
        let Some(goods) = self.wanted_shop_goods(shop_id)? else {
            return Ok(
                json!({"result":self.invalid()?,"shop":{"shop_id":shop_id,"goods_list":[]}}),
            );
        };
        let purchases: std::collections::HashMap<i64, i64> = query(
            self.db()?,
            "SELECT goods,count FROM qy_wanted_shop WHERE role=?1 AND shop=?2",
            params![self.role()?, shop_id],
        )?
        .into_iter()
        .map(|r| (i(&r, "goods"), i(&r, "count")))
        .collect();
        let list: Vec<Value> = goods
            .iter()
            .map(|(goods, _, price)| {
                json!({"goods_id":goods,"buy_count":purchases.get(goods).copied().unwrap_or(0),"price":price})
            })
            .collect();
        Ok(json!({"result":0,"shop":{"shop_id":shop_id,"goods_list":list}}))
    }
    fn wanted_inside_error(&self) -> Result<i32> {
        self.catalog().code("ENM_TEXT_WANTED_NOT_IN_WANTED")
    }
    pub(super) fn wanted(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let role = self.role()?;
        let out = match name {
            "CS_WANTED_OUTSIDE_DATA" => {
                let group = i(r, "group_id");
                let mut posters: Vec<&Value> = self
                    .content
                    .table("wanted", "p_wantedpostertable")
                    .iter()
                    .filter(|p| i(p, "Group") == group)
                    .collect();
                if posters.is_empty() {
                    return Ok(Some(vec![self.r(
                        "SC_WANTED_OUTSIDE_DATA",
                        json!({"result":self.invalid()?}),
                    )?]));
                }
                posters.sort_by_key(|p| i(p, "ID"));
                let counts: std::collections::HashMap<i64, i64> = query(
                    self.db()?,
                    "SELECT entry,count FROM qy_wanted_entry WHERE role=?1",
                    [role],
                )?
                .into_iter()
                .map(|row| (i(&row, "entry"), i(&row, "count")))
                .collect();
                let run = self.wanted_run()?;
                let active_entry = run.as_ref().map_or(0, |v| i(v, "entry"));
                let active_step = run.as_ref().map_or(0, |v| i(v, "step"));
                let mut types = Vec::new();
                for poster in posters {
                    let poster_id = i(poster, "ID");
                    let wanted_list: Vec<_> = self
                        .content
                        .table("wanted", "p_wantedposterentrytable")
                        .iter()
                        .filter(|e| i(e, "WantedPosterID") == poster_id)
                        .map(|e| {
                            json!({"id":i(e,"ID"),"finish_count":counts.get(&i(e,"ID")).copied().unwrap_or(0)})
                        })
                        .collect();
                    let current = if self
                        .wanted_entry(active_entry)
                        .is_some_and(|e| i(e, "WantedPosterID") == poster_id)
                    {
                        active_entry
                    } else {
                        0
                    };
                    types.push(json!({
                        "type_id": poster_id,
                        "wanted_list": wanted_list,
                        "current_id": current,
                        "current_step": if current > 0 { active_step } else { 0 }
                    }));
                }
                let cap = self
                    .wanted_config_int("WantedStaminaWeekFreeCnt")
                    .unwrap_or(0)
                    .max(0);
                vec![self.r(
                    "SC_WANTED_OUTSIDE_DATA",
                    json!({
                        "result":0,
                        "wanted_types":types,
                        "stamina_week_free_remaining":cap,
                        "choose_drops":self.wanted_choose_drops(None)?,
                        "switches":self.wanted_switches()?
                    }),
                )?]
            }
            "CS_WANTED_WP_SWITCH_QUERY_REQ" => vec![self.r(
                "SC_WANTED_WP_SWITCH_QUERY_RSP",
                json!({"result":0,"switches":self.wanted_switches()?}),
            )?],
            "CS_WANTED_WP_SWITCH_SET_REQ" => {
                let id = i(r, "id");
                let value = i(r, "value");
                let result = if !(0..=i64::from(u32::MAX)).contains(&value)
                    || self.content.row("wanted", "p_wpswitch", id).is_none()
                {
                    self.invalid()?
                } else {
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_switch VALUES(?1,?2,?3) ON CONFLICT(role,id) DO UPDATE SET value=excluded.value",
                        params![role, id, value],
                    )?;
                    0
                };
                let current = query(
                    self.db()?,
                    "SELECT value FROM qy_wanted_switch WHERE role=?1 AND id=?2",
                    params![role, id],
                )?
                .first()
                .map_or(0, |v| i(v, "value"));
                vec![self.r(
                    "SC_WANTED_WP_SWITCH_SET_RSP",
                    json!({"result":result,"id":id,"value":current}),
                )?]
            }
            "CS_WANTED_CHOOSE_DROP_QUERY_REQ" => {
                let entry = i(r, "entry_id");
                let result = if entry > 0 && self.wanted_entry(entry).is_none() {
                    self.invalid()?
                } else {
                    0
                };
                vec![self.r(
                    "SC_WANTED_CHOOSE_DROP_QUERY_RSP",
                    json!({"result":result,"choose_drops":self.wanted_choose_drops((entry>0).then_some(entry))?}),
                )?]
            }
            "CS_WANTED_CHOOSE_DROP_SET_REQ" => {
                let entry = i(r, "entry_id");
                let indexes: Vec<i64> = numbers(r, "indexes");
                let valid = self.wanted_entry(entry).is_some()
                    && indexes.len() <= 64
                    && indexes
                        .iter()
                        .all(|n| (0..=i64::from(u32::MAX)).contains(n));
                if !valid {
                    vec![self.r(
                        "SC_WANTED_CHOOSE_DROP_SET_RSP",
                        json!({"result":self.invalid()?}),
                    )?]
                } else if indexes.is_empty() {
                    self.db()?.execute(
                        "DELETE FROM qy_wanted_choose_drop WHERE role=?1 AND entry=?2",
                        params![role, entry],
                    )?;
                    vec![self.r(
                        "SC_WANTED_CHOOSE_DROP_SET_RSP",
                        json!({"result":0,"choose_drop":{"entry_id":entry,"indexes":[]}}),
                    )?]
                } else {
                    let mut unique = indexes;
                    unique.sort_unstable();
                    unique.dedup();
                    let encoded = serde_json::to_string(&unique)?;
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_choose_drop VALUES(?1,?2,?3) ON CONFLICT(role,entry) DO UPDATE SET indexes=excluded.indexes",
                        params![role, entry, encoded],
                    )?;
                    vec![self.r(
                        "SC_WANTED_CHOOSE_DROP_SET_RSP",
                        json!({"result":0,"choose_drop":{"entry_id":entry,"indexes":unique}}),
                    )?]
                }
            }
            "CS_ENTER_WANTED" => {
                let entry_id = i(r, "id");
                let _ = numbers(r, "character_ids");
                let result = (|| -> Result<i32> {
                    let Some(entry) = self.wanted_entry(entry_id) else {
                        return self.invalid();
                    };
                    let poster_id = i(entry, "WantedPosterID");
                    let Some(poster) = self.wanted_poster(poster_id) else {
                        return self.invalid();
                    };
                    let map = i(poster, "MapID");
                    if !self.content.maps.contains_key(&map) {
                        return self.invalid();
                    }
                    let route = {
                        let normal = i(entry, "NormalRouteID");
                        if normal > 0 {
                            normal
                        } else {
                            i(entry, "FristRouteID")
                        }
                    };
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_entry VALUES(?1,?2,?3,?4,0) ON CONFLICT(role,entry) DO UPDATE SET poster=excluded.poster,entered=excluded.entered",
                        params![role, entry_id, poster_id, crate::now() as i64],
                    )?;
                    let existing = self.wanted_run()?;
                    let same = existing
                        .as_ref()
                        .is_some_and(|v| i(v, "entry") == entry_id && i(v, "route") == route);
                    let play_id = if same {
                        i(existing.as_ref().unwrap(), "play_id")
                    } else {
                        self.wanted_play_id()?
                    };
                    if !same {
                        let event_id = self.wanted_pick_event(route, 1, play_id).unwrap_or(0);
                        let npcs = self.wanted_build_npcs(route, 1, play_id, event_id, 0)?;
                        self.db()?
                            .execute("DELETE FROM qy_wanted_run WHERE role=?1", [role])?;
                        self.db()?.execute(
                            "INSERT INTO qy_wanted_run(role,entry,poster,route,map,play_id,step,status,event_id,unlimited,revive_count,reset_id,reset_pos,reset_rot,history,npcs,coins,coins_total) VALUES(?1,?2,?3,?4,?5,?6,1,0,?7,0,0,0,'{}','{}','[]',?8,0,0)",
                            params![
                                role,
                                entry_id,
                                poster_id,
                                route,
                                map,
                                play_id,
                                event_id,
                                serde_json::to_string(&npcs)?
                            ],
                        )?;
                    }
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_state VALUES(?1,?2,?3,?4,?5) ON CONFLICT(role) DO UPDATE SET entry=excluded.entry,poster=excluded.poster,map=excluded.map,play_id=excluded.play_id",
                        params![role, entry_id, poster_id, map, play_id],
                    )?;
                    Ok(0)
                })();
                let result = match result {
                    Ok(code) => code,
                    Err(e) if e.downcast_ref::<super::economy::RuleViolation>().is_some() => {
                        self.invalid()?
                    }
                    Err(e) => return Err(e),
                };
                vec![self.r("SC_ENTER_WANTED", json!({"result":result}))?]
            }
            "CS_WANTED_INSIDE_DATA" => {
                let state = query(
                    self.db()?,
                    "SELECT entry,poster,map,play_id FROM qy_wanted_state WHERE role=?1",
                    [role],
                )?
                .into_iter()
                .next();
                let Some(state) = state else {
                    return Ok(Some(vec![self.r(
                        "SC_WANTED_INSIDE_DATA",
                        json!({"result":self.wanted_inside_error()?}),
                    )?]));
                };
                let Some(run) = self.wanted_run()? else {
                    return Ok(Some(vec![self.r(
                        "SC_WANTED_INSIDE_DATA",
                        json!({"result":self.wanted_inside_error()?}),
                    )?]));
                };
                let entry_id = i(&state, "entry");
                if i(&run, "entry") != entry_id {
                    return Ok(Some(vec![
                        self.r("SC_WANTED_INSIDE_DATA", json!({"result":self.invalid()?}))?,
                    ]));
                }
                let history: Vec<i64> =
                    serde_json::from_str(run["history"].as_str().unwrap_or("[]"))?;
                let npcs: Vec<Value> = serde_json::from_str(run["npcs"].as_str().unwrap_or("[]"))?;
                let gem_auto_off = query(
                    self.db()?,
                    "SELECT gem_auto_off FROM qy_wanted_flags WHERE role=?1",
                    [role],
                )?
                .first()
                .is_some_and(|v| i(v, "gem_auto_off") != 0);
                let cap = self
                    .wanted_config_int("WantedStaminaWeekFreeCnt")
                    .unwrap_or(0)
                    .max(0);
                vec![self.r(
                    "SC_WANTED_INSIDE_DATA",
                    json!({
                        "result":0,
                        "step_data":self.wanted_step_payload(&run, Vec::new()),
                        "event_history":history,
                        "reset_point":i(&run,"reset_id"),
                        "wanted_id":entry_id,
                        "max_step":self.wanted_max_step(i(&run,"route")),
                        "router_id":i(&run,"route"),
                        "revive_count":i(&run,"revive_count"),
                        "npc_list":npcs,
                        "gem_auto_equip_off":gem_auto_off,
                        "stamina_week_free_remaining":cap,
                        "uniq_id":i(&run,"play_id"),
                        "switches":self.wanted_switches()?
                    }),
                )?]
            }
            "CS_WANTED_NPC_INTERACT_REQ" => {
                let npc_id = i(r, "npc_id");
                let Some(run) = self.wanted_run()? else {
                    return Ok(Some(vec![self.r(
                        "SC_WANTED_NPC_INTERACT_RSP",
                        json!({"result":self.wanted_inside_error()?,"npc_id":npc_id}),
                    )?]));
                };
                let mut npcs: Vec<Value> =
                    serde_json::from_str(run["npcs"].as_str().unwrap_or("[]"))?;
                let position = npcs.iter().position(|n| i(n, "id") == npc_id);
                let Some(event) = self.wanted_event(i(&run, "event_id")) else {
                    return Ok(Some(vec![self.r(
                        "SC_WANTED_NPC_INTERACT_RSP",
                        json!({"result":self.invalid()?,"npc_id":npc_id}),
                    )?]));
                };
                if self.wanted_npc(npc_id).is_none() || position.is_none() {
                    return Ok(Some(vec![self.r(
                        "SC_WANTED_NPC_INTERACT_RSP",
                        json!({"result":self.invalid()?,"npc_id":npc_id}),
                    )?]));
                }
                let door = i(event, "DoorNpcId");
                if npc_id == door {
                    let route = i(&run, "route");
                    let play_id = i(&run, "play_id");
                    let max_step = self.wanted_max_step(route);
                    let current_step = i(&run, "step");
                    if i(&run, "status") != 1 || current_step >= max_step || max_step <= 0 {
                        return Ok(Some(vec![self.r(
                            "SC_WANTED_NPC_INTERACT_RSP",
                            json!({"result":self.invalid()?,"npc_id":npc_id}),
                        )?]));
                    }
                    let next_step = current_step + 1;
                    let next_event = self
                        .wanted_pick_event(route, next_step, play_id)
                        .unwrap_or(0);
                    let next_npcs =
                        self.wanted_build_npcs(route, next_step, play_id, next_event, 0)?;
                    let mut history: Vec<i64> =
                        serde_json::from_str(run["history"].as_str().unwrap_or("[]"))?;
                    let finished_event = i(&run, "event_id");
                    if !history.contains(&finished_event) {
                        history.push(finished_event);
                    }
                    self.db()?.execute(
                        "UPDATE qy_wanted_run SET step=?1,status=0,event_id=?2,npcs=?3,history=?4 WHERE role=?5",
                        params![
                            next_step,
                            next_event,
                            serde_json::to_string(&next_npcs)?,
                            serde_json::to_string(&history)?,
                            role
                        ],
                    )?;
                    let mut updated = run.clone();
                    updated["step"] = json!(next_step);
                    updated["status"] = json!(0);
                    updated["event_id"] = json!(next_event);
                    let removed: Vec<i64> = npcs.iter().map(|n| i(n, "id")).collect();
                    vec![
                        self.r(
                            "SC_WANTED_NPC_INTERACT_RSP",
                            json!({"result":0,"npc_id":npc_id}),
                        )?,
                        self.r(
                            "SC_WANTED_STEP_NTF",
                            json!({"step_data":self.wanted_step_payload(&updated, Vec::new())}),
                        )?,
                        self.r(
                            "SC_WANTED_NPC_NTF",
                            json!({"add_ids":next_npcs,"remove_ids":removed}),
                        )?,
                    ]
                } else {
                    npcs.remove(position.unwrap());
                    let mut added = Vec::new();
                    let mut status = i(&run, "status");
                    if status == 0 {
                        status = 1;
                        for id in numbers(event, "EventFinishAward") {
                            if self.wanted_npc(id).is_some()
                                && !npcs.iter().any(|n| i(n, "id") == id)
                            {
                                let next_event = self
                                    .wanted_pick_event(
                                        i(&run, "route"),
                                        i(&run, "step") + 1,
                                        i(&run, "play_id"),
                                    )
                                    .unwrap_or(i(&run, "event_id"));
                                let entry = json!({"id":id,"event_to":if id==door{next_event}else{0},"is_finish":false,"narrative_id":0});
                                added.push(entry.clone());
                                npcs.push(entry);
                            }
                        }
                    }
                    self.db()?.execute(
                        "UPDATE qy_wanted_run SET status=?1,npcs=?2 WHERE role=?3",
                        params![status, serde_json::to_string(&npcs)?, role],
                    )?;
                    let mut updated = run.clone();
                    updated["status"] = json!(status);
                    let mut out = vec![
                        self.r(
                            "SC_WANTED_NPC_INTERACT_RSP",
                            json!({"result":0,"npc_id":npc_id}),
                        )?,
                        self.r(
                            "SC_WANTED_STEP_NTF",
                            json!({"step_data":self.wanted_step_payload(&updated, Vec::new())}),
                        )?,
                        self.r(
                            "SC_WANTED_NPC_NTF",
                            json!({"add_ids":added,"remove_ids":[npc_id]}),
                        )?,
                    ];
                    if status == 1 {
                        let awards = self.wanted_step_awards(i(&run, "entry"), i(&run, "step"));
                        if !awards.is_empty()
                            && awards.iter().all(|(item, _)| self.supports_item(*item))
                        {
                            let source = format!(
                                "wanted-step:{}:{}:{}",
                                i(&run, "entry"),
                                i(&run, "play_id"),
                                i(&run, "step")
                            );
                            let reason = self
                                .content
                                .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_TASK")?;
                            out.extend(
                                self.economic_tx(|| self.grant_assets(&awards, &source, reason))?,
                            );
                        }
                    }
                    out
                }
            }
            "CS_WANTED_CHOOSE_AWARD" => vec![self.r(
                "SC_WANTED_CHOOSE_AWARD",
                json!({
                    "result":self.invalid()?,
                    "step_award_id":i(r,"step_award_id"),
                    "award":i(r,"award"),
                    "finish":false,
                    "step_award_uid":r["step_award_uid"].clone()
                }),
            )?],
            "CS_WANTED_AWARD_DATA_REQ" => {
                if self.wanted_run()?.is_none() {
                    vec![self.r(
                        "SC_WANTED_AWARD_DATA_RSP",
                        json!({"result":self.wanted_inside_error()?,"wanted_id":i(r,"wanted_id")}),
                    )?]
                } else {
                    vec![self.r(
                        "SC_WANTED_AWARD_DATA_RSP",
                        json!({"result":0,"wanted_id":i(r,"wanted_id"),"award_list":[]}),
                    )?]
                }
            }
            "CS_WANTED_AWARD_REFRESH_REQ" => vec![self.r(
                "SC_WANTED_AWARD_REFRESH_RSP",
                json!({"result":self.invalid()?,"wanted_id":i(r,"wanted_id"),"award_list":[]}),
            )?],
            "CS_WANTED_BLESS_BOND_REQ" => vec![self.r(
                "SC_WANTED_BLESS_BOND_RES",
                json!({"result":0,"bless_ids":[],"bonds":[]}),
            )?],
            "CS_WANTED_BIONICS_REQ" => {
                vec![self.r("SC_WANTED_BIONICS_RES", json!({"result":0,"bionics":[]}))?]
            }
            "CS_WANTED_RELICS_REQ" => {
                vec![self.r("SC_WANTED_RELICS_RES", json!({"result":0,"relics_ids":[]}))?]
            }
            "CS_WANTED_EFFECT_REQ" => {
                vec![self.r("SC_WANTED_EFFECT_RSP", json!({"result":0,"effect_ids":[]}))?]
            }
            "CS_WANTED_BIONIC_GIVEUP_REQ" => vec![self.r(
                "SC_WANTED_BIONIC_GIVEUP_RSP",
                json!({"result":self.invalid()?}),
            )?],
            "CS_WANTED_ADVENTURE_REQ" => {
                let adventures: Vec<Value> = query(
                    self.db()?,
                    "SELECT adventure,content_id,dialog_id,option_result FROM qy_wanted_adventure WHERE role=?1 ORDER BY adventure",
                    [role],
                )?
                .iter()
                .map(|a| {
                    json!({"adventure_id":i(a,"adventure"),"content_id":i(a,"content_id"),"dialog_id":i(a,"dialog_id"),"option_result":i(a,"option_result")})
                })
                .collect();
                vec![self.r(
                    "SC_WANTED_ADVENTURE_RES",
                    json!({"result":0,"adventures":adventures}),
                )?]
            }
            "CS_WANTED_ADVENTURE_CHANGE_REQ" => {
                let adventure_id = i(r, "adventure_id");
                let content_id = i(r, "content_id");
                let dialog_id = i(r, "dialog_id");
                let valid = self
                    .content
                    .row("wanted", "p_wpadventuretable", adventure_id)
                    .is_some()
                    && self.wanted_run()?.is_some();
                if !valid {
                    vec![self.r(
                        "SC_WANTED_ADVENTURE_CHANGE_RES",
                        json!({"result":self.invalid()?}),
                    )?]
                } else {
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_adventure VALUES(?1,?2,?3,?4,0) ON CONFLICT(role,adventure) DO UPDATE SET content_id=excluded.content_id,dialog_id=excluded.dialog_id",
                        params![role, adventure_id, content_id, dialog_id],
                    )?;
                    vec![self.r(
                        "SC_WANTED_ADVENTURE_CHANGE_RES",
                        json!({"result":0,"adventure":{"adventure_id":adventure_id,"content_id":content_id,"dialog_id":dialog_id,"option_result":0}}),
                    )?]
                }
            }
            "CS_WANTED_SHOP_REQ" => {
                let shop_id = i(r, "shop_id");
                let shop = self.wanted_shop_reply(shop_id)?;
                let result = i(&shop, "result");
                vec![self.r(
                    "SC_WANTED_SHOP_RES",
                    json!({"result":result,"shop":shop["shop"].clone()}),
                )?]
            }
            "CS_WANTED_SHOP_BUY_REQ" => {
                let shop_id = i(r, "shop_id");
                let goods_id = i(r, "goods_id");
                let buy_count = i(r, "buy_count");
                let result = self.wanted_code((|| -> Result<()> {
                    let run = self.wanted_run()?.context("Wanted run missing")?;
                    let goods = self
                        .wanted_shop_goods(shop_id)?
                        .context("Wanted shop missing")?;
                    let (limit, price) = goods
                        .iter()
                        .find(|(id, _, _)| *id == goods_id)
                        .map(|(_, limit, price)| (*limit, *price))
                        .context("Wanted shop goods missing")?;
                    check((1..=99).contains(&buy_count), "Invalid purchase count")?;
                    let owned = query(
                        self.db()?,
                        "SELECT count FROM qy_wanted_shop WHERE role=?1 AND shop=?2 AND goods=?3",
                        params![role, shop_id, goods_id],
                    )?
                    .first()
                    .map_or(0, |v| i(v, "count"));
                    let updated = owned.checked_add(buy_count).context("Purchase overflow")?;
                    check(limit == 0 || updated <= limit, "Purchase limit reached")?;
                    let total = price
                        .checked_mul(buy_count)
                        .context("Purchase cost overflow")?;
                    let coins = i(&run, "coins");
                    check(coins >= total, "Insufficient wanted coins")?;
                    self.db()?.execute(
                        "UPDATE qy_wanted_run SET coins=coins-?1 WHERE role=?2",
                        params![total, role],
                    )?;
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_shop VALUES(?1,?2,?3,?4) ON CONFLICT(role,shop,goods) DO UPDATE SET count=excluded.count",
                        params![role, shop_id, goods_id, updated],
                    )?;
                    Ok(())
                })())?;
                let owned = query(
                    self.db()?,
                    "SELECT count FROM qy_wanted_shop WHERE role=?1 AND shop=?2 AND goods=?3",
                    params![role, shop_id, goods_id],
                )?
                .first()
                .map_or(0, |v| i(v, "count"));
                let price = self
                    .wanted_shop_goods(shop_id)?
                    .and_then(|g| g.into_iter().find(|(id, _, _)| *id == goods_id))
                    .map_or(0, |(_, _, price)| price);
                vec![self.r(
                    "SC_WANTED_SHOP_BUY_RES",
                    json!({"result":result,"shop_id":shop_id,"goods":{"goods_id":goods_id,"buy_count":owned,"price":price}}),
                )?]
            }
            "CS_WANTED_REVIVE_REQ" => {
                let result = self.wanted_code((|| -> Result<()> {
                    let run = self.wanted_run()?.context("Wanted run missing")?;
                    let mut costs: Vec<i64> = self
                        .content
                        .table("wanted", "p_wantedposterrevive")
                        .iter()
                        .map(|v| i(v, "Type"))
                        .collect();
                    costs.sort_unstable();
                    check(!costs.is_empty(), "Revive cost table is empty")?;
                    let index = (i(&run, "revive_count") as usize).min(costs.len() - 1);
                    let cost = costs[index];
                    let coins = i(&run, "coins");
                    check(coins >= cost, "Insufficient wanted coins")?;
                    self.db()?.execute(
                        "UPDATE qy_wanted_run SET coins=coins-?1,revive_count=revive_count+1 WHERE role=?2",
                        params![cost, role],
                    )?;
                    Ok(())
                })())?;
                let count = self.wanted_run()?.map_or(0, |v| i(&v, "revive_count"));
                vec![self.r(
                    "SC_WANTED_REVIVE_RES",
                    json!({"result":result,"revive_count":count}),
                )?]
            }
            "CS_WANTED_RECOVER_REQ" => {
                let result = if self.wanted_run()?.is_some() {
                    0
                } else {
                    self.wanted_inside_error()?
                };
                vec![self.r("SC_WANTED_RECOVER_RES", json!({"result":result}))?]
            }
            "CS_WANTED_RESET_POINT" => {
                let id = i(r, "id");
                let result = if self.wanted_run()?.is_some() {
                    self.db()?.execute(
                        "UPDATE qy_wanted_run SET reset_id=?1,reset_pos=?2,reset_rot=?3 WHERE role=?4",
                        params![
                            id,
                            serde_json::to_string(&r["location"])?,
                            serde_json::to_string(&r["rotation"])?,
                            role
                        ],
                    )?;
                    0
                } else {
                    self.wanted_inside_error()?
                };
                vec![self.r("SC_WANTED_RESET_POINT", json!({"id":id,"result":result}))?]
            }
            "CS_WANTED_OVER" => {
                let wanted_id = i(r, "wanted_id");
                let mut out = Vec::new();
                let result = self.wanted_code((|| -> Result<()> {
                    let run = self.wanted_run()?.context("Wanted run missing")?;
                    check(
                        wanted_id == 0 || i(&run, "entry") == wanted_id,
                        "Settlement poster differs from active run",
                    )?;
                    Ok(())
                })())?;
                if result != 0 {
                    return Ok(Some(vec![self.r(
                        "SC_WANTED_OVER",
                        json!({"result":result,"wanted_id":wanted_id}),
                    )?]));
                }
                let run = self.wanted_run()?.unwrap();
                let entry_id = i(&run, "entry");
                let route = i(&run, "route");
                let max_step = self.wanted_max_step(route);
                let step = i(&run, "step");
                let settled = i(&run, "status") == 1;
                let victory = max_step > 0 && step >= max_step && settled;
                let finish_step = if victory {
                    max_step
                } else if settled {
                    step
                } else {
                    step.saturating_sub(1)
                };
                let entry = self.wanted_entry(entry_id).cloned();
                let previous_count = query(
                    self.db()?,
                    "SELECT count FROM qy_wanted_entry WHERE role=?1 AND entry=?2",
                    params![role, entry_id],
                )?
                .first()
                .map_or(0, |v| i(v, "count"));
                let mut award_first: Vec<Value> = Vec::new();
                let mut award_common: Vec<Value> = Vec::new();
                let mut changes = Vec::new();
                let mut finish_count = previous_count;
                if victory {
                    finish_count = previous_count + 1;
                    self.db()?.execute(
                        "UPDATE qy_wanted_entry SET count=count+1 WHERE role=?1 AND entry=?2",
                        params![role, entry_id],
                    )?;
                    if let Some(entry) = entry.as_ref() {
                        let first_id = i(entry, "FirstAward");
                        let common_id = i(entry, "OptionalAward");
                        let (drop_id, first) = if previous_count == 0 && first_id > 0 {
                            (first_id, true)
                        } else {
                            (common_id, false)
                        };
                        if drop_id > 0
                            && self
                                .content
                                .row("economy", "p_droptable_system", drop_id)
                                .is_some()
                        {
                            let pairs = self.fixed_drop(drop_id)?;
                            let source = format!("wanted-over:{entry_id}:{finish_count}");
                            let reason = self
                                .content
                                .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_TASK")?;
                            changes.extend(self.grant_assets(&pairs, &source, reason)?);
                            let list: Vec<Value> = pairs
                                .iter()
                                .map(|(item, count)| json!({"item_id":item,"item_num":count}))
                                .collect();
                            if first {
                                award_first.extend(list);
                            } else {
                                award_common.extend(list);
                            }
                        }
                        if previous_count == 0 {
                            let display = i(entry, "TalentPointDisplay");
                            if display > 0 {
                                self.wanted_add_talent_points(display, &mut changes)?;
                            }
                        }
                        let score = i(entry, "ScoreDisplay");
                        if score > 0 {
                            self.wanted_add_credit(score, &mut changes)?;
                        }
                    }
                    self.db()?
                        .execute("DELETE FROM qy_wanted_run WHERE role=?1", [role])?;
                } else {
                    self.db()?
                        .execute("DELETE FROM qy_wanted_run WHERE role=?1", [role])?;
                }
                let talent_point = self.wanted_talent_points()?;
                let season_id = self
                    .content
                    .table("wanted", "p_wantedposterseasontable")
                    .first()
                    .map_or(0, |v| i(v, "ID"));
                let battle_total = query(
                    self.db()?,
                    "SELECT score FROM qy_wanted_bp WHERE role=?1 AND season=?2",
                    params![role, season_id],
                )?
                .first()
                .map_or(0, |v| i(v, "score"));
                let team = self.current_team()?;
                let team_data = team["team_data"].clone();
                out.extend(changes);
                out.insert(
                    0,
                    self.r(
                        "SC_WANTED_OVER",
                        json!({
                            "result":0,
                            "wanted_id":entry_id,
                            "award_first":award_first,
                            "award_common":award_common,
                            "resource":{
                                "bless_ids":[],
                                "coins_current":0,
                                "coins_total":i(&run,"coins_total"),
                                "bionics":[],
                                "relics_ids":[],
                                "bonds":[],
                                "effect_ids":[],
                                "gems":[]
                            },
                            "finish_step":finish_step,
                            "victory":victory,
                            "finish_count":finish_count,
                            "battle_pass_add_score":0,
                            "battle_pass_total_score":battle_total,
                            "battle_pass_id":season_id,
                            "max_step":max_step,
                            "unlimited_num":i(&run,"unlimited"),
                            "team_data":team_data,
                            "talent_point":talent_point,
                            "router_id":route,
                            "cur_team":team
                        }),
                    )?,
                );
                out
            }
            "CS_WANTED_LEAVE" => {
                let wanted_id = i(r, "wanted_id");
                let removed = if wanted_id > 0 {
                    self.db()?.execute(
                        "DELETE FROM qy_wanted_state WHERE role=?1 AND (entry=?2 OR poster=?2 OR map=?2)",
                        params![role, wanted_id],
                    )?
                } else {
                    self.db()?
                        .execute("DELETE FROM qy_wanted_state WHERE role=?1", [role])?
                };
                self.db()?
                    .execute("DELETE FROM qy_wanted_run WHERE role=?1", [role])?;
                let result = if removed > 0 {
                    0
                } else {
                    self.wanted_inside_error()?
                };
                vec![self.r("SC_WANTED_LEAVE", json!({"result":result}))?]
            }
            "CS_WANTED_TALENT_REQ" => {
                let mut list = Vec::new();
                for tree in self.content.table("wanted", "p_wptalenttable") {
                    let tree_id = i(tree, "ID");
                    let (earned, used) = self.wanted_talent_state(tree_id)?;
                    list.push(json!({
                        "id": tree_id,
                        "node_actived": self.wanted_talent_nodes(tree_id)?,
                        "points": earned.saturating_sub(used),
                        "points_used": used
                    }));
                }
                vec![self.r(
                    "SC_WANTED_TALENT_RSP",
                    json!({"result":0,"talent_list":list}),
                )?]
            }
            "CS_WANTED_TALENT_ACTIVE_REQ" => {
                let node_id = i(r, "node_id");
                let mut extra = Vec::new();
                let result = self.wanted_code((|| -> Result<()> {
                    let node = self
                        .content
                        .row("wanted", "p_wptalentnodetable", node_id)
                        .context("Talent node missing")?;
                    let tree = i(node, "TreeID");
                    check(
                        self.content
                            .row("wanted", "p_wptalenttable", tree)
                            .is_some(),
                        "Talent tree missing",
                    )?;
                    let active = self.wanted_talent_nodes(tree)?;
                    check(!active.contains(&node_id), "Talent node already active")?;
                    for pre in numbers(node, "PreID") {
                        check(pre <= 0 || active.contains(&pre), "Talent prerequisite missing")?;
                    }
                    let consume = i(node, "NodeConsume");
                    check(consume >= 0, "Talent node cost invalid")?;
                    let (earned, used) = self.wanted_talent_state(tree)?;
                    let remaining = earned.saturating_sub(used);
                    check(remaining >= consume, "Insufficient talent points")?;
                    let updated_used = used
                        .checked_add(consume)
                        .context("Talent point overflow")?;
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_talent(role,tree,earned,used) VALUES(?1,?2,?3,?4) ON CONFLICT(role,tree) DO UPDATE SET used=excluded.used",
                        params![role, tree, earned, updated_used],
                    )?;
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_talent_node VALUES(?1,?2,?3)",
                        params![role, tree, node_id],
                    )?;
                    extra.push(self.r(
                        "SC_WANTED_TALENT_POINT_NTF",
                        json!({"talent_id":tree,"points":earned.saturating_sub(updated_used),"points_used":updated_used}),
                    )?);
                    Ok(())
                })())?;
                let mut replies = vec![self.r(
                    "SC_WANTED_TALENT_ACTIVE_RSP",
                    json!({"result":result,"node_id":node_id}),
                )?];
                replies.extend(extra);
                replies
            }
            "CS_WANTED_TALENT_RESET_REQ" => {
                let tree_id = i(r, "talent_id");
                let result = if self
                    .content
                    .row("wanted", "p_wptalenttable", tree_id)
                    .is_none()
                {
                    self.invalid()?
                } else {
                    self.db()?.execute(
                        "DELETE FROM qy_wanted_talent_node WHERE role=?1 AND tree=?2",
                        params![role, tree_id],
                    )?;
                    let (earned, _) = self.wanted_talent_state(tree_id)?;
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_talent(role,tree,earned,used) VALUES(?1,?2,?3,0) ON CONFLICT(role,tree) DO UPDATE SET used=0",
                        params![role, tree_id, earned],
                    )?;
                    0
                };
                let (earned, used) = self.wanted_talent_state(tree_id)?;
                vec![self.r(
                    "SC_WANTED_TALENT_RESET_RSP",
                    json!({"result":result,"talent":{"id":tree_id,"node_actived":self.wanted_talent_nodes(tree_id)?,"points":earned.saturating_sub(used),"points_used":used}}),
                )?]
            }
            "CS_WANTED_CREDIT_DATA" => {
                let (credit, max, claimed, group) = self.wanted_credit_snapshot()?;
                vec![self.r(
                    "SC_WANTED_CREDIT_DATA",
                    json!({
                        "result":0,
                        "weekly_credit":credit,
                        "credit_group_id":group,
                        "credit_claimed":claimed,
                        "credit_max_week":max
                    }),
                )?]
            }
            "CS_WANTED_CREDIT_CLAIM" => {
                let award_id = i(r, "award_id");
                let mut changes = Vec::new();
                let result = self.wanted_code((|| -> Result<()> {
                    let (credit, _, claimed, group) = self.wanted_credit_snapshot()?;
                    check(!claimed.contains(&award_id), "Credit award already claimed")?;
                    let row = self
                        .content
                        .row("wanted", "p_wpcreditawardtable", award_id)
                        .context("Credit award missing")?;
                    check(i(row, "GroupID") == group, "Credit award group differs")?;
                    check(i(row, "Target") <= credit, "Credit milestone not reached")?;
                    let awards = Self::wanted_award_pairs(row);
                    check(!awards.is_empty(), "Credit award is empty")?;
                    let week = self.wanted_week()?;
                    let source = format!("wanted-credit:{week}:{award_id}");
                    let reason = self
                        .content
                        .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_TASK")?;
                    changes.extend(self.grant_assets(&awards, &source, reason)?);
                    self.db()?.execute(
                        "INSERT INTO qy_wanted_credit_claim VALUES(?1,?2,?3)",
                        params![role, week, award_id],
                    )?;
                    Ok(())
                })())?;
                if result != 0 {
                    changes.clear();
                }
                let mut out = vec![self.r(
                    "SC_WANTED_CREDIT_CLAIM",
                    json!({"result":result,"award_id":award_id}),
                )?];
                out.extend(changes);
                out
            }
            "CS_WANTED_CREDIT_CLAIM_ALL" => {
                let mut changes = Vec::new();
                let mut newly = Vec::new();
                let result = self.wanted_code((|| -> Result<()> {
                    let (credit, _, claimed, group) = self.wanted_credit_snapshot()?;
                    let week = self.wanted_week()?;
                    let reason = self
                        .content
                        .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_TASK")?;
                    let mut rows: Vec<&Value> = self
                        .content
                        .table("wanted", "p_wpcreditawardtable")
                        .iter()
                        .filter(|r| i(r, "GroupID") == group)
                        .collect();
                    rows.sort_by_key(|r| (i(r, "Target"), i(r, "ID")));
                    for row in rows {
                        let id = i(row, "ID");
                        if claimed.contains(&id) || i(row, "Target") > credit {
                            continue;
                        }
                        let awards = Self::wanted_award_pairs(row);
                        if awards.is_empty() {
                            continue;
                        }
                        let source = format!("wanted-credit:{week}:{id}");
                        changes.extend(self.grant_assets(&awards, &source, reason)?);
                        self.db()?.execute(
                            "INSERT INTO qy_wanted_credit_claim VALUES(?1,?2,?3)",
                            params![role, week, id],
                        )?;
                        newly.push(id);
                    }
                    Ok(())
                })())?;
                if result != 0 {
                    changes.clear();
                    newly.clear();
                }
                let mut out = vec![self.r(
                    "SC_WANTED_CREDIT_CLAIM_ALL",
                    json!({"result":result,"credit_claimed":newly}),
                )?];
                out.extend(changes);
                out
            }
            "CS_WANTED_GEMS_REQ" => {
                let gems: Vec<Value> = query(
                    self.db()?,
                    "SELECT gem,level FROM qy_wanted_gem WHERE role=?1 ORDER BY gem",
                    [role],
                )?
                .iter()
                .map(|g| json!({"gem_id":i(g,"gem"),"level":i(g,"level")}))
                .collect();
                vec![self.r("SC_WANTED_GEMS_RSP", json!({"result":0,"gems":gems}))?]
            }
            "CS_WANTED_GEM_CHAIN_REQ" => vec![self.r(
                "SC_WANTED_GEM_CHAIN_RSP",
                json!({"result":0,"gem_chain":{"evolve_edges":[],"merge_edges":[]}}),
            )?],
            "CS_WANTED_GEM_AUTO_EQUIP_REQ" => {
                let off = r["off"].as_bool().unwrap_or(false);
                self.db()?.execute(
                    "INSERT INTO qy_wanted_flags(role,gem_auto_off) VALUES(?1,?2) ON CONFLICT(role) DO UPDATE SET gem_auto_off=excluded.gem_auto_off",
                    params![role, i64::from(off)],
                )?;
                vec![self.r(
                    "SC_WANTED_GEM_AUTO_EQUIP_RSP",
                    json!({"result":0,"off":off}),
                )?]
            }
            _ => return Ok(None),
        };
        Ok(Some(out))
    }
}
