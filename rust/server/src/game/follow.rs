use super::economy::{check, numbers};
use super::*;
use rusqlite::params;
impl Game {
    // The official social channels the client offers for this build.
    fn follow_channels(&self) -> Vec<i64> {
        self.content
            .table("follow", "p_followchanneltable")
            .iter()
            .filter(|row| flag(row, "bEnable"))
            .map(|row| i(row, "ID"))
            .collect()
    }
    fn follow_tiers(&self) -> Vec<i64> {
        self.content
            .table("follow", "p_followawardtable")
            .iter()
            .map(|row| i(row, "ID"))
            .collect()
    }
    fn follow_recorded(&self, table: &str) -> Result<Vec<i64>> {
        Ok(query(
            self.db()?,
            &format!("SELECT id FROM {table} WHERE role=?1 ORDER BY id"),
            [self.role()?],
        )?
        .iter()
        .map(|row| i(row, "id"))
        .collect())
    }
    // The client reports the channels the player follows; the server keeps the
    // reported identities that exist in the authored channel table.
    fn follow_report(&self, r: &Value) -> Result<Vec<Envelope>> {
        let ids = numbers(r, "follow_ids");
        let channels = self.follow_channels();
        check(
            ids.len() <= 128
                && ids.iter().collect::<HashSet<_>>().len() == ids.len()
                && ids.iter().all(|id| channels.contains(id)),
            "Followed channel identity invalid",
        )?;
        for id in &ids {
            self.db()?.execute(
                "INSERT OR IGNORE INTO qy_follow_channel VALUES(?1,?2)",
                params![self.role()?, id],
            )?;
        }
        let recorded = self.follow_recorded("qy_follow_channel")?;
        Ok(vec![self.r(
            "SC_FOLLOW_REPORT_RSP",
            json!({"result": 0, "follow_ids": recorded}),
        )?])
    }
    // The state of the follow rewards: the claimed tiers and the followed
    // channels.
    fn follow_state(&self) -> Result<Vec<Envelope>> {
        Ok(vec![self.r(
            "SC_FOLLOW_REWARD_RSP",
            json!({
                "result": 0,
                "reward_ids": self.follow_recorded("qy_follow_reward")?,
                "followed_ids": self.follow_recorded("qy_follow_channel")?,
            }),
        )?])
    }
    // A tier is claimable when the player follows at least that many official
    // channels and the tier was not claimed before.
    fn follow_claim(&self, r: &Value) -> Result<Vec<Envelope>> {
        let requested = numbers(r, "reward_ids");
        let tiers = self.follow_tiers();
        let channels = self.follow_channels();
        let followed = self.follow_recorded("qy_follow_channel")?;
        let count = followed.iter().filter(|id| channels.contains(id)).count() as i64;
        let claimed = self.follow_recorded("qy_follow_reward")?;
        check(
            !requested.is_empty()
                && requested.len() <= 16
                && requested.iter().collect::<HashSet<_>>().len() == requested.len(),
            "Follow reward request invalid",
        )?;
        for tier in &requested {
            check(tiers.contains(tier), "Follow reward tier unavailable")?;
            check(
                !claimed.contains(tier),
                "Follow reward tier is already claimed",
            )?;
            check(*tier <= count, "Follow reward tier is not reached")?;
        }
        let mut out = Vec::new();
        for tier in &requested {
            let drop = self
                .content
                .row("follow", "p_followawardtable", *tier)
                .map(|row| i(row, "DropID"))
                .unwrap_or(0);
            let source = format!("follow-reward:{tier}");
            let (_, changes) = self.reward(&source, drop)?;
            self.db()?.execute(
                "INSERT OR IGNORE INTO qy_follow_reward VALUES(?1,?2)",
                params![self.role()?, tier],
            )?;
            out.extend(changes);
        }
        out.push(self.r(
            "SC_FOLLOW_REWARD_CLAIM_RSP",
            json!({"result": 0, "reward_ids": requested}),
        )?);
        Ok(out)
    }
    pub(super) fn follow(&self, name: &str, r: &Value) -> Result<Option<Vec<Envelope>>> {
        let response = match name {
            "CS_FOLLOW_REPORT_REQ" => "SC_FOLLOW_REPORT_RSP",
            "CS_FOLLOW_REWARD_REQ" => "SC_FOLLOW_REWARD_RSP",
            "CS_FOLLOW_REWARD_CLAIM_REQ" => "SC_FOLLOW_REWARD_CLAIM_RSP",
            _ => return Ok(None),
        };
        let result = match name {
            "CS_FOLLOW_REPORT_REQ" => self.follow_report(r),
            "CS_FOLLOW_REWARD_REQ" => self.follow_state(),
            _ => self.follow_claim(r),
        };
        match result {
            Ok(replies) => Ok(Some(replies)),
            Err(e) if e.downcast_ref::<super::economy::RuleViolation>().is_some() => {
                tracing::warn!(event = "FOLLOW_OPERATION_REJECTED", operation = name, reason = %e);
                Ok(Some(vec![self.r(
                    response,
                    json!({"result": self.catalog().code("ENM_TEXT_CMD_FORBIDDEN_BY_SERVER")?}),
                )?]))
            }
            Err(e) => Err(e),
        }
    }
}
