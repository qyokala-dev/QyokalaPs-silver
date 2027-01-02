use super::economy::{RuleViolation, check, numbers};
use super::progression::reward_pairs;
use super::*;
use rusqlite::params;
#[derive(Debug)]
pub(super) struct AffinityError(pub(super) i32);
impl std::fmt::Display for AffinityError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Affinity native error {}", self.0)
    }
}
impl std::error::Error for AffinityError {}
fn valid_date(s: &str) -> bool {
    s.len() == 10
        && s.is_ascii()
        && s.as_bytes()[4] == b'-'
        && s.as_bytes()[7] == b'-'
        && super::events::valid_day(&s.replace('-', ""))
}
impl Game {
    pub(super) fn affinity_check(&self, condition: bool, suffix: &str) -> Result<()> {
        if condition {
            Ok(())
        } else {
            Err(AffinityError(
                self.catalog()
                    .code(&format!("ENM_TEXT_AFFINITY_{suffix}"))?,
            )
            .into())
        }
    }
    pub(super) fn affinity_constant(&self, name: &str) -> Result<i64> {
        let key = i(&self.content.domain("affinity")["common_keys"], name);
        self.content
            .table("affinity", "p_affinitycommon")
            .iter()
            .find(|r| i(r, "Key") == key)
            .map(|r| i(r, "Value"))
            .context("Affinity constant missing")
    }
    fn affinity_level(&self, character: i64, level: i64) -> Result<&Value> {
        self.content
            .table("affinity", "p_affinitylevel")
            .iter()
            .find(|r| i(r, "CharacterID") == character && i(r, "Level") == level)
            .context("Affinity level missing")
    }
    fn affinity_daily(&self) -> Result<(String, i64)> {
        let day = super::gacha::day(crate::now() as i64, 0);
        let today = format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..]);
        self.db()?.execute(
            "INSERT OR IGNORE INTO qy_affinity_day VALUES(?1,?2,0)",
            params![self.role()?, today],
        )?;
        let row = query(
            self.db()?,
            "SELECT day,used FROM qy_affinity_day WHERE role=?1",
            [self.role()?],
        )?
        .remove(0);
        let previous = row["day"]
            .as_str()
            .context("Stored affinity date missing")?;
        let used = i(&row, "used");
        ensure!(
            valid_date(previous)
                && (0..=self.affinity_constant("MaxGiftLimitAllCharacter")?).contains(&used),
            "Stored affinity daily quota invalid"
        );
        if today.as_str() > previous {
            self.db()?.execute(
                "UPDATE qy_affinity_day SET day=?1,used=0 WHERE role=?2",
                params![today, self.role()?],
            )?;
            Ok((today, 0))
        } else {
            Ok((previous.to_owned(), used))
        }
    }
    pub(super) fn affinity_character(&self, uid: i64) -> Result<i64> {
        let row = query(
            self.db()?,
            "SELECT character FROM qy_character WHERE role=?1 AND instance=?2",
            params![self.role()?, uid],
        )?;
        let id = row.first().map_or(0, |r| i(r, "character"));
        self.affinity_check(
            numbers(self.content.domain("affinity"), "characters").contains(&id),
            "INVALID_CHARUID",
        )?;
        Ok(id)
    }
    pub(super) fn affinity_unlocked(
        &self,
        character: i64,
        level: i64,
        field: &str,
    ) -> HashSet<i64> {
        self.content
            .table("affinity", "p_affinitylevel")
            .iter()
            .filter(|r| i(r, "CharacterID") == character && i(r, "Level") <= level)
            .flat_map(|r| numbers(r, field))
            .collect()
    }
    pub(super) fn affinity_validate_reads(&self, data: &Value, character: i64) -> Result<()> {
        let red = &data["red_point_info"];
        let stage = i(self.affinity_level(character, i(data, "level"))?, "Stage");
        let unlocked_photos = numbers(data, "unlocked_memoir_photos");
        let photo_set: HashSet<i64> = unlocked_photos.iter().copied().collect();
        let read_photos = numbers(red, "read_memoir_photos");
        let read_events = numbers(red, "read_memoir_events");
        let cover = i(data, "cover_photo_id");
        let assistant = i(data, "assistant_pos");
        // The couple actions and date tasks are recorded by the authored
        // interaction protocols, so their identities are validated instead of
        // rejected.
        let couple_actions = numbers(red, "completed_couple_action_ids");
        let date_tasks = numbers(data, "completed_date_task_ids");
        let authored_date_tasks = self.affinity_date_tasks();
        ensure!(
            (0..=stage).contains(&i(red, "read_stage"))
                && (assistant == 0
                    || self
                        .content
                        .row("affinity", "c_affinityassistantpos", assistant)
                        .is_some())
                && (cover == 0 || photo_set.contains(&cover))
                && unlocked_photos.len() <= 256
                && photo_set.len() == unlocked_photos.len()
                && unlocked_photos.iter().all(|id| {
                    self.content
                        .row("affinity", "c_affinitymemoir", *id)
                        .is_some_and(|row| i(row, "CharacterID") == character)
                })
                && read_photos.len() <= 256
                && read_photos.iter().collect::<HashSet<_>>().len() == read_photos.len()
                && read_photos.iter().all(|id| photo_set.contains(id))
                && read_events.len() <= 4096
                && read_events.iter().all(|id| *id > 0)
                && read_events.iter().collect::<HashSet<_>>().len() == read_events.len()
                && couple_actions.len() <= 256
                && couple_actions.iter().collect::<HashSet<_>>().len() == couple_actions.len()
                && couple_actions.iter().all(|id| {
                    self.content
                        .row("affinity", "c_affinityanimation", *id)
                        .is_some()
                })
                && date_tasks.len() <= 256
                && date_tasks.iter().collect::<HashSet<_>>().len() == date_tasks.len()
                && date_tasks.iter().all(|id| authored_date_tasks.contains(id)),
            "Stored affinity contains unsupported progress"
        );
        for (field, authored) in [
            ("read_intel_ids", "UnlockIntel"),
            ("read_voice_ids", "UnlockVoices"),
        ] {
            let ids = numbers(red, field);
            let allowed = self.affinity_unlocked(character, i(data, "level"), authored);
            ensure!(
                ids.len() <= 4096
                    && ids.iter().collect::<HashSet<_>>().len() == ids.len()
                    && ids.iter().all(|id| allowed.contains(id)),
                "Stored affinity read identity locked"
            );
        }
        Ok(())
    }
    pub(super) fn affinity_read(&self, uid: i64) -> Result<Value> {
        let character = self.affinity_character(uid)?;
        let (day, _) = self.affinity_daily()?;
        let first = json!({"char_uid":uid,"level":1,"exp":0,"claimed_reward_level":0,"total_gift_count":0,"red_point_info":{}});
        self.db()?.execute(
            "INSERT OR IGNORE INTO qy_affinity VALUES(?1,?2,?3,?4,0,0)",
            params![
                self.role()?,
                uid,
                self.catalog().encode("msg.AffinityInfo", &first)?,
                day
            ],
        )?;
        let row = query(
            self.db()?,
            "SELECT data,day,used,gift_exp FROM qy_affinity WHERE role=?1 AND uid=?2",
            params![self.role()?, uid],
        )?
        .remove(0);
        let mut data = self
            .catalog()
            .decode("msg.AffinityInfo", &blob(&row["data"])?)?;
        let definition = self.affinity_level(character, i(&data, "level"))?;
        let previous = row["day"]
            .as_str()
            .context("Stored affinity date missing")?;
        let limit = self.affinity_constant("MaxGiftLimitPerCharacter")?;
        ensure!(
            i(&data, "char_uid") == uid
                && i(&data, "exp") >= 0
                && if i(definition, "Exp") == 0 {
                    i(&data, "exp") == 0
                } else {
                    i(&data, "exp") < i(definition, "Exp")
                },
            "Stored affinity level invalid"
        );
        ensure!(
            (0..=i(&data, "level")).contains(&i(&data, "claimed_reward_level"))
                && i(&data, "total_gift_count") >= 0
                && (0..=limit).contains(&i(&row, "used"))
                && (0..self.affinity_constant("ReturnGiftAffinityThreshold")?)
                    .contains(&i(&row, "gift_exp"))
                && valid_date(previous)
                && previous <= day.as_str(),
            "Stored affinity quota invalid"
        );
        self.affinity_validate_reads(&data, character)?;
        let mut used = i(&row, "used");
        if previous != day {
            self.db()?.execute(
                "UPDATE qy_affinity SET day=?1,used=0 WHERE role=?2 AND uid=?3",
                params![day, self.role()?, uid],
            )?;
            used = 0;
        }
        data["remaining_day_gift_cnt"] = json!(limit - used);
        data["remaining_extra_day_gift_cnt"] = json!(0);
        Ok(data)
    }
    pub(super) fn affinity_save(&self, data: &Value) -> Result<()> {
        self.db()?.execute(
            "UPDATE qy_affinity SET data=?1 WHERE role=?2 AND uid=?3",
            params![
                self.catalog().encode("msg.AffinityInfo", data)?,
                self.role()?,
                i(data, "char_uid")
            ],
        )?;
        Ok(())
    }
    fn affinity_quotas(&self) -> Result<Vec<Value>> {
        let rows = query(
            self.db()?,
            "SELECT type,task,action,character,remaining,given FROM qy_affinity_task_gift WHERE role=?1 ORDER BY type,task,action LIMIT 4097",
            [self.role()?],
        )?;
        ensure!(rows.len() <= 4096, "Affinity quota count exceeds bound");
        for r in &rows {
            let expected_character = i(r, "character").to_string();
            let expected_count = (i(r, "remaining") + i(r, "given")).to_string();
            let action = self
                .content
                .actions
                .get(&(i(r, "type"), i(r, "action")))
                .context("Stored quota action missing")?;
            ensure!(
                i(action, "server_target_type") == 53
                    && self
                        .content
                        .steps
                        .get(&(i(r, "type"), i(action, "origin_step")))
                        .is_some_and(|s| i(s, "origin_task_id") == i(r, "task"))
                    && numbers(self.content.domain("affinity"), "characters")
                        .contains(&i(r, "character"))
                    && action["server_param1"].as_str() == Some(expected_character.as_str())
                    && i(r, "remaining") >= 0
                    && i(r, "given") >= 0
                    && action["server_param2"].as_str() == Some(expected_count.as_str()),
                "Stored quota differs from authored action"
            );
        }
        Ok(rows)
    }
    pub(super) fn affinity_snapshot(&self) -> Result<Value> {
        let mut owned = Vec::new();
        let characters = numbers(self.content.domain("affinity"), "characters");
        for c in self.characters()?.iter().take(257) {
            if characters.contains(&i(c, "character_id")) {
                owned.push(self.affinity_read(i(c, "inst_id"))?);
            }
        }
        let mut quotas = std::collections::BTreeMap::new();
        for r in self.affinity_quotas()? {
            *quotas.entry(i(&r, "character")).or_insert(0i64) += i(&r, "remaining");
        }
        Ok(
            json!({"affinity_list":owned,"total_remaining_day_gift_cnt":self.affinity_constant("MaxGiftLimitAllCharacter")?-self.affinity_daily()?.1,"task_gift_quota_list":quotas.iter().map(|(id,count)|json!({"char_id":id,"cnt":count})).collect::<Vec<_>>(),"daily_invite_remaining_cnt":self.affinity_invite_remaining()?}),
        )
    }
    pub(super) fn affinity_grant_quota(
        &self,
        kind: i64,
        task: i64,
        action: &Value,
    ) -> Result<Vec<Envelope>> {
        let character =
            super::quest_actions::positive(action["server_param1"].as_str().unwrap_or(""))?;
        let count = super::quest_actions::positive(action["server_param2"].as_str().unwrap_or(""))?;
        check(
            numbers(self.content.domain("affinity"), "characters").contains(&character)
                && (1..=100).contains(&count)
                && i(action, "server_target_type") == 53
                && self
                    .content
                    .steps
                    .get(&(kind, i(action, "origin_step")))
                    .is_some_and(|s| i(s, "origin_task_id") == task),
            "Authored affinity quota invalid",
        )?;
        let changed = self.db()?.execute(
            "INSERT OR IGNORE INTO qy_affinity_task_gift VALUES(?1,?2,?3,?4,?5,?6,0)",
            params![self.role()?, kind, task, i(action, "ID"), character, count],
        )?;
        self.affinity_quotas()?;
        Ok(if changed == 0 {
            vec![]
        } else {
            vec![self.r("SC_AFFINITY_INFO_UPDATE_NTF", self.affinity_snapshot()?)?]
        })
    }
    pub(super) fn affinity_has_gift(&self, kind: i64, task: i64, character: i64) -> Result<bool> {
        Ok(self.affinity_quotas()?.iter().any(|r| {
            i(r, "type") == kind
                && i(r, "task") == task
                && i(r, "character") == character
                && i(r, "given") > 0
        }))
    }
    pub(super) fn affinity_event_rule(&self, event_type: i64) -> Option<&Value> {
        self.content
            .table("affinity", "p_affinityevent")
            .iter()
            .find(|r| i(r, "Event") == event_type)
    }
    fn affinity_memoir_config(&self, character: i64, event_type: i64) -> Option<&Value> {
        self.content
            .table("affinity", "c_affinityevent")
            .iter()
            .find(|r| i(r, "CharacterID") == character && i(r, "Event") == event_type)
    }
    // Mirrors s_CSM_A_AffinityMemoir:_GetEventTextIDs/_ParseEventTextConfig so every
    // stored record can be resolved to non-zero title and content text IDs by the client.
    fn memoir_text_resolves(value: &Value, param: i64) -> bool {
        let Some(text) = value.as_str() else {
            return false;
        };
        if text.contains('=') {
            return text.split('#').any(|segment| {
                let mut parts = segment.trim().split('=');
                let key = parts.next().and_then(|v| v.trim().parse::<i64>().ok());
                let id = parts.next().and_then(|v| v.trim().parse::<i64>().ok());
                parts.next().is_none() && key == Some(param) && id.is_some_and(|v| v > 0)
            });
        }
        text.trim().parse::<i64>().is_ok_and(|id| id > 0)
    }
    fn memoir_param_for(&self, character: i64, rule: &Value, requested: i64) -> Option<i64> {
        if !(0..=i64::from(u32::MAX)).contains(&requested) {
            return None;
        }
        let record_args = numbers(rule, "RecordArgs");
        let config = self.affinity_memoir_config(character, i(rule, "Event"))?;
        let param = if !record_args.is_empty() {
            let p = if requested != 0 {
                requested
            } else {
                record_args[0]
            };
            if !record_args.contains(&p) {
                return None;
            }
            p
        } else if config["Titles"].as_str().unwrap_or("").contains('=') {
            requested
        } else {
            0
        };
        if Self::memoir_text_resolves(&config["Titles"], param)
            && Self::memoir_text_resolves(&config["Contents"], param)
        {
            Some(param)
        } else {
            None
        }
    }
    pub(super) fn affinity_memoir_insert(
        &self,
        char_uid: i64,
        rule: &Value,
        requested_param: i64,
        out: &mut Vec<Envelope>,
    ) -> Result<bool> {
        if !flag(rule, "IsRecord") {
            return Ok(false);
        }
        let character = self.affinity_character(char_uid)?;
        let event_type = i(rule, "Event");
        let Some(param) = self.memoir_param_for(character, rule, requested_param) else {
            return Ok(false);
        };
        let existing = query(
            self.db()?,
            "SELECT COUNT(*) AS count FROM qy_affinity_memoir WHERE role=?1 AND char_uid=?2 AND event_type=?3 AND param=?4",
            params![self.role()?, char_uid, event_type, param],
        )?;
        if existing.first().map_or(0, |r| i(r, "count")) > 0 {
            return Ok(false);
        }
        let stats = query(
            self.db()?,
            "SELECT COALESCE(MAX(id),0) AS max_id, COUNT(*) AS count FROM qy_affinity_memoir WHERE role=?1 AND char_uid=?2",
            params![self.role()?, char_uid],
        )?;
        let max_id = i(&stats[0], "max_id");
        let count = i(&stats[0], "count");
        ensure!(
            max_id < i64::from(u32::MAX) && count < 1024,
            "Memoir event record limit reached"
        );
        let next_id = max_id + 1;
        let mut data = self.affinity_read(char_uid)?;
        let companion_days = i(&data, "total_companion_days")
            .max(0)
            .min(i64::from(u32::MAX));
        let create_ts = crate::now().min(u64::from(u32::MAX)) as i64;
        self.db()?.execute(
            "INSERT INTO qy_affinity_memoir(role,char_uid,id,event_type,param,create_ts,companion_days,is_favorite,is_read) VALUES(?1,?2,?3,?4,?5,?6,?7,0,0)",
            params![self.role()?, char_uid, next_id, event_type, param, create_ts, companion_days],
        )?;
        let item = json!({
            "char_uid": char_uid,
            "id": next_id,
            "event_type": event_type,
            "param": param,
            "create_ts": create_ts,
            "companion_days": companion_days,
            "is_favorite": false,
            "is_read": false,
        });
        out.push(self.r(
            "SC_AFFINITY_MEMOIR_EVENT_ADD_NTF",
            json!({"memoir_event": item}),
        )?);
        // Souvenir memoir events (event_type 25) carry a photo ID in RecordArgs and unlock it.
        if event_type == 25
            && param > 0
            && self
                .content
                .row("affinity", "c_affinitymemoir", param)
                .is_some_and(|row| i(row, "CharacterID") == character)
        {
            let mut photos = numbers(&data, "unlocked_memoir_photos");
            if !photos.contains(&param) {
                photos.push(param);
                photos.sort_unstable();
                data["unlocked_memoir_photos"] = json!(photos);
                self.affinity_validate_reads(&data, character)?;
                self.affinity_save(&data)?;
            }
        }
        Ok(true)
    }
    fn affinity_memoir_rows(&self) -> Result<Vec<Value>> {
        Ok(query(
            self.db()?,
            "SELECT char_uid,id,event_type,param,create_ts,companion_days,is_favorite,is_read FROM qy_affinity_memoir WHERE role=?1 ORDER BY char_uid,id",
            params![self.role()?],
        )?
        .into_iter()
        .map(|row| {
            json!({
                "char_uid": i(&row, "char_uid"),
                "id": i(&row, "id"),
                "event_type": i(&row, "event_type"),
                "param": i(&row, "param"),
                "create_ts": i(&row, "create_ts"),
                "companion_days": i(&row, "companion_days"),
                "is_favorite": i(&row, "is_favorite") != 0,
                "is_read": i(&row, "is_read") != 0,
            })
        })
        .collect())
    }
    fn affinity_limit_consume(&self, char_uid: i64, rule: &Value, count: i64) -> Result<i64> {
        let (day, _) = self.affinity_daily()?;
        let event_type = i(rule, "Event");
        let limit_type = i(rule, "LimitType");
        let limit_value = i(rule, "LimitValue");
        let per_exp = i(rule, "AffinityValue").max(0);
        let period = if limit_type == 3 {
            "life".to_owned()
        } else {
            day.clone()
        };
        let used = query(
            self.db()?,
            "SELECT used FROM qy_affinity_event_limit WHERE role=?1 AND char_uid=?2 AND event_type=?3 AND period=?4",
            params![self.role()?, char_uid, event_type, period],
        )?
        .first()
        .map_or(0, |r| i(r, "used"));
        let requested = count.clamp(1, 1000);
        let mut allowed = if limit_type != 1 && limit_value > 0 {
            requested.min((limit_value - used).max(0))
        } else {
            requested
        };
        let cap = self.affinity_constant("DailyMaxEventAffinityValue")?;
        if cap > 0 && per_exp > 0 {
            let today_exp = query(
                self.db()?,
                "SELECT exp FROM qy_affinity_event_day WHERE role=?1 AND day=?2",
                params![self.role()?, day],
            )?
            .first()
            .map_or(0, |r| i(r, "exp"));
            allowed = allowed.min(((cap - today_exp).max(0)) / per_exp);
        }
        if allowed > 0 {
            self.db()?.execute(
                "INSERT INTO qy_affinity_event_limit(role,char_uid,event_type,period,used) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(role,char_uid,event_type,period) DO UPDATE SET used=used+excluded.used",
                params![self.role()?, char_uid, event_type, period, allowed],
            )?;
            let delta_exp = per_exp * allowed;
            if delta_exp > 0 {
                self.db()?.execute(
                    "INSERT INTO qy_affinity_event_day(role,day,exp) VALUES(?1,?2,?3) ON CONFLICT(role,day) DO UPDATE SET exp=exp+excluded.exp",
                    params![self.role()?, day, delta_exp],
                )?;
            }
        }
        Ok(allowed)
    }
    fn affinity_apply_exp(&self, character: i64, data: &mut Value, gain: i64) -> Result<()> {
        if gain <= 0 {
            return Ok(());
        }
        let mut level = i(data, "level");
        let mut exp = i(data, "exp")
            .checked_add(gain)
            .context("Affinity experience overflow")?;
        for _ in 0..256 {
            let d = self.affinity_level(character, level)?;
            let required = i(d, "Exp");
            if required <= 0
                || exp < required
                || i(d, "BreakTaskId") != 0
                || self.affinity_level(character, level + 1).is_err()
            {
                break;
            }
            exp -= required;
            level += 1;
            if i(self.affinity_level(character, level)?, "Exp") == 0 {
                exp = 0;
                break;
            }
        }
        data["level"] = json!(level);
        data["exp"] = json!(exp);
        Ok(())
    }
    pub(super) fn affinity_run_event_rule(
        &self,
        rule: &Value,
        targets: &[i64],
        count: i64,
        param: i64,
        out: &mut Vec<Envelope>,
    ) -> Result<bool> {
        let mut any_applied = false;
        let mut exp_changed = false;
        let per_exp = i(rule, "AffinityValue").max(0);
        for &uid in targets {
            let applied = self.affinity_limit_consume(uid, rule, count)?;
            if applied == 0 {
                continue;
            }
            any_applied = true;
            if per_exp > 0 {
                let character = self.affinity_character(uid)?;
                let mut data = self.affinity_read(uid)?;
                self.affinity_apply_exp(character, &mut data, per_exp * applied)?;
                self.affinity_validate_reads(&data, character)?;
                self.affinity_save(&data)?;
                exp_changed = true;
            }
            if flag(rule, "IsRecord") {
                self.affinity_memoir_insert(uid, rule, param, out)?;
            }
        }
        if exp_changed {
            out.push(self.r("SC_AFFINITY_INFO_UPDATE_NTF", self.affinity_snapshot()?)?);
        }
        Ok(any_applied)
    }
    // A gameplay subsystem reports its own affinity event, for example a
    // collected object or a cleared world battle.
    pub(super) fn affinity_run_team_event(
        &self,
        event_type: i64,
        out: &mut Vec<Envelope>,
    ) -> Result<()> {
        let Some(rule) = self.affinity_event_rule(event_type) else {
            return Ok(());
        };
        let Some(targets) = self.affinity_event_targets(rule, 0)? else {
            return Ok(());
        };
        self.affinity_run_event_rule(rule, &targets, 1, 0, out)?;
        Ok(())
    }
    fn affinity_event_targets(&self, rule: &Value, char_uid: i64) -> Result<Option<Vec<i64>>> {
        if char_uid > 0 {
            self.affinity_character(char_uid)?;
            return Ok(Some(vec![char_uid]));
        }
        if i(rule, "Target") != 2 {
            return Ok(None);
        }
        let eligible: HashSet<i64> = numbers(self.content.domain("affinity"), "characters")
            .into_iter()
            .collect();
        let mut targets: Vec<i64> = query(
            self.db()?,
            "SELECT instance,character FROM qy_character WHERE role=?1",
            [self.role()?],
        )?
        .into_iter()
        .filter(|row| eligible.contains(&i(row, "character")))
        .map(|row| i(&row, "instance"))
        .take(64)
        .collect();
        targets.sort_unstable();
        targets.dedup();
        Ok(Some(targets))
    }
    fn affinity_extended(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        if !matches!(
            name,
            "CS_REQ_AFFINITY_MEMOIR_EVENT_LIST"
                | "CS_REQ_AFFINITY_READ_MEMOIR_EVENT"
                | "CS_REQ_AFFINITY_MEMOIR_FAVORITE"
                | "CS_REQ_AFFINITY_READ_MEMOIR_PHOTO"
                | "CS_REQ_AFFINITY_SET_COVER_PHOTO"
                | "CS_REQ_AFFINITY_ASSISTANT"
                | "CS_REQ_AFFINITY_EVENT"
        ) {
            return Ok(None);
        }
        if name == "CS_REQ_AFFINITY_MEMOIR_EVENT_LIST" {
            return Ok(Some(vec![self.r(
                "SC_RES_AFFINITY_MEMOIR_EVENT_LIST",
                json!({"result": 0, "memoir_events": self.affinity_memoir_rows()?}),
            )?]));
        }
        let response = name.replacen("CS_REQ_", "SC_RES_", 1);
        let uid = i(r, "char_uid");
        let invalid_reply = || {
            self.r(
                &response,
                json!({"result": self.invalid()?, "char_uid": uid}),
            )
        };

        let result: Result<Vec<Envelope>> = match name {
            "CS_REQ_AFFINITY_READ_MEMOIR_EVENT" => {
                let ids = numbers(r, "ids");
                if uid <= 0
                    || !(1..=256).contains(&ids.len())
                    || ids.iter().any(|id| *id <= 0 || *id > i64::from(u32::MAX))
                    || ids.iter().collect::<HashSet<_>>().len() != ids.len()
                {
                    return Ok(Some(vec![invalid_reply()?]));
                }
                self.economic_tx(|| {
                    let character = self.affinity_character(uid)?;
                    let mut data = self.affinity_read(uid)?;
                    let mut existing = HashSet::new();
                    for row in query(
                        self.db()?,
                        "SELECT id FROM qy_affinity_memoir WHERE role=?1 AND char_uid=?2",
                        params![self.role()?, uid],
                    )? {
                        existing.insert(i(&row, "id"));
                    }
                    if !ids.iter().all(|id| existing.contains(id)) {
                        return Ok(vec![invalid_reply()?]);
                    }
                    for id in &ids {
                        self.db()?.execute(
                            "UPDATE qy_affinity_memoir SET is_read=1 WHERE role=?1 AND char_uid=?2 AND id=?3",
                            params![self.role()?, uid, id],
                        )?;
                    }
                    let mut read_ids: Vec<i64> = query(
                        self.db()?,
                        "SELECT id FROM qy_affinity_memoir WHERE role=?1 AND char_uid=?2 AND is_read=1",
                        params![self.role()?, uid],
                    )?
                    .iter()
                    .map(|row| i(row, "id"))
                    .collect();
                    read_ids.sort_unstable();
                    let mut red = data
                        .get("red_point_info")
                        .filter(|v| v.is_object())
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    red["read_memoir_events"] = json!(read_ids);
                    data["red_point_info"] = red;
                    self.affinity_validate_reads(&data, character)?;
                    self.affinity_save(&data)?;
                    Ok(vec![self.r(
                        &response,
                        json!({"result": 0, "char_uid": uid, "read_ids": read_ids}),
                    )?])
                })
            }
            "CS_REQ_AFFINITY_MEMOIR_FAVORITE" => {
                let id = i(r, "id");
                if uid <= 0 || id <= 0 || id > i64::from(u32::MAX) {
                    return Ok(Some(vec![invalid_reply()?]));
                }
                let is_favorite = r["is_favorite"].as_bool().unwrap_or(false);
                self.economic_tx(|| {
                    self.affinity_character(uid)?;
                    let changed = self.db()?.execute(
                        "UPDATE qy_affinity_memoir SET is_favorite=?1 WHERE role=?2 AND char_uid=?3 AND id=?4",
                        params![i64::from(is_favorite), self.role()?, uid, id],
                    )?;
                    if changed == 0 {
                        return Ok(vec![invalid_reply()?]);
                    }
                    Ok(vec![self.r(
                        &response,
                        json!({"result": 0, "char_uid": uid, "id": id, "is_favorite": is_favorite}),
                    )?])
                })
            }
            "CS_REQ_AFFINITY_READ_MEMOIR_PHOTO" => {
                let ids = numbers(r, "memoir_photo_ids");
                if uid <= 0
                    || !(1..=128).contains(&ids.len())
                    || ids.iter().any(|id| *id <= 0)
                    || ids.iter().collect::<HashSet<_>>().len() != ids.len()
                {
                    return Ok(Some(vec![invalid_reply()?]));
                }
                self.economic_tx(|| {
                    let character = self.affinity_character(uid)?;
                    let mut data = self.affinity_read(uid)?;
                    let unlocked: HashSet<i64> = numbers(&data, "unlocked_memoir_photos")
                        .into_iter()
                        .collect();
                    if !ids.iter().all(|id| unlocked.contains(id)) {
                        return Ok(vec![invalid_reply()?]);
                    }
                    let mut all = numbers(&data["red_point_info"], "read_memoir_photos");
                    all.extend(ids);
                    all.sort_unstable();
                    all.dedup();
                    let mut red = data
                        .get("red_point_info")
                        .filter(|v| v.is_object())
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    red["read_memoir_photos"] = json!(all);
                    data["red_point_info"] = red;
                    self.affinity_validate_reads(&data, character)?;
                    self.affinity_save(&data)?;
                    Ok(vec![self.r(
                        &response,
                        json!({"result": 0, "char_uid": uid, "read_memoir_photos": all}),
                    )?])
                })
            }
            "CS_REQ_AFFINITY_SET_COVER_PHOTO" => {
                let photo = i(r, "memoir_photo_id");
                if uid <= 0 || !(0..=i64::from(u32::MAX)).contains(&photo) {
                    return Ok(Some(vec![invalid_reply()?]));
                }
                self.economic_tx(|| {
                    let character = self.affinity_character(uid)?;
                    let mut data = self.affinity_read(uid)?;
                    let unlocked: HashSet<i64> = numbers(&data, "unlocked_memoir_photos")
                        .into_iter()
                        .collect();
                    if photo != 0 && !unlocked.contains(&photo) {
                        return Ok(vec![self.r(
                            &response,
                            json!({"result": self.invalid()?, "char_uid": uid, "memoir_photo_id": photo}),
                        )?]);
                    }
                    data["cover_photo_id"] = json!(photo);
                    self.affinity_validate_reads(&data, character)?;
                    self.affinity_save(&data)?;
                    Ok(vec![self.r(
                        &response,
                        json!({"result": 0, "char_uid": uid, "memoir_photo_id": photo}),
                    )?])
                })
            }
            "CS_REQ_AFFINITY_ASSISTANT" => {
                let pos = i(r, "assistant_pos");
                if uid <= 0 || pos < 0 {
                    return Ok(Some(vec![invalid_reply()?]));
                }
                self.economic_tx(|| {
                    self.affinity_character(uid)?;
                    self.affinity_check(
                        pos == 0
                            || self
                                .content
                                .row("affinity", "c_affinityassistantpos", pos)
                                .is_some(),
                        "INVALID_ASSISTANT_POS",
                    )?;
                    let mut changed = Vec::new();
                    if pos > 0 {
                        for row in query(
                            self.db()?,
                            "SELECT uid,data FROM qy_affinity WHERE role=?1 AND uid != ?2",
                            params![self.role()?, uid],
                        )? {
                            let mut other = self
                                .catalog()
                                .decode("msg.AffinityInfo", &blob(&row["data"])?)?;
                            if i(&other, "assistant_pos") == pos {
                                other["assistant_pos"] = json!(0);
                                self.affinity_save(&other)?;
                                changed.push(
                                    json!({"char_uid": i(&other, "char_uid"), "assistant_pos": 0}),
                                );
                            }
                        }
                    }
                    let character = self.affinity_character(uid)?;
                    let mut data = self.affinity_read(uid)?;
                    data["assistant_pos"] = json!(pos);
                    self.affinity_validate_reads(&data, character)?;
                    self.affinity_save(&data)?;
                    changed.push(json!({"char_uid": uid, "assistant_pos": pos}));
                    changed.sort_by_key(|item| i(item, "char_uid"));
                    let mut out = vec![self.r(
                        "SC_RES_AFFINITY_ASSISTANT",
                        json!({"result": 0, "affinity_list": changed}),
                    )?];
                    if pos > 0
                        && let Some(rule) = self.affinity_event_rule(15)
                    {
                        self.affinity_run_event_rule(rule, &[uid], 1, 0, &mut out)?;
                    }
                    Ok(out)
                })
            }
            "CS_REQ_AFFINITY_EVENT" => {
                let event_type = i(r, "event_type");
                let count = i(r, "count");
                let param = i(r, "param");
                if event_type <= 0 || !(0..=1000).contains(&count) || param < 0 || uid < 0 {
                    return Ok(Some(vec![invalid_reply()?]));
                }
                let Some(rule) = self.affinity_event_rule(event_type) else {
                    return Ok(Some(vec![invalid_reply()?]));
                };
                let int_args = numbers(rule, "IntArgs");
                if !int_args.is_empty() && !int_args.contains(&param) {
                    return Ok(Some(vec![self.r(&response, json!({"result": 0}))?]));
                }
                self.economic_tx(|| {
                    let Some(targets) = self.affinity_event_targets(rule, uid)? else {
                        return Ok(vec![invalid_reply()?]);
                    };
                    let mut out = vec![self.r(&response, json!({"result": 0}))?];
                    self.affinity_run_event_rule(rule, &targets, count.max(1), param, &mut out)?;
                    Ok(out)
                })
            }
            _ => unreachable!(),
        };
        let out = match result {
            Ok(v) => v,
            Err(e) if e.downcast_ref::<AffinityError>().is_some() => vec![self.r(
                &response,
                json!({"result": e.downcast_ref::<AffinityError>().unwrap().0}),
            )?],
            Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                tracing::warn!(event="AFFINITY_OPERATION_REJECTED",operation=name,reason=%e);
                vec![self.r(
                    &response,
                    json!({"result": self.catalog().code("ENM_TEXT_CMD_FORBIDDEN_BY_SERVER")?}),
                )?]
            }
            Err(e) => return Err(e),
        };
        Ok(Some(out))
    }

    pub(super) fn affinity(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        if let Some(out) = self.affinity_interaction(name, r)? {
            return Ok(Some(out));
        }
        if let Some(out) = self.affinity_extended(name, r)? {
            return Ok(Some(out));
        }
        if !matches!(
            name,
            "CS_REQ_AFFINITY_INFO"
                | "CS_REQ_AFFINITY_GIFT"
                | "CS_REQ_AFFINITY_REWARD"
                | "CS_REQ_AFFINITY_READ_STAGE"
                | "CS_REQ_AFFINITY_READ_INTEL"
                | "CS_REQ_AFFINITY_READ_VOICE"
        ) {
            return Ok(None);
        }
        let response = name.replacen("CS_REQ_", "SC_RES_", 1);
        let result=self.economic_tx(||{
            if name=="CS_REQ_AFFINITY_INFO"{let mut data=self.affinity_snapshot()?;data["result"]=json!(0);return Ok(vec![self.r(&response,data)?])}
            let uid=i(r,"char_uid");let character=self.affinity_character(uid)?;let mut data=self.affinity_read(uid)?;
            if name=="CS_REQ_AFFINITY_REWARD"{let claimed=i(&data,"claimed_reward_level");self.affinity_check(claimed<i(&data,"level"),"ALREADY_CLAIMED")?;let mut rewards=Vec::new();for level in claimed+1..=i(&data,"level"){rewards.extend(reward_pairs(self.affinity_level(character,level)?,"Reward")?);}let mut changes=Vec::new();for chunk in rewards.chunks(128){changes.extend(self.grant_assets(chunk,&format!("affinity-level-reward:{uid}"),self.content.enum_value("EnmItemReason","ENM_ITEM_CHANGE_TASK_ACTION_ADD")?)?);}data["claimed_reward_level"]=data["level"].clone();self.affinity_save(&data)?;let mut out=vec![self.r(&response,json!({"result":0,"affinity_info":data,"items":rewards.iter().map(|(id,count)|json!({"item_id":id,"count":count})).collect::<Vec<_>>()}))?];out.extend(changes);return Ok(out)}
            if name!="CS_REQ_AFFINITY_GIFT"{let mut result=json!({"result":0,"char_uid":uid});let mut red=data.get("red_point_info").filter(|v|v.is_object()).cloned().unwrap_or_else(||json!({}));if name=="CS_REQ_AFFINITY_READ_STAGE"{let stage=i(r,"read_stage");check((0..=i(self.affinity_level(character,i(&data,"level"))?,"Stage")).contains(&stage),"Affinity stage locked")?;red["read_stage"]=json!(stage.max(i(&red,"read_stage")));result["read_stage"]=red["read_stage"].clone();}else{let intel=name=="CS_REQ_AFFINITY_READ_INTEL";let field=if intel{"read_intel_ids"}else{"read_voice_ids"};let ids=numbers(r,if intel{"intel_ids"}else{"voice_ids"});let allowed=self.affinity_unlocked(character,i(&data,"level"),if intel{"UnlockIntel"}else{"UnlockVoices"});check(ids.len()<=256&&ids.iter().collect::<HashSet<_>>().len()==ids.len()&&ids.iter().all(|id|allowed.contains(id)),"Affinity read identities invalid or locked")?;let mut all=numbers(&red,field);all.extend(ids);all.sort_unstable();all.dedup();red[field]=json!(all);result[field]=red[field].clone();}data["red_point_info"]=red;self.affinity_validate_reads(&data,character)?;self.affinity_save(&data)?;return Ok(vec![self.r(&response,result)?])}
            let invite=r["is_invite"]==true;if invite{self.affinity_check(self.affinity_invite_used()?.1>0,"INVITE_NOT_ENOUGH_CNT")?;}let items=rows(r,"items");check((1..=128).contains(&items.len())&&items.iter().map(|r|i(r,"item_id")).collect::<HashSet<_>>().len()==items.len(),"Invalid gift list")?;let mut count=0i64;let mut gain=0i64;for item in items{let quantity=i(item,"count");let d=self.content.row("affinity","p_affinitygift",i(item,"item_id"));check((1..=10000).contains(&quantity)&&d.is_some(),"Gift identity or quantity invalid")?;let d=d.unwrap();let limits=numbers(d,"LimitCharacters");self.affinity_check(limits.is_empty()||limits.contains(&character),"GIFT_CHARACTER_LIMITED")?;count=count.checked_add(quantity).context("Gift count overflow")?;let unit=i(d,"BasicValue")+if numbers(d,"PreferCharacters").contains(&character){i(d,"ExtraValue")}else{0};gain=gain.checked_add(unit.checked_mul(quantity).context("Gift gain overflow")?).context("Gift gain sum overflow")?;}
            let quota=self.affinity_quotas()?.into_iter().filter(|r|i(r,"character")==character&&i(r,"remaining")>0).collect::<Vec<_>>();let free=if invite{0}else{count.min(quota.iter().map(|r|i(r,"remaining")).sum())};let normal=count-free;let (_,used)=self.affinity_daily()?;self.affinity_check(normal<=self.affinity_constant("MaxGiftLimitAllCharacter")?-used,"NOT_ENOUGH_TOTAL_GIFT_CNT")?;self.affinity_check(normal<=i(&data,"remaining_day_gift_cnt"),"NOT_ENOUGH_GIFT_CNT")?;let old:i64=self.db()?.query_row("SELECT gift_exp FROM qy_affinity WHERE role=?1 AND uid=?2",params![self.role()?,uid],|r|r.get(0))?;check(old.checked_add(gain).is_some_and(|n|n<self.affinity_constant("ReturnGiftAffinityThreshold").unwrap_or(0)),"Unresolved return-gift threshold")?;
            let old_stage=i(self.affinity_level(character,i(&data,"level"))?,"Stage");let mut level=i(&data,"level");let mut exp=i(&data,"exp").checked_add(gain).context("Affinity experience overflow")?;for _ in 0..256{let d=self.affinity_level(character,level)?;let required=i(d,"Exp");self.affinity_check(required>0,"STAGE_MAX_LEVEL")?;if exp<required{break}self.affinity_check(i(d,"BreakTaskId")==0&&self.affinity_level(character,level+1).is_ok(),"STAGE_MAX_LEVEL")?;exp-=required;level+=1;if i(self.affinity_level(character,level)?,"Exp")==0{exp=0;break}}
            let changes=self.exchange(&items.iter().map(|r|(i(r,"item_id"),i(r,"count"))).collect::<Vec<_>>(),&[],&format!("affinity-gift:{uid}"),self.content.enum_value("EnmItemReason","ENM_ITEM_CHANGE_TASK_ACTION_COST")?)?;let mut remaining=free;for q in quota{let amount=remaining.min(i(&q,"remaining"));if amount==0{break}self.db()?.execute("UPDATE qy_affinity_task_gift SET remaining=remaining-?1,given=given+?1 WHERE role=?2 AND type=?3 AND task=?4 AND action=?5",params![amount,self.role()?,i(&q,"type"),i(&q,"task"),i(&q,"action")])?;remaining-=amount;}
            data["level"]=json!(level);data["exp"]=json!(exp);data["total_gift_count"]=json!(i(&data,"total_gift_count").checked_add(count).context("Gift lifetime count overflow")?);self.affinity_save(&data)?;self.db()?.execute("UPDATE qy_affinity SET used=used+?1,gift_exp=gift_exp+?2 WHERE role=?3 AND uid=?4",params![normal,gain,self.role()?,uid])?;self.db()?.execute("UPDATE qy_affinity_day SET used=used+?1 WHERE role=?2",params![normal,self.role()?])?;let after=self.affinity_read(uid)?;let task_count:i64=self.affinity_quotas()?.iter().filter(|r|i(r,"character")==character).map(|r|i(r,"remaining")).sum();let mut out=vec![self.r(&response,json!({"result":0,"affinity_info":after,"total_remaining_day_gift_cnt":self.affinity_constant("MaxGiftLimitAllCharacter")?-self.affinity_daily()?.1,"items":[],"task_gift_cnt":task_count}))?];out.extend(changes);let new_stage=i(self.affinity_level(character,i(&after,"level"))?,"Stage");if new_stage>old_stage && let Some(rule)=self.affinity_event_rule(21){for stage in (old_stage+1)..=new_stage.min(old_stage+32){self.affinity_memoir_insert(uid,rule,stage,&mut out)?;}}Ok(out)
        });
        let output = match result {
            Ok(v) => v,
            Err(e) if e.downcast_ref::<AffinityError>().is_some() => vec![self.r(
                &response,
                json!({"result":e.downcast_ref::<AffinityError>().unwrap().0}),
            )?],
            Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                tracing::warn!(event="AFFINITY_OPERATION_REJECTED",operation=name,reason=%e);
                vec![self.r(
                    &response,
                    json!({"result":self.catalog().code("ENM_TEXT_CMD_FORBIDDEN_BY_SERVER")?}),
                )?]
            }
            Err(e) => return Err(e),
        };
        Ok(Some(output))
    }
}
