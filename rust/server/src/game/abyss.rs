use super::economy::{RuleViolation, numbers};
use super::*;
use rusqlite::params;

/// One abyss settlement: granted wallet assets plus the envelope batch.
type AbyssRewards = (Vec<(i64, i64)>, Vec<Envelope>);

impl Game {
    fn abyss_row(&self, id: i64) -> Option<&Value> {
        self.content.row("abyss", "p_abysstable", id)
    }
    fn abyss_layer(&self, abyss: i64, layer: i64) -> Option<&Value> {
        self.content
            .table("abyss", "p_abysslayertable")
            .iter()
            .find(|r| i(r, "AbyssID") == abyss && i(r, "LayerIndex") == layer)
    }
    fn abyss_layer_star_clear(&self, abyss: i64, layer: i64) -> Result<(i64, bool)> {
        Ok(query(
            self.db()?,
            "SELECT star,passed FROM qy_abyss_clear WHERE role=?1 AND abyss=?2 AND layer=?3",
            params![self.role()?, abyss, layer],
        )?
        .first()
        .map_or((0, false), |r| (i(r, "star"), flag(r, "passed"))))
    }
    fn abyss_star_total(&self, abyss: i64) -> Result<i64> {
        Ok(query(
            self.db()?,
            "SELECT COALESCE(SUM(star),0) AS total FROM qy_abyss_clear WHERE role=?1 AND abyss=?2 AND passed=1",
            params![self.role()?, abyss],
        )?
        .first()
        .map_or(0, |r| i(r, "total")))
    }
    fn abyss_awarded(&self, abyss: i64) -> Result<i64> {
        Ok(query(
            self.db()?,
            "SELECT star_awarded FROM qy_abyss_award WHERE role=?1 AND abyss=?2",
            params![self.role()?, abyss],
        )?
        .first()
        .map_or(0, |r| i(r, "star_awarded")))
    }
    fn abyss_schedule(&self, row: &Value) -> Result<(i64, i64, bool)> {
        let offset = i(self.content.domain("events_policy"), "reset_offset_minutes");
        let start = super::events::epoch(row["StartTime"].as_str().unwrap_or(""), offset)?;
        let end = super::events::epoch(row["EndTime"].as_str().unwrap_or(""), offset)?;
        let now = crate::now() as i64;
        Ok((start, end, now >= start && (end == 0 || now <= end)))
    }
    fn abyss_active(&self) -> Result<Option<Value>> {
        Ok(query(
            self.db()?,
            "SELECT abyss,layer,room,play_id FROM qy_abyss_active WHERE role=?1",
            [self.role()?],
        )?
        .into_iter()
        .next())
    }
    fn abyss_active_list(&self) -> Result<Vec<Value>> {
        let mut active = Vec::new();
        for row in self.content.table("abyss", "p_abysstable") {
            let id = i(row, "ID");
            let (start, end, live) = self.abyss_schedule(row)?;
            if live {
                active.push(json!({
                    "abyss_id": id,
                    "start_time": u32::try_from(start.max(0)).unwrap_or(u32::MAX),
                    "end_time": u32::try_from(end.max(0)).unwrap_or(u32::MAX),
                }));
            }
        }
        active.sort_by_key(|v| i(v, "abyss_id"));
        Ok(active)
    }
    pub(super) fn abyss_has_victory(&self) -> Result<bool> {
        Ok(!query(
            self.db()?,
            "SELECT 1 AS present FROM qy_abyss_clear WHERE role=?1 AND passed=1",
            [self.role()?],
        )?
        .is_empty())
    }
    fn abyss_info(&self) -> Result<Value> {
        let mut list = Vec::new();
        for row in self.content.table("abyss", "p_abysstable") {
            let id = i(row, "ID");
            let mut layers = Vec::new();
            for layer in self
                .content
                .table("abyss", "p_abysslayertable")
                .iter()
                .filter(|l| i(l, "AbyssID") == id)
            {
                let layer_index = i(layer, "LayerIndex");
                let (star, passed) = self.abyss_layer_star_clear(id, layer_index)?;
                let room_ids = numbers(layer, "RoomID");
                let recorded = query(
                    self.db()?,
                    "SELECT room_index,finish_time FROM qy_abyss_room WHERE role=?1 AND abyss=?2 AND layer=?3 ORDER BY room_index",
                    params![self.role()?, id, layer_index],
                )?;
                let mut room_list = Vec::new();
                for r in &recorded {
                    let index = i(r, "room_index");
                    if let Some(room_id) = usize::try_from(index)
                        .ok()
                        .and_then(|n| room_ids.get(n.saturating_sub(1)))
                    {
                        room_list.push(json!({"room_id":room_id,"finish_time":i(r,"finish_time")}));
                    }
                }
                layers.push(json!({
                    "layer": layer_index,
                    "room_list": room_list,
                    "star": star,
                    "is_passed": passed,
                }));
            }
            layers.sort_by_key(|v| i(v, "layer"));
            list.push(json!({
                "abyss_id": id,
                "layer_list": layers,
                "star_total": self.abyss_star_total(id)?,
                "star_awarded": self.abyss_awarded(id)?,
            }));
        }
        list.sort_by_key(|v| i(v, "abyss_id"));
        let current = self.abyss_active()?;
        let (cur_abyss, cur_layer, cur_room) = current
            .as_ref()
            .map(|a| (i(a, "abyss"), i(a, "layer"), i(a, "room")))
            .unwrap_or((0, 0, 0));
        Ok(json!({
            "abyss_list": list,
            "cur_abyss_id": cur_abyss,
            "cur_layer": cur_layer,
            "cur_room": cur_room,
        }))
    }
    fn abyss_play_id(&self) -> Result<i64> {
        Ok(
            ((crate::now() as i64 % 4_000_000_000) * 1000 + self.role()? % 1000)
                .clamp(1, 4_294_967_295),
        )
    }
    pub(super) fn abyss(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let out = match name {
            "CS_REQ_ABYSS_INFO" => vec![self.r(
                "SC_RES_ABYSS_INFO",
                json!({"result":0,"abyss_data":self.abyss_info()?,"active_abyss_list":self.abyss_active_list()?}),
            )?],
            "CS_REQ_ABYSS_ENTER" => {
                let abyss_id = i(r, "abyss_id");
                let layer = i(r, "layer");
                let room = i(r, "room");
                let result = self.economic_tx(|| {
                    let Some(abyss) = self.abyss_row(abyss_id) else {
                        return self.catalog().code("ENM_TEXT_ABYSS_NOT_EXIST");
                    };
                    let (start, end, live) = self.abyss_schedule(abyss)?;
                    if !live {
                        let now = crate::now() as i64;
                        return Ok(if now < start {
                            self.catalog().code("ENM_TEXT_ABYSS_NOT_START")?
                        } else if end > 0 {
                            self.catalog().code("ENM_TEXT_ABYSS_NOT_UNLOCKED")?
                        } else {
                            self.catalog().code("ENM_TEXT_ABYSS_NOT_EXIST")?
                        });
                    }
                    let Some(layer_row) = self.abyss_layer(abyss_id, layer) else {
                        return self.catalog().code("ENM_TEXT_ABYSS_LAYER_NOT_EXIST");
                    };
                    let rooms = numbers(layer_row, "RoomID");
                    if room < 1 || room as usize > rooms.len() {
                        return self.catalog().code("ENM_TEXT_ABYSS_ROOM_NOT_EXIST");
                    }
                    if layer > 1 {
                        let (_, previous) = self.abyss_layer_star_clear(abyss_id, layer - 1)?;
                        if !previous {
                            return self.catalog().code("ENM_TEXT_ABYSS_LAYER_NOT_UNLOCKED");
                        }
                    }
                    let active = self.abyss_active()?;
                    let resuming = active.as_ref().is_some_and(|a| {
                        i(a, "abyss") == abyss_id && i(a, "layer") == layer && i(a, "room") >= room
                    });
                    if room > 1 && !resuming {
                        return self.catalog().code("ENM_TEXT_ABYSS_ROOM_NOT_UNLOCKED");
                    }
                    if room == 1 {
                        self.db()?.execute(
                            "DELETE FROM qy_abyss_room WHERE role=?1 AND abyss=?2 AND layer=?3",
                            params![self.role()?, abyss_id, layer],
                        )?;
                    }
                    self.db()?.execute(
                        "INSERT INTO qy_abyss_active VALUES(?1,?2,?3,?4,?5) ON CONFLICT(role) DO UPDATE SET abyss=excluded.abyss,layer=excluded.layer,room=excluded.room,play_id=excluded.play_id",
                        params![self.role()?, abyss_id, layer, room, self.abyss_play_id()?],
                    )?;
                    Ok(0)
                })?;
                vec![self.r("SC_RES_ABYSS_ENTER", json!({"result":result}))?]
            }
            "CS_REQ_ABYSS_PROGRESS_UPDATE" => {
                let abyss_id = i(r, "abyss_id");
                let layer = i(r, "layer");
                let room = i(r, "room");
                let finish_time = i(r, "finish_time");
                let reply = (|| -> Result<Value> {
                    let Some(active) = self.abyss_active()? else {
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_ABYSS_NOT_START")?,"play_id":0}));
                    };
                    if i(&active, "abyss") != abyss_id || i(&active, "layer") != layer {
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_ABYSS_NOT_START")?,"play_id":0}));
                    }
                    let Some(layer_row) = self.abyss_layer(abyss_id, layer) else {
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_ABYSS_LAYER_NOT_EXIST")?,"play_id":0}));
                    };
                    let rooms = numbers(layer_row, "RoomID");
                    if room < 1 || room as usize > rooms.len() {
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_ABYSS_ROOM_NOT_EXIST")?,"play_id":0}));
                    }
                    if room > i(&active, "room") {
                        return Ok(json!({"result":self.catalog().code("ENM_TEXT_ABYSS_ROOM_NOT_UNLOCKED")?,"play_id":0}));
                    }
                    if !(0..=86_400_000).contains(&finish_time) {
                        return Ok(json!({"result":self.invalid()?,"play_id":0}));
                    }
                    self.db()?.execute(
                        "INSERT INTO qy_abyss_room VALUES(?1,?2,?3,?4,?5) ON CONFLICT(role,abyss,layer,room_index) DO UPDATE SET finish_time=excluded.finish_time",
                        params![self.role()?, abyss_id, layer, room, finish_time],
                    )?;
                    if i(&active, "room") == room && (room as usize) < rooms.len() {
                        self.db()?.execute(
                            "UPDATE qy_abyss_active SET room=room+1 WHERE role=?1",
                            [self.role()?],
                        )?;
                    }
                    Ok(json!({"result":0,"play_id":i(&active, "play_id")}))
                })();
                vec![self.r("SC_RES_ABYSS_PROGRESS_UPDATE", reply?)?]
            }
            "CS_REQ_ABYSS_FINISH" => {
                let abyss_id = i(r, "abyss_id");
                let win = flag(r, "is_win");
                let reason = i(r, "finish_reason");
                let normal =
                    i64::from(self.content.enum_value("EnmAbyssFinishReason", "ENM_ABYSS_FINISH_REASON_NORMAL")?);
                let give_up = i64::from(
                    self.content.enum_value("EnmAbyssFinishReason", "ENM_ABYSS_FINISH_REASON_GIVE_UP")?,
                );
                let replay = i64::from(
                    self.content.enum_value("EnmAbyssFinishReason", "ENM_ABYSS_FINISH_REASON_REPLAY")?,
                );
                if ![normal, give_up, replay].contains(&reason) || win && reason != normal {
                    return Ok(Some(vec![self.r(
                        "SC_RES_ABYSS_FINISH",
                        json!({"result":self.invalid()?,"abyss_id":abyss_id}),
                    )?]));
                }
                if self.abyss_row(abyss_id).is_none() {
                    return Ok(Some(vec![self.r(
                        "SC_RES_ABYSS_FINISH",
                        json!({"result":self.catalog().code("ENM_TEXT_ABYSS_NOT_EXIST")?,"abyss_id":abyss_id}),
                    )?]));
                }
                let active = self.abyss_active()?;
                let active = match active.filter(|a| i(a, "abyss") == abyss_id) {
                    Some(active) => active,
                    None if !win && (reason == give_up || reason == replay) => {
                        let total = self.abyss_star_total(abyss_id)?;
                        return Ok(Some(vec![self.r(
                            "SC_RES_ABYSS_FINISH",
                            json!({"result":0,"abyss_id":abyss_id,"layer":0,"cur_star":0,"layer_star":0,"abyss_star":total}),
                        )?]));
                    }
                    None => {
                        return Ok(Some(vec![self.r(
                            "SC_RES_ABYSS_FINISH",
                            json!({"result":self.catalog().code("ENM_TEXT_ABYSS_NOT_START")?,"abyss_id":abyss_id}),
                        )?]));
                    }
                };
                let layer = i(&active, "layer");
                let Some(layer_row) = self.abyss_layer(abyss_id, layer) else {
                    return Ok(Some(vec![self.r(
                        "SC_RES_ABYSS_FINISH",
                        json!({"result":self.catalog().code("ENM_TEXT_ABYSS_LAYER_NOT_EXIST")?,"abyss_id":abyss_id}),
                    )?]));
                };
                if win {
                    let rooms = numbers(layer_row, "RoomID").len() as i64;
                    let recorded = query(
                        self.db()?,
                        "SELECT room_index,finish_time FROM qy_abyss_room WHERE role=?1 AND abyss=?2 AND layer=?3 ORDER BY room_index",
                        params![self.role()?, abyss_id, layer],
                    )?;
                    let complete = (1..=rooms).all(|index| {
                        recorded
                            .iter()
                            .any(|r| i(r, "room_index") == index)
                    });
                    if !complete {
                        return Ok(Some(vec![self.r(
                            "SC_RES_ABYSS_FINISH",
                            json!({"result":self.catalog().code("ENM_TEXT_ABYSS_LAYER_NOT_FINISH")?,"abyss_id":abyss_id,"layer":layer}),
                        )?]));
                    }
                    let total_ms: i64 = recorded.iter().map(|r| i(r, "finish_time")).sum();
                    let reported = numbers(r, "task_finish");
                    let mut star = 0i64;
                    for target in numbers(layer_row, "TargetTasks") {
                        let Some(task) = self
                            .content
                            .row("abyss", "p_abysstargettasktable", target)
                        else {
                            continue;
                        };
                        if reported.contains(&target) {
                            let threshold = i(task, "CostTime")
                                .checked_mul(1000)
                                .context("Abyss target time overflow")?;
                            if total_ms < threshold {
                                star += 1;
                            }
                        }
                    }
                    let (previous, _) = self.abyss_layer_star_clear(abyss_id, layer)?;
                    let layer_star = previous.max(star);
                    self.db()?.execute(
                        "INSERT INTO qy_abyss_clear VALUES(?1,?2,?3,?4,1) ON CONFLICT(role,abyss,layer) DO UPDATE SET star=MAX(star,excluded.star),passed=1",
                        params![self.role()?, abyss_id, layer, layer_star],
                    )?;
                    self.db()?.execute(
                        "DELETE FROM qy_abyss_active WHERE role=?1",
                        [self.role()?],
                    )?;
                    let total = self.abyss_star_total(abyss_id)?;
                    vec![self.r(
                        "SC_RES_ABYSS_FINISH",
                        json!({"result":0,"abyss_id":abyss_id,"layer":layer,"cur_star":star,"layer_star":layer_star,"abyss_star":total}),
                    )?]
                } else {
                    let (previous, _) = self.abyss_layer_star_clear(abyss_id, layer)?;
                    self.db()?.execute(
                        "DELETE FROM qy_abyss_active WHERE role=?1",
                        [self.role()?],
                    )?;
                    self.db()?.execute(
                        "DELETE FROM qy_abyss_room WHERE role=?1 AND abyss=?2 AND layer=?3",
                        params![self.role()?, abyss_id, layer],
                    )?;
                    let total = self.abyss_star_total(abyss_id)?;
                    vec![self.r(
                        "SC_RES_ABYSS_FINISH",
                        json!({"result":0,"abyss_id":abyss_id,"layer":layer,"cur_star":0,"layer_star":previous,"abyss_star":total}),
                    )?]
                }
            }
            "CS_REQ_ABYSS_ENTER_ALREADY" => {
                let reply = if let Some(active) = self.abyss_active()? {
                    json!({"result":0,"abyss_id":i(&active,"abyss"),"layer":i(&active,"layer"),"room":i(&active,"room")})
                } else {
                    json!({"result":self.catalog().code("ENM_TEXT_ABYSS_NOT_START")?})
                };
                vec![self.r("SC_RES_ABYSS_ENTER_ALREADY", reply)?]
            }
            "CS_REQ_ABYSS_STAR_AWARD" => {
                let abyss_id = i(r, "abyss_id");
                if self.abyss_row(abyss_id).is_none() {
                    return Ok(Some(vec![self.r(
                        "SC_RES_ABYSS_STAR_AWARD",
                        json!({"result":self.catalog().code("ENM_TEXT_ABYSS_NOT_EXIST")?,"abyss_id":abyss_id,"star_count":0}),
                    )?]));
                }
                let total_star = self.abyss_star_total(abyss_id)?;
                let awarded = self.abyss_awarded(abyss_id)?;
                let mut eligible: Vec<&Value> = self
                    .content
                    .table("abyss", "p_abyssrewardtable")
                    .iter()
                    .filter(|row| {
                        i(row, "AbyssID") == abyss_id
                            && i(row, "Star") <= total_star
                            && i(row, "Star") > awarded
                    })
                    .collect();
                eligible.sort_by_key(|row| i(row, "Star"));
                if eligible.is_empty() {
                    return Ok(Some(vec![self.r(
                        "SC_RES_ABYSS_STAR_AWARD",
                        json!({"result":self.catalog().code("ENM_TEXT_ABYSS_STAR_AWARD_ALL")?,"abyss_id":abyss_id,"star_count":awarded,"award_list":[]}),
                    )?]));
                }
                let new_awarded = eligible
                    .iter()
                    .map(|r| i(r, "Star"))
                    .max()
                    .unwrap_or(awarded);
                let result = self.economic_tx(|| -> Result<AbyssRewards> {
                    let mut totals = std::collections::BTreeMap::<i64, i64>::new();
                    for row in &eligible {
                        let drop = i(row, "Drop");
                        if drop <= 0 {
                            continue;
                        }
                        for (item, count) in self.fixed_drop(drop)? {
                            let entry = totals.entry(item).or_default();
                            *entry = entry
                                .checked_add(count)
                                .context("Abyss reward overflow")?;
                        }
                    }
                    let items: Vec<(i64, i64)> = totals.into_iter().collect();
                    let reason = self
                        .content
                        .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_ABYSS_STAR_REWARD")?;
                    let changes = self.grant_assets(
                        &items,
                        &format!("abyss-star:{abyss_id}:{new_awarded}"),
                        reason,
                    )?;
                    self.db()?.execute(
                        "INSERT INTO qy_abyss_award VALUES(?1,?2,?3) ON CONFLICT(role,abyss) DO UPDATE SET star_awarded=excluded.star_awarded",
                        params![self.role()?, abyss_id, new_awarded],
                    )?;
                    Ok((items, changes))
                });
                match result {
                    Ok((items, changes)) => {
                        let award_list: Vec<_> = items
                            .iter()
                            .map(|(id, num)| json!({"item_id":id,"item_num":num}))
                            .collect();
                        let mut replies = vec![self.r(
                            "SC_RES_ABYSS_STAR_AWARD",
                            json!({
                                "result":0,
                                "star_count":new_awarded,
                                "award_list":award_list,
                                "abyss_id":abyss_id
                            }),
                        )?];
                        replies.extend(changes);
                        replies
                    }
                    Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                        vec![self.r(
                            "SC_RES_ABYSS_STAR_AWARD",
                            json!({"result":self.invalid()?,"abyss_id":abyss_id,"star_count":awarded,"award_list":[]}),
                        )?]
                    }
                    Err(e) => return Err(e),
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(out))
    }
}
