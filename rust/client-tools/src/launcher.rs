use crate::{BuildIdentity, ContentPreparer, TEMPLATE};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Seek, SeekFrom, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub const DEFAULT_CONFIG_FILE: &str = "config.json";

fn default_server_executable() -> String {
    "qyokala-server.exe".into()
}
fn default_server_data() -> String {
    "server".into()
}
fn default_launch_mode() -> String {
    "game-userdir".into()
}
fn default_true() -> bool {
    true
}
fn default_http_port() -> u16 {
    31280
}
fn default_gate_port() -> u16 {
    31214
}
fn default_prepare_mode() -> String {
    "auto".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    #[serde(alias = "game_path", alias = "install_dir")]
    pub game_directory: String,
    #[serde(alias = "launcher_directory", alias = "launcher_dir")]
    pub launcher_path: String,
    #[serde(alias = "keyring")]
    pub keyring_path: String,
    pub private_user_directory: String,
    pub launch_mode: String,
    pub allow_elevation: bool,
    pub auto_start_server: bool,
    pub bridge_directory: String,
    pub server_executable: String,
    pub server_data_directory: String,
    pub server_state_directory: String,
    pub http_port: u16,
    pub gate_port: u16,
    pub manage_launcher_junction: bool,
    pub prepare_mode: String,
    pub allow_installed_fallback: bool,
    pub display_version: String,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            game_directory: String::new(),
            launcher_path: String::new(),
            keyring_path: String::new(),
            private_user_directory: String::new(),
            launch_mode: default_launch_mode(),
            allow_elevation: false,
            auto_start_server: true,
            bridge_directory: String::new(),
            server_executable: default_server_executable(),
            server_data_directory: default_server_data(),
            server_state_directory: String::new(),
            http_port: default_http_port(),
            gate_port: default_gate_port(),
            manage_launcher_junction: default_true(),
            prepare_mode: default_prepare_mode(),
            allow_installed_fallback: false,
            display_version: String::new(),
        }
    }
}

pub fn clean_path_text(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim();
    trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed).to_owned()
}

pub fn read_json_file<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = fs::read(path)
        .with_context(|| format!("无法读取 JSON 文件 / Cannot read JSON: {}", path.display()))?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    serde_json::from_slice(bytes).with_context(|| {
        format!(
            "JSON 格式错误或不是 UTF-8 编码 / Invalid JSON (save as UTF-8): {}",
            path.display()
        )
    })
}

pub fn write_json_file<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(value)? + "\n";
    fs::write(path, text)?;
    Ok(())
}

fn resolve_from(base: &Path, raw: &str) -> PathBuf {
    let cleaned = clean_path_text(raw);
    let path = PathBuf::from(&cleaned);
    if path.is_absolute() {
        path
    } else {
        base.join(path)
    }
}

fn is_launcher_version_dir(dir: &Path) -> bool {
    dir.join("SilverPalaceLauncherGlobal.exe").is_file() && dir.join("launcher_ipc.dll").is_file()
}

/// Resolve launcher_path from JSON (root folder, version folder, SilverPalaceLauncherGlobal.exe or Launcher.exe).
/// Returns the concrete version directory containing SilverPalaceLauncherGlobal.exe and launcher_ipc.dll.
pub fn resolve_launcher_version_dir(configured: &Path) -> Result<PathBuf> {
    ensure!(
        !configured.as_os_str().is_empty(),
        "启动器路径为空 / Launcher path is empty"
    );
    ensure!(
        configured.exists(),
        "启动器路径不存在 / Launcher path does not exist: {}",
        configured.display()
    );
    if configured.is_file() {
        if configured.file_name().is_some_and(|n| {
            n.to_string_lossy()
                .eq_ignore_ascii_case("SilverPalaceLauncherGlobal.exe")
        }) && let Some(parent) = configured.parent()
            && is_launcher_version_dir(parent)
        {
            return canonical_clean(parent);
        }
        if let Some(parent) = configured.parent() {
            return find_launcher_version_in_root(parent);
        }
    }
    if is_launcher_version_dir(configured) {
        return canonical_clean(configured);
    }
    find_launcher_version_in_root(configured)
}

fn find_launcher_version_in_root(root: &Path) -> Result<PathBuf> {
    if is_launcher_version_dir(root) {
        return canonical_clean(root);
    }
    let mut children = fs::read_dir(root)
        .with_context(|| {
            format!(
                "无法读取启动器目录 / Cannot list launcher dir: {}",
                root.display()
            )
        })?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect::<Vec<_>>();
    children.sort_by(|a, b| crate::natural_path(&a.to_string_lossy(), &b.to_string_lossy()));
    let mut matches = Vec::new();
    for child in children {
        if is_launcher_version_dir(&child) {
            let resolved = canonical_clean(&child)?;
            if !matches.contains(&resolved) {
                matches.push(resolved);
            }
        }
    }
    match matches.len() {
        1 => Ok(matches.remove(0)),
        0 => bail!(
            "启动器目录下未找到包含 SilverPalaceLauncherGlobal.exe 和 launcher_ipc.dll 的版本子目录 / No launcher version subfolder found under: {}",
            root.display()
        ),
        _ => bail!(
            "启动器目录下存在多个版本目录，请在 config.json 的 launcher_path 中指定具体版本目录 / Multiple launcher versions under {}; specify one version folder in launcher_path",
            root.display()
        ),
    }
}

fn canonical_clean(path: &Path) -> Result<PathBuf> {
    let canonical = fs::canonicalize(path)
        .with_context(|| format!("无法解析路径 / Cannot resolve path: {}", path.display()))?;
    Ok(PathBuf::from(clean_path_text(&canonical.to_string_lossy())))
}

/// Resolve game install root from JSON (install root, parent folder containing "Silver Palace", or exe path).
pub fn resolve_game_root(configured: &Path) -> Result<PathBuf> {
    ensure!(
        !configured.as_os_str().is_empty(),
        "游戏路径为空 / game_directory is empty in config.json"
    );
    ensure!(
        configured.exists(),
        "游戏路径不存在 / game_directory does not exist: {}",
        configured.display()
    );
    if configured.is_file() {
        let name = configured
            .file_name()
            .map(|s| s.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if name == "silverpalaceclient.exe" {
            let parent = configured.parent().context("游戏 exe 无上级目录")?;
            return validate_game_root(parent);
        }
        if name == "silverpalaceclient-win64-shipping.exe" {
            let root = configured
                .parent()
                .and_then(Path::parent)
                .and_then(Path::parent)
                .and_then(Path::parent)
                .context("Shipping exe 路径层级不正确")?;
            return validate_game_root(root);
        }
        if let Some(parent) = configured.parent() {
            return validate_game_root(parent);
        }
    }
    if is_game_root(configured) {
        return validate_game_root(configured);
    }
    if let Ok(entries) = fs::read_dir(configured) {
        let mut subdirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir() && is_game_root(p))
            .collect();
        subdirs.sort();
        if subdirs.len() == 1 {
            return validate_game_root(&subdirs[0]);
        }
    }
    bail!(
        "该目录不是游戏安装根目录（需包含 SilverPalaceClient.exe 和 SilverPalace/Binaries/Win64/...）/ Not a valid game install root: {}",
        configured.display()
    )
}

fn is_game_root(dir: &Path) -> bool {
    dir.join("SilverPalaceClient.exe").is_file()
        || dir
            .join("SilverPalace/Binaries/Win64/SilverPalaceClient-Win64-Shipping.exe")
            .is_file()
}

fn validate_game_root(dir: &Path) -> Result<PathBuf> {
    let root = canonical_clean(dir)?;
    ensure!(
        root.join("SilverPalace/Binaries/Win64/SilverPalaceClient-Win64-Shipping.exe")
            .is_file(),
        "缺少 SilverPalaceClient-Win64-Shipping.exe / Missing shipping executable under: {}",
        root.display()
    );
    Ok(root)
}

pub fn shipping_executable(install: &Path) -> PathBuf {
    install.join("SilverPalace/Binaries/Win64/SilverPalaceClient-Win64-Shipping.exe")
}

pub fn auto_detect_game_dir() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("SILVERPALACE_GAME") {
        let cleaned = clean_path_text(&value);
        if !cleaned.is_empty() {
            let p = PathBuf::from(&cleaned);
            if p.exists() {
                return Some(p);
            }
        }
    }
    for candidate in [
        r"G:\SilverPalaceGamesGlobal\Silver Palace",
        r"E:\SilverPalaceGamesGlobal\Silver Palace",
    ] {
        let p = PathBuf::from(candidate);
        if is_game_root(&p) {
            return Some(p);
        }
    }
    None
}

pub fn auto_detect_launcher_dir(game_root: Option<&Path>) -> Option<PathBuf> {
    if let Ok(value) = std::env::var("SILVERPALACE_LAUNCHER") {
        let cleaned = clean_path_text(&value);
        if !cleaned.is_empty() {
            let p = PathBuf::from(&cleaned);
            if p.exists() {
                return Some(p);
            }
        }
    }
    let mut candidates = Vec::new();
    if let Some(root) = game_root.and_then(|g| g.parent()) {
        candidates.push(root.join("SilverPalaceLauncherGlobal"));
        candidates.push(root.join("LauncherSDK"));
    }
    for candidate in [
        r"E:\SilverPalaceLauncherGlobal",
        r"G:\SilverPalaceLauncherGlobal",
        r"D:\SilverPalaceLauncherGlobal",
    ] {
        candidates.push(PathBuf::from(candidate));
    }
    candidates.into_iter().find(|p| {
        p.exists() && (is_launcher_version_dir(p) || find_launcher_version_in_root(p).is_ok())
    })
}

pub fn default_user_directory() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        PathBuf::from(local).join("QyokalaPS/UserData")
    } else {
        PathBuf::from("QyokalaUserData")
    }
}

pub fn path_within(child: &Path, parent: &Path) -> bool {
    let child_str = clean_path_text(&child.to_string_lossy()).to_ascii_lowercase();
    let parent_str = clean_path_text(&parent.to_string_lossy()).to_ascii_lowercase();
    child_str == parent_str
        || child_str
            .strip_prefix(&parent_str)
            .is_some_and(|rest| rest.starts_with('\\') || rest.starts_with('/'))
}

#[derive(Debug, Clone, Deserialize)]
struct PreparationReport {
    archives: usize,
    build_executable_sha256: String,
    source_files: Vec<SourceFileStamp>,
}

#[derive(Debug, Clone, Deserialize)]
struct SourceFileStamp {
    relative: String,
    size: u64,
    last_write_filetime: u64,
}

pub fn count_manifest_rows(path: &Path) -> usize {
    fs::read_to_string(path)
        .map(|text| {
            text.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && !l.starts_with('#'))
                .count()
        })
        .unwrap_or(0)
}

pub enum Freshness {
    Fresh,
    Missing(String),
    Stale(String),
}

fn file_stamp(path: &Path) -> Result<(u64, u64)> {
    let metadata = fs::metadata(path)?;
    #[cfg(windows)]
    let time = {
        use std::os::windows::fs::MetadataExt;
        metadata.last_write_time()
    };
    #[cfg(not(windows))]
    let time = {
        let d = metadata.modified()?.duration_since(std::time::UNIX_EPOCH)?;
        d.as_secs()
            .checked_add(11_644_473_600)
            .and_then(|n| n.checked_mul(10_000_000))
            .context("timestamp overflow")?
            + u64::from(d.subsec_nanos() / 100)
    };
    Ok((metadata.len(), time))
}

fn installed_archive_paths(install: &Path) -> Result<Vec<(String, PathBuf)>> {
    let mut rows = Vec::new();
    let mut pending = Vec::new();
    for relative_root in [
        "SilverPalace/Content/Paks",
        "SilverPalace/Saved/Paks",
        "SilverPalace/Saved/PersistentDownloadDir/Paks",
    ] {
        let root = install.join(relative_root);
        if root.is_dir() {
            pending.push((root, 0usize));
        }
    }
    let mut paths = Vec::new();
    while let Some((directory, depth)) = pending.pop() {
        ensure!(depth <= 32, "归档目录层级超过上限");
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push((path, depth + 1));
            } else if path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pak"))
            {
                paths.push(path);
            }
        }
    }
    paths.sort_by(|a, b| {
        crate::natural_path(&a.to_string_lossy(), &b.to_string_lossy()).then_with(|| a.cmp(b))
    });
    for path in paths {
        let relative = path
            .strip_prefix(install)?
            .to_string_lossy()
            .replace('\\', "/");
        rows.push((relative, path));
    }
    Ok(rows)
}

fn read_archive_key_guid(path: &Path) -> Result<String> {
    let size = fs::metadata(path)?.len();
    ensure!(size >= 221, "归档过小，缺少 PAK 页脚");
    let mut file = fs::File::open(path)?;
    file.seek(SeekFrom::End(-221))?;
    let mut footer = [0u8; 221];
    file.read_exact(&mut footer)?;
    let magic = u32::from_le_bytes(footer[17..21].try_into().unwrap());
    let version = u32::from_le_bytes(footer[21..25].try_into().unwrap());
    ensure!(
        magic == 0x5a6f12e1 && version == 11,
        "不支持的 PAK 页脚格式: {}",
        path.display()
    );
    let mut words = String::new();
    for chunk in footer[..16].chunks_exact(4) {
        words.push_str(&format!(
            "{:08X}",
            u32::from_le_bytes(chunk.try_into().unwrap())
        ));
    }
    Ok(words)
}

fn known_resource_guids(bridge_dir: &Path) -> Result<std::collections::HashSet<String>> {
    let keys_file = bridge_dir.join("Qyokala.ResourceKeys.tsv");
    let mut known = std::collections::HashSet::new();
    if !keys_file.is_file() {
        return Ok(known);
    }
    let text = fs::read_to_string(&keys_file).with_context(|| {
        format!(
            "无法读取资源密钥文件 / Cannot read resource keys: {}",
            keys_file.display()
        )
    })?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(guid) = line.split('\t').next() {
            known.insert(guid.to_ascii_uppercase());
        }
    }
    Ok(known)
}

pub fn check_manifest_freshness(install: &Path, bridge_dir: &Path) -> Result<Freshness> {
    let manifest = bridge_dir.join("Qyokala.InstalledContent.tsv");
    if !manifest.is_file() || count_manifest_rows(&manifest) == 0 {
        return Ok(Freshness::Missing(
            "缺少 Qyokala.InstalledContent.tsv".into(),
        ));
    }
    let report_path = bridge_dir.join("Qyokala.ResourcePreparation.json");
    if !report_path.is_file() {
        return Ok(Freshness::Fresh);
    }
    let report: PreparationReport = match read_json_file(&report_path) {
        Ok(report) => report,
        Err(err) => return Ok(Freshness::Stale(format!("准备报告不可读: {err}"))),
    };
    let expected_build = BuildIdentity::bundled()?;
    if !report
        .build_executable_sha256
        .eq_ignore_ascii_case(&expected_build.executable_sha256)
    {
        return Ok(Freshness::Stale("游戏构建版本与准备报告不一致".into()));
    }
    if report.source_files.len() != report.archives || report.archives == 0 {
        return Ok(Freshness::Stale("准备报告归档数量无效".into()));
    }
    if count_manifest_rows(&manifest) != report.archives {
        return Ok(Freshness::Stale("清单行数与准备报告不一致".into()));
    }
    let mut reported = std::collections::HashSet::new();
    for entry in &report.source_files {
        reported.insert(entry.relative.replace('\\', "/").to_ascii_lowercase());
        let path = install.join(entry.relative.replace('/', "\\"));
        let Ok((size, time)) = file_stamp(&path) else {
            return Ok(Freshness::Stale(format!("归档缺失: {}", entry.relative)));
        };
        if size != entry.size || time != entry.last_write_filetime {
            return Ok(Freshness::Stale(format!(
                "归档大小或修改时间已变化: {}",
                entry.relative
            )));
        }
    }
    for (relative, _) in installed_archive_paths(install)? {
        if !reported.contains(&relative.to_ascii_lowercase()) {
            return Ok(Freshness::Stale(format!("发现未登记的新归档: {relative}")));
        }
    }
    Ok(Freshness::Fresh)
}

/// Refresh the installed-content manifest and its preparation report from the
/// current install. Archives that the launcher removed are dropped and
/// archives whose size or last-write time changed are rehashed, so the
/// manifest and the report describe the same archives.
pub fn refresh_installed_content(
    install: &Path,
    bridge_dir: &Path,
) -> Result<(usize, usize, usize, usize)> {
    let manifest = bridge_dir.join("Qyokala.InstalledContent.tsv");
    let report_path = bridge_dir.join("Qyokala.ResourcePreparation.json");
    let text = fs::read_to_string(&manifest).with_context(|| {
        format!(
            "无法读取内容清单 / Cannot read manifest: {}",
            manifest.display()
        )
    })?;
    let mut body = String::from(
        "# Existing installed archives in base/cache/update order; no resource copies.\n\
         # Refreshed against the current install: size, SHA-256 and last-write time per archive.\n",
    );
    let mut files = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let (mut kept, mut refreshed, mut added, mut dropped) = (0usize, 0usize, 0usize, 0usize);
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 3 {
            continue;
        }
        let relative = fields[0];
        let path = install.join(relative.replace('/', "\\"));
        let Ok((size, time)) = file_stamp(&path) else {
            dropped += 1;
            continue;
        };
        let recorded_size = fields[1].parse::<u64>().unwrap_or(0);
        let recorded_time = fields
            .get(3)
            .and_then(|value| value.parse::<u64>().ok())
            .unwrap_or(0);
        let hash = if size == recorded_size && time == recorded_time && fields[2].len() == 64 {
            fields[2].to_ascii_lowercase()
        } else {
            refreshed += 1;
            crate::hash(&path)?.to_ascii_lowercase()
        };
        seen.insert(relative.replace('\\', "/").to_ascii_lowercase());
        kept += 1;
        body.push_str(&format!("{relative}\t{size}\t{hash}\t{time}\n"));
        files.push(serde_json::json!({
            "relative": relative,
            "size": size,
            "last_write_filetime": time,
            "sha256": hash,
        }));
    }
    let known_guids = known_resource_guids(bridge_dir)?;
    for (relative, path) in installed_archive_paths(install)? {
        if seen.contains(&relative.to_ascii_lowercase()) {
            continue;
        }
        let (size, time) = file_stamp(&path)?;
        ensure!(
            (221..=crate::MAX_PAK).contains(&size),
            "归档大小超出范围: {relative}"
        );
        let guid = read_archive_key_guid(&path)?;
        if guid.chars().any(|c| c != '0') && !known_guids.contains(&guid) {
            bail!(
                "发现新的加密归档但缺少资源密钥：{relative}。请在 config.json 的 keyring_path 中配置私有密钥 catalog JSON，然后重试或运行 QyokalaLauncher.exe prepare --resources。"
            );
        }
        let hash = crate::hash(&path)?.to_ascii_lowercase();
        seen.insert(relative.to_ascii_lowercase());
        added += 1;
        body.push_str(&format!("{relative}\t{size}\t{hash}\t{time}\n"));
        files.push(serde_json::json!({
            "relative": relative,
            "size": size,
            "last_write_filetime": time,
            "sha256": hash,
        }));
    }
    ensure!(
        kept + added > 0,
        "内容清单没有可用归档 / Manifest has no usable archive"
    );
    crate::atomic_write(&manifest, &body)?;
    if report_path.is_file() {
        let mut report = read_json_file::<serde_json::Value>(&report_path)?;
        report["archives"] = serde_json::json!(kept + added);
        report["source_files"] = serde_json::Value::Array(files);
        crate::atomic_write(
            &report_path,
            &(serde_json::to_string_pretty(&report)? + "\n"),
        )?;
    }
    Ok((kept, refreshed, added, dropped))
}

pub fn prepare_installed(install: &Path, bridge_dir: &Path, check_only: bool) -> Result<usize> {
    fs::create_dir_all(bridge_dir)?;
    let preparer = ContentPreparer(BuildIdentity::bundled()?);
    preparer.installed(
        install,
        TEMPLATE,
        &bridge_dir.join("Qyokala.InstalledContent.tsv"),
        check_only,
    )
}

pub fn prepare_resources(
    install: &Path,
    keyring: &Path,
    bridge_dir: &Path,
) -> Result<crate::PreparationResult> {
    ensure!(
        keyring.is_file(),
        "keyring_path 指向的密钥 catalog JSON 不存在 / Keyring file not found: {}",
        keyring.display()
    );
    fs::create_dir_all(bridge_dir)?;
    let preparer = ContentPreparer(BuildIdentity::bundled()?);
    preparer.resources(install, keyring, bridge_dir)
}

pub struct RuntimePaths {
    pub config_dir: PathBuf,
    pub exe_dir: PathBuf,
    pub bridge_dir: PathBuf,
    pub game_root: PathBuf,
    pub launcher_version_dir: Option<PathBuf>,
    pub private_user_dir: PathBuf,
    pub server_exe: PathBuf,
    pub server_data: PathBuf,
    pub server_state: PathBuf,
    pub keyring_path: Option<PathBuf>,
}

pub fn load_launcher_config(path: &Path, exe_dir: &Path) -> Result<(LauncherConfig, PathBuf)> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::path::absolute(path)?
    };
    let mut config: LauncherConfig = if path.is_file() {
        read_json_file(&path)?
    } else {
        LauncherConfig::default()
    };
    let config_dir = path
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| exe_dir.to_path_buf());
    if !path.is_file() {
        if config.game_directory.is_empty()
            && let Some(detected) = auto_detect_game_dir()
        {
            config.game_directory = detected.to_string_lossy().into_owned();
        }
        if config.launcher_path.is_empty()
            && let Some(detected) = auto_detect_launcher_dir(
                (!config.game_directory.is_empty())
                    .then(|| PathBuf::from(&config.game_directory))
                    .as_deref(),
            )
        {
            config.launcher_path = detected.to_string_lossy().into_owned();
        }
        write_json_file(&path, &config)?;
        println!(
            "已生成默认配置文件 / Created default config: {}\n如需修改路径请编辑该 JSON 后重试。",
            path.display()
        );
    }
    Ok((config, config_dir))
}

pub fn build_runtime_paths(
    config: &LauncherConfig,
    config_dir: &Path,
    exe_dir: &Path,
) -> Result<RuntimePaths> {
    let game_raw = if config.game_directory.trim().is_empty() {
        auto_detect_game_dir().context(
            "未配置游戏路径，且自动搜索失败。请在 config.json 的 game_directory 填写游戏安装目录（含 SilverPalaceClient.exe）。",
        )?
    } else {
        resolve_from(config_dir, &config.game_directory)
    };
    let game_root = resolve_game_root(&game_raw)?;

    let bridge_dir = if config.bridge_directory.trim().is_empty() {
        exe_dir.to_path_buf()
    } else {
        resolve_from(config_dir, &config.bridge_directory)
    };

    let needs_launcher = config.launch_mode == "game-userdir"
        || !config.launcher_path.trim().is_empty()
        || config.manage_launcher_junction;
    let launcher_version_dir = if needs_launcher {
        let candidate = if config.launcher_path.trim().is_empty() {
            auto_detect_launcher_dir(Some(&game_root)).context(
                "未配置启动器路径且未自动找到。请在 config.json 的 launcher_path 中填写官方启动器目录（例如 E:\\SilverPalaceLauncherGlobal）。",
            )?
        } else {
            resolve_from(config_dir, &config.launcher_path)
        };
        Some(resolve_launcher_version_dir(&candidate)?)
    } else {
        None
    };

    let private_user_dir = if config.private_user_directory.trim().is_empty() {
        default_user_directory()
    } else {
        resolve_from(config_dir, &config.private_user_directory)
    };
    let private_user_dir = std::path::absolute(&private_user_dir)?;
    ensure!(
        !path_within(&private_user_dir, &game_root),
        "private_user_directory 不能位于游戏安装目录内 / Private user directory must be outside the game installation: {}",
        private_user_dir.display()
    );

    let server_exe = resolve_from(config_dir, &config.server_executable);
    let server_data = resolve_from(config_dir, &config.server_data_directory);
    let server_state = if config.server_state_directory.trim().is_empty() {
        server_data.join("state/rust")
    } else {
        resolve_from(config_dir, &config.server_state_directory)
    };
    let keyring_path = if config.keyring_path.trim().is_empty() {
        None
    } else {
        Some(resolve_from(config_dir, &config.keyring_path))
    };

    Ok(RuntimePaths {
        config_dir: config_dir.to_path_buf(),
        exe_dir: exe_dir.to_path_buf(),
        bridge_dir,
        game_root,
        launcher_version_dir,
        private_user_dir,
        server_exe,
        server_data,
        server_state,
        keyring_path,
    })
}

pub fn ensure_content_prepared(paths: &RuntimePaths, config: &LauncherConfig) -> Result<()> {
    let manifest = paths.bridge_dir.join("Qyokala.InstalledContent.tsv");
    let keys_file = paths.bridge_dir.join("Qyokala.ResourceKeys.tsv");
    let force_always = config.prepare_mode.eq_ignore_ascii_case("always");
    if config.prepare_mode.eq_ignore_ascii_case("off") {
        ensure!(
            manifest.is_file(),
            "prepare_mode 为 off 但缺少 {} / Missing manifest with prepare_mode off",
            manifest.display()
        );
        return Ok(());
    }

    let has_keys = keys_file.is_file() && count_manifest_rows(&keys_file) > 0;
    let freshness = check_manifest_freshness(&paths.game_root, &paths.bridge_dir)?;
    let fresh = matches!(freshness, Freshness::Fresh);
    if fresh && has_keys && !force_always {
        println!("资源清单与密钥已就绪（大小/时间戳校验通过，跳过重哈希）。");
        return Ok(());
    }
    if fresh && !has_keys && config.keyring_path.trim().is_empty() {
        if config.allow_installed_fallback {
            return run_installed_prepare(&paths.game_root, &paths.bridge_dir);
        }
        bail!(
            "缺少 Qyokala.ResourceKeys.tsv，且 config.json 未设置 keyring_path。请填入私有密钥 catalog JSON 路径，或设置 allow_installed_fallback=true 仅用 79 个序章包清单。"
        );
    }

    let reason = match &freshness {
        Freshness::Fresh => "手动/强制重新准备".to_string(),
        Freshness::Missing(m) | Freshness::Stale(m) => m.clone(),
    };
    if let Some(keyring) = &paths.keyring_path {
        println!("准备游戏资源清单与密钥（{reason}）... 大归档首次哈希可能需要几十秒，请稍候。");
        let result = prepare_resources(&paths.game_root, keyring, &paths.bridge_dir)?;
        println!(
            "资源准备完成：{} 个归档，{} 个动态密钥（复制资源字节 {}）。",
            result.archives, result.dynamic_keys, result.copied_resource_bytes
        );
        return Ok(());
    }

    // No keyring configured: never silently overwrite an existing full 4-column manifest with the 79-pack template.
    if fresh && has_keys {
        return Ok(());
    }
    match &freshness {
        Freshness::Stale(reason)
            if manifest.is_file() && count_manifest_rows(&manifest) > 0 && has_keys =>
        {
            // The official launcher removes patch archives, which leaves the
            // prepared manifest stale. Refresh it and the preparation report
            // from the current install before asking for a private keyring.
            let (kept, refreshed, added, dropped) =
                refresh_installed_content(&paths.game_root, &paths.bridge_dir)?;
            println!(
                "已按当前安装刷新内容清单 / Refreshed installed content: kept {kept}, added {added}, rehashed {refreshed}, dropped {dropped}."
            );
            if matches!(
                check_manifest_freshness(&paths.game_root, &paths.bridge_dir)?,
                Freshness::Fresh
            ) {
                return Ok(());
            }
            bail!(
                "游戏归档已变化（{reason}），自动更新清单需要在 config.json 的 keyring_path 中配置私有密钥 catalog JSON。修改后重试，或手动运行 prepare。"
            );
        }
        _ => {}
    }
    if !manifest.is_file() && config.allow_installed_fallback {
        return run_installed_prepare(&paths.game_root, &paths.bridge_dir);
    }
    bail!(
        "资源清单尚未准备且未配置 keyring_path。请在 config.json 中填写 keyring_path（私有 catalog JSON 路径），或运行 QyokalaLauncher.exe prepare --installed 仅生成序章清单。"
    )
}

fn run_installed_prepare(install: &Path, bridge_dir: &Path) -> Result<()> {
    println!("使用内置 79 个序章归档模板生成清单（installed 模式）...");
    let count = prepare_installed(install, bridge_dir, false)?;
    println!("installed 清单已生成：{count} 个归档。");
    Ok(())
}

pub fn write_bridge_ini(bridge_dir: &Path, http_port: u16, display_version: &str) -> Result<()> {
    ensure!(
        (1..=65535).contains(&http_port),
        "http_port 无效: {http_port}"
    );
    let display = display_version.trim();
    if !display.is_empty() {
        ensure!(
            display.len() <= 64 && !display.chars().any(|c| c.is_control() || c == ';'),
            "display_version 无效: {display}"
        );
    }
    fs::create_dir_all(bridge_dir)?;
    let ini = bridge_dir.join("Qyokala.ClientBridge.ini");
    let text = if display.is_empty() {
        format!("[LocalServer]\r\nHttpPort={http_port}\r\n")
    } else {
        format!("[LocalServer]\r\nHttpPort={http_port}\r\nDisplayVersion={display}\r\n")
    };
    fs::write(&ini, text)?;
    Ok(())
}

pub fn ensure_launcher_junction(install: &Path, launcher_version: &Path) -> Result<bool> {
    let parent = install.parent().context("游戏安装目录无上级目录")?;
    let link = parent.join("LauncherSDK");
    match fs::symlink_metadata(&link) {
        Ok(metadata) if is_reparse_point(&metadata) => {
            if let Ok(existing) = junction_target(&link)
                && paths_equivalent(&existing, launcher_version)
            {
                return Ok(false);
            }
            remove_junction(&link)?;
        }
        Ok(_) => {
            bail!(
                "LauncherSDK 已存在且不是目录联接（junction），为安全起见不删除该真实目录：{}。如需自动维护联接，请先移走该目录或设置 manage_launcher_junction=false。",
                link.display()
            );
        }
        Err(_) => {}
    }
    create_junction(&link, launcher_version)?;
    Ok(true)
}

fn paths_equivalent(a: &Path, b: &Path) -> bool {
    let left = canonical_clean(a).unwrap_or_else(|_| a.to_path_buf());
    let right = canonical_clean(b).unwrap_or_else(|_| b.to_path_buf());
    clean_path_text(&left.to_string_lossy())
        .eq_ignore_ascii_case(&clean_path_text(&right.to_string_lossy()))
}

#[cfg(windows)]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    metadata.file_type().is_symlink()
}

pub fn junction_target(link: &Path) -> Result<PathBuf> {
    let metadata = fs::symlink_metadata(link)
        .with_context(|| format!("无法读取 LauncherSDK: {}", link.display()))?;
    ensure!(
        is_reparse_point(&metadata),
        "{} 不是 reparse point / junction",
        link.display()
    );
    fs::read_link(link).context("read_link failed for junction")
}

fn remove_junction(link: &Path) -> Result<()> {
    // RemoveDirectoryW removes only the junction/symlink itself and fails on non-empty real directories.
    fs::remove_dir(link)
        .with_context(|| format!("无法移除旧的 LauncherSDK 联接: {}", link.display()))
}

pub fn create_junction(link: &Path, target: &Path) -> Result<()> {
    ensure!(
        target.is_dir(),
        "联接目标目录不存在 / Junction target directory missing: {}",
        target.display()
    );
    #[cfg(windows)]
    {
        let resolved = canonical_clean(target)?;
        win_junction::create(link, &resolved)
    }
    #[cfg(not(windows))]
    {
        std::os::unix::fs::symlink(target, link)?;
        Ok(())
    }
}

#[cfg(windows)]
mod win_junction {
    use super::*;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_SHARE_ALL: u32 = 0x0000_0007;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    const INVALID_HANDLE_VALUE: *mut core::ffi::c_void = -1isize as *mut core::ffi::c_void;

    #[repr(C)]
    struct SecurityAttributes {
        n_length: u32,
        lp_security_descriptor: *mut core::ffi::c_void,
        b_inherit_handle: i32,
    }

    unsafe extern "system" {
        fn CreateFileW(
            file_name: *const u16,
            desired_access: u32,
            share_mode: u32,
            security_attributes: *const SecurityAttributes,
            creation_disposition: u32,
            flags_and_attributes: u32,
            template_file: *mut core::ffi::c_void,
        ) -> *mut core::ffi::c_void;
        fn CloseHandle(object: *mut core::ffi::c_void) -> i32;
        fn DeviceIoControl(
            device: *mut core::ffi::c_void,
            control_code: u32,
            in_buffer: *const core::ffi::c_void,
            in_buffer_size: u32,
            out_buffer: *mut core::ffi::c_void,
            out_buffer_size: u32,
            bytes_returned: *mut u32,
            overlapped: *mut core::ffi::c_void,
        ) -> i32;
        fn GetLastError() -> u32;
    }

    struct Handle(*mut core::ffi::c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            if self.0 != INVALID_HANDLE_VALUE {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn open_directory(path: &Path, access: u32) -> Result<Handle> {
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let raw = unsafe {
            CreateFileW(
                wide.as_ptr(),
                access,
                FILE_SHARE_ALL,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                ptr::null_mut(),
            )
        };
        if raw == INVALID_HANDLE_VALUE {
            bail!("打开目录失败 {} (Win32 error {})", path.display(), unsafe {
                GetLastError()
            });
        }
        Ok(Handle(raw))
    }

    pub fn create(link: &Path, target: &Path) -> Result<()> {
        fs::create_dir_all(link)?;
        let target_clean = clean_path_text(&target.to_string_lossy()).replace('/', "\\");
        let substitute = format!("\\??\\{target_clean}");
        let sub_wide: Vec<u16> = substitute.encode_utf16().collect();
        let print_wide: Vec<u16> = target_clean.encode_utf16().collect();
        let sub_bytes = sub_wide.len() * 2;
        let print_bytes = print_wide.len() * 2;
        ensure!(
            sub_bytes + print_bytes + 4 < u16::MAX as usize,
            "Junction target path too long"
        );
        let data_length = (8 + sub_bytes + 2 + print_bytes + 2) as u16;
        let total = 8 + usize::from(data_length);
        let mut buf = vec![0u8; total];
        buf[0..4].copy_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        buf[4..6].copy_from_slice(&data_length.to_le_bytes());
        // SubstituteNameOffset at 8 = 0
        buf[10..12].copy_from_slice(&(sub_bytes as u16).to_le_bytes());
        let print_offset = (sub_bytes + 2) as u16;
        buf[12..14].copy_from_slice(&print_offset.to_le_bytes());
        buf[14..16].copy_from_slice(&(print_bytes as u16).to_le_bytes());
        for (i, w) in sub_wide.iter().enumerate() {
            buf[16 + i * 2..18 + i * 2].copy_from_slice(&w.to_le_bytes());
        }
        let print_start = 16 + sub_bytes + 2;
        for (i, w) in print_wide.iter().enumerate() {
            buf[print_start + i * 2..print_start + i * 2 + 2].copy_from_slice(&w.to_le_bytes());
        }

        let handle = open_directory(link, GENERIC_WRITE)?;
        let mut returned = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                handle.0,
                FSCTL_SET_REPARSE_POINT,
                buf.as_ptr().cast(),
                total as u32,
                ptr::null_mut(),
                0,
                &mut returned,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            bail!(
                "设置 LauncherSDK junction 失败 {} -> {} (Win32 error {})",
                link.display(),
                target.display(),
                unsafe { GetLastError() }
            );
        }
        Ok(())
    }
}

pub fn backend_healthy(port: u16) -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let Ok(mut stream) = TcpStream::connect_timeout(&address, Duration::from_millis(600)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(1500)));
    let request =
        format!("GET /health HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut buffer = [0u8; 1024];
    match stream.read(&mut buffer) {
        Ok(n) if n > 12 => {
            let head = String::from_utf8_lossy(&buffer[..n]);
            head.starts_with("HTTP/1.1 200") || head.starts_with("HTTP/1.0 200")
        }
        _ => false,
    }
}

pub fn ensure_backend(paths: &RuntimePaths, config: &LauncherConfig) -> Result<()> {
    if backend_healthy(config.http_port) {
        println!(
            "本地服务端已在线: http://127.0.0.1:{}/health",
            config.http_port
        );
        return Ok(());
    }
    ensure!(
        config.auto_start_server,
        "本地服务端未运行（http://127.0.0.1:{} 无响应）且 auto_start_server=false。请先启动服务端或设为 true。",
        config.http_port
    );
    ensure!(
        paths.server_exe.is_file(),
        "未找到服务端程序 / Server executable missing: {}（可先单独运行 qyokala-server.exe 或检查 config.json 的 server_executable）",
        paths.server_exe.display()
    );
    ensure!(
        paths.server_data.join("schema.sql").is_file(),
        "服务端数据目录无效 / Missing schema.sql under server_data_directory: {}",
        paths.server_data.display()
    );
    fs::create_dir_all(&paths.server_state)?;
    println!(
        "正在拉起本地服务端 {}（HTTP {}，网关 {}）...",
        paths.server_exe.display(),
        config.http_port,
        config.gate_port
    );
    let mut command = Command::new(&paths.server_exe);
    command
        .arg("--data")
        .arg(&paths.server_data)
        .arg("--state")
        .arg(&paths.server_state)
        .arg("--http-port")
        .arg(config.http_port.to_string())
        .current_dir(&paths.config_dir);
    if config.gate_port != 0 {
        command
            .arg("--experimental-gate-port")
            .arg(config.gate_port.to_string());
    } else {
        command.arg("--http-only");
    }
    // Redirect server logs to a file beside config.json so the server never inherits caller
    // pipes (which would hang callers waiting for EOF) and logs stay inspectable afterwards.
    let log_file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.config_dir.join("server.log"))
        .context("无法创建服务端日志文件 server.log")?;
    let log_err = log_file.try_clone().context("无法克隆服务端日志句柄")?;
    command
        .stdin(Stdio::null())
        .stdout(Stdio::from(log_file))
        .stderr(Stdio::from(log_err));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_CONSOLE gives the server its own console window for independent lifetime/Ctrl+C.
        command.creation_flags(0x0000_0010);
    }
    command.spawn().context("启动 qyokala-server.exe 失败")?;
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        thread::sleep(Duration::from_millis(500));
        if backend_healthy(config.http_port) {
            println!("本地服务端已就绪。");
            return Ok(());
        }
    }
    bail!(
        "服务端在 30 秒内未就绪，请查看弹出的服务端窗口日志（端口 {} 可能被其他程序占用）。",
        config.http_port
    )
}

pub fn run_connector_check(paths: &RuntimePaths) -> Result<()> {
    let connector = paths.bridge_dir.join("QyokalaConnect.exe");
    ensure!(
        connector.is_file(),
        "缺少 QyokalaConnect.exe: {}",
        connector.display()
    );
    ensure!(
        paths.bridge_dir.join("QyokalaClientBridge.dll").is_file(),
        "缺少 QyokalaClientBridge.dll（应与 QyokalaConnect.exe 同目录）: {}",
        paths.bridge_dir.display()
    );
    let exe = shipping_executable(&paths.game_root);
    let mut command = Command::new(&connector);
    command.arg("--check").arg(&exe);
    if let Some(launcher) = &paths.launcher_version_dir {
        command.env("QYOKALA_LAUNCHER_DIR", launcher);
    }
    let status = command
        .current_dir(&paths.bridge_dir)
        .status()
        .context("运行 QyokalaConnect.exe --check 失败")?;
    ensure!(
        status.success(),
        "客户端连接预检查未通过（退出码 {:?}）/ Connector --check failed",
        status.code()
    );
    Ok(())
}

pub fn launch_game(paths: &RuntimePaths, config: &LauncherConfig) -> Result<i32> {
    let connector = paths.bridge_dir.join("QyokalaConnect.exe");
    ensure!(
        connector.is_file(),
        "缺少 QyokalaConnect.exe: {}",
        connector.display()
    );
    let exe = shipping_executable(&paths.game_root);
    fs::create_dir_all(&paths.private_user_dir)?;

    let mut command = Command::new(&connector);
    match config.launch_mode.as_str() {
        "game-userdir" => {
            command
                .arg("--game-userdir")
                .arg(&exe)
                .arg(&paths.private_user_dir);
        }
        "game" => {
            command.arg("--game").arg(&exe);
            if !config.allow_elevation {
                command.arg("--no-elevation");
            }
        }
        "watch-official" => {
            command.arg("--watch-official").arg(&exe);
            if !config.allow_elevation {
                command.arg("--no-elevation");
            }
        }
        "attach-official" => {
            command.arg("--attach-official").arg(&exe);
            if !config.allow_elevation {
                command.arg("--no-elevation");
            }
        }
        other => bail!(
            "不支持的 launch_mode: {other}（可选 game-userdir / game / watch-official / attach-official）"
        ),
    }
    if let Some(launcher) = &paths.launcher_version_dir {
        command.env("QYOKALA_LAUNCHER_DIR", launcher);
        println!("使用启动器目录 / Launcher dir: {}", launcher.display());
    }
    println!("启动游戏 / Launching: {}", exe.display());
    println!(
        "私有用户目录 / UserDir: {}",
        paths.private_user_dir.display()
    );
    let mut child = command
        .current_dir(&paths.bridge_dir)
        .stdin(Stdio::null())
        .spawn()
        .context("启动 QyokalaConnect.exe 失败")?;
    let status = child.wait().context("等待 QyokalaConnect.exe 结束失败")?;
    Ok(status.code().unwrap_or(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_launcher_version(root: &Path) -> PathBuf {
        let dir = root.join("1.2.3.456");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("SilverPalaceLauncherGlobal.exe"), b"launcher").unwrap();
        fs::write(dir.join("launcher_ipc.dll"), b"ipc").unwrap();
        dir
    }

    #[test]
    fn launcher_path_accepts_root_version_and_exe_paths() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let version = make_launcher_version(temp.path());
        let from_root = resolve_launcher_version_dir(temp.path())?;
        let from_version = resolve_launcher_version_dir(&version)?;
        let from_exe =
            resolve_launcher_version_dir(&version.join("SilverPalaceLauncherGlobal.exe"))?;
        assert_eq!(from_root, canonical_clean(&version)?);
        assert_eq!(from_version, from_root);
        assert_eq!(from_exe, from_root);
        fs::write(temp.path().join("Launcher.exe"), b"outer")?;
        assert_eq!(
            resolve_launcher_version_dir(&temp.path().join("Launcher.exe"))?,
            from_root
        );
        Ok(())
    }

    #[test]
    fn game_directory_accepts_root_parent_and_shipping_exe() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let install = temp.path().join("Silver Palace");
        let bin = install.join("SilverPalace/Binaries/Win64");
        fs::create_dir_all(&bin)?;
        fs::write(install.join("SilverPalaceClient.exe"), b"w")?;
        fs::write(bin.join("SilverPalaceClient-Win64-Shipping.exe"), b"s")?;
        let expected = canonical_clean(&install)?;
        assert_eq!(resolve_game_root(&install)?, expected);
        assert_eq!(resolve_game_root(temp.path())?, expected);
        assert_eq!(
            resolve_game_root(&install.join("SilverPalaceClient.exe"))?,
            expected
        );
        assert_eq!(
            resolve_game_root(&bin.join("SilverPalaceClient-Win64-Shipping.exe"))?,
            expected
        );
        Ok(())
    }

    #[test]
    fn config_json_tolerates_bom_and_aliases() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("config.json");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(
            br#"{"game_path":"D:\\Game","launcher_dir":"D:\\Launcher","http_port":31281}"#,
        );
        fs::write(&path, bytes)?;
        let cfg: LauncherConfig = read_json_file(&path)?;
        assert_eq!(cfg.game_directory, r"D:\Game");
        assert_eq!(cfg.launcher_path, r"D:\Launcher");
        assert_eq!(cfg.http_port, 31281);
        assert_eq!(cfg.gate_port, 31214);
        assert!(cfg.auto_start_server);
        Ok(())
    }

    #[test]
    #[cfg(windows)]
    fn junction_create_query_and_safe_removal_never_deletes_real_dirs() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let target = temp.path().join("TargetVersion");
        fs::create_dir_all(&target)?;
        fs::write(target.join("marker.txt"), b"keep me")?;
        let link = temp.path().join("LauncherSDK");
        create_junction(&link, &target)?;
        assert_eq!(junction_target(&link)?, canonical_clean(&target)?);
        match fs::metadata(link.join("marker.txt")) {
            Ok(meta) => assert!(meta.is_file()),
            Err(err)
                if err.kind() == std::io::ErrorKind::PermissionDenied
                    || err.raw_os_error() == Some(448) =>
            {
                eprintln!(
                    "sandbox/untrusted-mount-point policy blocks junction traversal; link target verified via read_link"
                );
            }
            Err(err) => return Err(err.into()),
        }
        remove_junction(&link)?;
        assert!(fs::symlink_metadata(&link).is_err());
        assert!(target.join("marker.txt").is_file());

        // A real non-empty directory named LauncherSDK must never be deleted by ensure_launcher_junction.
        let install_parent = temp.path().join("Games");
        let install = install_parent.join("Silver Palace");
        fs::create_dir_all(&install)?;
        let real_dir = install_parent.join("LauncherSDK");
        fs::create_dir_all(&real_dir)?;
        fs::write(real_dir.join("user-data.txt"), b"do not delete")?;
        assert!(ensure_launcher_junction(&install, &target).is_err());
        assert!(real_dir.join("user-data.txt").is_file());
        Ok(())
    }
}
