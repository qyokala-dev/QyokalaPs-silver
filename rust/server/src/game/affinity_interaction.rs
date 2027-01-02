use super::economy::{RuleViolation, check, numbers};
use super::*;
use rusqlite::params;
impl Game {
    // The owned instance of an affinity character.
    fn affinity_instance(&self, character: i64) -> Result<i64> {
        let row = query(
            self.db()?,
            "SELECT instance FROM qy_character WHERE role=?1 AND character=?2 ORDER BY instance LIMIT 1",
            params![self.role()?, character],
        )?;
        row.first()
            .map(|r| i(r, "instance"))
            .filter(|uid| *uid > 0)
            .context("Affinity character is not owned")
    }
    fn affinity_appointment(&self, id: i64) -> Option<&Value> {
        self.content
            .table("affinity", "p_affinityinteractionreward")
            .iter()
            .find(|row| i(row, "ID") == id)
    }
    // Every authored date task, including the sub tasks of an appointment.
    pub(super) fn affinity_date_tasks(&self) -> Vec<i64> {
        let mut tasks: Vec<i64> = Vec::new();
        for row in self
            .content
            .table("affinity", "p_affinityinteractionreward")
        {
            tasks.extend(numbers(row, "DateTaskID"));
            for packed in row["SubDateTaskID"].as_array().into_iter().flatten() {
                if let Some(text) = packed.as_str() {
                    tasks.extend(
                        text.split('=')
                            .filter_map(|part| part.trim().parse::<i64>().ok())
                            .filter(|id| *id > 0),
                    );
                }
            }
        }
        tasks.sort_unstable();
        tasks.dedup();
        tasks
    }
    // The scenarios an affinity character owns at an invite place.
    fn affinity_invite_scenarios(location: &Value, character: i64) -> Vec<i64> {
        let mut scenarios = Vec::new();
        for field in ["FirstTimeScenarioIDs", "ScenarioIDs"] {
            let text = location[field].as_str().unwrap_or("");
            for entry in text.split('#') {
                let Some((owner, ids)) = entry.split_once('=') else {
                    continue;
                };
                if owner.trim().parse::<i64>().ok() != Some(character) {
                    continue;
                }
                for id in ids.split('-') {
                    if let Ok(id) = id.trim().parse::<i64>()
                        && id > 0
                        && !scenarios.contains(&id)
                    {
                        scenarios.push(id);
                    }
                }
            }
        }
        scenarios
    }
    pub(super) fn affinity_invite_used(&self) -> Result<(String, i64)> {
        let day = super::gacha::day(crate::now() as i64, 0);
        let today = format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..]);
        self.db()?.execute(
            "INSERT OR IGNORE INTO qy_affinity_invite_day VALUES(?1,?2,0)",
            params![self.role()?, today],
        )?;
        let row = query(
            self.db()?,
            "SELECT day,used FROM qy_affinity_invite_day WHERE role=?1",
            [self.role()?],
        )?
        .remove(0);
        let previous = row["day"].as_str().context("Stored invite date missing")?;
        let used = i(&row, "used");
        let limit = self.affinity_constant("InviteDailyCount")?;
        ensure!(
            valid_invite_day(previous) && (0..=limit).contains(&used),
            "Stored invite quota invalid"
        );
        if today.as_str() > previous {
            self.db()?.execute(
                "UPDATE qy_affinity_invite_day SET day=?1,used=0 WHERE role=?2",
                params![today, self.role()?],
            )?;
            Ok((today, 0))
        } else {
            Ok((previous.to_owned(), used))
        }
    }
    pub(super) fn affinity_invite_remaining(&self) -> Result<i64> {
        let limit = self.affinity_constant("InviteDailyCount")?;
        Ok((limit - self.affinity_invite_used()?.1).max(0))
    }
    // A couple action is one of the authored affinity animations.
    pub(super) fn affinity_couple_action(&self, r: &Value) -> Result<Vec<Envelope>> {
        let uid = i(r, "char_uid");
        let action = i(r, "couple_action_id");
        let response = "SC_RES_AFFINITY_COUPLE_ACTION";
        let failure = |code: i32| {
            Ok(vec![self.r(
                response,
                json!({"result": code, "char_uid": uid, "couple_action_id": action, "memoir_photo_id": 0}),
            )?])
        };
        if uid <= 0 || action <= 0 || action > i64::from(u32::MAX) {
            return failure(self.invalid()?);
        }
        let result = self.economic_tx(|| {
            let character = self.affinity_character(uid)?;
            let animation = self
                .content
                .row("affinity", "c_affinityanimation", action)
                .ok_or_else(|| RuleViolation("Authored couple action unavailable".into()))?;
            check(
                i(animation, "AnimType") == 2,
                "Authored couple action unavailable",
            )?;
            let mut data = self.affinity_read(uid)?;
            let unlocked = self.affinity_unlocked(character, i(&data, "level"), "UnlockAnimation");
            check(unlocked.contains(&action), "Couple action is locked")?;
            // The completion is recorded so the red point no longer repeats.
            let mut red = data
                .get("red_point_info")
                .filter(|v| v.is_object())
                .cloned()
                .unwrap_or_else(|| json!({}));
            let mut completed = numbers(&red, "completed_couple_action_ids");
            if !completed.contains(&action) {
                completed.push(action);
                completed.sort_unstable();
                red["completed_couple_action_ids"] = json!(completed);
            }
            data["red_point_info"] = red;
            // The authored couple action can unlock its memoir photo.
            let photo = self
                .content
                .table("affinity", "p_affinityinteractionreward")
                .iter()
                .find(|row| i(row, "CoupleActionID") == action && i(row, "CharacterID") == character)
                .map(|row| i(row, "MemoirPhotoID"))
                .unwrap_or(0);
            if photo > 0
                && self
                    .content
                    .row("affinity", "c_affinitymemoir", photo)
                    .is_some_and(|row| i(row, "CharacterID") == character)
            {
                let mut photos = numbers(&data, "unlocked_memoir_photos");
                if !photos.contains(&photo) {
                    photos.push(photo);
                    photos.sort_unstable();
                    data["unlocked_memoir_photos"] = json!(photos);
                }
            }
            self.affinity_validate_reads(&data, character)?;
            self.affinity_save(&data)?;
            let mut out = Vec::new();
            // The couple action grants its affinity event once per day.
            if let Some(rule) = self.affinity_event_rule(17) {
                self.affinity_run_event_rule(rule, &[uid], 1, 0, &mut out)?;
            }
            out.push(self.r("SC_AFFINITY_INFO_UPDATE_NTF", self.affinity_snapshot()?)?);
            let mut replies = vec![self.r(
                response,
                json!({"result": 0, "char_uid": uid, "couple_action_id": action, "memoir_photo_id": photo}),
            )?];
            replies.extend(out);
            Ok(replies)
        });
        match result {
            Ok(replies) => Ok(replies),
            Err(e) if e.downcast_ref::<super::affinity::AffinityError>().is_some() => Ok(vec![self.r(
                    response,
                    json!({"result": e.downcast_ref::<super::affinity::AffinityError>().unwrap().0, "char_uid": uid, "couple_action_id": action, "memoir_photo_id": 0}),
                )?]),
            Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                tracing::warn!(event = "AFFINITY_OPERATION_REJECTED", operation = "CS_REQ_AFFINITY_COUPLE_ACTION", reason = %e);
                failure(self.catalog().code("ENM_TEXT_CMD_FORBIDDEN_BY_SERVER")?)
            }
            Err(e) => Err(e),
        }
    }
    // A date task is one of the authored appointment tasks.
    pub(super) fn affinity_accept_date_task(&self, r: &Value) -> Result<Vec<Envelope>> {
        let id = i(r, "id");
        let response = "SC_RES_AFFINITY_ACCEPT_DATE_TASK";
        let failure = |code: i32| {
            Ok(vec![self.r(
                response,
                json!({"result": code, "id": id, "date_task_id": 0}),
            )?])
        };
        if id <= 0 || id > i64::from(u32::MAX) {
            return failure(self.invalid()?);
        }
        let result = self.economic_tx(|| {
            let appointment = self
                .affinity_appointment(id)
                .ok_or_else(|| RuleViolation("Authored appointment unavailable".into()))?;
            let date_tasks = numbers(appointment, "DateTaskID");
            check(
                !date_tasks.is_empty(),
                "Authored appointment has no date task",
            )?;
            let character = i(appointment, "CharacterID");
            let uid = self.affinity_instance(character)?;
            let data = self.affinity_read(uid)?;
            let unlocked =
                self.affinity_unlocked(character, i(&data, "level"), "UnlockAppointment");
            check(unlocked.contains(&id), "Appointment is locked")?;
            let unlock_tasks = numbers(appointment, "UnlockTaskID");
            check(
                !unlock_tasks.is_empty(),
                "Authored appointment has no unlock task",
            )?;
            let ready = unlock_tasks.iter().any(|task| {
                self.quest(1, *task)
                    .ok()
                    .flatten()
                    .is_some_and(|(_, done)| done)
            });
            check(ready, "Appointment task is unfinished")?;
            let completed = numbers(&data, "completed_date_task_ids");
            let date_task = date_tasks
                .iter()
                .find(|task| !completed.contains(task))
                .copied()
                .ok_or_else(|| RuleViolation("Authored appointment is already completed".into()))?;
            check(
                self.content.tasks.contains_key(&(1, date_task)),
                "Authored date task unavailable",
            )?;
            let mut out = Vec::new();
            if self.quest(1, date_task)?.is_none() {
                out.push(self.quest_notification(
                    self.quest_begin(1, date_task)?,
                    "ETASK_ACTION_UPDATE_TYPE_NEW",
                )?);
            }
            self.db()?.execute(
                "UPDATE offline_quest SET activated=1 WHERE role=?1 AND type=1 AND task=?2",
                params![self.role()?, date_task],
            )?;
            out.push(self.r(
                response,
                json!({"result": 0, "id": id, "date_task_id": date_task}),
            )?);
            Ok(out)
        });
        match result {
            Ok(replies) => Ok(replies),
            Err(e) if e.downcast_ref::<super::affinity::AffinityError>().is_some() => Ok(vec![self.r(
                    response,
                    json!({"result": e.downcast_ref::<super::affinity::AffinityError>().unwrap().0, "id": id, "date_task_id": 0}),
                )?]),
            Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                tracing::warn!(event = "AFFINITY_OPERATION_REJECTED", operation = "CS_REQ_AFFINITY_ACCEPT_DATE_TASK", reason = %e);
                failure(self.catalog().code("ENM_TEXT_CMD_FORBIDDEN_BY_SERVER")?)
            }
            Err(e) => Err(e),
        }
    }
    // An invite spends one daily invite of the role and counts the place.
    pub(super) fn affinity_invite_start(&self, r: &Value) -> Result<Vec<Envelope>> {
        let uid = i(r, "char_uid");
        let location_id = i(r, "location_id");
        let scenario_id = i(r, "scenario_id");
        let response = "SC_RES_AFFINITY_INVITE_START";
        let failure = |code: i32| {
            Ok(vec![self.r(
                response,
                json!({"result": code, "char_uid": uid, "location_id": location_id, "invite_cnt": 0, "daily_invite_remaining_cnt": 0}),
            )?])
        };
        if uid <= 0 || location_id <= 0 || scenario_id <= 0 {
            return failure(self.invalid()?);
        }
        let result = self.economic_tx(|| {
            let character = self.affinity_character(uid)?;
            let location = self
                .content
                .row("affinity", "c_affinityinvitelocation", location_id)
                .ok_or_else(|| RuleViolation("Authored invite place unavailable".into()))?;
            let scenarios = Self::affinity_invite_scenarios(location, character);
            self.affinity_check(
                !scenarios.is_empty() && scenarios.contains(&scenario_id),
                "INVITE_LOCATION_INVALID",
            )?;
            let mut data = self.affinity_read(uid)?;
            let unlocked = self.affinity_unlocked(character, i(&data, "level"), "UnlockLocationID");
            self.affinity_check(unlocked.contains(&location_id), "INVITE_LOCATION_LOCKED")?;
            let (day, used) = self.affinity_invite_used()?;
            let limit = self.affinity_constant("InviteDailyCount")?;
            self.affinity_check(used < limit, "INVITE_NOT_ENOUGH_CNT")?;
            self.db()?.execute(
                "UPDATE qy_affinity_invite_day SET used=used+1 WHERE role=?1",
                params![self.role()?],
            )?;
            // The place keeps its lifetime counter and the played scenarios.
            let mut places = rows(&data, "invite_location_list").to_vec();
            let at = places
                .iter()
                .position(|entry| i(entry, "location_id") == location_id);
            let entry = match at {
                Some(at) => &mut places[at],
                None => {
                    places.push(json!({"location_id": location_id, "invite_cnt": 0, "scenario_ids": []}));
                    places.last_mut().expect("invite place inserted")
                }
            };
            let count = i(entry, "invite_cnt") + 1;
            let mut played = numbers(entry, "scenario_ids");
            if !played.contains(&scenario_id) {
                played.push(scenario_id);
                played.sort_unstable();
            }
            entry["invite_cnt"] = json!(count);
            entry["scenario_ids"] = json!(played);
            data["invite_location_list"] = json!(places);
            let character_id = self.affinity_character(uid)?;
            self.affinity_validate_reads(&data, character_id)?;
            self.affinity_save(&data)?;
            let _ = day;
            let mut out = vec![self.r(
                response,
                json!({"result": 0, "char_uid": uid, "location_id": location_id, "invite_cnt": count, "daily_invite_remaining_cnt": (limit - used - 1).max(0)}),
            )?];
            out.push(self.r("SC_AFFINITY_INFO_UPDATE_NTF", self.affinity_snapshot()?)?);
            Ok(out)
        });
        match result {
            Ok(replies) => Ok(replies),
            Err(e) if e.downcast_ref::<super::affinity::AffinityError>().is_some() => Ok(vec![self.r(
                    response,
                    json!({"result": e.downcast_ref::<super::affinity::AffinityError>().unwrap().0, "char_uid": uid, "location_id": location_id, "invite_cnt": 0, "daily_invite_remaining_cnt": 0}),
                )?]),
            Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                tracing::warn!(event = "AFFINITY_OPERATION_REJECTED", operation = "CS_REQ_AFFINITY_INVITE_START", reason = %e);
                failure(self.catalog().code("ENM_TEXT_CMD_FORBIDDEN_BY_SERVER")?)
            }
            Err(e) => Err(e),
        }
    }
    // A romantic date resets the in-flight affinity date tasks.
    pub(super) fn affinity_rollback_task(&self) -> Result<Vec<Envelope>> {
        let response = "SC_RES_AFFINITY_ROLLBACK_TASK";
        let failure = |code: i32| Ok(vec![self.r(response, json!({"result": code}))?]);
        let result = self.economic_tx(|| {
            let now = crate::now() as i64;
            let previous: Option<i64> = query(
                self.db()?,
                "SELECT ts FROM qy_affinity_rollback WHERE role=?1",
                [self.role()?],
            )?
            .first()
            .map(|r| i(r, "ts"));
            if let Some(previous) = previous
                && now.saturating_sub(previous) < 3
            {
                self.affinity_check(false, "ROLLBACK_TASK_TOO_FREQUENT")?;
            }
            self.db()?.execute(
                "INSERT INTO qy_affinity_rollback VALUES(?1,?2) ON CONFLICT(role) DO UPDATE SET ts=excluded.ts",
                params![self.role()?, now],
            )?;
            let mut out = Vec::new();
            for task in self.affinity_date_tasks() {
                let Some(state) = self.quest(1, task)? else {
                    continue;
                };
                if state.1 {
                    continue;
                }
                let Some(definition) = self.content.tasks.get(&(1, task)) else {
                    continue;
                };
                let steps = numbers(definition, "steps");
                if steps.is_empty() {
                    continue;
                }
                for table in [
                    "offline_quest_action",
                    "qy_quest_signal",
                    "qy_quest_pending",
                ] {
                    self.db()?.execute(
                        &format!(
                            "DELETE FROM {table} WHERE role=?1 AND type=1 AND task=?2"
                        ),
                        params![self.role()?, task],
                    )?;
                }
                self.db()?.execute(
                    "UPDATE offline_quest SET step=?1,finished=0 WHERE role=?2 AND type=1 AND task=?3",
                    params![steps[0], self.role()?, task],
                )?;
                out.push(self.quest_notification(
                    self.quest(1, task)?.unwrap().0,
                    "ETASK_ACTION_UPDATE_TYPE_RESET",
                )?);
            }
            out.push(self.r(response, json!({"result": 0}))?);
            Ok(out)
        });
        match result {
            Ok(replies) => Ok(replies),
            Err(e) if e.downcast_ref::<super::affinity::AffinityError>().is_some() => Ok(vec![self.r(
                    response,
                    json!({"result": e.downcast_ref::<super::affinity::AffinityError>().unwrap().0}),
                )?]),
            Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                tracing::warn!(event = "AFFINITY_OPERATION_REJECTED", operation = "CS_REQ_AFFINITY_ROLLBACK_TASK", reason = %e);
                failure(self.catalog().code("ENM_TEXT_AFFINITY_ROLLBACK_TASK_TOO_FREQUENT")?)
            }
            Err(e) => Err(e),
        }
    }
    pub(super) fn affinity_interaction(
        &self,
        name: &str,
        r: &Value,
    ) -> Result<Option<Vec<Envelope>>> {
        match name {
            "CS_REQ_AFFINITY_COUPLE_ACTION" => Ok(Some(self.affinity_couple_action(r)?)),
            "CS_REQ_AFFINITY_ACCEPT_DATE_TASK" => Ok(Some(self.affinity_accept_date_task(r)?)),
            "CS_REQ_AFFINITY_INVITE_START" => Ok(Some(self.affinity_invite_start(r)?)),
            "CS_REQ_AFFINITY_ROLLBACK_TASK" => Ok(Some(self.affinity_rollback_task()?)),
            _ => Ok(None),
        }
    }
    // A finished date task records its completion, its memoir event and the
    // reward of the appointment it completes.
    pub(super) fn affinity_date_task_finished(
        &self,
        kind: i64,
        task: i64,
    ) -> Result<Vec<Envelope>> {
        if kind != 1 {
            return Ok(Vec::new());
        }
        let Some(appointment) = self
            .content
            .table("affinity", "p_affinityinteractionreward")
            .iter()
            .find(|row| {
                numbers(row, "DateTaskID").contains(&task)
                    || row["SubDateTaskID"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|packed| packed.as_str())
                        .any(|text| {
                            text.split('=')
                                .filter_map(|part| part.trim().parse::<i64>().ok())
                                .any(|id| id == task)
                        })
            })
            .cloned()
        else {
            return Ok(Vec::new());
        };
        let character = i(&appointment, "CharacterID");
        let Ok(uid) = self.affinity_instance(character) else {
            return Ok(Vec::new());
        };
        let result = self.economic_tx(|| {
            let mut data = self.affinity_read(uid)?;
            let mut completed = numbers(&data, "completed_date_task_ids");
            if !completed.contains(&task) {
                completed.push(task);
                completed.sort_unstable();
                data["completed_date_task_ids"] = json!(completed);
            }
            self.affinity_validate_reads(&data, character)?;
            self.affinity_save(&data)?;
            let mut out = Vec::new();
            // The finished date task is recorded as an affinity event.
            if let Some(rule) = self.affinity_event_rule(24) {
                self.affinity_memoir_insert(uid, rule, task, &mut out)?;
            }
            // The appointment reward is granted once when every date task of
            // that appointment is finished.
            let date_tasks = numbers(&appointment, "DateTaskID");
            let finished = date_tasks.iter().all(|id| completed.contains(id));
            let source = format!("affinity-date:{}", i(&appointment, "ID"));
            let claimed = query(
                self.db()?,
                "SELECT state FROM qy_reward_receipt WHERE role=?1 AND source=?2",
                params![self.role()?, source],
            )?
            .first()
            .is_some_and(|r| r["state"] == "granted");
            if finished && !claimed && !date_tasks.is_empty() {
                let mut assets = Vec::new();
                for pair in row_pairs(&appointment["DateReward"]) {
                    assets.push(pair);
                }
                let reason = self
                    .content
                    .enum_value("EnmItemReason", "ENM_ITEM_CHANGE_TASK_ACTION_ADD")?;
                if !assets.is_empty() {
                    out.extend(self.grant_assets(&assets, &source, reason)?);
                }
                self.db()?.execute(
                    "INSERT INTO qy_reward_receipt VALUES(?1,?2,0,'granted','') ON CONFLICT(role,source) DO UPDATE SET state='granted',detail=''",
                    params![self.role()?, source],
                )?;
            }
            // The appointment can unlock its memoir photo.
            let photo = i(&appointment, "TaskMemoirPhotoID");
            if finished
                && photo > 0
                && self
                    .content
                    .row("affinity", "c_affinitymemoir", photo)
                    .is_some_and(|row| i(row, "CharacterID") == character)
            {
                let mut photos = numbers(&data, "unlocked_memoir_photos");
                if !photos.contains(&photo) {
                    photos.push(photo);
                    photos.sort_unstable();
                    data["unlocked_memoir_photos"] = json!(photos);
                    self.affinity_validate_reads(&data, character)?;
                    self.affinity_save(&data)?;
                }
            }
            out.push(self.r("SC_AFFINITY_INFO_UPDATE_NTF", self.affinity_snapshot()?)?);
            Ok(out)
        });
        match result {
            Ok(out) => Ok(out),
            Err(e) if e.downcast_ref::<RuleViolation>().is_some() => {
                tracing::warn!(event = "AFFINITY_OPERATION_REJECTED", operation = "affinity_date_task_finished", reason = %e);
                Ok(Vec::new())
            }
            Err(e) => Err(e),
        }
    }
}
fn row_pairs(value: &Value) -> Vec<(i64, i64)> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let text = entry.as_str()?;
            let (item, count) = text.split_once('=')?;
            Some((
                item.trim().parse::<i64>().ok()?,
                count.trim().parse::<i64>().ok()?,
            ))
        })
        .filter(|(item, count)| *item > 0 && *count > 0)
        .collect()
}
fn valid_invite_day(s: &str) -> bool {
    s.len() == 10 && s.is_ascii() && s.as_bytes()[4] == b'-' && s.as_bytes()[7] == b'-'
}
