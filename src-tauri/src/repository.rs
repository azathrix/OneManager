//! Static GitHub repositories. Automatic installs require an enabled plugin and a newer release from its installed source.
use crate::plugins::{self, Manifest};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use reqwest::{blocking::Client, redirect::Policy, Proxy, Url};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Duration,
};

const PRIMARY: &str = "azathrix/OneManager";
const INDEX_LIMIT: u64 = 512 * 1024;
const IMAGE_LIMIT: u64 = 1024 * 1024;
const UI_LIMIT: u64 = 2 * 1024 * 1024;
const FILE_LIMIT: u64 = 96 * 1024 * 1024;
static ROOT: OnceLock<PathBuf> = OnceLock::new();
static TEST_REPO: OnceLock<PathBuf> = OnceLock::new();
static STATUS: Mutex<Option<CatalogState>> = Mutex::new(None);
static EDIT: Mutex<()> = Mutex::new(());
static INSTALL: Mutex<()> = Mutex::new(());
static MANAGER: Mutex<()> = Mutex::new(());

pub fn initialize(dir: &Path, testing: bool) -> io::Result<()> {
    let root = dir.join("repository");
    fs::create_dir_all(&root)?;
    let _ = ROOT.set(root);
    if cfg!(debug_assertions) && testing {
        let repository = match std::env::var_os("ONEMANAGER_DEV_REGISTRY_DIR") {
            None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../registry"),
            Some(path) => {
                let data = dir.canonicalize()?;
                let fixture = PathBuf::from(path).canonicalize()?;
                if !fixture.is_dir() || fixture == data || !fixture.starts_with(&data) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "测试仓库必须位于隔离数据目录内。",
                    ));
                }
                fixture
            }
        };
        let _ = TEST_REPO.set(repository);
    }
    Ok(())
}

fn root() -> &'static Path {
    ROOT.get().expect("repository initialized before scheduler")
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
enum UpdatePolicy {
    #[default]
    Auto,
    Notify,
    Manual,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    #[serde(default, rename = "updatePolicy")]
    update_policy: UpdatePolicy,
    sources: Vec<String>,
    proxy: String,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            update_policy: UpdatePolicy::Auto,
            sources: vec![PRIMARY.into()],
            proxy: String::new(),
        }
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn client(settings: &Settings) -> Result<Client, String> {
    let mut seen = HashSet::new();
    if settings.sources.first().map(String::as_str) != Some(PRIMARY)
        || settings.sources.len() > 8
        || settings.sources.iter().any(|source| {
            source.len() > 160
                || !seen.insert(source.to_ascii_lowercase())
                || source.split('/').count() != 2
                || source.split('/').any(|part| {
                    part.is_empty()
                        || part == "."
                        || part == ".."
                        || !part
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
                })
        })
    {
        return Err("请使用不重复的 owner/repo，保留首个官方仓库，最多 8 个仓库。".into());
    }
    let mut builder = Client::builder()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(90))
        .user_agent(concat!("OneManager/", env!("CARGO_PKG_VERSION")));
    match settings.proxy.as_str() {
        "" => {}
        "direct" => builder = builder.no_proxy(),
        value => {
            let u = Url::parse(value).map_err(|_| "代理地址格式无效。")?;
            if !matches!(u.scheme(), "http" | "https" | "socks5" | "socks5h")
                || u.host().is_none()
                || !u.username().is_empty()
                || u.password().is_some()
                || u.query().is_some()
                || u.fragment().is_some()
                || !matches!(u.path(), "" | "/")
                || value.contains('@')
            {
                return Err(
                    "代理仅支持 HTTP、HTTPS、SOCKS5、SOCKS5H 地址，不接受账号口令和路径。".into(),
                );
            }
            builder = builder.proxy(Proxy::all(value).map_err(|_| "无效的代理服务器。")?);
        }
    }
    builder.build().map_err(err)
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    serde_json::from_slice(&fs::read(path).map_err(err)?).map_err(err)
}

fn atomic_save(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("无效的缓存路径。")?;
    fs::create_dir_all(dir).map_err(err)?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(err)?;
    file.write_all(bytes).map_err(err)?;
    file.as_file().sync_all().map_err(err)?;
    file.persist(path).map_err(err)?;
    Ok(())
}

#[tauri::command]
pub fn repository_settings() -> Result<Settings, String> {
    let path = root().join("settings.json");
    if !path.try_exists().map_err(err)? {
        return Ok(Settings::default());
    }
    read_json(&path)
}

#[tauri::command]
pub async fn save_repository_settings(settings: Settings) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || save_settings(settings))
        .await
        .map_err(err)?
}
fn save_settings(settings: Settings) -> Result<(), String> {
    client(&settings)?;
    let _guard = EDIT.lock().map_err(err)?;
    let invalidate = repository_settings().map_or(true, |old| {
        old.sources != settings.sources || old.proxy != settings.proxy
    });
    atomic_save(
        &root().join("settings.json"),
        &serde_json::to_vec_pretty(&settings).map_err(err)?,
    )?;
    if invalidate {
        *STATUS.lock().map_err(err)? = None;
    }
    Ok(())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    name: String,
    version: String,
    notes: String,
    sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cover_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ui_sha256: Option<String>,
    #[serde(default)]
    repo: String,
    #[serde(default)]
    installed_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    installed_repo: Option<String>,
}
impl Entry {
    fn validate(&self) -> Result<(), String> {
        if !valid_id(&self.id)
            || self.name.trim().is_empty()
            || self.name.len() > 150
            || self.version.len() > 40
            || Version::parse(&self.version).is_err()
            || std::iter::once(&self.sha256)
                .chain(self.cover_sha256.iter())
                .chain(self.icon_sha256.iter())
                .chain(self.ui_sha256.iter())
                .any(|hash| hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("仓库条目的标识、版本或 SHA-256 无效。".into());
        }
        Ok(())
    }
    fn stub(&self) -> Manifest {
        Manifest {
            protocol: 1,
            game_id: self.id.clone(),
            name: self.name.clone(),
            version: self.version.clone(),
            can_launch: false,
            release_notes: self.notes.clone(),
            description: String::new(),
            task_id: String::new(),
            tasks: Vec::new(),
            default_config: serde_json::json!({}),
        }
    }
    fn filename(&self) -> String {
        format!("{}-{}.exe", self.id, self.version)
    }
    fn local(&self) -> PathBuf {
        root()
            .join("packages")
            .join(&self.id)
            .join(&self.sha256)
            .join("plugin.exe")
    }
}
#[derive(Deserialize)]
struct Index {
    protocol: u32,
    app: Option<Entry>,
    plugins: Vec<Entry>,
}
#[derive(Serialize, Default, Clone)]
pub struct Status {
    warnings: Vec<String>,
    app: Option<Entry>,
    plugins: Vec<Entry>,
}
// Keep the last repository response separate from local installation state.
// An install, disable or client-path check must not re-fetch indexes or clear offline warnings.
struct CatalogState {
    index: Status,
    current: Status,
}
#[derive(Serialize)]
pub struct Catalog {
    revision: u32,
    manifests: Vec<CatalogManifest>,
    status: Status,
    #[serde(rename = "refreshFailed")]
    refresh_failed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogManifest {
    #[serde(flatten)]
    manifest: Manifest,
    #[serde(skip_serializing_if = "Option::is_none")]
    ui_sha256: Option<String>,
}

fn parse_index(bytes: &[u8], repo: &str) -> Result<Index, String> {
    let mut index: Index = serde_json::from_slice(bytes).map_err(err)?;
    if index.protocol != 1 || index.plugins.len() > 128 {
        return Err("索引协议或游戏列表无效。".into());
    }
    if repo != PRIMARY {
        index.app = None;
    }
    if let Some(app) = &mut index.app {
        app.validate()?;
        app.sha256.make_ascii_lowercase();
        if app.id != "onemanager" {
            return Err("管理器更新标识无效。".into());
        }
        app.repo = repo.into();
        app.installed_version = None;
        app.installed_repo = None;
    }
    let mut ids = HashSet::new();
    for entry in &mut index.plugins {
        entry.validate()?;
        entry.sha256.make_ascii_lowercase();
        for digest in entry
            .cover_sha256
            .iter_mut()
            .chain(entry.icon_sha256.iter_mut())
            .chain(entry.ui_sha256.iter_mut())
        {
            digest.make_ascii_lowercase();
        }
        if entry.id == "onemanager" || !ids.insert(&entry.id) {
            return Err("索引游戏标识重复或保留。".into());
        }
        entry.repo = repo.into();
        entry.installed_repo = None;
        entry.installed_version = None;
    }
    Ok(index)
}

fn read_limited(input: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    input.take(limit + 1).read_to_end(&mut bytes).map_err(err)?;
    if bytes.len() as u64 > limit {
        return Err("下载内容超过大小限制。".into());
    }
    Ok(bytes)
}

fn fetch(http: &Client, source: &str, file: &str, limit: u64) -> Result<Vec<u8>, String> {
    if let Some(fixture) = TEST_REPO.get() {
        if source != PRIMARY {
            return Err("隔离测试仅使用本地仓库样本。".into());
        }
        return read_limited(fs::File::open(fixture.join(file)).map_err(err)?, limit);
    }
    let url = format!("https://raw.githubusercontent.com/{source}/main/registry/{file}");
    let mut request = http.get(url);
    if limit != FILE_LIMIT {
        request = request.timeout(Duration::from_secs(10));
    }
    let response = request
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("GitHub 下载失败（{}）", e.without_url()))?;
    if !response.status().is_success() || response.content_length().is_some_and(|n| n > limit) {
        return Err("下载响应无效或文件过大。".into());
    }
    read_limited(response, limit)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(out, "{byte:02x}").expect("writing to String");
    }
    out
}
fn checksum(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
fn verify_file(path: &Path, entry: &Entry) -> Result<(), String> {
    let mut file = fs::File::open(path).map_err(err)?;
    if file.metadata().map_err(err)?.len() > FILE_LIMIT {
        return Err("插件文件过大。".into());
    }
    let mut digest = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer).map_err(err)?;
        if n == 0 {
            break;
        }
        digest.update(&buffer[..n]);
    }
    if hex(&digest.finalize()) != entry.sha256 {
        return Err("本地插件校验失败，请重新安装。".into());
    }
    Ok(())
}
fn receipt(id: &str) -> PathBuf {
    root().join("installed").join(format!("{id}.json"))
}
fn installed(id: &str) -> Result<Entry, String> {
    if !valid_id(id) {
        return Err("插件标识无效。".into());
    }
    let entry: Entry = read_json(&receipt(id)).map_err(|_| "尚未下载插件，请到游戏中心安装。")?;
    entry.validate()?;
    if entry.id != id {
        return Err("安装记录不匹配。".into());
    }
    Ok(entry)
}
pub fn executable(id: &str) -> Result<PathBuf, String> {
    if ROOT.get().is_none() {
        return Err("插件仓库尚未初始化。".into());
    }
    let entry = installed(id)?;
    let path = entry.local();
    verify_file(&path, &entry)?;
    Ok(path)
}

fn index_path(source: &str) -> PathBuf {
    root()
        .join("catalogs")
        .join(format!("{}.json", checksum(source.as_bytes())))
}

fn cached_index(source: &str) -> Option<Index> {
    let bytes = read_limited(fs::File::open(index_path(source)).ok()?, INDEX_LIMIT).ok()?;
    parse_index(&bytes, source).ok()
}

fn load_index(http: &Client, source: &str, warnings: &mut Vec<String>) -> Option<Index> {
    let path = index_path(source);
    let live = fetch(http, source, "index.json", INDEX_LIMIT).and_then(|raw| {
        let index = parse_index(&raw, source)?;
        if let Err(reason) = atomic_save(&path, &raw) {
            warnings.push(format!("索引缓存未保存，{reason}"));
        }
        Ok(index)
    });
    match live {
        Ok(index) => Some(index),
        Err(reason) => {
            let cached = cached_index(source);
            let fallback = if cached.is_some() {
                "已使用上次索引"
            } else {
                "没有可用缓存"
            };
            warnings.push(format!("{source} · {reason}，{fallback}。"));
            cached
        }
    }
}

fn refresh_index(settings: &Settings) -> Result<Status, String> {
    let http = client(settings)?;
    // Sources are independent. Keep their configured priority even when a later response arrives first.
    let indexes = std::thread::scope(|scope| {
        let jobs: Vec<_> = settings
            .sources
            .iter()
            .map(|source| {
                let client = http.clone();
                scope.spawn(move || {
                    let mut warnings = vec![];
                    let index = load_index(&client, source, &mut warnings);
                    (index, warnings)
                })
            })
            .collect();
        jobs.into_iter()
            .map(|job| job.join().map_err(|_| "仓库刷新失败。"))
            .collect::<Result<Vec<_>, _>>()
    })?;
    Ok(merge_indexes(settings, indexes))
}

fn merge_indexes(
    settings: &Settings,
    indexes: impl IntoIterator<Item = (Option<Index>, Vec<String>)>,
) -> Status {
    let mut status = Status::default();
    let mut seen = HashSet::new();
    for (source, (index, warnings)) in settings.sources.iter().zip(indexes) {
        status.warnings.extend(warnings);
        let Some(index) = index else { continue };
        if source == PRIMARY {
            status.app = index.app;
        }
        for entry in index.plugins {
            if installed(&entry.id).is_ok_and(|local| local.repo != entry.repo) {
                continue;
            }
            if seen.insert(entry.id.clone()) {
                status.plugins.push(entry);
            }
        }
    }
    status
}

pub enum CatalogMode {
    Local,
    Online,
    Detect,
}

// The descriptor is scoped to the verified executable's content-addressed directory.
// Only a path rescan or a missing/invalid descriptor needs a plugin process.
fn cached_manifest(path: &Path, entry: &Entry) -> Option<Manifest> {
    let bytes = read_limited(fs::File::open(path).ok()?, 1024 * 1024).ok()?;
    let (digest, manifest): (String, Manifest) = serde_json::from_slice(&bytes).ok()?;
    manifest.check(&entry.id).ok()?;
    (manifest.version == entry.version
        && manifest.name == entry.name
        && digest == checksum(&serde_json::to_vec(&manifest).ok()?))
    .then_some(manifest)
}

fn save_manifest(path: &Path, manifest: &Manifest) -> Result<(), String> {
    let digest = checksum(&serde_json::to_vec(manifest).map_err(err)?);
    atomic_save(path, &serde_json::to_vec(&(digest, manifest)).map_err(err)?)
}

fn local_manifest(
    entry: &Entry,
    detect: bool,
    warnings: &mut Vec<String>,
) -> Result<Manifest, String> {
    let executable = entry.local();
    let path = executable.with_file_name("manifest.json");
    if !detect {
        if let Some(manifest) = cached_manifest(&path, entry) {
            verify_file(&executable, entry)?;
            return Ok(manifest);
        }
    }
    let manifest = plugins::describe_installed(&entry.id)?;
    if manifest.version != entry.version || manifest.name != entry.name {
        return Err("本地插件清单与安装记录不符。".into());
    }
    if let Err(reason) = save_manifest(&path, &manifest) {
        warnings.push(format!("{} 清单缓存未保存，{reason}", entry.name));
    }
    Ok(manifest)
}

pub fn catalog(engine: &crate::Engine, mode: CatalogMode) -> Result<Catalog, String> {
    use std::sync::atomic::{AtomicU32, Ordering};
    static REVISION: AtomicU32 = AtomicU32::new(0);
    let settings = repository_settings()?;
    // Network access must never hold the repository or scheduler locks.
    let fetched = if matches!(mode, CatalogMode::Online) {
        Some(refresh_index(&settings)?)
    } else {
        None
    };
    let _guard = EDIT.lock().map_err(err)?;
    let index = match fetched {
        Some(index) => index,
        None => STATUS
            .lock()
            .map_err(err)?
            .as_ref()
            .map(|state| state.index.clone())
            .unwrap_or_else(|| {
                merge_indexes(
                    &settings,
                    settings
                        .sources
                        .iter()
                        .map(|source| (cached_index(source), vec![])),
                )
            }),
    };
    let mut status = index.clone();
    let mut refresh_failed = !status.warnings.is_empty();
    let enabled = engine.lock()?.game_settings()?;
    let mut manifests = vec![];
    for game in enabled {
        let id = game.game_id;
        let Ok(local) = installed(&id) else {
            continue;
        };
        match local_manifest(
            &local,
            matches!(mode, CatalogMode::Detect),
            &mut status.warnings,
        ) {
            Ok(manifest) => {
                let mut added = local.clone();
                added.installed_repo = Some(local.repo.clone());
                added.installed_version = Some(local.version.clone());
                if let Some(entry) = status.plugins.iter_mut().find(|e| e.id == id) {
                    entry.installed_repo = Some(local.repo);
                    entry.installed_version = Some(local.version);
                } else {
                    status.plugins.push(added);
                }
                manifests.push(CatalogManifest {
                    manifest,
                    ui_sha256: local.ui_sha256,
                });
            }
            _ => {
                refresh_failed = true;
                status
                    .warnings
                    .push(format!("{} 本地插件不可用，请重新下载。", local.name));
            }
        }
    }
    for entry in &status.plugins {
        if entry.installed_version.is_none() {
            manifests.push(CatalogManifest {
                manifest: entry.stub(),
                ui_sha256: None,
            });
        }
    }
    let current = repository_settings()?;
    if settings.sources != current.sources
        || settings.proxy != current.proxy
        || settings.update_policy != current.update_policy
    {
        return Err("仓库设置已变更，请重新检查。".into());
    }
    *STATUS.lock().map_err(err)? = Some(CatalogState {
        index,
        current: status.clone(),
    });
    Ok(Catalog {
        revision: REVISION.fetch_add(1, Ordering::Relaxed) + 1,
        manifests,
        status,
        refresh_failed,
    })
}

fn verify_jpeg(bytes: &[u8], digest: &str) -> Result<(), String> {
    if !bytes.starts_with(&[0xff, 0xd8, 0xff])
        || !bytes.ends_with(&[0xff, 0xd9])
        || checksum(bytes) != digest
    {
        return Err("插件图片格式或校验值不匹配。".into());
    }
    Ok(())
}

fn read_image(game_id: &str, digest: &str, cache_only: bool) -> Result<Option<String>, String> {
    // Only resolve an image advertised for this plugin, never a caller-supplied URL.
    let entry = STATUS
        .lock()
        .map_err(err)?
        .as_ref()
        .and_then(|state| state.current.plugins.iter().find(|e| e.id == game_id))
        .filter(|e| {
            e.cover_sha256.as_deref() == Some(digest) || e.icon_sha256.as_deref() == Some(digest)
        })
        .cloned()
        .ok_or("插件图片已变更，请刷新目录。")?;
    entry.validate()?;
    let filename = format!("{digest}.jpg");
    let path = root().join("images").join(&filename);
    let cached = fs::File::open(&path)
        .ok()
        .and_then(|file| read_limited(file, IMAGE_LIMIT).ok())
        .filter(|bytes| verify_jpeg(bytes, digest).is_ok());
    let bytes = if let Some(bytes) = cached {
        bytes
    } else if cache_only {
        return Ok(None);
    } else {
        let settings = repository_settings()?;
        if !settings.sources.contains(&entry.repo) {
            return Err("仓库已移除。".into());
        }
        let bytes = fetch(&client(&settings)?, &entry.repo, &filename, IMAGE_LIMIT)?;
        verify_jpeg(&bytes, digest)?;
        atomic_save(&path, &bytes)?;
        bytes
    };
    Ok(Some(format!(
        "data:image/jpeg;base64,{}",
        STANDARD.encode(bytes)
    )))
}

#[tauri::command]
pub async fn plugin_image(
    game_id: String,
    digest: String,
    cached: Option<bool>,
) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        read_image(&game_id, &digest, cached.unwrap_or(false))
    })
    .await
    .map_err(err)?
}

fn verify_ui(bytes: Vec<u8>, digest: &str) -> Result<String, String> {
    if bytes.len() as u64 > UI_LIMIT || checksum(&bytes) != digest {
        return Err("插件界面文件过大或 SHA-256 校验失败。".into());
    }
    let source = String::from_utf8(bytes).map_err(|_| "插件界面文件必须为 UTF-8。")?;
    if source.trim().is_empty() {
        return Err("插件界面文件为空。".into());
    }
    Ok(source)
}

fn read_ui_file(path: &Path, digest: &str) -> Result<String, String> {
    verify_ui(
        read_limited(fs::File::open(path).map_err(err)?, UI_LIMIT)?,
        digest,
    )
}

fn ui_filename(digest: &str) -> String {
    format!("{digest}.js")
}

fn read_installed_ui(entry: &Entry, executable: &Path, digest: &str) -> Result<String, String> {
    if entry.ui_sha256.as_deref() != Some(digest) {
        return Err("插件界面与安装记录不匹配，请刷新或重新安装。".into());
    }
    read_ui_file(&executable.with_file_name(ui_filename(digest)), digest)
        .map_err(|reason| format!("本地插件界面不可用，请重新安装。{reason}"))
}

pub fn read_plugin_ui(
    game_id: &str,
    digest: &str,
    engine: &crate::Engine,
) -> Result<String, String> {
    let _guard = EDIT.lock().map_err(err)?;
    if !engine
        .lock()?
        .game_settings()?
        .iter()
        .any(|game| game.game_id == game_id)
    {
        return Err("请先安装或启用该游戏插件。".into());
    }
    let entry = installed(game_id)?;
    read_installed_ui(&entry, &entry.local(), digest)
}

fn selected(id: &str, hash: &str) -> Result<Entry, String> {
    let guard = STATUS.lock().map_err(err)?;
    let status = &guard.as_ref().ok_or("请先刷新仓库索引。")?.current;
    let entry = if id == "onemanager" {
        status.app.as_ref()
    } else {
        status.plugins.iter().find(|e| e.id == id)
    };
    entry
        .filter(|e| e.sha256 == hash)
        .cloned()
        .ok_or_else(|| "仓库版本发生变化，请重新确认。".into())
}
fn download(entry: &Entry, path: &Path) -> Result<(), String> {
    let settings = repository_settings()?;
    if path.exists() && verify_file(path, entry).is_ok() {
        return Ok(());
    }
    if !settings.sources.contains(&entry.repo) {
        return Err("仓库已移除。".into());
    }
    let raw = fetch(
        &client(&settings)?,
        &entry.repo,
        &entry.filename(),
        FILE_LIMIT,
    )?;
    if checksum(&raw) != entry.sha256 {
        return Err("下载文件 SHA-256 校验不通过，未安装。".into());
    }
    atomic_save(path, &raw)?;
    verify_file(path, entry)
}

fn stage_ui(
    entry: &Entry,
    executable: &Path,
    download: impl FnOnce(&str, &str) -> Result<Vec<u8>, String>,
) -> Result<(), String> {
    let Some(digest) = &entry.ui_sha256 else {
        return Ok(());
    };
    let filename = ui_filename(digest);
    let path = executable.with_file_name(&filename);
    if read_ui_file(&path, digest).is_ok() {
        return Ok(());
    }
    let source = verify_ui(download(&entry.repo, &filename)?, digest)?;
    atomic_save(&path, source.as_bytes())
}

fn download_ui(entry: &Entry, executable: &Path) -> Result<(), String> {
    stage_ui(entry, executable, |repo, filename| {
        let settings = repository_settings()?;
        if !settings.sources.iter().any(|source| source == repo) {
            return Err("仓库已移除。".into());
        }
        fetch(&client(&settings)?, repo, filename, UI_LIMIT)
    })
}

pub fn disable(id: &str, engine: &crate::Engine) -> Result<(), String> {
    let _guard = EDIT.lock().map_err(err)?;
    engine.lock()?.disable_game(id)?;
    plugins::release_workers(id);
    Ok(())
}

fn check_automatic(entry: &Entry, engine: &crate::Engine) -> Result<(), String> {
    let old = installed(&entry.id)?;
    if entry.repo != PRIMARY
        || repository_settings()?.update_policy != UpdatePolicy::Auto
        || old.repo != entry.repo
        || Version::parse(&old.version).map_err(err)?
            >= Version::parse(&entry.version).map_err(err)?
        || (old.ui_sha256.is_some() && entry.ui_sha256.is_none())
    {
        return Err("自动更新只适用于官方插件的较新兼容版本。".into());
    }
    let scheduler = engine.lock()?;
    scheduler.require_idle()?;
    if !scheduler
        .game_settings()?
        .iter()
        .any(|g| g.game_id == entry.id)
    {
        return Err("插件已停用。".into());
    }
    Ok(())
}

pub fn install(
    id: &str,
    automatic: bool,
    hash: &str,
    ui_hash: Option<&str>,
    engine: &crate::Engine,
) -> Result<(), String> {
    let _install = INSTALL.lock().map_err(err)?;
    if id == "onemanager" {
        return Err("不能把管理器作为插件安装。".into());
    }
    let mut entry = selected(id, hash)?;
    if entry.ui_sha256.as_deref() != ui_hash {
        return Err("仓库插件界面版本发生变化，请重新确认。".into());
    }
    if let Ok(old) = installed(id) {
        if old.repo != entry.repo
            || Version::parse(&old.version).map_err(err)?
                > Version::parse(&entry.version).map_err(err)?
        {
            return Err("拒绝更换已安装插件的来源或降级。".into());
        }
    }
    if automatic {
        check_automatic(&entry, engine)?;
    }
    entry.installed_version = None;
    entry.installed_repo = None;
    let path = entry.local();
    download(&entry, &path)?;
    // Stage both packages before the single receipt switch, including UI-only updates.
    download_ui(&entry, &path)?;
    let _guard = EDIT.lock().map_err(err)?;
    let latest = selected(id, hash)?;
    if latest.repo != entry.repo
        || latest.version != entry.version
        || latest.ui_sha256 != entry.ui_sha256
    {
        return Err("下载期间插件来源或版本发生变化，请重新检查。".into());
    }
    if automatic {
        check_automatic(&entry, engine)?;
    }
    let requirements = engine.lock()?.plugin_requirements(id)?;
    let manifest = plugins::describe_package(&path, id, &requirements.1)?;
    if requirements.0 && !manifest.can_launch {
        return Err("当前游戏已开启自动启动，新插件不支持该设置，未更换版本。".into());
    }
    if manifest.version != entry.version || manifest.game_id != id || manifest.name != entry.name {
        return Err("插件标识、名称或版本与仓库不一致。".into());
    }
    let scheduler = engine.lock()?;
    // Recheck after the potentially slow handshake. A timer or profile edit may have intervened.
    if scheduler.plugin_requirements(id)? != requirements {
        return Err("核对期间任务表或启动设置已变化，请重新安装。".into());
    }
    let record = receipt(id);
    let old = if record.try_exists().map_err(err)? {
        Some(fs::read(&record).map_err(err)?)
    } else {
        None
    };
    plugins::release_workers(id);
    atomic_save(&record, &serde_json::to_vec_pretty(&entry).map_err(err)?)?;
    if let Err(e) = scheduler.install_game(
        id,
        manifest.default_config["gamePath"]
            .as_str()
            .unwrap_or_default(),
    ) {
        plugins::release_workers(id);
        match old {
            Some(data) => atomic_save(&record, &data)?,
            None => fs::remove_file(&record).map_err(err)?,
        }
        return Err(e);
    }
    Ok(())
}

pub fn prepare_manager(hash: &str, engine: &crate::Engine) -> Result<(), String> {
    let _manager = MANAGER.lock().map_err(err)?;
    let _guard = EDIT.lock().map_err(err)?;
    let entry = selected("onemanager", hash)?;
    if entry.repo != PRIMARY
        || Version::parse(&entry.version).map_err(err)?
            <= Version::parse(env!("CARGO_PKG_VERSION")).map_err(err)?
    {
        return Err("请重新检查官方版本。".into());
    }
    let path = root().join("updates").join(entry.filename());
    verify_file(&path, &entry)?;
    let scheduler = engine.lock()?;
    scheduler.require_idle()?;
    crate::updater::prepare(&path, hash)?;
    scheduler.shutdown();
    Ok(())
}

#[tauri::command]
pub async fn download_manager(sha256: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = MANAGER.lock().map_err(err)?;
        let entry = selected("onemanager", &sha256)?;
        if entry.repo != PRIMARY
            || Version::parse(&entry.version).map_err(err)?
                <= Version::parse(env!("CARGO_PKG_VERSION")).map_err(err)?
        {
            return Err("没有更新的官方版本。".into());
        }
        let path = root().join("updates").join(entry.filename());
        download(&entry, &path)?;
        Ok(path.display().to_string())
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_manifest_cache_requires_valid_protocol_identity_and_contents() {
        let bytes = include_bytes!("plugins/zenless.json");
        let mut manifest: Manifest = serde_json::from_slice(bytes).unwrap();
        manifest.default_config = serde_json::json!({"gamePath": "saved.exe"});
        let entry: Entry = serde_json::from_value(serde_json::json!({
            "id": manifest.game_id, "name": manifest.name, "version": manifest.version,
            "sha256":checksum(b"test"), "notes":""
        }))
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("manifest.json");
        assert!(cached_manifest(&file, &entry).is_none());
        save_manifest(&file, &manifest).unwrap();
        assert_eq!(
            cached_manifest(&file, &entry).unwrap().default_config,
            manifest.default_config
        );
        let mut changed = entry.clone();
        changed.version = "99.0.0".into();
        assert!(cached_manifest(&file, &changed).is_none());
        let mut value: serde_json::Value = read_json(&file).unwrap();
        value[1]["defaultConfig"]["gamePath"] = "changed.exe".into();
        atomic_save(&file, &serde_json::to_vec(&value).unwrap()).unwrap();
        assert!(cached_manifest(&file, &entry).is_none());
        manifest.protocol += 1;
        save_manifest(&file, &manifest).unwrap();
        assert!(cached_manifest(&file, &entry).is_none());
    }

    #[test]
    #[ignore = "推送仓库后手动核对 GitHub Raw，只下载到内存，不运行程序"]
    fn published_registry_matches_local_build() {
        let http = client(&Settings::default()).unwrap();
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../registry");
        let raw = fetch(&http, PRIMARY, "index.json", INDEX_LIMIT).unwrap();
        let index = parse_index(&raw, PRIMARY).unwrap();
        assert_eq!(
            checksum(&raw),
            checksum(&fs::read(base.join("index.json")).unwrap())
        );
        for entry in index.plugins.iter().chain(index.app.iter()) {
            verify_file(&base.join(entry.filename()), entry).unwrap();
            let bytes = fetch(&http, PRIMARY, &entry.filename(), FILE_LIMIT).unwrap();
            assert_eq!(checksum(&bytes), entry.sha256, "{}", entry.filename());
            for digest in entry.cover_sha256.iter().chain(&entry.icon_sha256) {
                let file = format!("{digest}.jpg");
                verify_jpeg(&fetch(&http, PRIMARY, &file, IMAGE_LIMIT).unwrap(), digest).unwrap();
            }
            if let Some(digest) = &entry.ui_sha256 {
                let file = ui_filename(digest);
                read_ui_file(&base.join(&file), digest).unwrap();
                verify_ui(fetch(&http, PRIMARY, &file, UI_LIMIT).unwrap(), digest).unwrap();
            }
        }
    }

    #[test]
    fn ui_digest_is_optional_and_must_be_hexadecimal() {
        let mut raw = serde_json::json!({
            "protocol": 1,
            "plugins": [{
                "id": "test-game",
                "name": "test",
                "version": "1.2.3",
                "sha256": checksum(b"executable"),
                "notes": ""
            }]
        });
        let decode = |raw: &serde_json::Value| {
            parse_index(raw.to_string().as_bytes(), PRIMARY)
                .map(|mut index| index.plugins.remove(0))
        };
        let legacy = decode(&raw).unwrap();
        assert!(legacy.ui_sha256.is_none());
        assert!(serde_json::to_value(&legacy)
            .unwrap()
            .get("uiSha256")
            .is_none());
        let digest = checksum(b"export {}");
        raw["plugins"][0]["uiSha256"] = digest.to_ascii_uppercase().into();
        assert_eq!(
            decode(&raw).unwrap().ui_sha256.as_deref(),
            Some(digest.as_str())
        );
        for invalid in [
            "../resources/ui.js".to_owned(),
            "z".repeat(64),
            "a".repeat(63),
        ] {
            raw["plugins"][0]["uiSha256"] = invalid.into();
            assert!(decode(&raw).is_err());
        }
    }

    #[test]
    fn ui_source_requires_matching_digest_and_nonempty_utf8_within_limit() {
        let source = "export const title = '界面'";
        let digest = checksum(source.as_bytes());
        assert_eq!(
            verify_ui(source.as_bytes().to_vec(), &digest).unwrap(),
            source
        );
        assert!(verify_ui(b"export {}".to_vec(), &digest).is_err());
        for invalid in [
            vec![],
            b" \t\n".to_vec(),
            vec![0xff],
            vec![b'a'; UI_LIMIT as usize + 1],
        ] {
            let digest = checksum(&invalid);
            assert!(verify_ui(invalid, &digest).is_err());
        }
    }

    #[test]
    fn ui_cache_uses_selected_source_and_cannot_replace_an_installed_digest() {
        let old_source = "export const title = 'old'";
        let old_hash = checksum(old_source.as_bytes());
        let new_source = "export const title = 'new'";
        let new_hash = checksum(new_source.as_bytes());
        let raw = serde_json::json!({
            "protocol": 1,
            "plugins": [{
                "id": "test-game",
                "name": "test",
                "version": "1.2.3",
                "sha256": checksum(b"executable"),
                "notes": "",
                "repo": "untrusted/override",
                "uiSha256": old_hash
            }]
        });
        let old = parse_index(raw.to_string().as_bytes(), "selected/source")
            .unwrap()
            .plugins
            .remove(0);
        let mut new = old.clone();
        new.ui_sha256 = Some(new_hash.clone());
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("plugin.exe");
        stage_ui(&old, &executable, |repo, filename| {
            assert_eq!(repo, "selected/source");
            assert_eq!(filename, format!("{old_hash}.js"));
            Ok(old_source.as_bytes().to_vec())
        })
        .unwrap();
        stage_ui(&old, &executable, |_, _| {
            panic!("valid UI should use the cache")
        })
        .unwrap();
        assert!(stage_ui(&new, &executable, |_, _| Ok(old_source.as_bytes().to_vec())).is_err());
        assert_eq!(
            read_installed_ui(&old, &executable, &old_hash).unwrap(),
            old_source
        );
        assert!(read_installed_ui(&new, &executable, &new_hash).is_err());
        assert!(read_installed_ui(&old, &executable, "../plugin.exe").is_err());

        stage_ui(&new, &executable, |_, _| Ok(new_source.as_bytes().to_vec())).unwrap();
        assert!(read_installed_ui(&old, &executable, &new_hash).is_err());
        assert_eq!(
            read_installed_ui(&new, &executable, &new_hash).unwrap(),
            new_source
        );
        let catalog = CatalogManifest {
            manifest: old.stub(),
            ui_sha256: old.ui_sha256.clone(),
        };
        assert_eq!(serde_json::to_value(catalog).unwrap()["uiSha256"], old_hash);

        atomic_save(&dir.path().join(ui_filename(&old_hash)), b"tampered").unwrap();
        assert!(read_installed_ui(&old, &executable, &old_hash).is_err());
        stage_ui(&old, &executable, |_, _| Ok(old_source.as_bytes().to_vec())).unwrap();
        assert_eq!(
            read_installed_ui(&old, &executable, &old_hash).unwrap(),
            old_source
        );
    }

    #[test]
    fn artwork_requires_a_matching_digest_and_jpeg() {
        let jpeg = include_bytes!("../../src/assets/games/wuthering-waves-icon.jpg");
        assert!(verify_jpeg(jpeg, &checksum(jpeg)).is_ok());
        assert!(verify_jpeg(jpeg, &checksum(b"changed")).is_err());
        assert!(verify_jpeg(b"html", &checksum(b"html")).is_err());
        let mut item = serde_json::json!({"id":"test-game","name":"test","version":"1.2.3","sha256":checksum(b"data"),"notes":"","coverSha256":"../cover.jpg"});
        let decode = |item: &serde_json::Value| {
            parse_index(
                serde_json::json!({"protocol":1,"plugins":[item],"planned":["old"]})
                    .to_string()
                    .as_bytes(),
                PRIMARY,
            )
        };
        assert!(decode(&item).is_err());
        item["coverSha256"] = checksum(jpeg).into();
        let index = decode(&item).unwrap();
        assert_eq!(index.plugins.len(), 1);
        assert!(index.plugins[0].icon_sha256.is_none());
    }
    #[test]
    fn rejects_unsafe_ambiguous_or_duplicate_sources_and_proxies() {
        for bad in [
            "x/..",
            "x/../y",
            "user@host/repo",
            "/repo",
            "https://other/?",
            "Azathrix/OneManager",
        ] {
            let mut s = Settings::default();
            s.sources.push(bad.into());
            assert!(client(&s).is_err());
        }
        for proxy in [
            "file:///local",
            "http://user:pass@localhost",
            "http://localhost/a",
            "http://localhost#x",
        ] {
            assert!(client(&Settings {
                proxy: proxy.into(),
                ..Settings::default()
            })
            .is_err());
        }
        for proxy in [
            "direct",
            "http://127.0.0.1:7890",
            "socks5h://localhost:1080",
        ] {
            assert!(client(&Settings {
                proxy: proxy.into(),
                ..Settings::default()
            })
            .is_ok());
        }
    }
    #[test]
    fn old_preferences_default_to_auto_and_unknown_modes_are_rejected() {
        let mut settings = serde_json::json!({"sources":[PRIMARY],"proxy":"direct"});
        let old: Settings = serde_json::from_value(settings.clone()).unwrap();
        assert!(old.update_policy == UpdatePolicy::Auto);
        for policy in ["notify", "manual", "auto"] {
            settings["updatePolicy"] = policy.into();
            let parsed: Settings = serde_json::from_value(settings.clone()).unwrap();
            assert_eq!(serde_json::to_value(parsed).unwrap(), settings);
        }
        settings["updatePolicy"] = "invalid".into();
        assert!(serde_json::from_value::<Settings>(settings).is_err());
    }
    #[test]
    fn remote_metadata_cannot_choose_source_executable_or_override_manager() {
        let mut item = serde_json::json!({"id":"test-game","name":"test","version":"1.2.3","sha256":checksum(b"data"),"notes":"test","repo":"fake/repo","installedVersion":"1.0.0","installedRepo":"fake/other"});
        let decode = |item: &serde_json::Value| {
            parse_index(
                serde_json::json!({"protocol":1,"app":item,"plugins":[item]})
                    .to_string()
                    .as_bytes(),
                "other/source",
            )
        };
        let index = decode(&item).unwrap();
        assert!(index.app.is_none());
        let entry = &index.plugins[0];
        assert_eq!(entry.repo, "other/source");
        assert_eq!(entry.installed_version, None);
        assert_eq!(entry.installed_repo, None);
        assert_eq!(entry.filename(), "test-game-1.2.3.exe");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        atomic_save(&path, b"data").unwrap();
        verify_file(&path, entry).unwrap();
        atomic_save(&path, b"modified").unwrap();
        assert!(verify_file(&path, entry).is_err());
        for invalid in ["../a", "a/b", "a\\b", "C:", ""] {
            item["id"] = invalid.into();
            assert!(decode(&item).is_err());
        }
        assert!(read_limited(&b"data"[..], 3).is_err());
    }
}
