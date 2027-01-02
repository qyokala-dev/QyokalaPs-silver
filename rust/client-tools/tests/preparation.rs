use anyhow::Result;
use qyokala_client_tools::{BuildIdentity, ContentPreparer, hash, natural_path};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    cmp::Ordering,
    fs,
    path::{Path, PathBuf},
};

struct Fixture {
    root: tempfile::TempDir,
    install: PathBuf,
    keyring: PathBuf,
    tool: ContentPreparer,
    archives: Vec<PathBuf>,
}
impl Fixture {
    fn new() -> Result<Self> {
        let root = tempfile::tempdir()?;
        let install = root.path().join("game");
        let binary = install.join("SilverPalace/Binaries/Win64");
        fs::create_dir_all(&binary)?;
        let exe = binary.join("SyntheticGame.exe");
        let base = binary.join("SyntheticBase.dll");
        fs::write(&exe, "synthetic test executable")?;
        fs::write(&base, "synthetic test library")?;
        let tool = ContentPreparer(BuildIdentity {
            executable: "SyntheticGame.exe".into(),
            executable_sha256: hash(&exe)?,
            base_library: "SyntheticBase.dll".into(),
            base_library_sha256: hash(&base)?,
        });
        let keyring = root.path().join("private.json");
        fs::write(
            &keyring,
            serde_json::to_vec(&json!({"resource_aes_dynamic":[key_row()]}))?,
        )?;
        let mut archives = Vec::new();
        for (relative, dynamic) in [
            ("SilverPalace/Content/Paks/base2.pak", false),
            (
                "SilverPalace/Saved/PersistentDownloadDir/Paks/update2.pak",
                true,
            ),
            (
                "SilverPalace/Saved/PersistentDownloadDir/Paks/update10.pak",
                true,
            ),
        ] {
            let path = install.join(relative);
            fs::create_dir_all(path.parent().unwrap())?;
            let mut data = vec![0; 300];
            if dynamic {
                data[79..95].copy_from_slice(&(1u8..=16).collect::<Vec<_>>());
            }
            data[96..100].copy_from_slice(&0x5a6f12e1u32.to_le_bytes());
            data[100..104].copy_from_slice(&11u32.to_le_bytes());
            fs::write(&path, data)?;
            archives.push(path);
        }
        Ok(Self {
            root,
            install,
            keyring,
            tool,
            archives,
        })
    }
    fn output(&self) -> PathBuf {
        self.root.path().join("package")
    }
    fn row(&self) -> Result<String> {
        Ok(format!(
            "SilverPalace/Saved/PersistentDownloadDir/Paks/update2.pak\t300\t{}",
            hash(&self.archives[1])?
        ))
    }
}
fn key_row() -> serde_json::Value {
    let key = (1u8..=32).collect::<Vec<_>>();
    json!({"guid_raw_hex":hex::encode((1u8..=16).collect::<Vec<_>>()),"aes256_hex":hex::encode(&key),"key_sha256":hex::encode(Sha256::digest(key))})
}

#[test]
fn bundled_identity_and_synthetic_archive_preparation_match_native_format() -> Result<()> {
    let identity = BuildIdentity::bundled()?;
    assert_eq!(identity.executable, "SilverPalaceClient-Win64-Shipping.exe");
    assert_eq!(
        identity.executable_sha256,
        "a100d60c3fd46452060778bcb6931c290382a3a83080717ee4e717eebcda0b45"
    );
    let env = Fixture::new()?;
    let before = env
        .archives
        .iter()
        .map(|p| hash(p))
        .collect::<Result<Vec<_>>>()?;
    let result = env
        .tool
        .resources(&env.install, &env.keyring, &env.output())?;
    assert_eq!(
        (
            result.archives,
            result.dynamic_keys,
            result.copied_resource_bytes
        ),
        (3, 1, 0)
    );
    let manifest = fs::read_to_string(env.output().join("Qyokala.InstalledContent.tsv"))?;
    let rows = manifest
        .lines()
        .filter(|s| !s.starts_with('#'))
        .collect::<Vec<_>>();
    assert!(rows[0].contains("base2.pak"));
    assert!(rows[1].contains("update2.pak"));
    assert!(rows[2].contains("update10.pak"));
    let fields = rows[1].split('\t').collect::<Vec<_>>();
    assert_eq!(fields.len(), 4);
    assert_eq!(fields[1], "300");
    assert_eq!(fields[2], before[1]);
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        assert_eq!(
            fields[3].parse::<u64>()?,
            fs::metadata(&env.archives[1])?.last_write_time()
        );
    }
    let keys = fs::read_to_string(env.output().join("Qyokala.ResourceKeys.tsv"))?;
    assert_eq!(
        keys.lines().find(|s| !s.starts_with('#')).unwrap(),
        "04030201080706050C0B0A09100F0E0D\tAQIDBAUGBwgJCgsMDQ4PEBESExQVFhcYGRobHB0eHyA="
    );
    assert_eq!(
        env.archives
            .iter()
            .map(|p| hash(p))
            .collect::<Result<Vec<_>>>()?,
        before
    );
    Ok(())
}
#[test]
fn installed_manifest_check_only_and_failed_checks_preserve_inputs() -> Result<()> {
    let env = Fixture::new()?;
    let output = env.root.path().join("checked.tsv");
    let row = env.row()?;
    assert_eq!(env.tool.installed(&env.install, &row, &output, true)?, 1);
    assert!(!output.exists());
    assert_eq!(env.tool.installed(&env.install, &row, &output, false)?, 1);
    let before = fs::read(&output)?;
    for bad in [
        format!("{row}\n{row}"),
        format!("../escape.pak\t300\t{}", "0".repeat(64)),
        format!(
            "SilverPalace/Saved/PersistentDownloadDir/Paks/update2.pak\t300\t{}",
            "0".repeat(64)
        ),
    ] {
        assert!(
            env.tool
                .installed(&env.install, &bad, &output, false)
                .is_err()
        );
        assert_eq!(fs::read(&output)?, before);
    }
    assert!(
        env.tool
            .installed(
                &env.install,
                &row,
                &env.install.join("forbidden.tsv"),
                false
            )
            .is_err()
    );
    assert!(!env.install.join("forbidden.tsv").exists());
    assert_eq!(natural_path("chunk2.pak", "chunk10.pak"), Ordering::Less);
    assert_eq!(natural_path("chunk0002.pak", "chunk2.pak"), Ordering::Equal);
    Ok(())
}
#[test]
fn invalid_keys_archives_and_build_never_publish_partial_validation_results() -> Result<()> {
    let env = Fixture::new()?;
    env.tool
        .resources(&env.install, &env.keyring, &env.output())?;
    let before = fs::read(env.output().join("Qyokala.ResourceKeys.tsv"))?;
    let mut wrong = key_row();
    wrong["key_sha256"] = json!("0".repeat(64));
    for bad in [
        json!({"resource_aes_dynamic":[key_row(),key_row()]}),
        json!({"resource_aes_dynamic":[wrong]}),
        json!({"resource_aes_dynamic":[42]}),
        json!({"resource_aes_dynamic":[]}),
    ] {
        fs::write(&env.keyring, serde_json::to_vec(&bad)?)?;
        assert!(
            env.tool
                .resources(&env.install, &env.keyring, &env.output())
                .is_err()
        );
        assert_eq!(
            fs::read(env.output().join("Qyokala.ResourceKeys.tsv"))?,
            before
        );
    }
    fs::write(
        &env.keyring,
        serde_json::to_vec(&json!({"resource_aes_dynamic":[key_row()]}))?,
    )?;
    let mut data = fs::read(&env.archives[2])?;
    data[100] = 0;
    fs::write(&env.archives[2], data)?;
    assert!(
        env.tool
            .resources(&env.install, &env.keyring, &env.output())
            .is_err()
    );
    assert_eq!(
        fs::read(env.output().join("Qyokala.ResourceKeys.tsv"))?,
        before
    );
    assert!(
        env.tool
            .resources(&env.install, &env.keyring, &env.install.join("forbidden"))
            .is_err()
    );
    assert!(!env.install.join("forbidden").exists());
    fs::write(
        env.install
            .join("SilverPalace/Binaries/Win64/SyntheticGame.exe"),
        "changed",
    )?;
    assert!(
        env.tool
            .installed(&env.install, &env.row()?, Path::new("unused.tsv"), true)
            .is_err()
    );
    Ok(())
}

#[test]
fn refresh_installed_content_drops_removed_archives_and_updates_the_report() -> Result<()> {
    use qyokala_client_tools::launcher::refresh_installed_content;
    let root = tempfile::tempdir()?;
    let install = root.path().join("game");
    let bridge = root.path().join("bridge");
    fs::create_dir_all(install.join("SilverPalace/Content/Paks"))?;
    fs::create_dir_all(&bridge)?;
    let kept = install.join("SilverPalace/Content/Paks/pakchunk0-Project-WindowsClient.pak");
    fs::write(&kept, "synthetic archive")?;
    let kept_relative = "SilverPalace/Content/Paks/pakchunk0-Project-WindowsClient.pak";
    let removed_relative = "SilverPalace/Content/Paks/pakchunk1-Removed-WindowsClient.pak";
    let manifest = bridge.join("Qyokala.InstalledContent.tsv");
    let stamp: u64 = 132222816000000000;
    fs::write(
        &manifest,
        format!(
            "# archives\n{kept_relative}\t16\t{}\t{stamp}\n{removed_relative}\t16\t{}\t{stamp}\n",
            "0".repeat(64),
            "1".repeat(64)
        ),
    )?;
    let report = bridge.join("Qyokala.ResourcePreparation.json");
    fs::write(
        &report,
        serde_json::to_string_pretty(&json!({
            "archives": 2,
            "build_executable_sha256": "0".repeat(64),
            "dynamic_keys": 0,
            "source_files": [
                {"relative": kept_relative, "size": 16, "last_write_filetime": stamp},
                {"relative": removed_relative, "size": 16, "last_write_filetime": stamp}
            ]
        }))?,
    )?;

    let (kept_count, refreshed, added, dropped) = refresh_installed_content(&install, &bridge)?;
    assert_eq!(kept_count, 1);
    assert_eq!(dropped, 1);
    assert_eq!(added, 0);
    assert_eq!(refreshed, 1, "a changed archive must be rehashed");

    let text = fs::read_to_string(&manifest)?;
    assert_eq!(
        text.lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .count(),
        1
    );
    assert!(text.contains(kept_relative));
    assert!(!text.contains(removed_relative));
    let row = text
        .lines()
        .find(|l| l.starts_with(kept_relative))
        .unwrap_or_default();
    let fields: Vec<&str> = row.split('\t').collect();
    assert_eq!(fields.len(), 4);
    assert_eq!(fields[1], fs::metadata(&kept)?.len().to_string());
    assert_eq!(fields[2], hash(&kept)?);
    assert_ne!(fields[3], stamp.to_string());

    let updated: serde_json::Value = serde_json::from_slice(&fs::read(&report)?)?;
    assert_eq!(updated["archives"], 1);
    assert_eq!(updated["source_files"].as_array().map(Vec::len), Some(1));
    assert_eq!(updated["source_files"][0]["sha256"], hash(&kept)?);

    // A newly downloaded archive with a zero GUID is added without a keyring.
    let added_path = install.join("SilverPalace/Content/Paks/pakchunk2-New-WindowsClient.pak");
    let mut pak = vec![0u8; 300];
    pak[79..95].copy_from_slice(&[0u8; 16]);
    pak[96..100].copy_from_slice(&0x5a6f12e1u32.to_le_bytes());
    pak[100..104].copy_from_slice(&11u32.to_le_bytes());
    fs::write(&added_path, &pak)?;
    let (kept_count, refreshed, added, dropped) = refresh_installed_content(&install, &bridge)?;
    assert_eq!((kept_count, refreshed, added, dropped), (1, 0, 1, 0));
    let text = fs::read_to_string(&manifest)?;
    assert!(text.contains("pakchunk2-New-WindowsClient.pak"));
    let updated: serde_json::Value = serde_json::from_slice(&fs::read(&report)?)?;
    assert_eq!(updated["archives"], 2);

    // An unknown dynamic GUID fails instead of publishing an unmountable manifest.
    let mut encrypted = pak.clone();
    encrypted[79..95].copy_from_slice(&(1u8..=16).collect::<Vec<_>>());
    let encrypted_path =
        install.join("SilverPalace/Content/Paks/pakchunk3-Encrypted-WindowsClient.pak");
    fs::write(&encrypted_path, &encrypted)?;
    let before = fs::read(&manifest)?;
    assert!(refresh_installed_content(&install, &bridge).is_err());
    assert_eq!(fs::read(&manifest)?, before);
    Ok(())
}
