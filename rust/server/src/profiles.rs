use crate::{
    accounts::{Account, TutorialMode},
    protocol::Catalog,
};
use anyhow::{Context, Result, ensure};
use rusqlite::{OptionalExtension, Transaction, params};

const LEGACY_UNGRANTED_SKIP_DETAIL: &str =
    "Local skip checkpoint; no quest reward imported or granted";
const GRANTED_SKIP_DETAIL: &str = "Local skip checkpoint; reward granted for skipped task";
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub struct ProfileSeeds {
    policy: Value,
    pub(crate) tables: Value,
    pub(crate) collectibles: Value,
    pub(crate) graphics: Value,
    pub(crate) economy: Value,
    pub catalog: Catalog,
}
fn load(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn verified(data: &Path, name: &str, manifest: &str, key: &str) -> Result<Value> {
    let m = load(&data.join(manifest))?;
    ensure!(
        m["client_sha256"]
            .as_str()
            .is_some_and(|h| h.eq_ignore_ascii_case(crate::CLIENT_SHA256)),
        "Content build differs"
    );
    let b = fs::read(data.join(name))?;
    ensure!(b.len() <= 16 * 1024 * 1024, "Content exceeds bound");
    ensure!(
        hex::encode(Sha256::digest(&b))
            .eq_ignore_ascii_case(m[key].as_str().context("Missing content hash")?),
        "Content hash differs: {name}"
    );
    Ok(serde_json::from_slice(&b)?)
}
impl ProfileSeeds {
    pub fn load(data: &Path) -> Result<Self> {
        let content = data.join("content");
        let tables = verified(&content, "catalog.json", "manifest.json", "catalog_sha256")?;
        let collectibles = verified(
            &content,
            "collectibles.json",
            "collectibles_manifest.json",
            "collectibles_sha256",
        )?;
        let graphics = verified(
            &content,
            "graphic_guides.json",
            "graphic_guides_manifest.json",
            "graphic_guides_sha256",
        )?;
        let economy = verified(
            &content,
            "economy.json",
            "economy_manifest.json",
            "economy_sha256",
        )?;
        let policy = load(&data.join("profile-defaults.json"))?;
        let build = load(&data.join("build_profile.json"))?;
        ensure!(
            policy["client_sha256"] == crate::CLIENT_SHA256
                && build["client_sha256"] == crate::CLIENT_SHA256,
            "Starting profile build differs"
        );
        let result = Self {
            policy,
            tables,
            collectibles,
            graphics,
            economy,
            catalog: Catalog::load(&data.join("protocol"))?,
        };
        for mode in ["play", "skip"] {
            let spec = &result.policy[mode];
            let map = spec["map_id"].as_i64().context("Missing start map")?;
            ensure!(
                build["available_map_ids"]
                    .as_array()
                    .context("Missing map allowlist")?
                    .iter()
                    .any(|v| v.as_i64() == Some(map)),
                "Start map is not admitted by this build"
            );
            result.task(
                spec["task_type"].as_i64().context("Missing task type")?,
                spec["task_id"].as_i64().context("Missing initial task")?,
            )?;
            if let Some(spawn) = spec.get("spawn") {
                ensure!(
                    spawn["map_id"].as_i64() == Some(map)
                        && spawn["x"].as_i64().is_some()
                        && spawn["y"].as_i64().is_some()
                        && spawn["z"].as_i64().is_some(),
                    "Start spawn is incomplete or targets another map"
                );
            }
            for id in spec["completed_tasks"]
                .as_array()
                .context("Missing completed tasks")?
            {
                result.task(1, id.as_i64().context("Invalid completed task")?)?;
            }
            if let Some(ids) = spec.get("followup_tasks") {
                for id in ids.as_array().context("Invalid followup tasks")? {
                    result.task(1, id.as_i64().context("Invalid followup task")?)?;
                }
            }
        }
        Ok(result)
    }
    pub fn map(&self, mode: TutorialMode) -> Result<i64> {
        self.policy[mode_name(mode)]["map_id"]
            .as_i64()
            .context("Invalid start map")
    }
    pub fn task(&self, kind: i64, id: i64) -> Result<&Value> {
        // The official task-type 1 tables supersede legacy debug quest rows.
        let names = if kind == 1 {
            vec!["p_taskslist_questmain", "p_taskslist"]
        } else {
            vec![
                "p_taskslist_poiquest",
                "p_taskslist_wanted",
                "p_taskslist_dailytask",
            ]
        };
        for name in names {
            if let Some(row) = self.tables[name].as_array().and_then(|a| {
                a.iter().find(|r| {
                    r["ID"].as_i64() == Some(id) && r["TaskType"].as_i64().unwrap_or(1) == kind
                })
            }) {
                return Ok(row);
            }
        }
        anyhow::bail!("Starting quest {kind}/{id} was not found")
    }
    // Repair Skip saves created before checkpoint rewards were actually granted:
    // legacy builds wrote a 'granted' receipt with LEGACY_UNGRANTED_SKIP_DETAIL and no items.
    // Matching that exact marker (or a missing receipt) makes backfill safe and idempotent.
    pub(crate) fn migrate_v12(&self, tx: &Transaction<'_>, account: &Account) -> Result<()> {
        if account.tutorial != TutorialMode::Skip {
            return Ok(());
        }
        let spec = &self.policy["skip"];
        for entry in spec["completed_tasks"].as_array().into_iter().flatten() {
            let Some(task_id) = entry.as_i64() else {
                continue;
            };
            let source = format!("quest:1:{task_id}");
            let detail: Option<String> = tx
                .query_row(
                    "SELECT detail FROM qy_reward_receipt WHERE role=?1 AND source=?2",
                    params![account.role_id, source],
                    |r| r.get(0),
                )
                .optional()?;
            let missing_items = match detail {
                None => true,
                Some(text) => text == LEGACY_UNGRANTED_SKIP_DETAIL,
            };
            if missing_items {
                let task = self.task(1, task_id)?;
                if let Some(reward) = task["reward_id"].as_i64().filter(|n| *n > 0) {
                    seed_quest_reward(
                        tx,
                        account.role_id,
                        task_id,
                        reward,
                        &self.economy,
                        &self.tables,
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn seed(&self, tx: &Transaction<'_>, account: &Account) -> Result<()> {
        let role = account.role_id;
        let male = self.tables["p_characterconstconfig"]
            .as_array()
            .context("Missing character constants")?
            .iter()
            .find(|r| r["Key"] == "MaleMainCharacterID")
            .and_then(|r| r["Value"].as_i64())
            .context("Male protagonist is unknown")?;
        ensure!(
            self.tables["p_charactertable"]
                .as_array()
                .context("Missing character table")?
                .iter()
                .any(|r| r["ID"].as_i64() == Some(male)),
            "Protagonist does not exist in build"
        );
        tx.execute(
            "INSERT INTO qy_character(role,character,level) VALUES(?1,?2,1)",
            params![role, male],
        )?;
        let instance = tx.last_insert_rowid();
        let team=self.catalog.encode("msg.TeamData",&json!({"team_id":1,"name":"Qyokala","member_data":[{"member_slot_id":1,"inst_id":instance,"character_id":male}]}))?;
        tx.execute("INSERT INTO qy_team VALUES(?1,?2,1)", params![role, &team])?;
        tx.execute(
            "INSERT INTO qy_saved_team VALUES(?1,1,?2)",
            params![role, &team],
        )?;
        tx.execute("INSERT INTO qy_progression(role) VALUES(?1)", [role])?;
        let spec = &self.policy[mode_name(account.tutorial)];
        for id in spec["completed_tasks"].as_array().unwrap() {
            let id = id.as_i64().unwrap();
            let task = self.task(1, id)?;
            let step = task["steps"]
                .as_array()
                .and_then(|a| a.last())
                .and_then(Value::as_i64)
                .context("Missing final quest step")?;
            tx.execute(
                "INSERT INTO offline_quest VALUES(?1,1,?2,?3,1,1)",
                params![role, id, step],
            )?;
            // Skipped checkpoint tasks never run their automatic grant steps. Any
            // AddCharacter item handed out by such a step is still part of the
            // story state (task 11001 step 11001001 grants item 11041006 "劳伦"),
            // so the character is seeded directly for parity with a played save.
            for step_id in task["steps"].as_array().into_iter().flatten() {
                let Some(step_row) = self.tables["p_tasksteps_questmain"]
                    .as_array()
                    .and_then(|rows| rows.iter().find(|r| r["ID"] == *step_id))
                else {
                    continue;
                };
                for action in step_row["actions"].as_array().into_iter().flatten() {
                    let Some(action_row) = self.tables["p_taskactions_questmain"]
                        .as_array()
                        .and_then(|rows| rows.iter().find(|r| r["ID"] == *action))
                    else {
                        continue;
                    };
                    if action_row["server_target_type"].as_i64() != Some(1) {
                        continue;
                    }
                    let Some(pairs) = action_row["server_param1"].as_str() else {
                        continue;
                    };
                    for pair in pairs.split('|') {
                        let Some(item_id) =
                            pair.split('#').next().and_then(|v| v.parse::<i64>().ok())
                        else {
                            continue;
                        };
                        let Some(item) = self.tables["p_itemtable"].as_array().and_then(|rows| {
                            rows.iter().find(|r| r["ID"].as_i64() == Some(item_id))
                        }) else {
                            continue;
                        };
                        // UseEffectType.AddCharacter
                        if item["UseType"].as_i64() != Some(6) {
                            continue;
                        }
                        let Some(character) = item["Param"]
                            .as_array()
                            .and_then(|p| p.first())
                            .and_then(Value::as_i64)
                        else {
                            continue;
                        };
                        tx.execute(
                            "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,?2,1)",
                            params![role, character],
                        )?;
                    }
                }
            }
            if let Some(reward) = task["reward_id"].as_i64().filter(|n| *n > 0) {
                // A skipped checkpoint still hands over its task reward (currency,
                // team experience and materials) so the profile reaches the same
                // starting progression as one that played the checkpoint steps.
                seed_quest_reward(tx, role, id, reward, &self.economy, &self.tables)?;
            }
        }
        let kind = spec["task_type"].as_i64().unwrap();
        let task_id = spec["task_id"].as_i64().unwrap();
        let task = self.task(kind, task_id)?;
        let first = task["steps"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_i64)
            .context("Initial step unavailable")?;
        tx.execute(
            "INSERT INTO offline_quest VALUES(?1,?2,?3,?4,?5,0)",
            params![
                role,
                kind,
                task_id,
                first,
                i64::from(task["ActiveState"].as_i64() == Some(1))
            ],
        )?;
        // A task that finishes normally starts its `next_tasks`. The skip policy marks
        // earlier tasks finished directly, so any later mainline step that waits on a
        // parallel successor (server operation 20 `wait_finished_subquest`) needs that
        // successor started here; otherwise the story deadlocks after the skipped checkpoint.
        if let Some(ids) = spec.get("followup_tasks") {
            for id in ids.as_array().context("Invalid followup tasks")? {
                let id = id.as_i64().context("Invalid followup task")?;
                let task = self.task(1, id)?;
                let first = task["steps"]
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(Value::as_i64)
                    .context("Followup quest initial step unavailable")?;
                tx.execute(
                    "INSERT OR IGNORE INTO offline_quest VALUES(?1,1,?2,?3,?4,0)",
                    params![
                        role,
                        id,
                        first,
                        i64::from(task["ActiveState"].as_i64() == Some(1))
                    ],
                )?;
            }
        }
        if account.tutorial == TutorialMode::Skip {
            if let Some(spawn) = spec.get("spawn") {
                // Authored city spawn for the Skip policy: without it the client falls back
                // to the raw map default position, which sits outside the playable boundary.
                tx.execute(
                    "INSERT INTO offline_position(role,map,x,y,z) VALUES(?1,?2,?3,?4,?5)",
                    params![
                        role,
                        spawn["map_id"].as_i64().context("Missing skip spawn map")?,
                        spawn["x"].as_i64().context("Missing skip spawn x")?,
                        spawn["y"].as_i64().context("Missing skip spawn y")?,
                        spawn["z"].as_i64().context("Missing skip spawn z")?
                    ],
                )?;
            }
            for guide in self.collectibles["tables"]["p_guideplatformtable"]
                .as_array()
                .context("Guide catalog unavailable")?
            {
                let id = guide["ID"].as_i64().context("Invalid guide ID")?;
                tx.execute(
                    "INSERT INTO qy_guide_state VALUES(?1,?2,0,0,1)",
                    params![role, id],
                )?;
                for index in 1..=3 {
                    if guide[format!("EventType{index}")].as_i64().unwrap_or(0) > 0 {
                        tx.execute(
                            "INSERT INTO qy_guide_event VALUES(?1,?2,?3)",
                            params![role, id, index],
                        )?;
                    }
                }
            }
            for guide in self.graphics["guides"]
                .as_array()
                .context("Graphic guides unavailable")?
            {
                tx.execute(
                    "INSERT INTO qy_unlock VALUES(?1,'graphic_guide',?2)",
                    params![role, guide["ID"].as_i64().context("Invalid graphic guide")?],
                )?;
            }
        }
        // Neither profile receives /give-all rewards. This is a starter profile.
        Ok(())
    }
}
fn mode_name(mode: TutorialMode) -> &'static str {
    match mode {
        TutorialMode::Play => "play",
        TutorialMode::Skip => "skip",
    }
}

fn seed_quest_reward(
    tx: &Transaction<'_>,
    role: i64,
    task: i64,
    reward: i64,
    economy: &Value,
    catalog: &Value,
) -> Result<()> {
    let tables = economy["tables"]
        .as_object()
        .context("Missing economy tables")?;
    let drop_row = ["p_droptable_system", "p_droptable_mono"]
        .iter()
        .find_map(|name| {
            tables
                .get(*name)?
                .as_array()?
                .iter()
                .find(|r| r["ID"].as_i64() == Some(reward))
        })
        .with_context(|| format!("Skip checkpoint reward {reward} is missing"))?;
    let effect = economy["enums"]["UseEffectType"]
        .as_object()
        .context("Missing UseEffectType")?;
    let add_coin = effect["AddCoin"].as_i64().context("Missing AddCoin")?;
    let add_team_exp = effect["AddTeamExp"]
        .as_i64()
        .context("Missing AddTeamExp")?;
    let mut team_exp = 0i64;
    for pair in drop_row["FixedDrop"]
        .as_array()
        .context("Missing fixed drop list")?
    {
        let mut parts = pair.as_str().context("Invalid fixed drop")?.split('=');
        let item = parts
            .next()
            .and_then(|v| v.parse::<i64>().ok())
            .context("Invalid drop item")?;
        let count = parts
            .next()
            .and_then(|v| v.parse::<i64>().ok())
            .context("Invalid drop count")?;
        let definition = catalog["p_itemtable"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["ID"].as_i64() == Some(item)))
            .with_context(|| format!("Drop item {item} is missing"))?;
        let use_type = definition["UseType"].as_i64().unwrap_or(0);
        if use_type == add_coin {
            let wallet = definition["Param"]
                .as_array()
                .and_then(|p| p.first())
                .and_then(Value::as_i64)
                .context("Invalid coin type")?;
            tx.execute(
                "INSERT INTO qy_wallet VALUES(?1,?2,?3) ON CONFLICT(role,type) DO UPDATE SET amount=amount+excluded.amount",
                params![role, wallet, count],
            )?;
        } else if use_type == add_team_exp {
            team_exp = team_exp.checked_add(count).context("Team exp overflow")?;
        } else {
            tx.execute(
                "INSERT INTO offline_inventory VALUES(?1,?2,?3) ON CONFLICT(role,item) DO UPDATE SET count=count+excluded.count",
                params![role, item, count],
            )?;
        }
    }
    if team_exp > 0 {
        let (mut level, mut exp, world): (i64, i64, i64) = tx.query_row(
            "SELECT level,exp,world FROM qy_progression WHERE role=?1",
            [role],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        exp = exp.checked_add(team_exp).context("Team exp overflow")?;
        let levels = tables["p_teamleveltable"]
            .as_array()
            .context("Missing team level table")?;
        let cap = tables["p_worldleveltable"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["ID"].as_i64() == Some(world)))
            .and_then(|r| r["max_team_level"].as_i64())
            .context("Missing world level cap")?;
        while level < cap {
            let Some(cost) = levels
                .iter()
                .find(|r| r["ID"].as_i64() == Some(level))
                .and_then(|r| r["require_team_exp"].as_i64())
            else {
                break;
            };
            if cost <= 0 || exp < cost {
                break;
            }
            exp -= cost;
            level += 1;
        }
        tx.execute(
            "UPDATE qy_progression SET level=?1,exp=?2 WHERE role=?3",
            params![level, exp, role],
        )?;
    }
    tx.execute(
        "INSERT INTO qy_reward_receipt VALUES(?1,?2,?3,'granted',?4) ON CONFLICT(role,source) DO UPDATE SET reward=excluded.reward,state='granted',detail=excluded.detail",
        params![
            role,
            format!("quest:1:{task}"),
            reward,
            GRANTED_SKIP_DETAIL
        ],
    )?;
    Ok(())
}
