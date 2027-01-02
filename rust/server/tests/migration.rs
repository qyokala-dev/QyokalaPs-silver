use anyhow::Result;
use http_body_util::BodyExt;
use http_body_util::Full;
use hyper::{Request, StatusCode, body::Bytes};
use qyokala_server::{
    accounts::{Accounts, TutorialMode},
    crypto::{Cipher, derive},
    http::App,
    protocol::{Catalog, Envelope, fields},
};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn store(dir: &tempfile::TempDir) -> Accounts {
    Accounts::open(dir.path(), root().join("server/schema.sql")).unwrap()
}
fn fixture() -> Value {
    serde_json::from_slice(&std::fs::read(root().join("tests/Fixtures/migration.json")).unwrap())
        .unwrap()
}

#[test]
fn crypto_matches_committed_reference() -> Result<()> {
    let f = fixture();
    let c = &f["crypto"];
    let raw = |key: &str| hex::decode(c[key].as_str().unwrap()).unwrap();
    let keys = derive(&raw("client_hello"), &raw("server_hello"), &raw("shared"))?;
    for (key, value) in [
        (keys.client_rx_tcp, "client_rx_tcp"),
        (keys.client_tx_tcp, "client_tx_tcp"),
        (keys.client_rx_udp, "client_rx_udp"),
        (keys.client_tx_udp, "client_tx_udp"),
    ] {
        assert_eq!(hex::encode(key), c[value]);
    }
    let sealed = raw("sealed");
    let mut read = Cipher::new(&keys.client_rx_tcp);
    let plain = read.open(sealed[0], &sealed[5..])?;
    assert_eq!(
        Cipher::new(&keys.client_rx_tcp).seal(sealed[0], &plain)?,
        sealed
    );
    assert!(read.open(sealed[0], &sealed[5..]).is_err());
    let mut tampered = sealed;
    *tampered.last_mut().unwrap() ^= 1;
    let mut read = Cipher::new(&keys.client_rx_tcp);
    assert!(read.open(tampered[0], &tampered[5..]).is_err());
    Ok(())
}
#[test]
fn every_committed_exchange_decodes_and_roundtrips() -> Result<()> {
    let catalog = Catalog::load(&root().join("server/protocol"))?;
    let f = fixture();
    let mut count = 0;
    for exchange in f["exchanges"].as_array().unwrap() {
        let mut wires = vec![exchange["request"].as_str().unwrap()];
        wires.extend(
            exchange["replies"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r.as_str().unwrap()),
        );
        for wire in wires {
            let envelope = Envelope::decode(&hex::decode(wire)?)?;
            let kind = catalog.command_type(envelope.command()?)?;
            let value = catalog.decode(kind, &envelope.body)?;
            let encoded = catalog.encode(kind, &value)?;
            assert_eq!(value, catalog.decode(kind, &encoded)?, "{kind}");
            count += 1;
        }
    }
    assert_eq!(f["exchanges"].as_array().unwrap().len(), 117);
    assert!(count > 200);
    Ok(())
}
#[test]
fn rejects_malformed_wire_and_schema() -> Result<()> {
    assert!(fields(&[0]).is_err());
    assert!(fields(&[10, 10, 0]).is_err());
    assert!(fields(&[8, 255, 255, 255, 255, 255, 255, 255, 255, 255, 2]).is_err());
    assert!(Envelope::decode(&[10, 0, 10, 0]).is_err());
    let catalog = Catalog::load(&root().join("server/protocol"))?;
    assert!(
        catalog
            .encode("msg.CS_Account_Login", &json!({"invented":1}))
            .is_err()
    );
    let kind = catalog.command_type(catalog.ids["CS_LOCATION_SYNC"])?;
    let first = catalog.encode(kind, &json!({"location":{"x":1}}))?;
    let second = catalog.encode(kind, &json!({"location":{"y":2}}))?;
    assert_eq!(
        catalog.decode(kind, &[first, second].concat())?,
        json!({"location":{"x":1,"y":2}})
    );
    Ok(())
}
#[test]
fn usernames_have_separate_saves_and_persist_tutorial_choice() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let store = store(&temp);
    let a = store.login("PlayerA", "correct horse", TutorialMode::Play)?;
    let b = store.login("PlayerB", "different password", TutorialMode::Skip)?;
    assert!(a.created && b.created);
    assert_ne!(a.account.id, b.account.id);
    assert_ne!(a.account.role_id, b.account.role_id);
    assert_ne!(
        store.profile_path(&a.account),
        store.profile_path(&b.account)
    );
    assert_eq!(store.inspect(&a.account)?["map_id"], 205001001001i64);
    assert_eq!(store.inspect(&b.account)?["map_id"], 100001001001i64);
    let a_db = store.profile(&a.account)?;
    let b_db = store.profile(&b.account)?;
    assert_eq!(
        a_db.query_row("SELECT count(*) FROM qy_guide_state", [], |r| r
            .get::<_, i64>(0))?,
        0
    );
    assert_eq!(
        b_db.query_row(
            "SELECT count(*) FROM qy_guide_state WHERE completed=1",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        343
    );
    assert_eq!(
        b_db.query_row(
            "SELECT count(*) FROM qy_unlock WHERE kind='graphic_guide'",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        110
    );
    assert_eq!(
        b_db.query_row(
            "SELECT count(*) FROM offline_quest WHERE finished=1",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        3
    );
    assert_eq!(
        b_db.query_row("SELECT task FROM offline_quest WHERE finished=0", [], |r| r
            .get::<_, i64>(0))?,
        11002
    );
    // Skip profiles receive the two skipped checkpoint rewards: currency rows
    // (coins and bound diamonds) plus the materials from both fixed drops.
    for (table, expected) in [
        ("qy_wallet", 2),
        ("qy_equipment", 0),
        ("qy_motive", 0),
        ("offline_inventory", 2),
    ] {
        assert_eq!(
            b_db.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r
                .get::<_, i64>(0))?,
            expected,
            "{table}"
        );
    }
    drop(a_db);
    drop(b_db);
    let db = store.profile(&a.account)?;
    db.execute(
        "INSERT INTO offline_inventory VALUES(?1,?2,?3)",
        rusqlite::params![a.account.role_id, 1234, 7],
    )?;
    let other = store.profile(&b.account)?;
    assert_eq!(
        other.query_row("SELECT count(*) FROM offline_inventory", [], |r| r
            .get::<_, i64>(0))?,
        2
    );
    drop(db);
    drop(other);
    drop(store);
    let reopened = Accounts::open(temp.path(), root().join("server/schema.sql"))?;
    let same = reopened.login(" playera ", "correct horse", TutorialMode::Skip)?;
    assert!(!same.created);
    assert_eq!(same.account, a.account);
    assert_eq!(
        reopened.profile(&same.account)?.query_row(
            "SELECT count FROM offline_inventory WHERE item=1234",
            [],
            |r| r.get::<_, i64>(0)
        )?,
        7
    );
    assert_eq!(reopened.authenticate(&same.ticket)?, a.account);
    reopened.revoke(&same.ticket)?;
    assert!(reopened.authenticate(&same.ticket).is_err());
    assert!(
        reopened
            .login("PlayerA", "wrong password", TutorialMode::Skip)
            .is_err()
    );
    assert!(Accounts::normalize("../../outside").is_err());
    assert!(Accounts::normalize(" ").is_err());
    let registry = rusqlite::Connection::open(temp.path().join("accounts.sqlite3"))?;
    let hash: String = registry.query_row(
        "SELECT password_hash FROM accounts WHERE id=?1",
        [a.account.id],
        |r| r.get(0),
    )?;
    assert!(hash.starts_with("$argon2id$"));
    assert!(!hash.contains("correct horse"));
    Ok(())
}
#[test]
fn native_username_extension_is_explicit_and_validated() -> Result<()> {
    assert_eq!(
        Accounts::parse_native_username("QY1|skip|qy")?,
        ("qy".to_owned(), TutorialMode::Skip)
    );
    assert_eq!(
        Accounts::parse_native_username("QY1|play|alice")?,
        ("alice".to_owned(), TutorialMode::Play)
    );
    assert_eq!(
        Accounts::parse_native_username("bob")?,
        ("bob".to_owned(), TutorialMode::Play)
    );
    for input in [
        "QY1|unknown|qy",
        "QY1|skip|..\\outside",
        "QY1|skip|a|b",
        "QY1|skip|",
        "",
    ] {
        assert!(Accounts::parse_native_username(input).is_err());
    }
    Ok(())
}
#[test]
fn concurrent_first_login_cannot_share_or_replace_an_account() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let store = Arc::new(store(&temp));
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let mut jobs = Vec::new();
    for (password, mode) in [
        ("first-password", TutorialMode::Play),
        ("second-password", TutorialMode::Skip),
    ] {
        let store = store.clone();
        let barrier = barrier.clone();
        jobs.push(std::thread::spawn(move || {
            barrier.wait();
            store.login("same-user", password, mode)
        }));
    }
    let result: Vec<_> = jobs.into_iter().map(|j| j.join().unwrap()).collect();
    assert_eq!(result.iter().filter(|r| r.is_ok()).count(), 1);
    let winner = result.into_iter().find_map(Result::ok).unwrap();
    let db = rusqlite::Connection::open(temp.path().join("accounts.sqlite3"))?;
    assert_eq!(
        db.query_row("SELECT count(*) FROM accounts", [], |r| r.get::<_, i64>(0))?,
        1
    );
    assert_eq!(store.authenticate(&winner.ticket)?, winner.account);
    Ok(())
}
#[tokio::test]
async fn http_login_has_one_start_action_and_private_cookie() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let app = App {
        experimental_gate: None,
        accounts: Arc::new(store(&temp)),
        content: None,
        icons_root: None,
        http_port: 31280,

        hash_capacity: Arc::new(tokio::sync::Semaphore::new(2)),
    };
    let page = app
        .clone()
        .handle(
            Request::builder()
                .header("host", "127.0.0.1:31280")
                .uri("/login")
                .body(request_body(""))?,
        )
        .await?;
    assert_eq!(page.status(), StatusCode::OK);
    let text = String::from_utf8(page.into_body().collect().await?.to_bytes().to_vec())?;
    assert_eq!(text.matches("type=\"submit\"").count(), 1);
    assert!(text.contains("Click Start"));
    assert!(text.contains("Skip all tutorials"));
    assert!(!text.contains("Offline Login") && !text.contains("Online Login"));
    let request = || {
        Request::builder()
            .header("host", "127.0.0.1:31280")
            .method("POST")
            .uri("/api/login")
            .header("content-type", "application/json")
            .body(request_body(
                json!({"username":"qy","password":"localpass","tutorial":"skip"}).to_string(),
            ))
            .unwrap()
    };
    let response = app.clone().handle(request()).await?;
    assert_eq!(response.status(), StatusCode::OK);
    let cookie = response.headers()["set-cookie"].to_str()?.to_owned();
    assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
    let body: Value = serde_json::from_slice(&response.into_body().collect().await?.to_bytes())?;
    assert!(body.get("ticket").is_none());
    assert_eq!(body["created"], true);
    assert_eq!(body["gameplay_ready"], false);
    let profile = app
        .clone()
        .handle(
            Request::builder()
                .header("host", "127.0.0.1:31280")
                .uri("/api/profile")
                .header("cookie", cookie.split(';').next().unwrap())
                .body(request_body(""))?,
        )
        .await?;
    assert_eq!(profile.status(), StatusCode::OK);
    let unauth = app
        .clone()
        .handle(
            Request::builder()
                .header("host", "127.0.0.1:31280")
                .uri("/api/profile")
                .body(request_body(""))?,
        )
        .await?;
    assert_eq!(unauth.status(), StatusCode::UNAUTHORIZED);
    let origin = app
        .clone()
        .handle(
            Request::builder()
                .header("host", "127.0.0.1:31280")
                .method("POST")
                .uri("/api/login")
                .header("origin", "https://elsewhere.example")
                .header("host", "127.0.0.1:31280")
                .header("content-type", "application/json")
                .body(request_body("{}"))?,
        )
        .await?;
    assert_eq!(origin.status(), StatusCode::FORBIDDEN);
    let not_ready = app
        .handle(
            Request::builder()
                .header("host", "127.0.0.1:31280")
                .uri("/server_info")
                .body(request_body(""))?,
        )
        .await?;
    assert_eq!(not_ready.status(), StatusCode::SERVICE_UNAVAILABLE);
    Ok(())
}

#[test]
fn existing_v12_profiles_receive_additive_collection_and_memoir_tables() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let accounts = store(&dir);
    let login = accounts.login("additive-tables", "test-password", TutorialMode::Skip)?;
    {
        let db = accounts.profile(&login.account)?;
        for table in [
            "qy_collection",
            "qy_affinity_memoir",
            "qy_affinity_event_limit",
            "qy_affinity_event_day",
        ] {
            db.execute(&format!("DROP TABLE IF EXISTS {table}"), [])?;
        }
        let version: i64 = db.pragma_query_value(None, "user_version", |r| r.get(0))?;
        assert_eq!(version, 12);
    }
    // Re-login opens the existing v12 profile and runs additive migrations without wiping progress.
    accounts.login("additive-tables", "test-password", TutorialMode::Skip)?;
    let db = accounts.profile(&login.account)?;
    for table in [
        "qy_collection",
        "qy_affinity_memoir",
        "qy_affinity_event_limit",
        "qy_affinity_event_day",
    ] {
        let present: bool = db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
            [table],
            |r| r.get(0),
        )?;
        assert!(present, "{table} missing after v12 migration");
    }
    Ok(())
}

#[test]
fn legacy_skip_ungranted_receipts_backfill_once_and_are_idempotent() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let accounts = store(&dir);
    let login = accounts.login("legacy-skip", "test-password", TutorialMode::Skip)?;
    {
        let db = accounts.profile(&login.account)?;
        db.execute(
            "UPDATE qy_reward_receipt SET detail='Local skip checkpoint; no quest reward imported or granted' WHERE source='quest:1:10001'",
            [],
        )?;
        db.execute(
            "DELETE FROM qy_reward_receipt WHERE source='quest:1:11001'",
            [],
        )?;
        db.execute("DELETE FROM offline_inventory", [])?;
        db.execute("UPDATE qy_wallet SET amount=0", [])?;
        db.execute("UPDATE qy_progression SET level=1, exp=0", [])?;
    }

    accounts.login("legacy-skip", "test-password", TutorialMode::Skip)?;
    let snapshot = |accounts: &Accounts| -> Result<(i64, i64, i64, i64, i64, i64)> {
        let db = accounts.profile(&login.account)?;
        let coin1: i64 = db.query_row("SELECT amount FROM qy_wallet WHERE type=1", [], |r| {
            r.get(0)
        })?;
        let coin3: i64 = db.query_row("SELECT amount FROM qy_wallet WHERE type=3", [], |r| {
            r.get(0)
        })?;
        let item_a: i64 = db.query_row(
            "SELECT COALESCE(SUM(count),0) FROM offline_inventory WHERE item=11201003",
            [],
            |r| r.get(0),
        )?;
        let item_b: i64 = db.query_row(
            "SELECT COALESCE(SUM(count),0) FROM offline_inventory WHERE item=12240001",
            [],
            |r| r.get(0),
        )?;
        let level: i64 = db.query_row("SELECT level FROM qy_progression", [], |r| r.get(0))?;
        let exp: i64 = db.query_row("SELECT exp FROM qy_progression", [], |r| r.get(0))?;
        Ok((coin1, coin3, item_a, item_b, level, exp))
    };

    let first = snapshot(&accounts)?;
    assert_eq!(first.0, 80000, "two skipped 40000 coin drops");
    assert_eq!(first.1, 100, "two skipped 50 bound-diamond drops");
    assert_eq!(first.2, 10, "two skipped 5x 11201003 drops");
    assert_eq!(first.3, 10, "two skipped 5x 12240001 drops");
    assert!(first.4 > 1, "team level increases from authored team exp");

    {
        let db = accounts.profile(&login.account)?;
        let details: Vec<String> = {
            let mut stmt = db
                .prepare("SELECT detail FROM qy_reward_receipt WHERE source IN ('quest:1:10001','quest:1:11001') ORDER BY source")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            let mut out = Vec::new();
            for r in rows {
                out.push(r?);
            }
            out
        };
        assert_eq!(details.len(), 2);
        for d in details {
            assert_eq!(d, "Local skip checkpoint; reward granted for skipped task");
        }
    }

    accounts.login("legacy-skip", "test-password", TutorialMode::Skip)?;
    assert_eq!(
        snapshot(&accounts)?,
        first,
        "second migration must not double-grant"
    );
    Ok(())
}

fn request_body(value: impl Into<Bytes>) -> Full<Bytes> {
    Full::new(value.into())
}
