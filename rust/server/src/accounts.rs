use anyhow::{Context, Result, bail, ensure};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TutorialMode {
    Play,
    Skip,
}
impl TutorialMode {
    fn text(self) -> &'static str {
        match self {
            Self::Play => "play",
            Self::Skip => "skip",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Account {
    pub id: i64,
    pub username: String,
    pub tutorial: TutorialMode,
    pub role_id: i64,
}
#[derive(Debug, Clone, Serialize)]
pub struct AccountSummary {
    pub id: i64,
    pub username: String,
    pub tutorial: TutorialMode,
    pub role_id: i64,
    pub created: i64,
}
/// An account with at least one live game-gateway session. The web GM console
/// uses this to auto-target the account the client is logged in as.
#[derive(Debug, Clone, Serialize)]
pub struct OnlineAccount {
    pub id: i64,
    pub username: String,
    pub role_id: i64,
    pub since: u64,
}
#[derive(Serialize)]
pub struct Login {
    pub account: Account,
    pub created: bool,
    pub ticket: String,
    pub expires_at: u64,
}

/// account id -> (username, online since, live binding reference count)
type OnlineMap = HashMap<i64, (String, u64, u64)>;

// A short-lived SQLite connection is owned only by the blocking worker executing
// this operation. An HTTP async task never holds a synchronous DB lock.
#[derive(Clone)]
pub struct Accounts {
    root: PathBuf,
    schema: String,
    pub seeds: Arc<crate::profiles::ProfileSeeds>,
    online: Arc<Mutex<OnlineMap>>,
}
impl Accounts {
    pub fn open(root: impl AsRef<Path>, schema: impl AsRef<Path>) -> Result<Self> {
        fs::create_dir_all(root.as_ref().join("profiles"))?;
        let data = schema
            .as_ref()
            .parent()
            .context("Schema has no data directory")?;
        let store = Self {
            root: fs::canonicalize(root)?,
            schema: fs::read_to_string(schema.as_ref())?,
            seeds: Arc::new(crate::profiles::ProfileSeeds::load(data)?),
            online: Arc::new(Mutex::new(HashMap::new())),
        };
        let db = store.connect()?;
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS accounts(
          id INTEGER PRIMARY KEY AUTOINCREMENT,
          canonical TEXT NOT NULL UNIQUE,
          username TEXT NOT NULL,
          password_hash TEXT NOT NULL,
          tutorial TEXT NOT NULL CHECK(tutorial IN ('play','skip')),
          created INTEGER NOT NULL);
          CREATE TABLE IF NOT EXISTS tickets(
          hash BLOB PRIMARY KEY, account_id INTEGER NOT NULL REFERENCES accounts(id),
          expires INTEGER NOT NULL);
          CREATE INDEX IF NOT EXISTS tickets_expiry ON tickets(expires);",
        )?;
        Ok(store)
    }
    fn connect(&self) -> Result<Connection> {
        let db = Connection::open(self.root.join("accounts.sqlite3"))?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "foreign_keys", true)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "FULL")?;
        Ok(db)
    }
    pub fn normalize(name: &str) -> Result<(String, String)> {
        let display = name.trim();
        ensure!(
            !display.is_empty()
                && display.len() <= 32
                && display
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')),
            "Use 1-32 ASCII letters, numbers, dots, underscores or hyphens for the username"
        );
        Ok((display.to_owned(), display.to_ascii_lowercase()))
    }
    pub fn parse_native_username(userid: &str) -> Result<(String, TutorialMode)> {
        if let Some(rest) = userid.strip_prefix("QY1|") {
            let (mode, username) = rest
                .split_once('|')
                .context("Invalid local login extension")?;
            let mode = parse_mode(mode)?;
            let (display, _) = Self::normalize(username)?;
            Ok((display, mode))
        } else {
            let (display, _) = Self::normalize(userid)?;
            Ok((display, TutorialMode::Play))
        }
    }
    pub fn profile_path(&self, account: &Account) -> PathBuf {
        // User input is never used in a filesystem path.
        self.root
            .join("profiles")
            .join(format!("{}.sqlite3", account.id))
    }
    pub fn login(&self, username: &str, password: &str, tutorial: TutorialMode) -> Result<Login> {
        let (display, canonical) = Self::normalize(username)?;
        ensure!(
            !password.is_empty() && password.len() <= 128,
            "Password must contain 1-128 bytes"
        );
        let mut db = self.connect()?;
        let stored: Option<(i64, String, String, String)> = db
            .query_row(
                "SELECT id,username,password_hash,tutorial FROM accounts WHERE canonical=?1",
                [&canonical],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let (account, created) = if let Some((id, name, hash, mode)) = stored {
            let parsed = PasswordHash::new(&hash)
                .map_err(|_| anyhow::anyhow!("Stored password hash is invalid"))?;
            ensure!(
                Argon2::default()
                    .verify_password(password.as_bytes(), &parsed)
                    .is_ok(),
                "Username or password is incorrect"
            );
            (
                Account {
                    id,
                    username: name,
                    tutorial: parse_mode(&mode)?,
                    role_id: role_id(id)?,
                },
                false,
            )
        } else {
            let mut salt = [0u8; 16];
            getrandom::fill(&mut salt).map_err(|e| anyhow::anyhow!("Random source failed: {e}"))?;
            let salt = SaltString::encode_b64(&salt)
                .map_err(|e| anyhow::anyhow!("Salt encoding failed: {e}"))?;
            let hash = Argon2::default()
                .hash_password(password.as_bytes(), &salt)
                .map_err(|e| anyhow::anyhow!("Password hashing failed: {e}"))?
                .to_string();
            let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            // Competing registrations cannot replace the winning account or its password.
            let exists: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM accounts WHERE canonical=?1)",
                [&canonical],
                |r| r.get(0),
            )?;
            if exists {
                drop(tx);
                return self.login(username, password, tutorial);
            }
            tx.execute("INSERT INTO accounts(canonical,username,password_hash,tutorial,created) VALUES(?1,?2,?3,?4,?5)", params![canonical, display, hash, tutorial.text(), crate::now()])?;
            let id = tx.last_insert_rowid();
            let account = Account {
                id,
                username: display,
                tutorial,
                role_id: role_id(id)?,
            };
            // Commit ownership before creating the separate profile file. A crash
            // cannot leave an orphan profile whose ID is reused by another user.
            // Failed profile preparation is retried only after password verification.
            tx.commit()?;
            (account, true)
        };
        self.initialize_profile(&account)?;
        let mut raw = Zeroizing::new([0u8; 32]);
        getrandom::fill(raw.as_mut()).map_err(|e| anyhow::anyhow!("Random source failed: {e}"))?;
        let ticket = hex::encode(raw.as_ref());
        let digest = Sha256::digest(ticket.as_bytes());
        let expires_at = crate::now() + 600;
        let tx = db.transaction()?;
        tx.execute("DELETE FROM tickets WHERE expires<=?1", [crate::now()])?;
        tx.execute(
            "INSERT INTO tickets VALUES(?1,?2,?3)",
            params![digest.as_slice(), account.id, expires_at],
        )?;
        tx.commit()?;
        Ok(Login {
            account,
            created,
            ticket,
            expires_at,
        })
    }
    pub fn authenticate(&self, ticket: &str) -> Result<Account> {
        ensure!(
            ticket.len() == 64 && ticket.bytes().all(|v| v.is_ascii_hexdigit()),
            "Invalid login ticket"
        );
        let digest = Sha256::digest(ticket.as_bytes());
        let row: Option<(i64, String, String)> = self.connect()?.query_row(
            "SELECT a.id,a.username,a.tutorial FROM accounts a JOIN tickets t ON t.account_id=a.id WHERE t.hash=?1 AND t.expires>?2",
            params![digest.as_slice(), crate::now()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?;
        let (id, username, mode) = row.context("Login ticket is expired or unknown")?;
        Ok(Account {
            id,
            username,
            tutorial: parse_mode(&mode)?,
            role_id: role_id(id)?,
        })
    }
    pub fn revoke(&self, ticket: &str) -> Result<()> {
        let digest = Sha256::digest(ticket.as_bytes());
        self.connect()?
            .execute("DELETE FROM tickets WHERE hash=?1", [digest.as_slice()])?;
        Ok(())
    }
    /// Lists every registered account for the web GM console. Passwords are
    /// salted Argon2id hashes and are never included.
    pub fn list(&self) -> Result<Vec<AccountSummary>> {
        let db = self.connect()?;
        let mut statement =
            db.prepare("SELECT id,username,tutorial,created FROM accounts ORDER BY id")?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?;
        let mut accounts = Vec::new();
        for row in rows {
            let (id, username, mode, created) = row?;
            accounts.push(AccountSummary {
                id,
                username,
                tutorial: parse_mode(&mode)?,
                role_id: role_id(id)?,
                created,
            });
        }
        Ok(accounts)
    }
    /// Resolves an account by username without touching its password.
    pub fn find(&self, username: &str) -> Result<Account> {
        let (display, canonical) = Self::normalize(username)?;
        let row: Option<(i64, String, String)> = self
            .connect()?
            .query_row(
                "SELECT id,username,tutorial FROM accounts WHERE canonical=?1",
                [&canonical],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (id, name, mode) = row.with_context(|| format!("Account {display} does not exist"))?;
        Ok(Account {
            id,
            username: name,
            tutorial: parse_mode(&mode)?,
            role_id: role_id(id)?,
        })
    }
    /// Marks a game-gateway binding as online. Repeat bindings for the same
    /// account (resume windows) keep a reference count.
    pub fn register_online(&self, account_id: i64, username: &str) {
        if let Ok(mut all) = self.online.lock() {
            let entry = all
                .entry(account_id)
                .or_insert((username.to_owned(), crate::now(), 0));
            entry.0 = username.to_owned();
            entry.2 = entry.2.saturating_add(1);
        }
    }
    pub fn unregister_online(&self, account_id: i64) {
        if let Ok(mut all) = self.online.lock()
            && let Some(state) = all.get_mut(&account_id)
        {
            state.2 = state.2.saturating_sub(1);
            if state.2 == 0 {
                all.remove(&account_id);
            }
        }
    }
    pub fn online(&self) -> Vec<OnlineAccount> {
        match self.online.lock() {
            Ok(all) => {
                let mut list = all
                    .iter()
                    .map(|(id, (username, since, _))| OnlineAccount {
                        id: *id,
                        username: username.clone(),
                        role_id: role_id(*id).unwrap_or(*id),
                        since: *since,
                    })
                    .collect::<Vec<_>>();
                list.sort_by_key(|a| a.id);
                list
            }
            Err(_) => Vec::new(),
        }
    }
    pub fn inspect(&self, account: &Account) -> Result<serde_json::Value> {
        let db = self.profile(account)?;
        let map: i64 = db.query_row(
            "SELECT map FROM qy_player WHERE id=?1",
            [account.role_id],
            |r| r.get(0),
        )?;
        Ok(
            serde_json::json!({"account":account,"map_id":map,"migration_stage":"accounts_and_protocol","gameplay_ready":false}),
        )
    }
    pub fn profile(&self, account: &Account) -> Result<Connection> {
        let db = Connection::open(self.profile_path(account))?;
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "foreign_keys", true)?;
        Ok(db)
    }
    fn initialize_profile(&self, account: &Account) -> Result<()> {
        let mut db = self.profile(account)?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "FULL")?;
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        ensure!(version <= 12, "Profile schema is newer than this runtime");
        if version == 12 {
            let existing: Option<(i64, String)> = db
                .query_row("SELECT account,tutorial FROM qy_account_seed", [], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })
                .optional()?;
            if let Some((id, mode)) = existing {
                ensure!(
                    id == account.id && mode == account.tutorial.text(),
                    "Profile ownership or tutorial mode does not match"
                );
                let present: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM qy_player WHERE id=?1)",
                    [account.role_id],
                    |r| r.get(0),
                )?;
                ensure!(present, "Profile player row is missing");
                // Additive migrations for tables introduced after profile schema v12.
                let tx = db.transaction()?;
                tx.execute_batch(
                    "CREATE TABLE IF NOT EXISTS qy_collection (role INTEGER NOT NULL REFERENCES qy_player(id), uniq_id INTEGER NOT NULL CHECK(uniq_id BETWEEN 1 AND 4294967295), status INTEGER NOT NULL CHECK(status IN (0,1,2,3)), PRIMARY KEY(role,uniq_id));
CREATE TABLE IF NOT EXISTS qy_affinity_memoir (role INTEGER NOT NULL REFERENCES qy_player(id), char_uid INTEGER NOT NULL REFERENCES qy_character(instance), id INTEGER NOT NULL CHECK(id BETWEEN 1 AND 4294967295), event_type INTEGER NOT NULL CHECK(event_type BETWEEN 1 AND 4294967295), param INTEGER NOT NULL CHECK(param BETWEEN 0 AND 4294967295), create_ts INTEGER NOT NULL CHECK(create_ts BETWEEN 0 AND 4294967295), companion_days INTEGER NOT NULL CHECK(companion_days BETWEEN 0 AND 4294967295), is_favorite INTEGER NOT NULL DEFAULT 0 CHECK(is_favorite IN (0,1)), is_read INTEGER NOT NULL DEFAULT 0 CHECK(is_read IN (0,1)), PRIMARY KEY(role,char_uid,id));
CREATE UNIQUE INDEX IF NOT EXISTS qy_affinity_memoir_once ON qy_affinity_memoir(role,char_uid,event_type,param);
CREATE TABLE IF NOT EXISTS qy_affinity_event_limit (role INTEGER NOT NULL REFERENCES qy_player(id), char_uid INTEGER NOT NULL REFERENCES qy_character(instance), event_type INTEGER NOT NULL, period TEXT NOT NULL, used INTEGER NOT NULL CHECK(used>=0), PRIMARY KEY(role,char_uid,event_type,period));
CREATE TABLE IF NOT EXISTS qy_affinity_event_day (role INTEGER NOT NULL REFERENCES qy_player(id), day TEXT NOT NULL CHECK(length(day)=10), exp INTEGER NOT NULL CHECK(exp>=0), PRIMARY KEY(role,day));
CREATE TABLE IF NOT EXISTS qy_affinity_invite_day (role INTEGER PRIMARY KEY REFERENCES qy_player(id), day TEXT NOT NULL CHECK(length(day)=10), used INTEGER NOT NULL CHECK(used BETWEEN 0 AND 100));
CREATE TABLE IF NOT EXISTS qy_affinity_rollback (role INTEGER PRIMARY KEY REFERENCES qy_player(id), ts INTEGER NOT NULL CHECK(ts>=0));
CREATE TABLE IF NOT EXISTS qy_follow_channel (role INTEGER NOT NULL REFERENCES qy_player(id), id INTEGER NOT NULL CHECK(id>0), PRIMARY KEY(role,id));
CREATE TABLE IF NOT EXISTS qy_follow_reward (role INTEGER NOT NULL REFERENCES qy_player(id), id INTEGER NOT NULL CHECK(id>0), PRIMARY KEY(role,id));
CREATE TABLE IF NOT EXISTS qy_collection_dynamic (role INTEGER NOT NULL REFERENCES qy_player(id), uniq_id INTEGER NOT NULL CHECK(uniq_id BETWEEN 1000000000 AND 4294967295), cfg_id INTEGER NOT NULL CHECK(cfg_id>0), parent_uid INTEGER NOT NULL CHECK(parent_uid>0), block_id INTEGER NOT NULL, x INTEGER NOT NULL CHECK(abs(x)<=10000000), y INTEGER NOT NULL CHECK(abs(y)<=10000000), z INTEGER NOT NULL CHECK(abs(z)<=10000000), pitch INTEGER NOT NULL CHECK(abs(pitch)<=360), yaw INTEGER NOT NULL CHECK(abs(yaw)<=360), roll INTEGER NOT NULL CHECK(abs(roll)<=360), status INTEGER NOT NULL CHECK(status IN (0,1,2,3)), status_time INTEGER NOT NULL, from_type INTEGER NOT NULL, from_id INTEGER NOT NULL, fx INTEGER NOT NULL CHECK(abs(fx)<=10000000), fy INTEGER NOT NULL CHECK(abs(fy)<=10000000), fz INTEGER NOT NULL CHECK(abs(fz)<=10000000), PRIMARY KEY(role,uniq_id));\nCREATE TABLE IF NOT EXISTS qy_buff (role INTEGER NOT NULL REFERENCES qy_player(id), buff INTEGER NOT NULL CHECK(buff>0), attach_time INTEGER NOT NULL CHECK(attach_time>=0), left_time INTEGER NOT NULL CHECK(left_time>=-1), left_battle INTEGER NOT NULL CHECK(left_battle>=-1), PRIMARY KEY(role,buff));
CREATE TABLE IF NOT EXISTS qy_dungeon_finish (role INTEGER NOT NULL REFERENCES qy_player(id), dungeon INTEGER NOT NULL CHECK(dungeon>0), count INTEGER NOT NULL CHECK(count>=0), PRIMARY KEY(role,dungeon));
CREATE TABLE IF NOT EXISTS qy_dungeon_type_count (role INTEGER NOT NULL REFERENCES qy_player(id), type INTEGER NOT NULL CHECK(type>0), period TEXT NOT NULL CHECK(length(period)=8), count INTEGER NOT NULL CHECK(count>=0), PRIMARY KEY(role,type,period));
CREATE TABLE IF NOT EXISTS qy_dungeon_group (role INTEGER NOT NULL REFERENCES qy_player(id), group_id INTEGER NOT NULL CHECK(group_id>0), state INTEGER NOT NULL CHECK(state IN (1,2)), PRIMARY KEY(role,group_id));
CREATE TABLE IF NOT EXISTS qy_dungeon_active (role INTEGER PRIMARY KEY REFERENCES qy_player(id), dungeon INTEGER NOT NULL CHECK(dungeon>0), drop_id INTEGER NOT NULL CHECK(drop_id>=0), continuous INTEGER NOT NULL CHECK(continuous BETWEEN 1 AND 100), battle_progress INTEGER NOT NULL CHECK(battle_progress>=0), play_id INTEGER NOT NULL CHECK(play_id BETWEEN 0 AND 4294967295), started INTEGER NOT NULL CHECK(started>=0));
CREATE TABLE IF NOT EXISTS qy_dungeon_select (role INTEGER NOT NULL REFERENCES qy_player(id), dungeon INTEGER NOT NULL CHECK(dungeon>0), drop_id INTEGER NOT NULL CHECK(drop_id>=0), continuous INTEGER NOT NULL CHECK(continuous BETWEEN 1 AND 100), PRIMARY KEY(role,dungeon));
CREATE TABLE IF NOT EXISTS qy_abyss_active (role INTEGER PRIMARY KEY REFERENCES qy_player(id), abyss INTEGER NOT NULL CHECK(abyss>0), layer INTEGER NOT NULL CHECK(layer>0), room INTEGER NOT NULL CHECK(room>=1), play_id INTEGER NOT NULL CHECK(play_id BETWEEN 1 AND 4294967295));
CREATE TABLE IF NOT EXISTS qy_abyss_room (role INTEGER NOT NULL REFERENCES qy_player(id), abyss INTEGER NOT NULL CHECK(abyss>0), layer INTEGER NOT NULL CHECK(layer>0), room_index INTEGER NOT NULL CHECK(room_index>=1), finish_time INTEGER NOT NULL CHECK(finish_time BETWEEN 0 AND 86400000), PRIMARY KEY(role,abyss,layer,room_index));
CREATE TABLE IF NOT EXISTS qy_abyss_clear (role INTEGER NOT NULL REFERENCES qy_player(id), abyss INTEGER NOT NULL CHECK(abyss>0), layer INTEGER NOT NULL CHECK(layer>0), star INTEGER NOT NULL CHECK(star BETWEEN 0 AND 3), passed INTEGER NOT NULL CHECK(passed IN (0,1)), PRIMARY KEY(role,abyss,layer));
CREATE TABLE IF NOT EXISTS qy_abyss_award (role INTEGER NOT NULL REFERENCES qy_player(id), abyss INTEGER NOT NULL CHECK(abyss>0), star_awarded INTEGER NOT NULL CHECK(star_awarded BETWEEN 0 AND 1000), PRIMARY KEY(role,abyss));
CREATE TABLE IF NOT EXISTS qy_wanted_entry (role INTEGER NOT NULL REFERENCES qy_player(id), entry INTEGER NOT NULL CHECK(entry>0), poster INTEGER NOT NULL CHECK(poster>0), entered INTEGER NOT NULL CHECK(entered>=0), count INTEGER NOT NULL DEFAULT 0 CHECK(count>=0), PRIMARY KEY(role,entry));
CREATE TABLE IF NOT EXISTS qy_wanted_state (role INTEGER PRIMARY KEY REFERENCES qy_player(id), entry INTEGER NOT NULL CHECK(entry>0), poster INTEGER NOT NULL CHECK(poster>0), map INTEGER NOT NULL CHECK(map>0), play_id INTEGER NOT NULL CHECK(play_id BETWEEN 1 AND 4294967295));
CREATE TABLE IF NOT EXISTS qy_wanted_switch (role INTEGER NOT NULL REFERENCES qy_player(id), id INTEGER NOT NULL CHECK(id>0), value INTEGER NOT NULL CHECK(value BETWEEN 0 AND 4294967295), PRIMARY KEY(role,id));
CREATE TABLE IF NOT EXISTS qy_wanted_talent (role INTEGER NOT NULL REFERENCES qy_player(id), tree INTEGER NOT NULL CHECK(tree>0), earned INTEGER NOT NULL DEFAULT 0 CHECK(earned>=0), used INTEGER NOT NULL DEFAULT 0 CHECK(used>=0), PRIMARY KEY(role,tree));
CREATE TABLE IF NOT EXISTS qy_wanted_talent_node (role INTEGER NOT NULL REFERENCES qy_player(id), tree INTEGER NOT NULL CHECK(tree>0), node INTEGER NOT NULL CHECK(node>0), PRIMARY KEY(role,node));
CREATE TABLE IF NOT EXISTS qy_wanted_credit (role INTEGER NOT NULL REFERENCES qy_player(id), week TEXT NOT NULL CHECK(length(week)=8), credit INTEGER NOT NULL CHECK(credit>=0), PRIMARY KEY(role,week));
CREATE TABLE IF NOT EXISTS qy_wanted_credit_claim (role INTEGER NOT NULL REFERENCES qy_player(id), week TEXT NOT NULL CHECK(length(week)=8), award INTEGER NOT NULL CHECK(award>0), PRIMARY KEY(role,week,award));
CREATE TABLE IF NOT EXISTS qy_wanted_gem (role INTEGER NOT NULL REFERENCES qy_player(id), gem INTEGER NOT NULL CHECK(gem>0), level INTEGER NOT NULL CHECK(level>0), PRIMARY KEY(role,gem));
CREATE TABLE IF NOT EXISTS qy_wanted_flags (role INTEGER PRIMARY KEY REFERENCES qy_player(id), gem_auto_off INTEGER NOT NULL DEFAULT 0 CHECK(gem_auto_off IN (0,1)));
CREATE TABLE IF NOT EXISTS qy_wanted_choose_drop (role INTEGER NOT NULL REFERENCES qy_player(id), entry INTEGER NOT NULL CHECK(entry>0), indexes TEXT NOT NULL, PRIMARY KEY(role,entry));
CREATE TABLE IF NOT EXISTS qy_wanted_run (role INTEGER PRIMARY KEY REFERENCES qy_player(id), entry INTEGER NOT NULL CHECK(entry>0), poster INTEGER NOT NULL CHECK(poster>0), route INTEGER NOT NULL CHECK(route>=0), map INTEGER NOT NULL CHECK(map>0), play_id INTEGER NOT NULL CHECK(play_id BETWEEN 1 AND 4294967295), step INTEGER NOT NULL CHECK(step>=1), status INTEGER NOT NULL CHECK(status IN (0,1)), event_id INTEGER NOT NULL CHECK(event_id>=0), unlimited INTEGER NOT NULL CHECK(unlimited>=0), revive_count INTEGER NOT NULL CHECK(revive_count>=0), reset_id INTEGER NOT NULL CHECK(reset_id>=0), reset_pos TEXT NOT NULL DEFAULT '{}', reset_rot TEXT NOT NULL DEFAULT '{}', history TEXT NOT NULL DEFAULT '[]', npcs TEXT NOT NULL DEFAULT '[]', coins INTEGER NOT NULL CHECK(coins>=0), coins_total INTEGER NOT NULL CHECK(coins_total>=0));
CREATE TABLE IF NOT EXISTS qy_wanted_adventure (role INTEGER NOT NULL REFERENCES qy_player(id), adventure INTEGER NOT NULL CHECK(adventure>0), content_id INTEGER NOT NULL CHECK(content_id>=0), dialog_id INTEGER NOT NULL CHECK(dialog_id>=0), option_result INTEGER NOT NULL, PRIMARY KEY(role,adventure));
CREATE TABLE IF NOT EXISTS qy_wanted_shop (role INTEGER NOT NULL REFERENCES qy_player(id), shop INTEGER NOT NULL CHECK(shop>0), goods INTEGER NOT NULL CHECK(goods>0), count INTEGER NOT NULL CHECK(count>0), PRIMARY KEY(role,shop,goods));
CREATE TABLE IF NOT EXISTS qy_wanted_bp (role INTEGER NOT NULL REFERENCES qy_player(id), season INTEGER NOT NULL CHECK(season>0), score INTEGER NOT NULL CHECK(score>=0), PRIMARY KEY(role,season));
CREATE TABLE IF NOT EXISTS qy_lock_picking (role INTEGER PRIMARY KEY REFERENCES qy_player(id), level INTEGER NOT NULL DEFAULT 1 CHECK(level>=1), exp INTEGER NOT NULL DEFAULT 0 CHECK(exp>=0), pin_quality INTEGER NOT NULL DEFAULT 1 CHECK(pin_quality>0), pin_count INTEGER NOT NULL DEFAULT 0 CHECK(pin_count>=0), pin_durability INTEGER NOT NULL DEFAULT 0 CHECK(pin_durability>=0), recover_at INTEGER NOT NULL DEFAULT 0 CHECK(recover_at>=0));",
                )?;
                self.seeds.migrate_v12(&tx, account)?;
                tx.commit()?;
                return Ok(());
            }
        }
        let tx = db.transaction()?;
        tx.execute_batch(&self.schema)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS qy_account_seed(account INTEGER PRIMARY KEY, tutorial TEXT NOT NULL);")?;
        let existing: Option<(i64, String)> = tx
            .query_row("SELECT account,tutorial FROM qy_account_seed", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        if let Some((id, mode)) = existing {
            ensure!(
                id == account.id && mode == account.tutorial.text(),
                "Profile ownership or tutorial mode does not match"
            );
        } else {
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM qy_player", [], |r| r.get(0))?;
            ensure!(
                count == 0,
                "Refusing to adopt a pre-existing unowned profile"
            );
            let map = self.seeds.map(account.tutorial)?;
            tx.execute(
                "INSERT INTO qy_player VALUES(?1,?2,?3,?4)",
                params![
                    account.role_id,
                    account.username.as_bytes(),
                    b"Qyokala".as_slice(),
                    map
                ],
            )?;
            self.seeds.seed(&tx, account)?;
            tx.execute(
                "INSERT INTO qy_account_seed VALUES(?1,?2)",
                params![account.id, account.tutorial.text()],
            )?;
        }
        tx.pragma_update(None, "user_version", 12)?;
        tx.commit()?;
        Ok(())
    }
}
fn role_id(id: i64) -> Result<i64> {
    id.checked_add(10000)
        .context("Account ID exceeds role range")
}
fn parse_mode(mode: &str) -> Result<TutorialMode> {
    match mode {
        "play" => Ok(TutorialMode::Play),
        "skip" => Ok(TutorialMode::Skip),
        _ => bail!("Stored tutorial mode is invalid"),
    }
}
