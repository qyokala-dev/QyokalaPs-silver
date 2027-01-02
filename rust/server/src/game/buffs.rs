use super::economy::{RuleViolation, check, numbers};
use super::*;
use rusqlite::params;
impl Game {
    /// Authored outside buff definition from P_OutsideBuffTable.
    fn buff_definition(&self, id: i64) -> Result<&Value> {
        self.content
            .row("economy", "p_outsidebufftable", id)
            .context("Outside buff definition unavailable")
    }
    /// The buffs that are still active for the role. A buff ends when its
    /// battle count is spent or when its wall clock duration elapsed.
    fn active_buffs(&self) -> Result<Vec<Value>> {
        let now = i64::try_from(crate::now())?;
        let rows = query(
            self.db()?,
            "SELECT buff,attach_time,left_time,left_battle FROM qy_buff WHERE role=?1 ORDER BY buff",
            [self.role()?],
        )?;
        let mut out = Vec::new();
        for row in rows {
            let id = i(&row, "buff");
            let attach_time = i(&row, "attach_time");
            let left_time = i(&row, "left_time");
            let left_battle = i(&row, "left_battle");
            let elapsed = (now - attach_time).max(0);
            let remaining = if left_time < 0 {
                -1
            } else {
                (left_time - elapsed).max(0)
            };
            if (left_time >= 0 && remaining == 0) || left_battle <= 0 {
                self.db()?.execute(
                    "DELETE FROM qy_buff WHERE role=?1 AND buff=?2",
                    params![self.role()?, id],
                )?;
                continue;
            }
            out.push(json!({
                "id": id,
                "attach_time": attach_time,
                "left_time": remaining,
                "left_battle": left_battle,
            }));
        }
        Ok(out)
    }
    /// Applies authored outside buffs and reports them to the client. Buffs of
    /// the same mutex group replace each other, a repeated buff refreshes.
    pub(super) fn apply_buffs(&self, ids: &[i64], changes: &mut Vec<Envelope>) -> Result<()> {
        let now = i64::try_from(crate::now())?;
        for id in ids {
            check(*id > 0, "Outside buff identity differs")?;
            let definition = self.buff_definition(*id)?;
            let mutex = i(definition, "MutexGroup");
            let duration_time = i(definition, "DurationTime");
            let duration_battle = i(definition, "DurationBattle");
            check(
                duration_time >= -1 && duration_battle >= -1 && mutex >= 0,
                "Outside buff definition is malformed",
            )?;
            if mutex > 0 {
                let stored = query(
                    self.db()?,
                    "SELECT buff FROM qy_buff WHERE role=?1 AND buff<>?2",
                    params![self.role()?, *id],
                )?;
                for other in stored {
                    let other_id = i(&other, "buff");
                    let group = self
                        .buff_definition(other_id)
                        .map(|row| i(row, "MutexGroup"))
                        .unwrap_or(0);
                    if group == mutex {
                        self.db()?.execute(
                            "DELETE FROM qy_buff WHERE role=?1 AND buff=?2",
                            params![self.role()?, other_id],
                        )?;
                        changes.push(self.r("SC_BUFF_DEL", json!({"result": 0, "id": other_id}))?);
                    }
                }
            }
            self.db()?.execute(
                "INSERT INTO qy_buff(role,buff,attach_time,left_time,left_battle) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(role,buff) DO UPDATE SET attach_time=excluded.attach_time,left_time=excluded.left_time,left_battle=excluded.left_battle",
                params![self.role()?, *id, now, duration_time, duration_battle],
            )?;
            changes.push(self.r(
                "SC_BUFF_ADD",
                json!({
                    "result": 0,
                    "data": {
                        "id": *id,
                        "attach_time": now,
                        "left_time": duration_time,
                        "left_battle": duration_battle,
                    },
                }),
            )?);
        }
        Ok(())
    }
    /// The buff list of the role, requested by the client after login.
    pub(super) fn buffs(&mut self, name: &str, _r: &Value) -> Result<Option<Vec<Envelope>>> {
        if name != "CS_BUFF_SYNC" {
            return Ok(None);
        }
        let data = self.active_buffs()?;
        Ok(Some(vec![
            self.r("SC_BUFF_SYNC", json!({"result": 0, "data": data}))?,
        ]))
    }
    /// Buffs that survive one battle spend a battle count.
    pub(super) fn consume_battle_buffs(&self, changes: &mut Vec<Envelope>) -> Result<()> {
        let rows = query(
            self.db()?,
            "SELECT buff,attach_time,left_time,left_battle FROM qy_buff WHERE role=?1 ORDER BY buff",
            [self.role()?],
        )?;
        for row in rows {
            let id = i(&row, "buff");
            let attach_time = i(&row, "attach_time");
            let left_time = i(&row, "left_time");
            let left_battle = i(&row, "left_battle") - 1;
            if left_battle <= 0 {
                self.db()?.execute(
                    "DELETE FROM qy_buff WHERE role=?1 AND buff=?2",
                    params![self.role()?, id],
                )?;
                changes.push(self.r("SC_BUFF_DEL", json!({"result": 0, "id": id}))?);
                continue;
            }
            self.db()?.execute(
                "UPDATE qy_buff SET left_battle=?1 WHERE role=?2 AND buff=?3",
                params![left_battle, self.role()?, id],
            )?;
            changes.push(self.r(
                "SC_BUFF_UPDATE",
                json!({
                    "result": 0,
                    "data": {
                        "id": id,
                        "attach_time": attach_time,
                        "left_time": left_time,
                        "left_battle": left_battle,
                    },
                }),
            )?);
        }
        Ok(())
    }
    /// The buff ids of an item effect row, validated against the authored buff
    /// table.
    pub(super) fn buff_effect(&self, item: i64) -> Result<Vec<i64>> {
        let definition = self
            .content
            .item(item)
            .ok_or_else(|| RuleViolation("Unknown item".into()))?;
        let args = numbers(definition, "Param");
        check(args.len() == 1, "Item buff effect parameter differs")?;
        let effect = self
            .content
            .row("economy", "p_itemeffecttable", args[0])
            .ok_or_else(|| RuleViolation("Item buff effect template is unavailable".into()))?;
        let type_id = i(effect, "TypeID");
        check(
            self.content
                .row("economy", "p_itemeffecttypetable", type_id)
                .is_some(),
            "Item buff effect type is unavailable",
        )?;
        let buffs = numbers(effect, "BuffList");
        check(
            !buffs.is_empty() && buffs.len() <= 2,
            "Item buff effect carries no buff",
        )?;
        for id in &buffs {
            let definition = self
                .buff_definition(*id)
                .map_err(|_| RuleViolation("Outside buff definition is unavailable".into()))?;
            check(
                i(definition, "DurationTime") >= -1 && i(definition, "DurationBattle") >= -1,
                "Outside buff duration differs",
            )?;
        }
        Ok(buffs)
    }
}
