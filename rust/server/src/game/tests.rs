use super::economy::numbers;
use super::*;
use crate::{accounts::TutorialMode, transport::Application};
use rusqlite::params;
struct TestGame {
    game: Game,
    _state: tempfile::TempDir,
}
#[test]
fn administration_caps_unlocks_and_menu_changes_preserve_story_and_are_repeatable() -> Result<()> {
    let mut env = TestGame::new()?;
    let before = env.game.task_data()?;
    env.reply(
        "CS_NEWBIE_GET_DATA_REQUEST",
        json!({}),
        "SC_NEWBIE_GET_DATA_RESPONSE",
    )?;
    env.reply("CS_ACHIEVEMENT_QUERY", json!({}), "SC_ACHIEVEMENT_QUERY")?;
    let revision = env.game.db()?.total_changes();
    env.game.admin_command("/give all characters")?;
    for command in [
        "/level max",
        "/character max",
        "/talent max",
        "/constellation max",
    ] {
        let result = env.game.admin_command(command)?;
        assert!(result.0.starts_with("Local admin:"));
    }
    assert!(!env.game.menu_updates(revision, &[])?.is_empty());
    let no_change = env.game.db()?.total_changes();
    assert!(env.game.menu_updates(no_change, &[])?.is_empty());
    for command in [
        "/level max",
        "/character max",
        "/talent max",
        "/constellation max",
    ] {
        assert!(env.game.admin_command(command)?.1.is_empty(), "{command}");
    }
    env.game.admin_command("/unlock all")?;
    let role = env.game.role()?;
    let savepoints: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_savepoint WHERE role=?1",
        [role],
        |r| r.get(0),
    )?;
    let expected = rows(
        &env.game.content.systems["tables"],
        "p_functionalnpctable_main",
    )
    .iter()
    .filter(|r| {
        i(r, "Type")
            == i(
                &env.game.content.systems["enums"]["FunctionalNPCType"],
                "SavePoint",
            )
    })
    .count();
    assert!(expected > 0);
    assert_eq!(savepoints, expected as i64);
    assert_eq!(env.game.task_data()?, before);
    let cases = env.game.cases("CS_CASE_DATA", &json!({}))?.unwrap();
    let case_type = env.game.catalog().command_type(cases[0].command()?)?;
    let data = env.game.catalog().decode(case_type, &cases[0].body)?;
    assert_eq!(
        rows(&data, "processing_case").len(),
        env.game
            .content
            .table("case_mechanics", "p_casetable")
            .len()
    );
    let count = env.game.db()?.total_changes();
    env.game.admin_command("/unlock all")?;
    assert_eq!(env.game.db()?.total_changes(), count);
    assert_eq!(env.game.task_data()?, before);
    Ok(())
}
#[test]
fn console_command_runs_bot_commands_offline_and_mirrors_chat() -> Result<()> {
    let state = tempfile::tempdir()?;
    let data = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../server");
    let accounts = Arc::new(Accounts::open(state.path(), data.join("schema.sql"))?);
    let content = Arc::new(Content::load(&data, accounts.seeds.clone())?);
    let login = accounts.login("console-tests", "test-password", TutorialMode::Skip)?;
    assert_eq!(accounts.find("Console-Tests")?.id, login.account.id);
    assert!(accounts.find("missing-account").is_err());
    let reply = Game::console_command(
        accounts.clone(),
        content.clone(),
        login.account.clone(),
        "/wallet",
    )?;
    assert!(reply.starts_with("Wallet:"));
    let reply = Game::console_command(
        accounts.clone(),
        content.clone(),
        login.account.clone(),
        "/quest list",
    )?;
    assert!(reply.starts_with("Active quests:"));
    let reply = Game::console_command(
        accounts.clone(),
        content.clone(),
        login.account.clone(),
        "/give abc 5",
    )?;
    assert!(
        reply.contains("not a bounded nonnegative integer"),
        "{reply}"
    );
    assert!(
        Game::console_command(accounts.clone(), content, login.account.clone(), "wallet").is_err()
    );
    let db = accounts.profile(&login.account)?;
    let mine: i64 = db.query_row(
        "SELECT COUNT(*) FROM offline_chat_message WHERE role=?1 AND sender=?1 AND receiver=1",
        [login.account.role_id],
        |r| r.get(0),
    )?;
    assert_eq!(mine, 3);
    let bot: i64 = db.query_row(
        "SELECT COUNT(*) FROM offline_chat_message WHERE role=?1 AND sender=1 AND sender<>receiver",
        [login.account.role_id],
        |r| r.get(0),
    )?;
    assert_eq!(bot, 3);
    Ok(())
}
#[test]
fn console_instance_commands_grant_and_validate() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    let reply = env.game.admin_command("/motive 12051001 80 7 5")?.0;
    assert!(reply.contains("Granted motive 12051001"), "{reply}");
    let rejected = env
        .game
        .admin_command("/motive 12051001 1 9 1")
        .expect_err("out-of-cap break must be rejected");
    assert!(
        rejected.to_string().contains("exceeds the authored cap"),
        "{rejected}"
    );
    let reply = env
        .game
        .admin_command("/epiphany 72805175 refine 3 enchant 1 2 enchant 2 4")?
        .0;
    assert!(reply.contains("Granted epiphany"), "{reply}");
    let reply = env.game.admin_command("/implement 71201011 refine 2")?.0;
    assert!(reply.contains("Granted implement"), "{reply}");
    let reply = env.game.admin_command("/suit 1")?.0;
    assert!(reply.contains("Granted suit 1"), "{reply}");
    let reply = env.game.admin_command("/give 11041001 1")?.0;
    assert!(reply.contains("Granted item 11041001"), "{reply}");
    let reply = env.game.admin_command("/charset 1001 level 30")?.0;
    assert!(reply.contains("set to level 30"), "{reply}");
    let reply = env.game.admin_command("/charset 1001 talents")?.0;
    assert!(reply.contains("updated"), "{reply}");
    let reply = env.game.admin_command("/charset 1001 constellation")?.0;
    assert!(reply.contains("updated"), "{reply}");
    let motives: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_motive WHERE role=?1",
        [role],
        |r| r.get(0),
    )?;
    assert_eq!(motives, 1);
    let equipment: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_equipment WHERE role=?1",
        [role],
        |r| r.get(0),
    )?;
    assert!(equipment >= 6, "{equipment}");
    let level: i64 = env.game.db()?.query_row(
        "SELECT level FROM qy_character WHERE character=1001 AND role=?1",
        [role],
        |r| r.get(0),
    )?;
    assert_eq!(level, 30);
    Ok(())
}
#[test]
fn delayed_position_packets_during_map_loading_do_not_persist_or_disconnect() -> Result<()> {
    let mut env = TestGame::new()?;
    env.game.phase = Phase::MapReady;
    let before = query(env.game.db()?, "SELECT * FROM offline_position", [])?;
    assert!(
        env.call(
            "CS_LOCATION_SYNC",
            json!({"map_id":205001001001i64,"location":{"x":100,"y":200,"z":300}})
        )?
        .is_empty()
    );
    assert_eq!(
        query(env.game.db()?, "SELECT * FROM offline_position", [])?,
        before
    );
    assert_eq!(env.game.phase, Phase::MapReady);
    Ok(())
}
#[test]
fn interrupted_encounter_replays_only_its_authored_checkpoint_interval() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(1, 10001)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=1000186 WHERE role=?1 AND type=1 AND task=10001",
        [role],
    )?;
    for action in [100017000i64, 100017700, 100017601, 100018000, 100018300] {
        env.game.db()?.execute(
            "INSERT INTO offline_quest_action VALUES(?1,1,10001,?2,1)",
            params![role, action],
        )?;
    }
    assert_eq!(env.game.recover_interrupted_battles()?, 1);
    assert_eq!(
        env.game.quest(1, 10001)?.unwrap().0["current_step"]["step_id"],
        1000177
    );
    assert_eq!(
        query(
            env.game.db()?,
            "SELECT action FROM offline_quest_action WHERE role=?1",
            [role]
        )?
        .iter()
        .map(|r| i(r, "action"))
        .collect::<Vec<_>>(),
        vec![100017000]
    );
    assert_eq!(env.game.recover_interrupted_battles()?, 0);
    Ok(())
}
impl TestGame {
    fn reply(&mut self, name: &str, fields: Value, response: &str) -> Result<Value> {
        let request = self.game.catalog().reply(name, &fields)?;
        let replies = self.game.process(request, 123456789, 31214)?;
        let id = self.game.catalog().ids[response];
        let e = replies
            .iter()
            .find(|e| e.command().ok() == Some(id))
            .context("Expected native reply missing")?;
        self.game
            .catalog()
            .decode(self.game.catalog().command_type(id)?, &e.body)
    }
    fn new() -> Result<Self> {
        let state = tempfile::tempdir()?;
        let data = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../server");
        let accounts = Arc::new(Accounts::open(state.path(), data.join("schema.sql"))?);
        let content = Arc::new(Content::load(&data, accounts.seeds.clone())?);
        let login = accounts.login("native-tests", "test-password", TutorialMode::Skip)?;
        let mut game = Game::new(
            accounts.clone(),
            content,
            Arc::new(tokio::sync::Semaphore::new(4)),
        );
        game.db = Some(accounts.profile(&login.account)?);
        game.account = Some(login.account);
        game.map = 100001001001;
        game.phase = Phase::Entered;
        game.initialize_economy()?;
        Ok(Self {
            game,
            _state: state,
        })
    }
    fn call(&mut self, name: &str, fields: Value) -> Result<Vec<Value>> {
        let request = self.game.catalog().reply(name, &fields)?;
        let replies = self.game.process(request, 123456789, 31214)?;
        replies
            .iter()
            .map(|e| {
                self.game
                    .catalog()
                    .decode(self.game.catalog().command_type(e.command()?)?, &e.body)
            })
            .collect()
    }
}

#[test]
fn combat_registration_encrypted_rows_and_logout_cleanup_follow_native_identity() -> Result<()> {
    let mut env = TestGame::new()?;
    let field = i(
        &env.game
            .content
            .table("catalog", "c_battlefieldsystemtable")[0],
        "ID",
    );
    let invalid = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_INVALID")?;
    let max = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_MAX")?;
    let kind = *env.game.catalog().enums["msg.EBattleType"]
        .values()
        .filter(|v| **v > invalid && **v < max)
        .min()
        .unwrap();
    let source = env
        .game
        .content
        .enum_value("EnmMonsterFromType", "EMONSTER_FROM_INVALID")?;
    let request = json!({"battle_type":kind,"battle_field_id":field,"battle_inst_id":0,"monster_from_type":source,"battle_play_id":1});
    let first = env.reply("CS_ENTER_BATTLE", request.clone(), "SC_ENTER_BATTLE")?;
    assert_eq!(first["ret"], 0);
    let uid = first["battle_uid"].as_u64().unwrap();
    let repeated = env.reply("CS_ENTER_BATTLE", request, "SC_ENTER_BATTLE")?;
    assert_eq!(first, repeated);
    let data = env.reply(
        "CS_GET_BATTLE_DATA_REQ",
        json!({"battle_key":1,"play_data":{"type":1,"id":2,"attr_ids":[15]}}),
        "SC_GET_BATTLE_DATA_RSP",
    )?;
    assert_eq!(data["result"], 0);
    let cipher = blob(&data["data"][0]["data"])?;
    let plaintext = super::battle_codec::decrypt(env.game.role()? as u64, 1, 15, &cipher)?;
    let row = super::battle_codec::decode_row(&plaintext)?;
    assert_eq!(row["AttributeID"], 15);
    assert_eq!(row["MAXHP"], 7000);
    assert_ne!(
        env.reply(
            "CS_GET_BATTLE_DATA_REQ",
            json!({"battle_key":1,"play_data":{"type":1,"id":3,"attr_ids":[15]}}),
            "SC_GET_BATTLE_DATA_RSP"
        )?["result"],
        0
    );
    let result = env
        .game
        .content
        .enum_value("EBattleResultType", "ENM_BATTLE_RESULT_TYPE_FORCE_FAIL")?;
    let mut leave = json!({"battle_uid":uid,"battle_type":kind,"battle_field_id":field,"battle_inst_id":0,"monster_from_type":source,"battle_play_id":2,"battle_result":result});
    assert_ne!(
        env.reply("CS_LEAVE_BATTLE", leave.clone(), "SC_LEAVE_BATTLE")?["ret"],
        0
    );
    leave["battle_play_id"] = json!(1);
    assert_eq!(
        env.reply("CS_LEAVE_BATTLE", leave.clone(), "SC_LEAVE_BATTLE")?["ret"],
        0
    );
    assert_ne!(
        env.reply("CS_LEAVE_BATTLE", leave, "SC_LEAVE_BATTLE")?["ret"],
        0
    );
    let role = env.game.role()?;
    assert_eq!(
        env.call("CS_REQ_ROLE_LOGOUT", json!({"role_id":role}))?[0]["result"],
        0
    );
    assert!(
        env.reply(
            "CS_ALL_BATTLE_DATA_REQ",
            json!({}),
            "SC_ALL_BATTLE_DATA_RSP"
        )?
        .get("entries")
        .is_none()
    );
    Ok(())
}

#[test]
fn temporary_story_team_uses_verified_profiles_and_preserves_owned_characters() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let owned_before = env.game.characters()?.len();
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(1, 10001)?;
    env.game.map = 205001001001;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=1000186,activated=1 WHERE role=?1 AND type=1 AND task=10001",
        [role],
    )?;
    let kind = env
        .game
        .content
        .enum_value("EnmTmpTeamType", "ENM_TMP_TEAM_TYPE_WORLD")?;
    let source = json!({"src":100010135u64,"src_ext":1});
    let request = json!({"team_type":kind,"team_src":source});
    let reply = env.reply(
        "CS_SET_TMP_TEAM_REQ",
        request.clone(),
        "SC_SET_TMP_TEAM_RSP",
    )?;
    assert_eq!(reply["result"], 0);
    let members = &reply["cur_team"]["team_data"]["member_data"];
    assert_eq!(members.as_array().unwrap().len(), 2);
    assert_eq!(members[0]["character_id"], 1002);
    assert_eq!(members[1]["character_id"], 1001);
    let repeated = env.reply("CS_SET_TMP_TEAM_REQ", request, "SC_SET_TMP_TEAM_RSP")?;
    assert_eq!(repeated["cur_team"]["team_data"]["member_data"], *members);
    let ids = members
        .as_array()
        .unwrap()
        .iter()
        .map(|m| i(m, "inst_id"))
        .collect::<Vec<_>>();
    let attributes = env.reply(
        "CS_OUTSIDE_ATTRIB_QUERY",
        json!({"inst_id":ids}),
        "SC_OUTSIDE_ATTRIB_QUERY",
    )?;
    assert_eq!(attributes["result"], 0);
    assert_eq!(attributes["data"].as_array().unwrap().len(), 2);
    assert_eq!(
        env.reply(
            "CS_CHARACTER_SWITCH_MEMBER",
            json!({"member_slot":2}),
            "SC_CHARACTER_SWITCH_MEMBER"
        )?["result"],
        0
    );
    assert_eq!(
        env.reply(
            "CS_CHARACTER_CUR_TEAM_REQ",
            json!({}),
            "SC_CHARACTER_CUR_TEAM_RSP"
        )?["cur_team"]["using_member_slot"],
        2
    );
    assert_ne!(
        env.reply(
            "CS_CHARACTER_SWITCH_TEAM",
            json!({"team_id":1}),
            "SC_CHARACTER_SWITCH_TEAM"
        )?["result"],
        0
    );
    assert_eq!(
        env.reply("CS_SET_TMP_TEAM_REQ", json!({}), "SC_SET_TMP_TEAM_RSP")?["result"],
        0
    );
    assert_eq!(env.game.characters()?.len(), owned_before);
    assert!(env.game.temporary.characters.is_empty());
    Ok(())
}

#[test]
fn authored_map_arrival_commits_only_after_confirmation_and_retires_temporary_team() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(1, 10001)?;
    env.game.map = 205001001001;
    env.game
        .db()?
        .execute("UPDATE qy_player SET map=205001001001 WHERE id=?1", [role])?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=1000195,activated=1 WHERE role=?1 AND type=1 AND task=10001",
        [role],
    )?;
    for action in [100018600i64, 100019500, 100019501, 100019502, 100019503] {
        env.game.db()?.execute(
            "INSERT INTO offline_quest_action VALUES(?1,1,10001,?2,1)",
            params![role, action],
        )?;
    }
    let target = 211001001001i64;
    let map = json!({"role_id":role,"map_id":target});
    let rejected = env.reply("CS_FIN_ENTER_MAP", map.clone(), "SC_FIN_ENTER_MAP")?;
    assert_ne!(rejected["result"], 0);
    let pending = env.reply(
        "CS_TASK_ACTION_UPDATE",
        json!({"task_type":1,"action_id":100019504i64,"progress":1}),
        "SC_TASK_ACTION_UPDATE",
    )?;
    assert_eq!(pending["progress"], 0);
    assert!(!env.game.quest(1, 10001)?.unwrap().1);
    assert_eq!(
        env.reply("CS_ENTER_MAP", map.clone(), "SC_ENTER_MAP")?["result"],
        0
    );
    let saved: i64 =
        env.game
            .db()?
            .query_row("SELECT map FROM qy_player WHERE id=?1", [role], |r| {
                r.get(0)
            })?;
    assert_eq!(saved, 205001001001);
    assert!(!env.game.quest(1, 10001)?.unwrap().1);
    let finished = env.reply("CS_FIN_ENTER_MAP", map, "SC_FIN_ENTER_MAP")?;
    assert_eq!(finished["result"], 0);
    assert!(env.game.quest(1, 10001)?.unwrap().1);
    assert_eq!(
        env.game.quest(1, 11001)?.unwrap().0["current_step"]["step_id"],
        1100140
    );
    assert!(
        finished["task_data"]["finished_tasks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|q| q["task_id"] == 10001)
    );
    assert_eq!(
        env.game
            .db()?
            .query_row("SELECT map FROM qy_player WHERE id=?1", [role], |r| r
                .get::<_, i64>(0))?,
        target
    );
    Ok(())
}

#[test]
fn early_parallel_exit_restores_immutable_position_and_rejects_stale_coordinates() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let city = 100001001001i64;
    let mind = 212001001001i64;
    env.game.db()?.execute("UPDATE offline_quest SET step=11002008,activated=1 WHERE role=?1 AND type=1 AND task=11002",[role])?;
    let source = json!({"x":154767,"y":39095,"z":32214});
    env.call("CS_LOCATION_SYNC", json!({"map_id":city,"location":source}))?;
    let no_use = env
        .game
        .content
        .enum_value("EnmReturnPos", "ENM_RETURN_POS_NO_USE")?;
    assert_eq!(
        env.reply(
            "CS_ENTER_MAP",
            json!({"role_id":role,"map_id":mind,"next_return_pos":no_use}),
            "SC_ENTER_MAP"
        )?["result"],
        0
    );
    assert_eq!(
        env.reply(
            "CS_FIN_ENTER_MAP",
            json!({"role_id":role,"map_id":mind}),
            "SC_FIN_ENTER_MAP"
        )?["result"],
        0
    );
    env.game.quest_begin(1, 91001)?;
    env.game.db()?.execute("UPDATE offline_quest SET step=91001006,activated=1 WHERE role=?1 AND type=1 AND task=91001",[role])?;
    env.game.db()?.execute(
        "UPDATE offline_position SET x=100,y=200,z=300 WHERE role=?1 AND map=?2",
        params![role, city],
    )?;
    let back = env.reply(
        "CS_ENTER_MAP",
        json!({"role_id":role,"map_id":city}),
        "SC_MAP_READY_NTF",
    )?;
    assert_eq!(back["last_logout_location"]["x"], 154767);
    let finished = env.reply(
        "CS_FIN_ENTER_MAP",
        json!({"role_id":role,"map_id":city}),
        "SC_FIN_ENTER_MAP",
    )?;
    assert_eq!(finished["last_logout_location"]["x"], 154767);
    env.call(
        "CS_LOCATION_SYNC",
        json!({"map_id":city,"location":{"x":100,"y":200,"z":300}}),
    )?;
    assert!(
        !env.game
            .feature_bytes(&format!("parallel_return_{role}"))?
            .is_empty()
    );
    env.call(
        "CS_LOCATION_SYNC",
        json!({"map_id":100001001002i64,"location":source}),
    )?;
    assert!(
        env.game
            .feature_bytes(&format!("parallel_return_{role}"))?
            .is_empty()
    );
    assert_eq!(
        env.reply(
            "CS_ENTER_MAP",
            json!({"role_id":role,"map_id":mind}),
            "SC_ENTER_MAP"
        )?["result"],
        0
    );
    Ok(())
}
#[test]
fn case_ownership_clues_and_failed_compound_effect_are_durable() -> Result<()> {
    let mut env = TestGame::new()?;
    let game = &env.game;
    let unlocked = game.case_unlock(1002)?;
    assert_eq!(unlocked.len(), 2);
    assert_eq!(
        unlocked[0].command().ok(),
        game.catalog().ids.get("SC_CASE_RECEIVE_NTF").copied()
    );
    assert_eq!(
        unlocked[1].command().ok(),
        game.catalog().ids.get("SC_CASE_UPDATE_NTF").copied()
    );
    assert!(game.case_grant_clue(1002201)?.len() == 1);
    assert!(game.case_has_clue(1002201)?);
    assert!(game.case_grant_clue(1002201)?.is_empty());
    assert!(game.case_unlock(1002)?.is_empty());
    let before = query(game.db()?, "SELECT * FROM qy_case ORDER BY id", [])?;
    let failed: Result<()> = game.economic_tx(|| {
        game.case_unlock(4003)?;
        game.case_grant_clue(i64::MAX)?;
        Ok(())
    });
    assert!(failed.is_err());
    assert_eq!(
        before,
        query(game.db()?, "SELECT * FROM qy_case ORDER BY id", [])?
    );
    let data = env.call("CS_CASE_DATA", json!({}))?;
    assert_eq!(data[0]["processing_case"].as_array().unwrap().len(), 1);
    assert_eq!(
        data[0]["processing_case"][0]["clue_status"][0]["clue_id"],
        1002201
    );
    let invalid = env.call(
        "CS_CASE_CLUE_PUT",
        json!({"clues":[{"clue_id":1002201,"node_id":u32::MAX}]}),
    )?;
    assert_ne!(invalid[0]["result"], 0);
    assert_eq!(
        before,
        query(env.game.db()?, "SELECT * FROM qy_case ORDER BY id", [])?
    );
    env.game.case_hide(1002)?;
    let hidden = env.call("CS_CASE_DATA", json!({}))?;
    assert!(hidden[0].get("processing_case").is_none());
    env.game.case_unlock(1002)?;
    assert!(env.game.case_has_clue(1002201)?);
    Ok(())
}
#[test]
fn case_unlock_advances_free_auto_stages_and_accepts_clue_frames() -> Result<()> {
    let mut env = TestGame::new()?;
    let unlocked = env.game.case_unlock(1002)?;
    assert_eq!(
        unlocked[0].command().ok(),
        env.game.catalog().ids.get("SC_CASE_RECEIVE_NTF").copied()
    );
    let data = env.call("CS_CASE_DATA", json!({}))?;
    assert_eq!(data[0]["processing_case"][0]["case_id"], 1002);
    assert_eq!(data[0]["processing_case"][0]["finished_phase"], 1002102);
    for clue in [1002201, 1002202, 1002203] {
        assert_eq!(env.game.case_grant_clue(clue)?.len(), 1);
    }
    let put = env.call(
        "CS_CASE_CLUE_PUT",
        json!({"clues":[
            {"clue_id":1002201,"node_id":0},
            {"clue_id":1002202,"node_id":0},
            {"clue_id":1002203,"node_id":0}
        ]}),
    )?;
    assert_eq!(put[0]["result"], 0);
    assert_eq!(put[0]["finished_phase"], 1002103);
    let placed = put[0]["clues"].as_array().unwrap();
    assert_eq!(placed.len(), 3);
    for (index, clue) in [1002201, 1002202, 1002203].into_iter().enumerate() {
        assert_eq!(placed[index]["clue_id"], clue);
        assert_eq!(placed[index]["node_id"], clue);
        assert_eq!(placed[index]["on_slot"], true);
        assert_eq!(placed[index]["deduced"], true);
    }
    assert_eq!(put[1]["processing_case"]["finished_phase"], 1002103);
    // An older save stuck at phase 0 is repaired by the next case query.
    let stuck = json!({"case_id":1002,"finished_phase":0,"clue_status":[{"clue_id":1002201,"on_slot":false,"node_id":0,"gain_time":0,"deduced":false}]});
    let blob = env.game.catalog().encode("msg.ProcessingCase", &stuck)?;
    env.game.db()?.execute(
        "UPDATE qy_case SET data=?1 WHERE role=?2 AND id=1002",
        params![blob, env.game.role()?],
    )?;
    let repaired = env.call("CS_CASE_DATA", json!({}))?;
    assert_eq!(repaired[0]["processing_case"][0]["finished_phase"], 1002102);
    Ok(())
}
#[test]
fn board_task_step_unlocks_functional_npc_condition() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest_action", [])?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,11003,11003222,1,0)",
        [role],
    )?;
    assert!(env.game.unlock_conditions()?.contains(&302002101));
    let initial = env.call("CS_UNLOCK_DATA_GET", json!({}))?;
    assert_eq!(initial[0]["result"], 0);
    assert!(
        initial[0]["unlock_condition_list"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == 302002101)
    );
    // A later state change pushes the full unlocked condition list.
    env.game.db()?.execute(
        "DELETE FROM qy_unlock WHERE role=?1 AND kind='condition' AND id=302002101",
        [role],
    )?;
    let world = i(&env.game.content.table("catalog", "c_worlddata")[0], "ID");
    let tracked = env.call(
        "CS_TASK_TRACK_REQ",
        json!({"world_map_id":world,"task":{"task_type":1,"task_id":11003}}),
    )?;
    assert_eq!(tracked[0]["result"], 0);
    assert!(
        tracked.iter().skip(1).any(|v| {
            v["unlock_condition_list"]
                .as_array()
                .is_some_and(|l| l.iter().any(|id| id == 302002101))
        }),
        "{tracked:?}"
    );
    Ok(())
}

#[test]
fn native_bot_bulk_grant_is_idempotent_and_all_new_menu_queries_encode() -> Result<()> {
    let mut env = TestGame::new()?;
    let request = json!({"peer_role_id":1,"msg_type":1,"content":"/give all"});
    let replies = env.call("CS_CHAT_SEND_MSG", request.clone())?;
    assert_eq!(replies[0]["result"], 0);
    let texts: Vec<_> = replies
        .iter()
        .filter_map(|r| r["msg"]["content"].as_str())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("item IDs updated")),
        "{texts:?}"
    );
    let before = env
        .game
        .db()?
        .query_row("SELECT COUNT(*) FROM qy_asset_audit", [], |r| {
            r.get::<_, i64>(0)
        })?;
    let repeated = env.call("CS_CHAT_SEND_MSG", request)?;
    let texts: Vec<_> = repeated
        .iter()
        .filter_map(|r| r["msg"]["content"].as_str())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("0 item IDs updated")),
        "{texts:?}"
    );
    assert_eq!(
        before,
        env.game
            .db()?
            .query_row("SELECT COUNT(*) FROM qy_asset_audit", [], |r| r
                .get::<_, i64>(0))?
    );
    for name in [
        "CS_PROFILE_FULL_DATA_REQ",
        "CS_VEHICLE_DATA_REQ",
        "CS_VEHICLE_HORSE_PARAM_REQ",
        "CS_FURNITURE_GET_INVENTORY_REQ",
        "CS_SILVER_CREATURE_REQ",
        "CS_TALENT_QUERY",
        "CS_CONSTELLATION_QUERY_REQ",
        "CS_WORLD_SKILL_TREE_DATA_REQ",
        "CS_CHARACTER_TEAMS",
        "CS_CHARACTER_CUR_TEAM_REQ",
        "CS_COMPOSE_GET_RECIPES",
        "CS_REQ_GUIDE_INFO",
        "CS_REQ_AFFINITY_INFO",
        "CS_ITEM_BAG_GET_LIST",
        "CS_EQUIPMENT_DATA",
        "CS_MOTIVE_QUERY",
    ] {
        let response = env.call(name, json!({}))?;
        assert_eq!(response[0]["result"], 0, "{name}");
    }
    let owned = env.game.characters()?;
    assert!(owned.len() > 1);
    let uid = i(&owned[0], "inst_id");
    assert_eq!(
        env.call("CS_OUTSIDE_ATTRIB_QUERY", json!({"inst_id":[uid]}))?[0]["result"],
        0
    );
    let types = env
        .game
        .content
        .table("menus", "c_newstoretable")
        .iter()
        .map(|r| i(r, "ChargeType"))
        .collect::<HashSet<_>>();
    for kind in types {
        assert_eq!(
            env.call("CS_STORE_GOODS_LIST_REQ", json!({"charge_type":kind}))?[0]["result"],
            0
        );
    }
    assert_eq!(
        env.call(
            "CS_CHARACTER_UPDATE_TEAM_NAME",
            json!({"team_id":1,"name":"Test Team"})
        )?[0]["result"],
        0
    );
    let no_points = env.game.content.table("menus", "p_worldskilltreenodetable")[0].clone();
    let _ = env.call(
        "CS_WORLD_SKILL_TREE_UPGRADE_NODE_REQ",
        json!({"node_id":i(&no_points,"ID"),"tree_type":i(&no_points,"TreeType")}),
    )?;
    assert_eq!(
        query(env.game.db()?, "PRAGMA foreign_key_check", [])?.len(),
        0
    );
    Ok(())
}
#[test]
fn authored_letters_require_read_and_matching_reply_before_quest_progress() -> Result<()> {
    let mut env = TestGame::new()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    assert_ne!(
        env.call("CS_LETTER_READ_REQ", json!({"letter_id":31150009}))?[0]["result"],
        0
    );
    env.game.quest_begin(1, 111001)?;
    let delivered = env.game.deliver_letters()?;
    assert!(
        delivered
            .iter()
            .any(|e| e.command().ok() == env.game.catalog().ids.get("SC_LETTER_RECV_NTF").copied())
    );
    assert!(env.game.deliver_letters()?.is_empty());
    assert_ne!(
        env.call(
            "CS_LETTER_REPLY_REQ",
            json!({"letter_id":31150009,"option_id":46001})
        )?[0]["result"],
        0
    );
    assert_eq!(
        env.call("CS_LETTER_READ_REQ", json!({"letter_id":31150009}))?[0]["result"],
        0
    );
    assert!(!env.game.letter_condition(31150009, Some(0))?);
    assert_ne!(
        env.call(
            "CS_LETTER_REPLY_REQ",
            json!({"letter_id":31150009,"option_id":6001})
        )?[0]["result"],
        0
    );
    let request = json!({"letter_id":31150009,"option_id":46001});
    assert_eq!(
        env.call("CS_LETTER_REPLY_REQ", request.clone())?[0]["result"],
        0
    );
    assert!(env.game.letter_condition(31150009, Some(46001))?);
    let before = query(env.game.db()?, "SELECT * FROM qy_letter ORDER BY id", [])?;
    assert_eq!(env.call("CS_LETTER_REPLY_REQ", request)?[0]["result"], 0);
    assert_eq!(
        before,
        query(env.game.db()?, "SELECT * FROM qy_letter ORDER BY id", [])?
    );
    env.game.quest_pump()?;
    assert_eq!(
        env.game.db()?.query_row(
            "SELECT progress FROM offline_quest_action WHERE role=?1 AND action=11100100101",
            [env.game.role()?],
            |r| r.get::<_, i64>(0)
        )?,
        1
    );
    Ok(())
}
#[test]
fn quest_gift_quota_is_prepared_before_its_interaction_signal_and_never_reissued() -> Result<()> {
    let mut env = TestGame::new()?;
    let row = env
        .game
        .content
        .actions
        .iter()
        .find(|(_, a)| i(a, "server_target_type") == 53)
        .context("Authored gift quota action missing")?;
    let (kind, action) = *row.0;
    let definition = row.1.clone();
    let step = i(&definition, "origin_step");
    let task = i(
        env.game.content.steps.get(&(kind, step)).unwrap(),
        "origin_task_id",
    );
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(kind, task)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=?1,activated=1 WHERE role=?2 AND type=?3 AND task=?4",
        params![step, env.game.role()?, kind, task],
    )?;
    let authored_map = i(&definition, "MapID");
    if authored_map != 0 {
        env.game.map = env
            .game
            .content
            .maps
            .values()
            .find(|m| i(m, "ID") == authored_map || i(m, "WorldID") == authored_map)
            .context("Gift world missing")?["ID"]
            .as_i64()
            .unwrap();
    }
    env.game.quest_pump()?;
    let before = query(env.game.db()?, "SELECT * FROM qy_affinity_task_gift", [])?;
    assert_eq!(before.len(), 1);
    assert_eq!(before[0]["action"], action);
    assert_eq!(before[0]["given"], 0);
    env.game.quest_pump()?;
    assert_eq!(
        before,
        query(env.game.db()?, "SELECT * FROM qy_affinity_task_gift", [])?
    );
    assert!(
        !env.game
            .affinity_has_gift(kind, task, i(&before[0], "character"))?
    );
    let reply = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    assert_eq!(reply[0]["result"], 0);
    assert!(
        !reply[0]["task_gift_quota_list"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    Ok(())
}
#[test]
fn book_read_and_platform_guide_actions_complete_only_from_persisted_state() -> Result<()> {
    let mut env = TestGame::new()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    let (kind, action, definition) = {
        let ((k, id), a) = env
            .game
            .content
            .actions
            .iter()
            .find(|(_, a)| i(a, "server_target_type") == 27 && a["server_param1"] == "21700014")
            .context("Authored book action missing")?;
        (*k, *id, a.clone())
    };
    let step = i(&definition, "origin_step");
    let task = i(
        env.game
            .content
            .steps
            .get(&(kind, step))
            .context("Book step missing")?,
        "origin_task_id",
    );
    env.game.quest_begin(kind, task)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=?1,activated=1 WHERE role=?2 AND type=?3 AND task=?4",
        params![step, env.game.role()?, kind, task],
    )?;
    env.game.quest_pump()?;
    assert!(query(env.game.db()?,"SELECT 1 AS present FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",params![env.game.role()?,kind,task,action])?.is_empty());
    env.game.db()?.execute(
        "INSERT INTO offline_inventory VALUES(?1,?2,1) ON CONFLICT(role,item) DO UPDATE SET count=excluded.count",
        params![env.game.role()?, 21700014],
    )?;
    assert_eq!(
        env.call(
            "CS_URBAN_MEMORY_READ_BOOK_REQUEST",
            json!({"book_item_id":21700014})
        )?[0]["result"],
        0
    );
    env.game.quest_pump()?;
    assert_eq!(
        query(
            env.game.db()?,
            "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",
            params![env.game.role()?, kind, task, action]
        )?[0]["progress"],
        1
    );

    let mut env = TestGame::new()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    let (kind, action, definition) = {
        let ((k, id), a) = env
            .game
            .content
            .actions
            .iter()
            .find(|(_, a)| i(a, "server_target_type") == 51 && a["server_param1"] == "20002")
            .context("Authored guide action missing")?;
        (*k, *id, a.clone())
    };
    let step = i(&definition, "origin_step");
    let task = i(
        env.game
            .content
            .steps
            .get(&(kind, step))
            .context("Guide step missing")?,
        "origin_task_id",
    );
    env.game
        .db()?
        .execute("DELETE FROM qy_guide_state WHERE guide=20002", [])?;
    env.game.quest_begin(kind, task)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=?1,activated=1 WHERE role=?2 AND type=?3 AND task=?4",
        params![step, env.game.role()?, kind, task],
    )?;
    env.game.quest_pump()?;
    assert!(query(env.game.db()?,"SELECT 1 AS present FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",params![env.game.role()?,kind,task,action])?.is_empty());
    assert_eq!(
        env.call(
            "CS_ROOKIE_GUIDE_STEP_COMPLETE_REQ",
            json!({"guide_id":20002,"step_id":0})
        )?[0]["result"],
        0
    );
    env.game.quest_pump()?;
    assert_eq!(
        query(
            env.game.db()?,
            "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",
            params![env.game.role()?, kind, task, action]
        )?[0]["progress"],
        1
    );
    Ok(())
}
#[test]
fn skip_profile_starts_at_authored_city_spawn_and_activation_begins_target_task() -> Result<()> {
    let env = TestGame::new()?;
    let policy: Value = serde_json::from_slice(&std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../server/profile-defaults.json"),
    )?)?;
    let spawn = &policy["skip"]["spawn"];
    let stored = query(
        env.game.db()?,
        "SELECT x,y,z FROM offline_position WHERE role=?1 AND map=?2",
        params![env.game.role()?, i(spawn, "map_id")],
    )?;
    assert_eq!(stored.len(), 1);
    assert_eq!(i(&stored[0], "x"), i(spawn, "x"));
    assert_eq!(i(&stored[0], "y"), i(spawn, "y"));
    assert_eq!(i(&stored[0], "z"), i(spawn, "z"));

    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    let (kind, action, definition) = {
        let ((k, id), a) = env
            .game
            .content
            .actions
            .iter()
            .find(|(_, a)| i(a, "server_target_type") == 54 && a["server_param1"] == "70117")
            .context("Authored activation action missing")?;
        (*k, *id, a.clone())
    };
    let step = i(&definition, "origin_step");
    let task = i(
        env.game
            .content
            .steps
            .get(&(kind, step))
            .context("Activation step missing")?,
        "origin_task_id",
    );
    env.game.quest_begin(kind, task)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=?1,activated=1 WHERE role=?2 AND type=?3 AND task=?4",
        params![step, env.game.role()?, kind, task],
    )?;
    assert!(env.game.quest(1, 70117)?.is_none());
    env.game.quest_pump()?;
    assert!(env.game.quest(1, 70117)?.is_some());
    assert_eq!(
        query(
            env.game.db()?,
            "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=?2 AND task=?3 AND action=?4",
            params![env.game.role()?, kind, task, action]
        )?[0]["progress"],
        1
    );
    Ok(())
}
#[test]
fn skip_profile_starts_the_subquests_mainline_steps_wait_on() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    for (task, step) in [(91001i64, 91001001i64), (91003, 91003001)] {
        let row = query(
            env.game.db()?,
            "SELECT step,activated,finished FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
            params![role, task],
        )?;
        assert_eq!(row.len(), 1, "follow-up task {task} missing");
        assert_eq!(i(&row[0], "step"), step);
        assert_eq!(i(&row[0], "activated"), 1);
        assert_eq!(i(&row[0], "finished"), 0);
    }
    for skipped in [41014i64, 99972, 111002] {
        assert!(
            query(
                env.game.db()?,
                "SELECT 1 AS present FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
                params![role, skipped],
            )?
            .is_empty(),
            "unwaited tutorial or helper task {skipped} should not be auto-started"
        );
    }
    // Entering the mind-space map settles the arrival step of the freshly started 91001.
    env.game.settle_quest_map(212001001001)?;
    let row = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=91001",
        [role],
    )?;
    assert_eq!(i(&row[0], "step"), 91001002);
    Ok(())
}
#[test]
fn buff_shop_serves_authored_goods_and_shop_order_step_completes_on_purchase() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,11003,11003040,1,0)",
        [role],
    )?;

    let served = env.call("CS_SHOP_GOODS", json!({"shop_id": 202}))?;
    let reply = served.first().context("shop goods reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    let goods = rows(reply, "goods");
    assert_eq!(goods.len(), 6);
    assert!(goods.iter().all(|g| flag(g, "precond_met")));
    assert!(goods.iter().any(|g| i(g, "id") == 20100001));

    env.game.quest_pump()?;
    let step = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=11003",
        [role],
    )?;
    assert_eq!(
        i(&step[0], "step"),
        11003040,
        "order step must wait for a purchase"
    );

    env.game.db()?.execute(
        "INSERT INTO qy_wallet VALUES(?1,1,5000) ON CONFLICT(role,type) DO UPDATE SET amount=excluded.amount",
        [role],
    )?;
    let bought = env.call(
        "CS_SHOP_BUY",
        json!({"shop_id": 202, "goods": [{"id": 20100001, "num": 1}]}),
    )?;
    let result = bought
        .iter()
        .find(|r| r.get("shop_id").is_some())
        .context("shop buy reply missing")?;
    assert_eq!(i(result, "result"), 0);
    let coins = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=1",
        [role],
    )?;
    assert_eq!(
        i(&coins[0], "amount"),
        4000,
        "buff-shop order must cost CostNum"
    );
    let bag = query(
        env.game.db()?,
        "SELECT COALESCE(SUM(count),0) AS count FROM offline_inventory WHERE role=?1 AND item=21207001",
        [role],
    )?;
    assert_eq!(
        i(&bag[0], "count"),
        0,
        "auto-use buff items are applied instead of stored"
    );
    let buffs = query(
        env.game.db()?,
        "SELECT buff FROM qy_buff WHERE role=?1 ORDER BY buff",
        [role],
    )?;
    assert_eq!(
        buffs.iter().map(|r| i(r, "buff")).collect::<Vec<_>>(),
        vec![130001, 150011],
        "buff shop purchase must apply the authored buffs"
    );

    env.game.quest_pump()?;
    let after = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=11003",
        [role],
    )?;
    assert_eq!(
        i(&after[0], "step"),
        1100305,
        "purchase must satisfy type 52"
    );
    Ok(())
}
#[test]
fn quest_reward_grants_currency_experience_and_materials() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    let (granted, _) = env.game.reward("quest:1:11002", 600002)?;
    assert!(granted);
    let coins = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=1",
        [role],
    )?;
    // 80000 coins/diamonds 100 come from the two Skip checkpoint rewards.
    assert_eq!(i(&coins[0], "amount"), 120000);
    let diamonds = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=3",
        [role],
    )?;
    assert_eq!(i(&diamonds[0], "amount"), 150);
    let prog = query(
        env.game.db()?,
        "SELECT level,exp FROM qy_progression WHERE role=?1",
        [role],
    )?;
    // Skip checkpoint rewards give 1600 exp (level 6, exp 100); this reward adds
    // 800 exp -> level 8 with 125 remainder.
    assert_eq!(i(&prog[0], "level"), 8);
    assert_eq!(i(&prog[0], "exp"), 125);
    for (item, count) in [(11201003i64, 15i64), (12240001, 15), (11401001, 3)] {
        let bag = query(
            env.game.db()?,
            "SELECT count FROM offline_inventory WHERE role=?1 AND item=?2",
            params![role, item],
        )?;
        assert_eq!(i(&bag[0], "count"), count, "item {item}");
    }
    Ok(())
}
#[test]
fn skip_profile_owns_story_character_granted_by_skipped_checkpoint_steps() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    let characters = query(
        env.game.db()?,
        "SELECT character,level FROM qy_character WHERE role=?1 ORDER BY character",
        [role],
    )?;
    assert!(
        characters
            .iter()
            .any(|r| i(r, "character") == 1006 && i(r, "level") == 1),
        "story companion 劳伦 must be seeded for a Skip profile"
    );
    assert_eq!(characters.len(), 2, "only protagonist and story companion");
    Ok(())
}

#[test]
fn start_battle_acknowledges_the_registered_encounter() -> Result<()> {
    let mut env = TestGame::new()?;
    let source = env
        .game
        .content
        .enum_value("EnmMonsterFromType", "EMONSTER_FROM_TASK")?;
    let kind = env
        .game
        .content
        .enum_value("EBattleType", "ENM_BATTLE_TYPE_INVALID")?
        + 1;
    let entered = env.call(
        "CS_ENTER_BATTLE",
        json!({"battle_type":kind,"battle_field_id":1000104,"battle_inst_id":11110303,"monster_from_type":source,"battle_play_id":1100202402}),
    )?;
    let reply = entered.first().context("enter battle reply missing")?;
    assert_eq!(i(reply, "ret"), 0);
    let uid = reply["battle_uid"].as_u64().context("battle uid missing")?;
    let started = env.call(
        "CS_START_BATTLE",
        json!({"battle_uid":uid,"battle_type":kind,"battle_field_id":1000104,"battle_key":0}),
    )?;
    assert_eq!(
        i(
            started.first().context("start battle reply missing")?,
            "ret"
        ),
        0
    );
    let wrong = env.call(
        "CS_START_BATTLE",
        json!({"battle_uid":uid+1,"battle_type":kind,"battle_field_id":1000104,"battle_key":0}),
    )?;
    assert_ne!(
        i(wrong.first().context("start battle reply missing")?, "ret"),
        0
    );
    Ok(())
}
#[test]
fn progress_event_trigger_and_memoir_list_are_acknowledged() -> Result<()> {
    let mut env = TestGame::new()?;
    let trigger = env.call(
        "CS_PROGRESS_EVENT_TRIGGER",
        json!({"event":7,"args":["AQID"]}),
    )?;
    let reply = trigger.first().context("progress event reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert_eq!(i(reply, "event"), 7);
    assert_eq!(reply["args"], json!([[65, 81, 73, 68]]));

    let memoir = env.call("CS_REQ_AFFINITY_MEMOIR_EVENT_LIST", json!({}))?;
    let reply = memoir.first().context("memoir reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert!(rows(reply, "memoir_events").is_empty());
    Ok(())
}

#[test]
fn follow_channels_and_reward_tiers_are_recorded_once() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // A channel that is not in the authored table is refused.
    let invalid = env.reply(
        "CS_FOLLOW_REPORT_REQ",
        json!({"follow_ids": [999999i64]}),
        "SC_FOLLOW_REPORT_RSP",
    )?;
    assert_ne!(i(&invalid, "result"), 0, "an unknown channel is refused");
    let reported = env.reply(
        "CS_FOLLOW_REPORT_REQ",
        json!({"follow_ids": [101i64]}),
        "SC_FOLLOW_REPORT_RSP",
    )?;
    assert_eq!(i(&reported, "result"), 0);
    assert_eq!(numbers(&reported, "follow_ids"), vec![101]);
    // The reported channel is remembered and returned by the state query.
    let state = env.reply("CS_FOLLOW_REWARD_REQ", json!({}), "SC_FOLLOW_REWARD_RSP")?;
    assert_eq!(i(&state, "result"), 0);
    assert_eq!(numbers(&state, "followed_ids"), vec![101]);
    assert!(rows(&state, "reward_ids").is_empty());
    // The first tier needs one followed channel.
    let early = env.reply(
        "CS_FOLLOW_REWARD_CLAIM_REQ",
        json!({"reward_ids": [2i64]}),
        "SC_FOLLOW_REWARD_CLAIM_RSP",
    )?;
    assert_ne!(
        i(&early, "result"),
        0,
        "a tier above the follow count is refused"
    );
    let claimed = env.reply(
        "CS_FOLLOW_REWARD_CLAIM_REQ",
        json!({"reward_ids": [1i64]}),
        "SC_FOLLOW_REWARD_CLAIM_RSP",
    )?;
    assert_eq!(i(&claimed, "result"), 0);
    assert_eq!(numbers(&claimed, "reward_ids"), vec![1]);
    let receipt: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_reward_receipt WHERE role=?1 AND source='follow-reward:1' AND state='granted'",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(receipt, 1, "the tier reward is granted once");
    // A claimed tier cannot be claimed again.
    let repeated = env.reply(
        "CS_FOLLOW_REWARD_CLAIM_REQ",
        json!({"reward_ids": [1i64]}),
        "SC_FOLLOW_REWARD_CLAIM_RSP",
    )?;
    assert_ne!(i(&repeated, "result"), 0, "a claimed tier stays claimed");
    let state = env.reply("CS_FOLLOW_REWARD_REQ", json!({}), "SC_FOLLOW_REWARD_RSP")?;
    assert_eq!(numbers(&state, "reward_ids"), vec![1]);
    Ok(())
}

#[test]
fn collected_object_reports_its_affinity_event() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,1004,1)",
        params![role],
    )?;
    env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    // The placement 101 is a normal collectible, 103057 is a chest.
    for (uniq_id, event) in [(101i64, 3i64), (103057i64, 4i64)] {
        env.call(
            "CS_COLLECTION_OPERATE",
            json!({"uniq_id": uniq_id, "op": 1}),
        )?;
        // The team event counts for every owned affinity character.
        let reported: i64 = env.game.db()?.query_row(
            "SELECT COUNT(*) FROM qy_affinity_event_limit WHERE role=?1 AND event_type=?2 AND used>0",
            params![role, event],
            |r| r.get(0),
        )?;
        assert!(
            reported > 0,
            "the affinity event of the collectible is reported"
        );
    }
    Ok(())
}

#[test]
fn collection_collect_grants_authored_drop_and_persists_state() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // Object 101 (block 206001001001, template 20000) drops 770013 x15, which is
    // currency type 13, and auto-destroys on collection.
    let uniq_id = 101i64;
    let block = 206001001001i64;
    let listed = env.call("CS_COLLECTION_GET_LIST", json!({"block_list": [block]}))?;
    let list = listed.first().context("collection list reply missing")?;
    assert_eq!(i(list, "result"), 0);
    assert!(
        !rows(list, "item_list")
            .iter()
            .any(|r| i(r, "uniq_id") == uniq_id),
        "untouched default-state collectibles rely on the client's local table state"
    );

    let wallet_amount = |db: &Connection, kind: i64| -> Result<i64> {
        Ok(query(
            db,
            "SELECT amount FROM qy_wallet WHERE role=?1 AND type=?2",
            params![role, kind],
        )?
        .first()
        .map_or(0, |r| i(r, "amount")))
    };
    let before = wallet_amount(env.game.db()?, 13)?;
    let operated = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let reply = operated
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("collection operate reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert_eq!(i(&reply["collection_item"], "uniq_id"), uniq_id);
    assert_eq!(i(&reply["collection_item"], "status"), 3);
    assert_eq!(
        wallet_amount(env.game.db()?, 13)?,
        before + 15,
        "collect must grant the authored drop"
    );

    // Re-collecting is idempotent: no second grant, state already destroyed.
    let again = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let again_reply = again
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("collection operate reply missing")?;
    assert_eq!(i(again_reply, "result"), 0);
    assert_eq!(i(&again_reply["collection_item"], "status"), 3);
    assert_eq!(wallet_amount(env.game.db()?, 13)?, before + 15);
    let persisted_list = env.call("CS_COLLECTION_GET_LIST", json!({"block_list": [block]}))?;
    let persisted_items = rows(
        persisted_list
            .iter()
            .find(|r| r.get("item_list").is_some())
            .context("persisted collection list reply missing")?,
        "item_list",
    );
    assert!(
        persisted_items
            .iter()
            .any(|r| i(r, "uniq_id") == uniq_id && i(r, "status") == 3),
        "collected override must be returned by subsequent list syncs"
    );
    Ok(())
}

#[test]
fn functional_npc_positions_serve_map_and_id_queries_in_fixed_point() -> Result<()> {
    let mut env = TestGame::new()?;
    let object = env
        .game
        .content
        .row("npc", "p_functionalnpctable_main", 1101)
        .context("NPC 1101 missing")?;
    let map_id = i(object, "MapID");
    let id = i(object, "ID");
    assert_eq!(id, 1101);

    let by_id = env.reply(
        "CS_NPC_POS_BY_ID_REQ",
        json!({"npc_ids": [id, 999999999i64]}),
        "SC_NPC_POS_BY_ID_RES",
    )?;
    assert_eq!(i(&by_id, "result"), 0);
    let npcs = rows(&by_id, "npcs");
    assert_eq!(npcs.len(), 1);
    assert_eq!(i(&npcs[0], "id"), id);
    assert_eq!(i(&npcs[0]["pos"], "x"), -1842366);
    assert_eq!(i(&npcs[0]["pos"], "y"), 3688963);
    assert_eq!(i(&npcs[0]["pos"], "z"), 211703);
    assert_eq!(i(&npcs[0]["rot"], "x"), 0);
    assert_eq!(i(&npcs[0]["rot"], "y"), 4500);
    assert_eq!(i(&npcs[0]["rot"], "z"), 0);

    let expected_map_ids: HashSet<i64> = [
        "p_functionalnpctable_main",
        "p_functionalnpctable_qd",
        "p_functionalnpc_com",
        "p_functionalnpc_com_qd",
    ]
    .into_iter()
    .flat_map(|table| env.game.content.table("npc", table))
    .filter(|r| {
        i(r, "MapID") == map_id && r.get("Position").is_some() && r.get("Rotation").is_some()
    })
    .map(|r| i(r, "ID"))
    .collect();
    assert!(expected_map_ids.len() > 1);
    let by_map = env.reply(
        "CS_NPC_POS_REQ",
        json!({"map_ids": [map_id]}),
        "SC_NPC_POS_RES",
    )?;
    assert_eq!(i(&by_map, "result"), 0);
    let map_npcs = rows(&by_map, "npcs");
    assert_eq!(map_npcs.len(), expected_map_ids.len());
    assert!(
        map_npcs
            .iter()
            .all(|n| expected_map_ids.contains(&i(n, "id")))
    );

    // The cafe-ordering NormalConversationNPC lives in the Com composite table,
    // which carries no coordinates client-side and relies on this response.
    let cafe = env.reply(
        "CS_NPC_POS_BY_ID_REQ",
        json!({"npc_ids": [17010100i64]}),
        "SC_NPC_POS_BY_ID_RES",
    )?;
    assert_eq!(i(&cafe, "result"), 0);
    let cafe_npcs = rows(&cafe, "npcs");
    assert_eq!(cafe_npcs.len(), 1);
    assert_eq!(i(&cafe_npcs[0], "id"), 17010100);
    assert_eq!(i(&cafe_npcs[0]["pos"], "x"), 13_982_613);
    assert_eq!(i(&cafe_npcs[0]["pos"], "y"), 3_287_384);
    assert_eq!(i(&cafe_npcs[0]["pos"], "z"), 3_214_316);
    assert_eq!(i(&cafe_npcs[0]["rot"], "x"), 0);
    assert_eq!(i(&cafe_npcs[0]["rot"], "y"), 18_000);
    assert_eq!(i(&cafe_npcs[0]["rot"], "z"), 0);

    let too_many = env.reply(
        "CS_NPC_POS_BY_ID_REQ",
        json!({"npc_ids": vec![1i64; 201]}),
        "SC_NPC_POS_BY_ID_RES",
    )?;
    assert_ne!(i(&too_many, "result"), 0);
    assert!(rows(&too_many, "npcs").is_empty());

    let unknown = env.reply(
        "CS_NPC_POS_BY_ID_REQ",
        json!({"npc_ids": [999999999i64]}),
        "SC_NPC_POS_BY_ID_RES",
    )?;
    assert_eq!(i(&unknown, "result"), 0);
    assert!(rows(&unknown, "npcs").is_empty());
    Ok(())
}

#[test]
fn affinity_couple_action_records_the_completion_and_its_memoir_event() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,1004,1)",
        params![role],
    )?;
    let uid: i64 = env.game.db()?.query_row(
        "SELECT instance FROM qy_character WHERE role=?1 AND character=1004",
        params![role],
        |r| r.get(0),
    )?;
    env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    // The follow action is unlocked for every character at level one.
    let reply = env.reply(
        "CS_REQ_AFFINITY_COUPLE_ACTION",
        json!({"char_uid": uid, "couple_action_id": 100000}),
        "SC_RES_AFFINITY_COUPLE_ACTION",
    )?;
    assert_eq!(i(&reply, "result"), 0);
    assert_eq!(i(&reply, "char_uid"), uid);
    assert_eq!(i(&reply, "couple_action_id"), 100000);
    assert_eq!(
        i(&reply, "memoir_photo_id"),
        0,
        "the follow action has no authored photo"
    );
    let info = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    let entry = rows(
        &info
            .iter()
            .find(|r| r.get("affinity_list").is_some())
            .context("affinity info reply missing")?
            .clone(),
        "affinity_list",
    )
    .iter()
    .find(|a| i(a, "char_uid") == uid)
    .cloned()
    .context("owned affinity entry missing")?;
    assert!(
        numbers(&entry["red_point_info"], "completed_couple_action_ids").contains(&100000),
        "the completed couple action is recorded"
    );
    let memoirs = env.reply(
        "CS_REQ_AFFINITY_MEMOIR_EVENT_LIST",
        json!({}),
        "SC_RES_AFFINITY_MEMOIR_EVENT_LIST",
    )?;
    let events = rows(&memoirs, "memoir_events");
    assert!(
        events
            .iter()
            .any(|e| i(e, "event_type") == 17 && i(e, "char_uid") == uid),
        "the couple action records its memoir event"
    );
    // A repeated couple action does not repeat the daily memoir record.
    let repeated = env.reply(
        "CS_REQ_AFFINITY_COUPLE_ACTION",
        json!({"char_uid": uid, "couple_action_id": 100000}),
        "SC_RES_AFFINITY_COUPLE_ACTION",
    )?;
    assert_eq!(i(&repeated, "result"), 0);
    let memoirs = env.reply(
        "CS_REQ_AFFINITY_MEMOIR_EVENT_LIST",
        json!({}),
        "SC_RES_AFFINITY_MEMOIR_EVENT_LIST",
    )?;
    assert_eq!(
        rows(&memoirs, "memoir_events")
            .iter()
            .filter(|e| i(e, "event_type") == 17)
            .count(),
        1,
        "the daily couple action record stays unique"
    );
    Ok(())
}

#[test]
fn affinity_date_task_is_accepted_and_completes_its_appointment_reward() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,1004,1)",
        params![role],
    )?;
    let uid: i64 = env.game.db()?.query_row(
        "SELECT instance FROM qy_character WHERE role=?1 AND character=1004",
        params![role],
        |r| r.get(0),
    )?;
    env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    // The appointment of the second date task is unlocked at affinity level 7.
    let row = query(
        env.game.db()?,
        "SELECT data FROM qy_affinity WHERE role=?1 AND uid=?2",
        params![role, uid],
    )?;
    let mut info = env
        .game
        .catalog()
        .decode("msg.AffinityInfo", &blob(&row[0]["data"])?)?;
    info["level"] = json!(7);
    info["exp"] = json!(0);
    let encoded = env.game.catalog().encode("msg.AffinityInfo", &info)?;
    env.game.db()?.execute(
        "UPDATE qy_affinity SET data=?1 WHERE role=?2 AND uid=?3",
        params![encoded, role, uid],
    )?;
    // The appointment requires the authored unlock task to be finished.
    let unlock_step: i64 = env
        .game
        .content
        .tasks
        .get(&(1, 91003))
        .map(|task| numbers(task, "steps")[0])
        .unwrap_or(0);
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,91003,?2,1,1)",
        params![role, unlock_step],
    )?;
    let accepted = env.reply(
        "CS_REQ_AFFINITY_ACCEPT_DATE_TASK",
        json!({"id": 100402}),
        "SC_RES_AFFINITY_ACCEPT_DATE_TASK",
    )?;
    assert_eq!(i(&accepted, "result"), 0);
    assert_eq!(i(&accepted, "id"), 100402);
    assert_eq!(i(&accepted, "date_task_id"), 111001);
    let started: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest WHERE role=?1 AND type=1 AND task=111001 AND finished=0",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(started, 1, "the date task is started");
    // A locked appointment is refused.
    let locked = env.reply(
        "CS_REQ_AFFINITY_ACCEPT_DATE_TASK",
        json!({"id": 100403}),
        "SC_RES_AFFINITY_ACCEPT_DATE_TASK",
    )?;
    assert_ne!(
        i(&locked, "result"),
        0,
        "the level 10 appointment stays locked"
    );

    let before: i64 = env.game.db()?.query_row(
        "SELECT COALESCE(SUM(count),0) FROM offline_inventory WHERE role=?1 AND item=11201002",
        params![role],
        |r| r.get(0),
    )?;
    env.game.affinity_date_task_finished(1, 111001)?;
    let after: i64 = env.game.db()?.query_row(
        "SELECT COALESCE(SUM(count),0) FROM offline_inventory WHERE role=?1 AND item=11201002",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(after, before + 3, "the appointment reward is granted");
    let claimed: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_reward_receipt WHERE role=?1 AND source='affinity-date:100402' AND state='granted'",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(claimed, 1, "the appointment reward is recorded");
    // The completion is not granted twice.
    env.game.affinity_date_task_finished(1, 111001)?;
    let repeated: i64 = env.game.db()?.query_row(
        "SELECT COALESCE(SUM(count),0) FROM offline_inventory WHERE role=?1 AND item=11201002",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(repeated, after, "the appointment reward stays granted once");
    let info = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    let entry = rows(
        &info
            .iter()
            .find(|r| r.get("affinity_list").is_some())
            .context("affinity info reply missing")?
            .clone(),
        "affinity_list",
    )
    .iter()
    .find(|a| i(a, "char_uid") == uid)
    .cloned()
    .context("owned affinity entry missing")?;
    assert!(
        numbers(&entry, "completed_date_task_ids").contains(&111001),
        "the finished date task is recorded"
    );
    Ok(())
}

#[test]
fn affinity_invite_spends_the_daily_invite_and_counts_the_place() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,1004,1)",
        params![role],
    )?;
    let uid: i64 = env.game.db()?.query_row(
        "SELECT instance FROM qy_character WHERE role=?1 AND character=1004",
        params![role],
        |r| r.get(0),
    )?;
    env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    let row = query(
        env.game.db()?,
        "SELECT data FROM qy_affinity WHERE role=?1 AND uid=?2",
        params![role, uid],
    )?;
    let mut info = env
        .game
        .catalog()
        .decode("msg.AffinityInfo", &blob(&row[0]["data"])?)?;
    info["level"] = json!(2);
    info["exp"] = json!(0);
    let encoded = env.game.catalog().encode("msg.AffinityInfo", &info)?;
    env.game.db()?.execute(
        "UPDATE qy_affinity SET data=?1 WHERE role=?2 AND uid=?3",
        params![encoded, role, uid],
    )?;
    let first = env.reply(
        "CS_REQ_AFFINITY_INVITE_START",
        json!({"char_uid": uid, "location_id": 12100002, "scenario_id": 883000}),
        "SC_RES_AFFINITY_INVITE_START",
    )?;
    assert_eq!(i(&first, "result"), 0);
    assert_eq!(i(&first, "invite_cnt"), 1);
    assert_eq!(i(&first, "daily_invite_remaining_cnt"), 1);
    let second = env.reply(
        "CS_REQ_AFFINITY_INVITE_START",
        json!({"char_uid": uid, "location_id": 12100002, "scenario_id": 883001}),
        "SC_RES_AFFINITY_INVITE_START",
    )?;
    assert_eq!(i(&second, "result"), 0);
    assert_eq!(i(&second, "invite_cnt"), 2);
    assert_eq!(i(&second, "daily_invite_remaining_cnt"), 0);
    let exhausted = env.reply(
        "CS_REQ_AFFINITY_INVITE_START",
        json!({"char_uid": uid, "location_id": 12100002, "scenario_id": 883000}),
        "SC_RES_AFFINITY_INVITE_START",
    )?;
    assert_eq!(
        i(&exhausted, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_AFFINITY_INVITE_NOT_ENOUGH_CNT")?
        ),
        "the daily invite count is limited"
    );
    let foreign = env.reply(
        "CS_REQ_AFFINITY_INVITE_START",
        json!({"char_uid": uid, "location_id": 12100002, "scenario_id": 883014}),
        "SC_RES_AFFINITY_INVITE_START",
    )?;
    assert_ne!(i(&foreign, "result"), 0, "a foreign scenario is refused");
    let info = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
    let snapshot = info
        .iter()
        .find(|r| r.get("affinity_list").is_some())
        .context("affinity info reply missing")?;
    assert_eq!(i(snapshot, "daily_invite_remaining_cnt"), 0);
    let entry = rows(snapshot, "affinity_list")
        .iter()
        .find(|a| i(a, "char_uid") == uid)
        .cloned()
        .context("owned affinity entry missing")?;
    let places = rows(&entry, "invite_location_list");
    assert_eq!(places.len(), 1);
    assert_eq!(i(&places[0], "invite_cnt"), 2);
    assert_eq!(numbers(&places[0], "scenario_ids"), vec![883000, 883001]);
    Ok(())
}

#[test]
fn affinity_rollback_task_restores_the_date_task_and_is_rate_limited() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let steps = numbers(
        env.game
            .content
            .tasks
            .get(&(1, 111001))
            .context("authored date task missing")?,
        "steps",
    );
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,111001,?2,1,0)",
        params![role, steps[1]],
    )?;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest_action VALUES(?1,1,111001,1110010100,1)",
        params![role],
    )?;
    let reply = env.reply(
        "CS_REQ_AFFINITY_ROLLBACK_TASK",
        json!({}),
        "SC_RES_AFFINITY_ROLLBACK_TASK",
    )?;
    assert_eq!(i(&reply, "result"), 0);
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=111001",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(current, steps[0], "the date task returns to its first step");
    let cleared: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest_action WHERE role=?1 AND type=1 AND task=111001",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(cleared, 0, "the rolled back task loses its progress");
    let repeated = env.reply(
        "CS_REQ_AFFINITY_ROLLBACK_TASK",
        json!({}),
        "SC_RES_AFFINITY_ROLLBACK_TASK",
    )?;
    assert_eq!(
        i(&repeated, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_AFFINITY_ROLLBACK_TASK_TOO_FREQUENT")?
        ),
        "the rollback request is rate limited"
    );
    Ok(())
}

#[test]
fn affinity_memoir_events_photo_cover_and_assistant_persist() -> Result<()> {
    fn char_uid_for(game: &Game, role: i64, character: i64) -> Result<i64> {
        game.db()?.execute(
            "INSERT OR IGNORE INTO qy_character(role,character,level) VALUES(?1,?2,1)",
            params![role, character],
        )?;
        Ok(game.db()?.query_row(
            "SELECT instance FROM qy_character WHERE role=?1 AND character=?2",
            params![role, character],
            |r| r.get(0),
        )?)
    }
    fn memoir_list(env: &mut TestGame) -> Result<Vec<Value>> {
        let reply = env.reply(
            "CS_REQ_AFFINITY_MEMOIR_EVENT_LIST",
            json!({}),
            "SC_RES_AFFINITY_MEMOIR_EVENT_LIST",
        )?;
        assert_eq!(i(&reply, "result"), 0);
        Ok(rows(&reply, "memoir_events").to_vec())
    }
    fn info_of(env: &mut TestGame, uid: i64) -> Result<Value> {
        let replies = env.call("CS_REQ_AFFINITY_INFO", json!({}))?;
        let reply = replies
            .iter()
            .find(|r| r.get("affinity_list").is_some())
            .context("affinity info reply missing")?;
        assert_eq!(i(reply, "result"), 0);
        rows(reply, "affinity_list")
            .iter()
            .find(|a| i(a, "char_uid") == uid)
            .cloned()
            .context("owned affinity entry missing")
    }

    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let uid = char_uid_for(&env.game, role, 1004)?;
    let uid2 = char_uid_for(&env.game, role, 1003)?;
    let uid3 = char_uid_for(&env.game, role, 1501)?;
    assert!(memoir_list(&mut env)?.is_empty());

    // SetAsAssistant (event_type 15) assigns position, records a memoir card and grants rule affinity.
    let assign = env.reply(
        "CS_REQ_AFFINITY_ASSISTANT",
        json!({"char_uid": uid, "assistant_pos": 1}),
        "SC_RES_AFFINITY_ASSISTANT",
    )?;
    assert_eq!(i(&assign, "result"), 0);
    assert!(
        rows(&assign, "affinity_list")
            .iter()
            .any(|a| i(a, "char_uid") == uid && i(a, "assistant_pos") == 1)
    );
    let list1 = memoir_list(&mut env)?;
    assert_eq!(list1.len(), 1);
    assert_eq!(i(&list1[0], "event_type"), 15);
    assert_eq!(i(&list1[0], "param"), 0);
    assert_eq!(i(&list1[0], "char_uid"), uid);
    assert_eq!(list1[0]["is_read"], json!(false));
    assert_eq!(list1[0]["is_favorite"], json!(false));
    let record_id = i(&list1[0], "id");

    // Assigning another character to the same slot displaces the first one.
    let second = env.reply(
        "CS_REQ_AFFINITY_ASSISTANT",
        json!({"char_uid": uid2, "assistant_pos": 1}),
        "SC_RES_AFFINITY_ASSISTANT",
    )?;
    assert_eq!(i(&second, "result"), 0);
    assert!(
        rows(&second, "affinity_list")
            .iter()
            .any(|a| i(a, "char_uid") == uid && i(a, "assistant_pos") == 0)
    );
    assert!(
        rows(&second, "affinity_list")
            .iter()
            .any(|a| i(a, "char_uid") == uid2 && i(a, "assistant_pos") == 1)
    );
    assert_eq!(i(&info_of(&mut env, uid)?, "assistant_pos"), 0);
    assert_eq!(i(&info_of(&mut env, uid2)?, "assistant_pos"), 1);

    // Invalid position rejected with native INVALID_ASSISTANT_POS code.
    let bad_pos = env.reply(
        "CS_REQ_AFFINITY_ASSISTANT",
        json!({"char_uid": uid, "assistant_pos": 99999}),
        "SC_RES_AFFINITY_ASSISTANT",
    )?;
    assert_eq!(
        i(&bad_pos, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_AFFINITY_INVALID_ASSISTANT_POS")?
        )
    );

    // Read memoir events returns full read_ids for the character and is idempotent.
    let read = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_EVENT",
        json!({"char_uid": uid, "ids": [record_id]}),
        "SC_RES_AFFINITY_READ_MEMOIR_EVENT",
    )?;
    assert_eq!(i(&read, "result"), 0);
    assert_eq!(numbers(&read, "read_ids"), vec![record_id]);
    let reread = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_EVENT",
        json!({"char_uid": uid, "ids": [record_id]}),
        "SC_RES_AFFINITY_READ_MEMOIR_EVENT",
    )?;
    assert_eq!(i(&reread, "result"), 0);
    assert_eq!(numbers(&reread, "read_ids"), vec![record_id]);

    let bad_read = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_EVENT",
        json!({"char_uid": uid, "ids": [record_id + 999]}),
        "SC_RES_AFFINITY_READ_MEMOIR_EVENT",
    )?;
    assert_ne!(i(&bad_read, "result"), 0);

    let fav = env.reply(
        "CS_REQ_AFFINITY_MEMOIR_FAVORITE",
        json!({"char_uid": uid, "id": record_id, "is_favorite": true}),
        "SC_RES_AFFINITY_MEMOIR_FAVORITE",
    )?;
    assert_eq!(i(&fav, "result"), 0);
    assert_eq!(fav["is_favorite"], json!(true));
    let after_fav = memoir_list(&mut env)?;
    assert!(after_fav.iter().any(|e| i(e, "id") == record_id
        && e["is_favorite"] == json!(true)
        && e["is_read"] == json!(true)));

    let fav_missing = env.reply(
        "CS_REQ_AFFINITY_MEMOIR_FAVORITE",
        json!({"char_uid": uid, "id": record_id + 999, "is_favorite": false}),
        "SC_RES_AFFINITY_MEMOIR_FAVORITE",
    )?;
    assert_ne!(i(&fav_missing, "result"), 0);

    // Re-triggering plain-title param=0 event 15 deduplicates the memoir card.
    env.reply(
        "CS_REQ_AFFINITY_ASSISTANT",
        json!({"char_uid": uid, "assistant_pos": 2}),
        "SC_RES_AFFINITY_ASSISTANT",
    )?;
    assert_eq!(
        memoir_list(&mut env)?
            .iter()
            .filter(|e| i(e, "event_type") == 15 && i(e, "char_uid") == uid)
            .count(),
        1
    );

    // Parameterized stage-up (21) accepts authored stage 2, rejects unknown param 99.
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 21, "char_uid": uid, "count": 1, "param": 2}),
    )?;
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 21, "char_uid": uid, "count": 1, "param": 2}),
    )?;
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 21, "char_uid": uid, "count": 1, "param": 99}),
    )?;
    let after_stage = memoir_list(&mut env)?;
    assert_eq!(
        after_stage
            .iter()
            .filter(|e| i(e, "event_type") == 21 && i(e, "param") == 2)
            .count(),
        1
    );
    assert!(
        !after_stage
            .iter()
            .any(|e| i(e, "event_type") == 21 && i(e, "param") == 99)
    );

    // CompanionMilestone (23) only records RecordArgs params (100/300/500), not 50.
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 23, "char_uid": uid, "count": 1, "param": 50}),
    )?;
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 23, "char_uid": uid, "count": 1, "param": 100}),
    )?;
    assert!(
        memoir_list(&mut env)?
            .iter()
            .any(|e| i(e, "event_type") == 23 && i(e, "param") == 100)
    );
    assert!(
        !memoir_list(&mut env)?
            .iter()
            .any(|e| i(e, "event_type") == 23 && i(e, "param") == 50)
    );

    // Souvenir (25) defaults param to RecordArgs 100403, records memoir and unlocks photo 100403.
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 25, "char_uid": uid, "count": 1, "param": 0}),
    )?;
    assert!(
        memoir_list(&mut env)?
            .iter()
            .any(|e| i(e, "event_type") == 25 && i(e, "param") == 100403)
    );
    let info1 = info_of(&mut env, uid)?;
    assert_eq!(i(&info1, "assistant_pos"), 2);
    assert!(numbers(&info1, "unlocked_memoir_photos").contains(&100403));

    // Photo read requires unlocked photos; cover photo accepts unlocked and 0.
    let pr_ok = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_PHOTO",
        json!({"char_uid": uid, "memoir_photo_ids": [100403]}),
        "SC_RES_AFFINITY_READ_MEMOIR_PHOTO",
    )?;
    assert_eq!(i(&pr_ok, "result"), 0);
    assert_eq!(numbers(&pr_ok, "read_memoir_photos"), vec![100403]);
    let pr_locked = env.reply(
        "CS_REQ_AFFINITY_READ_MEMOIR_PHOTO",
        json!({"char_uid": uid, "memoir_photo_ids": [100401]}),
        "SC_RES_AFFINITY_READ_MEMOIR_PHOTO",
    )?;
    assert_ne!(i(&pr_locked, "result"), 0);

    let cov = env.reply(
        "CS_REQ_AFFINITY_SET_COVER_PHOTO",
        json!({"char_uid": uid, "memoir_photo_id": 100403}),
        "SC_RES_AFFINITY_SET_COVER_PHOTO",
    )?;
    assert_eq!(i(&cov, "result"), 0);
    assert_eq!(i(&info_of(&mut env, uid)?, "cover_photo_id"), 100403);
    let cov_clear = env.reply(
        "CS_REQ_AFFINITY_SET_COVER_PHOTO",
        json!({"char_uid": uid, "memoir_photo_id": 0}),
        "SC_RES_AFFINITY_SET_COVER_PHOTO",
    )?;
    assert_eq!(i(&cov_clear, "result"), 0);
    assert_eq!(i(&info_of(&mut env, uid)?, "cover_photo_id"), 0);

    // Event rule rate limits: Event 5 (Chat, IsRecord=0, daily limited) caps repeated reports.
    let chat_rule = env
        .game
        .content
        .table("affinity", "p_affinityevent")
        .iter()
        .find(|r| i(r, "Event") == 5)
        .cloned()
        .context("Event 5 rule missing")?;
    assert!(!flag(&chat_rule, "IsRecord"));
    let limit_value = i(&chat_rule, "LimitValue");
    assert!(limit_value > 0);
    let first_event = env.reply(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 5, "char_uid": uid3, "count": 100, "param": 0}),
        "SC_RES_AFFINITY_EVENT",
    )?;
    assert_eq!(i(&first_event, "result"), 0);
    let after_first = info_of(&mut env, uid3)?;
    assert!(i(&after_first, "exp") > 0 || i(&after_first, "level") > 1);
    env.reply(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 5, "char_uid": uid3, "count": 100, "param": 0}),
        "SC_RES_AFFINITY_EVENT",
    )?;
    let after_second = info_of(&mut env, uid3)?;
    assert_eq!(after_second["level"], after_first["level"]);
    assert_eq!(after_second["exp"], after_first["exp"]);

    // IntArgs filter: Event 19 only accepts dungeon params 202015/202025.
    let before_int = info_of(&mut env, uid3)?;
    env.call(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 19, "char_uid": uid3, "count": 1, "param": 999}),
    )?;
    let after_bad_int = info_of(&mut env, uid3)?;
    assert_eq!(before_int["level"], after_bad_int["level"]);
    assert_eq!(before_int["exp"], after_bad_int["exp"]);
    let ok_int = env.reply(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 19, "char_uid": uid3, "count": 1, "param": 202015}),
        "SC_RES_AFFINITY_EVENT",
    )?;
    assert_eq!(i(&ok_int, "result"), 0);
    let after_good_int = info_of(&mut env, uid3)?;
    assert!(
        i(&after_good_int, "exp") > i(&after_bad_int, "exp")
            || i(&after_good_int, "level") > i(&after_bad_int, "level")
    );

    // Team event (Target=2) with char_uid=0 applies across owned affinity characters without error.
    let team_reply = env.reply(
        "CS_REQ_AFFINITY_EVENT",
        json!({"event_type": 19, "char_uid": 0, "count": 1, "param": 202015}),
        "SC_RES_AFFINITY_EVENT",
    )?;
    assert_eq!(i(&team_reply, "result"), 0);
    Ok(())
}

#[test]
fn world_context_action_completes_when_the_player_reaches_the_authored_world() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // The authored step waits for world 234 while the story runs in the city.
    let step = 21120018i64;
    let action = 2112001800i64;
    let task = 21120i64;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,?2,?3,1,0)",
        params![role, task, step],
    )?;
    // The city world does not satisfy the authored world context.
    env.game.quest_pump()?;
    let pending: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest_action WHERE role=?1 AND type=1 AND task=?2 AND action=?3 AND progress>=1",
        params![role, task, action],
        |r| r.get(0),
    )?;
    assert_eq!(pending, 0, "the world context does not match yet");
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(current, step, "the step waits for its world");

    // Entering the authored world completes the action and advances the step.
    env.game.map = 234001001001;
    env.game.quest_pump()?;
    let done: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest_action WHERE role=?1 AND type=1 AND task=?2 AND action=?3 AND progress>=1",
        params![role, task, action],
        |r| r.get(0),
    )?;
    assert_eq!(done, 1, "the world context action completes");
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(current, 21120030, "the quest advances past the world wait");
    Ok(())
}

#[test]
fn world_context_failure_condition_rolls_the_step_back_to_its_authored_step() -> Result<()> {
    let env = TestGame::new()?;
    let role = env.game.role()?;
    // Task 91001 runs in the mind palace; its step fails when the player is
    // back in the main city and returns to the first arrival step.
    let task = 91001i64;
    let step = 91001008i64;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,?2,?3,1,0)",
        params![role, task, step],
    )?;
    // Progress of an earlier step is discarded by the rollback.
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest_action VALUES(?1,1,?2,9100100200,1)",
        params![role, task],
    )?;
    env.game.quest_pump()?;
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(
        current, 91001001,
        "the failed step returns to its rollback step"
    );
    let cleared: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM offline_quest_action WHERE role=?1 AND type=1 AND task=?2 AND action=9100100200",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(cleared, 0, "the rolled back range loses its progress");
    Ok(())
}

#[test]
fn client_reported_failure_condition_rolls_the_step_back_to_its_authored_step() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // The battle-failure condition of task 31017 is reported by the client.
    let task = 31017i64;
    let step = 31017035i64;
    env.game.db()?.execute(
        "INSERT OR REPLACE INTO offline_quest VALUES(?1,1,?2,?3,1,0)",
        params![role, task, step],
    )?;
    let replies = env.call(
        "CS_TASK_ACTION_UPDATE",
        json!({"task_type": 1, "action_id": 3101703550i64, "progress": 1}),
    )?;
    assert!(
        replies
            .iter()
            .any(|r| i(r, "result") == 0 && r.get("result").is_some()),
        "the reported failure is accepted"
    );
    let current: i64 = env.game.db()?.query_row(
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=?2",
        params![role, task],
        |r| r.get(0),
    )?;
    assert_eq!(
        current, 31017031,
        "the failed step returns to its rollback step"
    );
    Ok(())
}

#[test]
fn container_collect_scatters_its_children_instead_of_being_consumed_for_nothing() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    let uniq_id = 100005i64;
    let block = 100001002003i64;
    // The authored container template of this placement.
    let drop_id = {
        let object = env
            .game
            .content
            .table("collection", "p_worldcollectobjtable")
            .iter()
            .find(|o| i(o, "ID") == uniq_id)
            .context("no authored container placement")?;
        let template = env
            .game
            .content
            .row("collection", "p_collectiontable", i(object, "TemplateID"))
            .context("no authored container template")?;
        i(template, "CollectionDropID")
    };
    let groups: Vec<i64> = env
        .game
        .content
        .table("collection", "p_collectiondroptable")
        .iter()
        .filter(|r| i(r, "CollectionDropID") == drop_id)
        .map(|r| i(r, "GroupID"))
        .collect();
    let groups: std::collections::BTreeSet<i64> = groups.into_iter().collect();

    let operated = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let reply = operated
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("collection operate reply missing")?;
    assert_eq!(
        i(reply, "result"),
        0,
        "an authored container is collectable"
    );
    assert_eq!(i(&reply["collection_item"], "status"), 3);

    // One child per authored drop group is scattered around the container.
    let ntf = operated
        .iter()
        .find(|r| r.get("ntf_list").is_some())
        .context("collection scatter notification missing")?;
    let children = rows(ntf, "ntf_list");
    assert_eq!(
        children.len(),
        groups.len(),
        "every authored drop group contributes one scattered child"
    );
    let mut ids = std::collections::BTreeSet::new();
    for child in children {
        assert!(i(child, "uniq_id") >= 1_000_000_000);
        assert!(
            ids.insert(i(child, "uniq_id")),
            "child identities are unique"
        );
    }

    // The container is consumed and the children persist for the next session.
    let stored: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_collection WHERE role=?1 AND uniq_id=?2 AND status=3",
        params![role, uniq_id],
        |r| r.get(0),
    )?;
    assert_eq!(stored, 1, "the container is persisted as consumed");
    let dynamic: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_collection_dynamic WHERE role=?1",
        params![role],
        |r| r.get(0),
    )?;
    assert_eq!(dynamic, children.len() as i64);

    let relisted = env.call("CS_COLLECTION_GET_LIST", json!({"block_list": [block]}))?;
    let list2 = relisted.first().context("collection list reply missing")?;
    for child in children {
        assert!(
            rows(list2, "item_list")
                .iter()
                .any(|r| i(r, "uniq_id") == i(child, "uniq_id")),
            "a scattered child must be restored by the list sync"
        );
    }
    Ok(())
}

#[test]
fn city_wide_collection_list_only_sends_overrides_in_compact_envelopes() -> Result<()> {
    let mut env = TestGame::new()?;
    let mut world100_blocks: Vec<i64> = env
        .game
        .content
        .table("catalog", "p_mapdatatable")
        .iter()
        .filter(|r| i(r, "WorldID") == 100)
        .map(|r| i(r, "ID"))
        .collect();
    world100_blocks.sort_unstable();
    world100_blocks.dedup();
    assert!(world100_blocks.contains(&100001001001));

    let request = env.game.catalog().reply(
        "CS_COLLECTION_GET_LIST",
        &json!({"block_list": world100_blocks, "skip_dynamic": false}),
    )?;
    let replies = env.game.process(request, 123456789, 31214)?;
    let expected_id = env.game.catalog().ids["SC_COLLECTION_GET_LIST"];
    let reply = replies
        .iter()
        .find(|e| e.command().ok() == Some(expected_id))
        .context("SC_COLLECTION_GET_LIST reply missing")?;
    let decoded = env
        .game
        .catalog()
        .decode(env.game.catalog().command_type(expected_id)?, &reply.body)?;
    assert_eq!(i(&decoded, "result"), 0);
    assert!(
        rows(&decoded, "item_list").is_empty(),
        "a fresh profile has no persisted collection overrides"
    );
    assert!(
        reply.encode()?.len() < 1024,
        "city-wide initial collection sync must stay small enough for client OnRecvMsg"
    );

    // Persist one override in a world-100 block and verify only that item returns.
    let object = env
        .game
        .content
        .table("collection", "p_worldcollectobjtable")
        .iter()
        .find(|o| i(o, "BlockID") == 100001001001)
        .context("no authored collectible in main city block")?;
    let uniq_id = i(object, "ID");
    env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let request = env.game.catalog().reply(
        "CS_COLLECTION_GET_LIST",
        &json!({"block_list": [100001001001i64]}),
    )?;
    let replies = env.game.process(request, 123456789, 31214)?;
    let reply = replies
        .iter()
        .find(|e| e.command().ok() == Some(expected_id))
        .context("SC_COLLECTION_GET_LIST reply missing")?;
    let decoded = env
        .game
        .catalog()
        .decode(env.game.catalog().command_type(expected_id)?, &reply.body)?;
    let items = rows(&decoded, "item_list");
    assert!(items.iter().any(|item| i(item, "uniq_id") == uniq_id));
    assert!(
        reply.encode()?.len() < 4096,
        "override-only collection sync stays compact even in a populated city block"
    );
    Ok(())
}

#[test]
fn container_scatter_spawns_children_that_grant_the_authored_reward() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // A container template carries CollectionDropID instead of a DropID; the
    // authored p_collectiondroptable resolves it to child templates.
    let (container_template, drop_id) = {
        let container = env
            .game
            .content
            .table("collection", "p_collectiontable")
            .iter()
            .find(|r| i(r, "CollectionDropID") > 0 && flag(r, "AutoDestroy"))
            .context("no authored container template")?;
        (i(container, "ID"), i(container, "CollectionDropID"))
    };
    let authored: Vec<i64> = env
        .game
        .content
        .table("collection", "p_collectiondroptable")
        .iter()
        .filter(|r| i(r, "CollectionDropID") == drop_id)
        .map(|r| i(r, "CollectionID"))
        .collect();
    assert!(!authored.is_empty(), "container drop group is empty");
    // The container object placed in the world for this template.
    let (uniq_id, block_id) = {
        let object = env
            .game
            .content
            .table("collection", "p_worldcollectobjtable")
            .iter()
            .find(|o| i(o, "TemplateID") == container_template)
            .context("no authored container placement")?;
        (i(object, "ID"), i(object, "BlockID"))
    };

    let wallet = |db: &Connection, kind: i64| -> Result<i64> {
        Ok(query(
            db,
            "SELECT amount FROM qy_wallet WHERE role=?1 AND type=?2",
            params![role, kind],
        )?
        .first()
        .map_or(0, |r| i(r, "amount")))
    };
    let before = wallet(env.game.db()?, 13)?;

    let operated = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": uniq_id, "op": 1}),
    )?;
    let reply = operated
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("collection operate reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert_eq!(i(&reply["collection_item"], "status"), 3);

    // The scattered children are announced through SC_COLLECTION_DATA_NTF.
    let ntf = operated
        .iter()
        .find(|r| r.get("ntf_list").is_some())
        .context("collection scatter notification missing")?;
    let children = rows(ntf, "ntf_list");
    assert_eq!(
        children.len(),
        authored.len(),
        "every authored drop group contributes one scattered child"
    );
    for child in children {
        assert!(
            authored.contains(&i(child, "cfg_id")),
            "scattered child must come from the authored drop table"
        );
        assert!(i(child, "uniq_id") >= 1_000_000_000);
        assert_eq!(i(child, "from_type"), 2, "children come from a collectible");
        assert_eq!(i(child, "from_id"), uniq_id);
        assert_eq!(i(child, "status"), 1);
    }

    // Collecting a scattered child grants its own authored drop.
    let (child_id, expected) = {
        let reward = children
            .iter()
            .find(|c| {
                env.game
                    .content
                    .row("collection", "p_collectiontable", i(c, "cfg_id"))
                    .is_some_and(|t| !numbers(t, "DropID").is_empty())
            })
            .context("no scattered child carries a reward")?;
        let child_id = i(reward, "uniq_id");
        let expected: i64 = env
            .game
            .content
            .row("collection", "p_collectiontable", i(reward, "cfg_id"))
            .map(|t| {
                numbers(t, "DropID")
                    .into_iter()
                    .filter_map(|d| env.game.fixed_drop(d).ok())
                    .flatten()
                    .filter(|(item, _)| env.game.content.currency(*item) == Some(13))
                    .map(|(_, count)| count)
                    .sum()
            })
            .unwrap_or(0);
        (child_id, expected)
    };
    let child_operated = env.call(
        "CS_COLLECTION_OPERATE",
        json!({"uniq_id": child_id, "op": 1}),
    )?;
    let child_reply = child_operated
        .iter()
        .find(|r| r.get("collection_item").is_some())
        .context("child collection reply missing")?;
    assert_eq!(i(child_reply, "result"), 0);
    assert_eq!(
        wallet(env.game.db()?, 13)?,
        before + expected,
        "collecting the scattered child must grant its authored drop"
    );

    // The scattered child survives a reconnect and is returned by the list sync.
    let relisted = env.call("CS_COLLECTION_GET_LIST", json!({"block_list": [block_id]}))?;
    let list = relisted.first().context("collection list reply missing")?;
    assert!(
        rows(list, "item_list")
            .iter()
            .any(|r| i(r, "uniq_id") == child_id),
        "a scattered child must be restored by the list sync"
    );
    Ok(())
}

#[test]
fn locked_collectible_unlocks_when_its_authored_condition_is_met() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    // LockPicking is the only unlock type the client implements; the locked
    // object references a P_LockInstanceTable identity.
    let (uniq_id, lock) = {
        let locked = env
            .game
            .content
            .table("collection", "p_worldcollectobjtable")
            .iter()
            .find(|o| i(o, "CollectUnlockType") == 3 && !numbers(o, "UnlockParam").is_empty())
            .context("no authored lock-picking collectible")?;
        (i(locked, "ID"), numbers(locked, "UnlockParam")[0])
    };
    assert_eq!(
        env.game.collection_status(uniq_id)?,
        0,
        "a locked collectible reports ECS_LOCK"
    );

    let opened = env.call(
        "CS_LOCK_PICKING_ACTION_REQ",
        json!({"lock_instance_id": lock, "durability_consume": 0, "is_success": true}),
    )?;
    let reply = opened
        .iter()
        .find(|r| r.get("result").is_some())
        .context("lock picking reply missing")?;
    assert_eq!(i(reply, "result"), 0);
    assert!(flag(reply, "is_success"), "a solved lock reports success");
    assert_eq!(
        env.game.collection_status(uniq_id)?,
        1,
        "a successful lock pick releases the collectible"
    );
    let stored: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_collection WHERE role=?1 AND uniq_id=?2 AND status=1",
        params![role, uniq_id],
        |r| r.get(0),
    )?;
    assert_eq!(stored, 1, "the unlock must persist");
    Ok(())
}

#[test]
fn activity_list_res_encodes_task_submessages_required_by_client_lua() -> Result<()> {
    let mut env = TestGame::new()?;
    let request = env
        .game
        .catalog()
        .reply("CS_ACTIVITY_LIST_REQ", &json!({}))?;
    let replies = env.game.process(request, 123456789, 31214)?;
    let expected_id = env.game.catalog().ids["SC_ACTIVITY_LIST_RES"];
    let reply = replies
        .iter()
        .find(|e| e.command().ok() == Some(expected_id))
        .context("SC_ACTIVITY_LIST_RES reply missing")?;
    let decoded = env
        .game
        .catalog()
        .decode(env.game.catalog().command_type(expected_id)?, &reply.body)?;
    assert_eq!(i(&decoded, "result"), 0);
    let infos = decoded["activity_list"]["activity_infos"]
        .as_array()
        .context("activity_infos array missing")?;
    assert!(!infos.is_empty(), "offered activities must be listed");
    for info in infos {
        for field in ["recommend_task", "early_required_task"] {
            assert!(
                info[field].is_object(),
                "ActivityInfo {field} must be present on the wire so Lua pb.decode yields a table, not nil"
            );
        }
    }
    Ok(())
}
#[test]
fn buff_item_use_applies_authored_outside_buffs() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT INTO offline_inventory VALUES(?1,?2,1) ON CONFLICT(role,item) DO UPDATE SET count=excluded.count",
        params![role, 21206001],
    )?;
    let character: i64 = env.game.db()?.query_row(
        "SELECT instance FROM qy_character WHERE role=?1 ORDER BY instance LIMIT 1",
        [role],
        |r| r.get(0),
    )?;
    let replies = env.call(
        "CS_ITEM_USE_COUNT",
        json!({"item_id":21206001,"item_num":1,"params":[character]}),
    )?;
    let used = replies
        .iter()
        .find(|r| r.get("total").is_some())
        .context("item use reply missing")?;
    assert_eq!(i(used, "result"), 0, "buff item use must succeed");
    let added = replies
        .iter()
        .find(|r| r.get("data").is_some())
        .context("buff add reply missing")?;
    assert_eq!(i(&added["data"], "id"), 140001);
    assert_eq!(i(&added["data"], "left_time"), -1);
    assert_eq!(i(&added["data"], "left_battle"), 1);
    let stored = query(
        env.game.db()?,
        "SELECT buff FROM qy_buff WHERE role=?1",
        [role],
    )?;
    assert_eq!(stored.len(), 1);
    assert_eq!(i(&stored[0], "buff"), 140001);
    let bag = query(
        env.game.db()?,
        "SELECT count FROM offline_inventory WHERE role=?1 AND item=21206001",
        [role],
    )?;
    assert_eq!(i(&bag[0], "count"), 0, "used buff item must be consumed");
    let sync = env.call("CS_BUFF_SYNC", json!({}))?;
    let data = rows(sync.first().context("buff sync reply missing")?, "data");
    assert_eq!(data.len(), 1);
    assert_eq!(i(&data[0], "id"), 140001);
    Ok(())
}
#[test]
fn buff_item_rejects_unauthored_effect_and_replaces_mutex_group() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute(
        "INSERT INTO offline_inventory VALUES(?1,?2,1) ON CONFLICT(role,item) DO UPDATE SET count=excluded.count",
        params![role, 21206031],
    )?;
    let rejected = env.call(
        "CS_ITEM_USE_COUNT",
        json!({"item_id":21206031,"item_num":1}),
    )?;
    let used = rejected
        .iter()
        .find(|r| r.get("total").is_some())
        .context("item use reply missing")?;
    assert_ne!(i(used, "result"), 0, "unauthored buff effect must fail");
    let empty = query(
        env.game.db()?,
        "SELECT buff FROM qy_buff WHERE role=?1",
        [role],
    )?;
    assert!(empty.is_empty(), "rejected item must not apply a buff");
    let bag = query(
        env.game.db()?,
        "SELECT count FROM offline_inventory WHERE role=?1 AND item=21206031",
        [role],
    )?;
    assert_eq!(i(&bag[0], "count"), 1, "rejected item must stay in the bag");
    for item in [21207001, 21206046] {
        env.game.db()?.execute(
            "INSERT INTO offline_inventory VALUES(?1,?2,1) ON CONFLICT(role,item) DO UPDATE SET count=excluded.count",
            params![role, item],
        )?;
        env.call("CS_ITEM_USE_COUNT", json!({"item_id":item,"item_num":1}))?;
    }
    let stored = query(
        env.game.db()?,
        "SELECT buff FROM qy_buff WHERE role=?1 ORDER BY buff",
        [role],
    )?;
    let ids = stored.iter().map(|r| i(r, "buff")).collect::<Vec<_>>();
    assert_eq!(ids, vec![120013, 150011], "mutex group buff must replace");
    Ok(())
}
#[test]
fn authored_world_sources_switch_temporary_teams_with_computed_attributes() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.quest_begin(1, 11002)?;
    env.game.db()?.execute(
        "UPDATE offline_quest SET step=11002024,activated=1 WHERE role=?1 AND type=1 AND task=11002",
        [role],
    )?;
    let kind = env
        .game
        .content
        .enum_value("EnmTmpTeamType", "ENM_TMP_TEAM_TYPE_WORLD")?;
    let reply = env.reply(
        "CS_SET_TMP_TEAM_REQ",
        json!({"team_type":kind,"team_src":{"src":1100216u64,"src_ext":1}}),
        "SC_SET_TMP_TEAM_RSP",
    )?;
    assert_eq!(reply["result"], 0, "story source 1100216 must be accepted");
    let members = reply["cur_team"]["team_data"]["member_data"]
        .as_array()
        .context("member list missing")?
        .clone();
    assert_eq!(members.len(), 2, "team 16 carries two characters");
    assert_eq!(members[0]["character_id"], 1002);
    assert_eq!(members[1]["character_id"], 1006);
    let ids = members.iter().map(|m| i(m, "inst_id")).collect::<Vec<_>>();
    let attributes = env.reply(
        "CS_OUTSIDE_ATTRIB_QUERY",
        json!({"inst_id":ids}),
        "SC_OUTSIDE_ATTRIB_QUERY",
    )?;
    assert_eq!(attributes["result"], 0);
    let data = attributes["data"]
        .as_array()
        .context("attribute rows missing")?;
    assert_eq!(data.len(), 2);
    for row in data {
        let list = row["attrib_data"]
            .as_array()
            .context("attrib_data missing")?;
        assert!(!list.is_empty(), "a temporary character carries attributes");
        assert!(
            list.iter()
                .any(|a| i(a, "attrib_type") == 101 && i(a, "total_base") > 0),
            "the computed profile carries the maximum health attribute"
        );
    }
    Ok(())
}

#[test]
fn dungeon_entry_finish_records_victory_rewards_and_satisfies_type_28() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,31100,31100007,1,0)",
        [role],
    )?;

    let full = env.reply("CS_DUNGEONS_FULL_DATA", json!({}), "SC_DUNGEONS_FULL_DATA")?;
    assert_eq!(i(&full, "result"), 0);
    let groups = rows(&full["data"]["group_state_data"], "list");
    assert!(
        groups
            .iter()
            .any(|g| i(g, "dungeons_group_id") == 20700 && i(g, "state") == 2),
        "the hidden world-level boss group is open"
    );

    let not_first = env.reply(
        "CS_DUNGEONS_SWEEP_REQ",
        json!({"dungeons_id":207004u64,"count":1}),
        "SC_DUNGEONS_SWEEP_RSP",
    )?;
    assert_eq!(
        i(&not_first, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_DUNGEONS_SWEEP_NOT_FIRST_PASS")?
        )
    );

    let entered = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id":207004u64,"reward_select_drop_id":606001,"continuous_times":1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(i(&entered, "result"), 0);
    assert_eq!(i(&entered, "continuous_times"), 1);
    let mat_before = query(
        env.game.db()?,
        "SELECT count FROM offline_inventory WHERE role=?1 AND item=11201003",
        [role],
    )?;

    let finished = env.reply(
        "CS_DUNGEONS_FINISH",
        json!({"dungeons_id":207004u64,"victory":true}),
        "SC_DUNGEONS_FINISH",
    )?;
    assert_eq!(i(&finished, "result"), 0);
    assert!(!rows(&finished, "reward_list").is_empty());
    let counts = query(
        env.game.db()?,
        "SELECT count FROM qy_dungeon_finish WHERE role=?1 AND dungeon=207004",
        [role],
    )?;
    assert_eq!(i(&counts[0], "count"), 1);
    let active = query(
        env.game.db()?,
        "SELECT * FROM qy_dungeon_active WHERE role=?1",
        [role],
    )?;
    assert!(active.is_empty());
    let step = query(
        env.game.db()?,
        "SELECT finished FROM offline_quest WHERE role=?1 AND type=1 AND task=31100",
        [role],
    )?;
    assert_eq!(
        i(&step[0], "finished"),
        1,
        "the type-28 wait advances and finishes the last authored step"
    );
    let mat_after = query(
        env.game.db()?,
        "SELECT count FROM offline_inventory WHERE role=?1 AND item=11201003",
        [role],
    )?;
    assert!(i(&mat_after[0], "count") > i(&mat_before[0], "count"));

    let swept = env.reply(
        "CS_DUNGEONS_SWEEP_REQ",
        json!({"dungeons_id":207004u64,"count":1}),
        "SC_DUNGEONS_SWEEP_RSP",
    )?;
    assert_eq!(i(&swept, "result"), 0);
    assert!(!rows(&swept, "reward_list").is_empty());
    let counts = query(
        env.game.db()?,
        "SELECT count FROM qy_dungeon_finish WHERE role=?1 AND dungeon=207004",
        [role],
    )?;
    assert_eq!(i(&counts[0], "count"), 2);

    let repeated = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id":207004u64,"reward_select_drop_id":606001,"continuous_times":1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(i(&repeated, "result"), 0);
    let finished = env.reply(
        "CS_DUNGEONS_FINISH",
        json!({"dungeons_id":207004u64,"victory":true}),
        "SC_DUNGEONS_FINISH",
    )?;
    assert_eq!(i(&finished, "result"), 0);
    let stray = env.reply(
        "CS_DUNGEONS_FINISH",
        json!({"dungeons_id":207004u64,"victory":true}),
        "SC_DUNGEONS_FINISH",
    )?;
    assert_eq!(
        i(&stray, "result"),
        i64::from(env.game.catalog().code("ENM_TEXT_DUNGEONS_NOT_IN")?)
    );

    // A vitality-cost dungeon needs stamina; the authored cost is charged on entry.
    let no_stamina = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id":201011u64,"reward_select_drop_id":332101,"continuous_times":1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(
        i(&no_stamina, "result"),
        i64::from(env.game.catalog().code("ENM_TEXT_STAMINA_NOT_ENOUGH")?)
    );
    env.game.db()?.execute(
        "INSERT INTO qy_energy(role,stamina,anchor) VALUES(?1,30,?2) ON CONFLICT(role) DO UPDATE SET stamina=30,anchor=excluded.anchor",
        params![role, crate::now() as i64],
    )?;
    let paid = env.reply(
        "CS_DUNGEONS_ENTER",
        json!({"dungeons_id":201011u64,"reward_select_drop_id":332101,"continuous_times":1}),
        "SC_DUNGEONS_ENTER",
    )?;
    assert_eq!(i(&paid, "result"), 0, "stamina is enough after seeding");
    let stamina: i64 =
        env.game
            .db()?
            .query_row("SELECT stamina FROM qy_energy WHERE role=?1", [role], |r| {
                r.get(0)
            })?;
    assert_eq!(stamina, 0, "VitalityCost 30 was deducted");
    let paid_finish = env.reply(
        "CS_DUNGEONS_FINISH",
        json!({"dungeons_id":201011u64,"victory":true}),
        "SC_DUNGEONS_FINISH",
    )?;
    assert_eq!(i(&paid_finish, "result"), 0);
    Ok(())
}

#[test]
fn wanted_poster_entry_records_hotel_and_satisfies_type_33() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,41006,41006001,1,0)",
        [role],
    )?;

    let outside = env.reply(
        "CS_WANTED_OUTSIDE_DATA",
        json!({"group_id":1}),
        "SC_WANTED_OUTSIDE_DATA",
    )?;
    assert_eq!(i(&outside, "result"), 0);
    let types = rows(&outside, "wanted_types");
    assert_eq!(types.len(), 3);
    assert!(
        types
            .iter()
            .all(|t| !rows(t, "wanted_list").is_empty() && i(t, "type_id") >= 101)
    );

    let entered = env.reply(
        "CS_ENTER_WANTED",
        json!({"id":10101,"character_ids":[]}),
        "SC_ENTER_WANTED",
    )?;
    assert_eq!(i(&entered, "result"), 0);
    let state = query(
        env.game.db()?,
        "SELECT entry,poster,map FROM qy_wanted_state WHERE role=?1",
        [role],
    )?;
    assert_eq!(i(&state[0], "entry"), 10101);
    assert_eq!(i(&state[0], "poster"), 101);
    assert_eq!(i(&state[0], "map"), 232001001001);
    let progress = query(
        env.game.db()?,
        "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=1 AND task=41006 AND action=4100600100",
        [role],
    )?;
    assert_eq!(i(&progress[0], "progress"), 1);
    let step = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=41006",
        [role],
    )?;
    assert_ne!(i(&step[0], "step"), 41006001);

    let inside = env.reply("CS_WANTED_INSIDE_DATA", json!({}), "SC_WANTED_INSIDE_DATA")?;
    assert_eq!(i(&inside, "result"), 0);
    assert_eq!(i(&inside, "wanted_id"), 10101);

    let target = json!({"role_id":role,"map_id":232001001001u64});
    let enter_map = env.reply("CS_ENTER_MAP", target.clone(), "SC_ENTER_MAP")?;
    assert_eq!(
        i(&enter_map, "result"),
        0,
        "an entered poster map is admitted"
    );
    let finish_map = env.reply("CS_FIN_ENTER_MAP", target, "SC_FIN_ENTER_MAP")?;
    assert_eq!(i(&finish_map, "result"), 0);
    let back = json!({"role_id":role,"map_id":100001001001u64});
    let return_map = env.reply("CS_ENTER_MAP", back.clone(), "SC_ENTER_MAP")?;
    assert_eq!(
        i(&return_map, "result"),
        0,
        "leaving the hotel map is allowed"
    );
    env.reply("CS_FIN_ENTER_MAP", back, "SC_FIN_ENTER_MAP")?;

    let left = env.reply(
        "CS_WANTED_LEAVE",
        json!({"wanted_id":10101}),
        "SC_WANTED_LEAVE",
    )?;
    assert_eq!(i(&left, "result"), 0);
    let state = query(
        env.game.db()?,
        "SELECT * FROM qy_wanted_state WHERE role=?1",
        [role],
    )?;
    assert!(state.is_empty());
    Ok(())
}

#[test]
fn abyss_challenge_finish_stars_rewards_and_satisfies_type_43() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;
    env.game.db()?.execute("DELETE FROM offline_quest", [])?;
    env.game.db()?.execute(
        "INSERT INTO offline_quest VALUES(?1,1,41008,41008002,1,0)",
        [role],
    )?;

    let info = env.reply("CS_REQ_ABYSS_INFO", json!({}), "SC_RES_ABYSS_INFO")?;
    assert_eq!(i(&info, "result"), 0);
    let abysses = rows(&info["abyss_data"], "abyss_list");
    assert_eq!(abysses.len(), 3);
    let layers = rows(&abysses[0], "layer_list");
    assert!(!layers.is_empty());
    assert!(
        rows(&abysses[0], "layer_list")
            .iter()
            .all(|l| i(l, "star") == 0)
    );

    let locked = env.reply(
        "CS_REQ_ABYSS_ENTER",
        json!({"abyss_id":1000,"layer":2,"room":1}),
        "SC_RES_ABYSS_ENTER",
    )?;
    assert_eq!(
        i(&locked, "result"),
        i64::from(
            env.game
                .catalog()
                .code("ENM_TEXT_ABYSS_LAYER_NOT_UNLOCKED")?
        )
    );
    let entered = env.reply(
        "CS_REQ_ABYSS_ENTER",
        json!({"abyss_id":1000,"layer":1,"room":1}),
        "SC_RES_ABYSS_ENTER",
    )?;
    assert_eq!(i(&entered, "result"), 0);

    let abyss_map = json!({"role_id":role,"map_id":203001001001u64});
    let enter_map = env.reply("CS_ENTER_MAP", abyss_map.clone(), "SC_ENTER_MAP")?;
    assert_eq!(
        i(&enter_map, "result"),
        0,
        "an active abyss map is admitted"
    );
    env.reply("CS_FIN_ENTER_MAP", abyss_map, "SC_FIN_ENTER_MAP")?;

    let progress = env.reply(
        "CS_REQ_ABYSS_PROGRESS_UPDATE",
        json!({"abyss_id":1000,"layer":1,"room":1,"finish_time":50000u64}),
        "SC_RES_ABYSS_PROGRESS_UPDATE",
    )?;
    assert_eq!(i(&progress, "result"), 0);
    assert!(i(&progress, "play_id") > 0);

    let finished = env.reply(
        "CS_REQ_ABYSS_FINISH",
        json!({"abyss_id":1000,"task_finish":[100101,100102,100103],"finish_reason":0,"is_win":true}),
        "SC_RES_ABYSS_FINISH",
    )?;
    assert_eq!(i(&finished, "result"), 0);
    assert_eq!(
        i(&finished, "cur_star"),
        3,
        "50s clears all three authored thresholds"
    );
    assert_eq!(i(&finished, "layer_star"), 3);
    assert_eq!(i(&finished, "abyss_star"), 3);
    let clears = query(
        env.game.db()?,
        "SELECT star,passed FROM qy_abyss_clear WHERE role=?1 AND abyss=1000 AND layer=1",
        [role],
    )?;
    assert_eq!(i(&clears[0], "star"), 3);
    assert_eq!(i(&clears[0], "passed"), 1);
    assert!(
        query(
            env.game.db()?,
            "SELECT * FROM qy_abyss_active WHERE role=?1",
            [role]
        )?
        .is_empty()
    );
    let progress = query(
        env.game.db()?,
        "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=1 AND task=41008 AND action=4100800200",
        [role],
    )?;
    assert_eq!(i(&progress[0], "progress"), 1);
    let step = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=41008",
        [role],
    )?;
    assert_eq!(i(&step[0], "step"), 41008003);

    let coins_before = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=1",
        [role],
    )?;
    let claimed = env.reply(
        "CS_REQ_ABYSS_STAR_AWARD",
        json!({"abyss_id":1000}),
        "SC_RES_ABYSS_STAR_AWARD",
    )?;
    assert_eq!(i(&claimed, "result"), 0);
    assert_eq!(i(&claimed, "star_count"), 3);
    assert!(!rows(&claimed, "award_list").is_empty());
    let coins_after = query(
        env.game.db()?,
        "SELECT amount FROM qy_wallet WHERE role=?1 AND type=1",
        [role],
    )?;
    assert!(i(&coins_after[0], "amount") > i(&coins_before[0], "amount"));
    let again = env.reply(
        "CS_REQ_ABYSS_STAR_AWARD",
        json!({"abyss_id":1000}),
        "SC_RES_ABYSS_STAR_AWARD",
    )?;
    assert_eq!(
        i(&again, "result"),
        i64::from(env.game.catalog().code("ENM_TEXT_ABYSS_STAR_AWARD_ALL")?)
    );

    let back = json!({"role_id":role,"map_id":100001001001u64});
    let return_map = env.reply("CS_ENTER_MAP", back.clone(), "SC_ENTER_MAP")?;
    assert_eq!(
        i(&return_map, "result"),
        0,
        "leaving the abyss map is allowed"
    );
    env.reply("CS_FIN_ENTER_MAP", back, "SC_FIN_ENTER_MAP")?;
    let progress = query(
        env.game.db()?,
        "SELECT progress FROM offline_quest_action WHERE role=?1 AND type=1 AND task=41008 AND action=4100800300",
        [role],
    )?;
    assert_eq!(i(&progress[0], "progress"), 1);
    let step = query(
        env.game.db()?,
        "SELECT step FROM offline_quest WHERE role=?1 AND type=1 AND task=41008",
        [role],
    )?;
    assert_eq!(i(&step[0], "step"), 41008005);
    Ok(())
}

#[test]
fn worn_refined_and_enchanted_equipment_folds_authored_modifiers_into_attributes() -> Result<()> {
    let mut env = TestGame::new()?;
    env.game
        .admin_command("/epiphany 72500030 refine 3 enchant 1 2 enchant 2 4")?;
    env.game.admin_command("/implement 71201011 refine 2")?;
    let roster = env.game.characters()?;
    let starter = roster.first().context("starter character missing")?;
    let character = i(starter, "inst_id");
    let char_id = i(starter, "character_id");
    env.game
        .admin_command(&format!("/charset {char_id} level 30"))?;

    let enchant_only = env.game.equipment_modifier_rows(&[json!({
        "tid": 72805175,
        "refine_level_array": [0,0,0,0,0],
        "enchant_data": {"slots": [{"id":1,"level":2},{"id":2,"level":4},{"id":0,"level":0},{"id":0,"level":0}]}
    })])?;
    let find = |rows: &[Value], kind: i64| {
        rows.iter()
            .find(|r| i(r, "attrib_type") == kind)
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert_eq!(i(&find(&enchant_only, 101), "total_add"), 5_340_000);
    assert_eq!(i(&find(&enchant_only, 102), "total_add"), 850_000);

    let refine_only = env.game.equipment_modifier_rows(&[json!({
        "tid": 71201011,
        "refine_level_array": [2],
        "enchant_data": {"slots": []}
    })])?;
    assert_eq!(i(&find(&refine_only, 102), "total_add"), 192_000);

    let instances = env.game.instances(true)?;
    let epiphany = instances
        .iter()
        .find(|e| i(e, "tid") == 72500030)
        .context("granted epiphany missing")?;
    let implement = instances
        .iter()
        .find(|e| i(e, "tid") == 71201011)
        .context("granted implement missing")?;
    for e in [epiphany, implement] {
        let reply = env.reply(
            "CS_EQUIPMENT_WEAR",
            json!({"owner_uid": character, "uid": i(e, "uid")}),
            "SC_EQUIPMENT_WEAR",
        )?;
        assert_eq!(
            reply["result"], 0,
            "refined/enchanted gear must be wearable"
        );
    }
    let attributes = env.reply(
        "CS_OUTSIDE_ATTRIB_QUERY",
        json!({"inst_id": [character]}),
        "SC_OUTSIDE_ATTRIB_QUERY",
    )?;
    assert_eq!(attributes["result"], 0);
    let list = attributes["data"][0]["attrib_data"]
        .as_array()
        .context("attrib_data missing")?;
    let row = |kind: i64| {
        list.iter()
            .find(|r| i(r, "attrib_type") == kind)
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert!(i(&row(101), "total_add") >= 5_340_000);
    assert!(i(&row(102), "total_add") >= 1_042_000);
    Ok(())
}

#[test]
fn wanted_hotel_meta_credit_talent_shop_settlement_and_lock_picking() -> Result<()> {
    let mut env = TestGame::new()?;
    let role = env.game.role()?;

    env.game.admin_command("/give 31000003 60")?;
    let talent = env.reply("CS_WANTED_TALENT_REQ", json!({}), "SC_WANTED_TALENT_RSP")?;
    assert_eq!(i(&talent, "result"), 0);
    let trees = rows(&talent, "talent_list");
    assert_eq!(trees.len(), 1);
    assert_eq!(i(&trees[0], "points"), 60);
    let activated = env.reply(
        "CS_WANTED_TALENT_ACTIVE_REQ",
        json!({"node_id": 1101}),
        "SC_WANTED_TALENT_ACTIVE_RSP",
    )?;
    assert_eq!(i(&activated, "result"), 0);
    let locked = env.reply(
        "CS_WANTED_TALENT_ACTIVE_REQ",
        json!({"node_id": 1102}),
        "SC_WANTED_TALENT_ACTIVE_RSP",
    )?;
    assert_ne!(i(&locked, "result"), 0);
    let reset = env.reply(
        "CS_WANTED_TALENT_RESET_REQ",
        json!({"talent_id": 1}),
        "SC_WANTED_TALENT_RESET_RSP",
    )?;
    assert_eq!(i(&reset, "result"), 0);
    assert_eq!(i(&reset["talent"], "points"), 60);
    assert_eq!(i(&reset["talent"], "points_used"), 0);

    env.game.admin_command("/give 31000004 600")?;
    let credit = env.reply("CS_WANTED_CREDIT_DATA", json!({}), "SC_WANTED_CREDIT_DATA")?;
    assert_eq!(i(&credit, "result"), 0);
    assert_eq!(i(&credit, "weekly_credit"), 600);
    assert_eq!(i(&credit, "credit_max_week"), 3000);
    assert_eq!(i(&credit, "credit_group_id"), 1);
    let claim = env.reply(
        "CS_WANTED_CREDIT_CLAIM",
        json!({"award_id": 101}),
        "SC_WANTED_CREDIT_CLAIM",
    )?;
    assert_eq!(i(&claim, "result"), 0);
    let duplicate = env.reply(
        "CS_WANTED_CREDIT_CLAIM",
        json!({"award_id": 101}),
        "SC_WANTED_CREDIT_CLAIM",
    )?;
    assert_ne!(i(&duplicate, "result"), 0);
    let unreached = env.reply(
        "CS_WANTED_CREDIT_CLAIM",
        json!({"award_id": 102}),
        "SC_WANTED_CREDIT_CLAIM",
    )?;
    assert_ne!(i(&unreached, "result"), 0);
    let claimed: i64 = env.game.db()?.query_row(
        "SELECT COUNT(*) FROM qy_wanted_credit_claim WHERE role=?1 AND award=101",
        [role],
        |r| r.get(0),
    )?;
    assert_eq!(claimed, 1);

    let switch = env.reply(
        "CS_WANTED_WP_SWITCH_SET_REQ",
        json!({"id": 1, "value": 1}),
        "SC_WANTED_WP_SWITCH_SET_RSP",
    )?;
    assert_eq!(i(&switch, "result"), 0);
    assert_eq!(i(&switch, "value"), 1);
    let switches = env.reply(
        "CS_WANTED_WP_SWITCH_QUERY_REQ",
        json!({}),
        "SC_WANTED_WP_SWITCH_QUERY_RSP",
    )?;
    assert_eq!(rows(&switches, "switches").len(), 3);
    let drop = env.reply(
        "CS_WANTED_CHOOSE_DROP_SET_REQ",
        json!({"entry_id": 10101, "indexes": [2, 0]}),
        "SC_WANTED_CHOOSE_DROP_SET_RSP",
    )?;
    assert_eq!(i(&drop, "result"), 0);
    let queried = env.reply(
        "CS_WANTED_CHOOSE_DROP_QUERY_REQ",
        json!({"entry_id": 10101}),
        "SC_WANTED_CHOOSE_DROP_QUERY_RSP",
    )?;
    assert_eq!(queried["choose_drops"][0]["indexes"], json!([0, 2]));

    let entered = env.reply(
        "CS_ENTER_WANTED",
        json!({"id": 10101, "character_ids": []}),
        "SC_ENTER_WANTED",
    )?;
    assert_eq!(i(&entered, "result"), 0);
    let inside = env.reply("CS_WANTED_INSIDE_DATA", json!({}), "SC_WANTED_INSIDE_DATA")?;
    assert_eq!(i(&inside, "result"), 0);
    assert!(i(&inside["step_data"], "event_id") > 0);
    assert!(!rows(&inside, "npc_list").is_empty());
    assert_eq!(i(&inside, "max_step"), 8);
    let shop = env.reply(
        "CS_WANTED_SHOP_REQ",
        json!({"shop_id": 101, "wanted_id": 10101}),
        "SC_WANTED_SHOP_RES",
    )?;
    assert_eq!(i(&shop, "result"), 0);
    assert_eq!(rows(&shop["shop"], "goods_list").len(), 3);
    let adventure = env.reply(
        "CS_WANTED_ADVENTURE_CHANGE_REQ",
        json!({"adventure_id": 100, "content_id": 10001, "dialog_id": 1010101, "wanted_id": 10101}),
        "SC_WANTED_ADVENTURE_CHANGE_RES",
    )?;
    assert_eq!(i(&adventure, "result"), 0);

    let mut guard = 0;
    loop {
        guard += 1;
        assert!(guard < 64, "hotel route did not settle");
        let inside = env.reply("CS_WANTED_INSIDE_DATA", json!({}), "SC_WANTED_INSIDE_DATA")?;
        assert_eq!(i(&inside, "result"), 0);
        let step = inside["step_data"].clone();
        let event_id = i(&step, "event_id");
        let event = env
            .game
            .content
            .row("wanted", "p_wantedpostereventtable", event_id)
            .context("wanted event missing")?
            .clone();
        let door = i(&event, "DoorNpcId");
        let npcs = rows(&inside, "npc_list").to_vec();
        let max_step = i(&inside, "max_step");
        if i(&step, "status") == 0 {
            let target = npcs
                .iter()
                .find(|n| i(n, "id") != door)
                .map(|n| i(n, "id"))
                .unwrap_or(door);
            let reply = env.reply(
                "CS_WANTED_NPC_INTERACT_REQ",
                json!({"npc_id": target}),
                "SC_WANTED_NPC_INTERACT_RSP",
            )?;
            assert_eq!(i(&reply, "result"), 0);
            continue;
        }
        if i(&step, "step") < max_step {
            let reply = env.reply(
                "CS_WANTED_NPC_INTERACT_REQ",
                json!({"npc_id": door}),
                "SC_WANTED_NPC_INTERACT_RSP",
            )?;
            assert_eq!(i(&reply, "result"), 0);
            continue;
        }
        break;
    }
    let credit_before = i(
        &env.reply("CS_WANTED_CREDIT_DATA", json!({}), "SC_WANTED_CREDIT_DATA")?,
        "weekly_credit",
    );
    assert!(credit_before > 600, "step clears must add weekly credit");
    let talent_before = env.reply("CS_WANTED_TALENT_REQ", json!({}), "SC_WANTED_TALENT_RSP")?;
    assert!(
        i(&rows(&talent_before, "talent_list")[0], "points") > 0,
        "step clears must add talent points"
    );

    let over = env.reply(
        "CS_WANTED_OVER",
        json!({"wanted_id": 10101}),
        "SC_WANTED_OVER",
    )?;
    assert_eq!(i(&over, "result"), 0);
    assert!(flag(&over, "victory"));
    assert_eq!(i(&over, "finish_count"), 1);
    assert!(!rows(&over, "award_first").is_empty());
    let count: i64 = env.game.db()?.query_row(
        "SELECT count FROM qy_wanted_entry WHERE role=?1 AND entry=10101",
        [role],
        |r| r.get(0),
    )?;
    assert_eq!(count, 1);
    let left = env.reply(
        "CS_WANTED_LEAVE",
        json!({"wanted_id": 10101}),
        "SC_WANTED_LEAVE",
    )?;
    assert_eq!(i(&left, "result"), 0);

    let info = env.reply(
        "CS_LOCK_PICKING_DATA_REQ",
        json!({}),
        "SC_LOCK_PICKING_DATA_RSP",
    )?;
    assert_eq!(i(&info, "result"), 0);
    assert_eq!(i(&info["info"]["pin_info"], "quality"), 1);
    assert_eq!(i(&info["info"]["pin_info"], "count"), 5);
    assert_eq!(i(&info["info"]["pin_info"], "durability"), 100);
    assert_eq!(i(&info["info"]["pin_info"], "max_count"), 5);
    assert_eq!(i(&info["info"]["pin_info"], "max_durability"), 100);
    Ok(())
}
