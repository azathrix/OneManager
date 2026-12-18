//! 通用环境依赖管理器：按 `<app_data_dir>/repository/runtimes/<id>/<sha256>/` 共享缓存，
//! 负责依赖状态检测、离线/远程下载、SHA-256 强制校验、防 zip-slip 安全解压、
//! 运行时路径注入以及本机运行环境体检（Windows OCR / WGC / 提权状态）。

use om_engine::{
    package::{validate_safe_rel_path, DependencyKind, DependencySpec},
    vision::windows_ocr_available,
};
use reqwest::{blocking::Client, redirect::Policy, Proxy, Url};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    mem::size_of,
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::{Component, Path, PathBuf},
    time::Duration,
};
use windows::{
    Graphics::Capture::GraphicsCaptureSession,
    Win32::{
        Foundation::HANDLE,
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::{
            Threading::{GetCurrentProcess, OpenProcessToken},
            WinRT::{RoInitialize, RO_INIT_MULTITHREADED},
        },
    },
    
};
use zip::ZipArchive;

const VERIFIED_FILE: &str = ".verified";
const ZIP_MAGIC: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];
const MAX_DEPENDENCY_BYTES: u64 = 512 * 1024 * 1024;
const MAX_EXTRACT_BYTES: u64 = 1024 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DependencyStatus {
    pub id: String,
    pub kind: DependencyKind,
    pub version: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub required: bool,
    pub ready: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CachedRuntime {
    pub id: String,
    pub sha256: String,
    pub local_path: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentReport {
    pub windows_ocr_zh_hans: bool,
    pub wgc_supported: bool,
    pub elevated: bool,
    pub cached_runtimes: Vec<CachedRuntime>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct VerifiedMeta {
    target_rel: String,
    size_bytes: u64,
}

fn runtimes_root(data_dir: &Path) -> PathBuf {
    data_dir.join("repository").join("runtimes")
}

fn valid_dep_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn normalize_sha256(sha: &str) -> Result<String, String> {
    let trimmed = sha.trim();
    if trimmed.len() != 64 || !trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("依赖的 SHA-256 摘要格式无效（须为 64 位十六进制）。".into());
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn dep_cache_dir(data_dir: &Path, id: &str, sha256_lower: &str) -> PathBuf {
    runtimes_root(data_dir).join(id).join(sha256_lower)
}

fn read_verified_target(dep_dir: &Path) -> Option<(PathBuf, u64)> {
    let marker = dep_dir.join(VERIFIED_FILE);
    let raw = fs::read(&marker).ok()?;
    let meta: VerifiedMeta = serde_json::from_slice(&raw).ok()?;
    let target = if meta.target_rel.is_empty() {
        dep_dir.to_path_buf()
    } else {
        validate_safe_rel_path(&meta.target_rel, "targetRel").ok()?;
        dep_dir.join(&meta.target_rel)
    };
    if !target.exists() {
        return None;
    }
    if target.is_dir() {
        // 目录型依赖除 .verified 外至少应包含一个实际条目。
        let has_content = fs::read_dir(&target).ok()?.flatten().any(|entry| {
            entry.file_name().to_str() != Some(VERIFIED_FILE)
        });
        if !has_content {
            return None;
        }
    } else if !target.is_file() {
        return None;
    }
    Some((target, meta.size_bytes))
}

/// 检查插件声明的所有依赖在本地共享缓存中的就绪状态。
pub fn inspect_dependencies(data_dir: &Path, deps: &[DependencySpec]) -> Vec<DependencyStatus> {
    deps.iter()
        .map(|dep| {
            if !valid_dep_id(&dep.id) {
                return DependencyStatus {
                    id: dep.id.clone(),
                    kind: dep.kind,
                    version: dep.version.clone(),
                    sha256: dep.sha256.clone(),
                    size_bytes: dep.size_bytes,
                    required: dep.required,
                    ready: false,
                    local_path: None,
                    reason: Some("依赖标识无效".into()),
                };
            }
            let Ok(sha) = normalize_sha256(&dep.sha256) else {
                return DependencyStatus {
                    id: dep.id.clone(),
                    kind: dep.kind,
                    version: dep.version.clone(),
                    sha256: dep.sha256.clone(),
                    size_bytes: dep.size_bytes,
                    required: dep.required,
                    ready: false,
                    local_path: None,
                    reason: Some("SHA-256 摘要格式无效".into()),
                };
            };
            let dir = dep_cache_dir(data_dir, &dep.id, &sha);
            if let Some((target, _)) = read_verified_target(&dir) {
                DependencyStatus {
                    id: dep.id.clone(),
                    kind: dep.kind,
                    version: dep.version.clone(),
                    sha256: sha,
                    size_bytes: dep.size_bytes,
                    required: dep.required,
                    ready: true,
                    local_path: Some(target.to_string_lossy().into_owned()),
                    reason: None,
                }
            } else {
                DependencyStatus {
                    id: dep.id.clone(),
                    kind: dep.kind,
                    version: dep.version.clone(),
                    sha256: sha,
                    size_bytes: dep.size_bytes,
                    required: dep.required,
                    ready: false,
                    local_path: None,
                    reason: Some("未安装".into()),
                }
            }
        })
        .collect()
}

/// 确保单个依赖已下载、校验并就绪；若缓存中已有 `.verified` 且内容完整则直接复用。
pub fn ensure_dependency(
    data_dir: &Path,
    dep: &DependencySpec,
    sources: &[String],
    proxy: &str,
    dev_registry_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    if !valid_dep_id(&dep.id) {
        return Err(format!("依赖标识 '{}' 无效。", dep.id));
    }
    let sha_expected = normalize_sha256(&dep.sha256)?;
    let dep_dir = dep_cache_dir(data_dir, &dep.id, &sha_expected);

    if let Some((existing, _)) = read_verified_target(&dep_dir) {
        return Ok(existing);
    }

    if let Some(sub) = &dep.extract_to {
        validate_safe_rel_path(sub, "extractTo").map_err(|e| e.message)?;
    }

    let root = runtimes_root(data_dir);
    fs::create_dir_all(&root).map_err(|e| format!("无法创建运行库缓存目录：{e}"))?;

    // 将依赖流式写入临时文件并同步计算 SHA-256，校验失败时 NamedTempFile 自动删除。
    let mut temp = tempfile::NamedTempFile::new_in(&root)
        .map_err(|e| format!("无法创建依赖临时文件：{e}"))?;
    let (actual_sha, downloaded_bytes, source_name) =
        fetch_dependency_to_temp(dep, sources, proxy, dev_registry_dir, temp.as_file_mut())?;

    if actual_sha != sha_expected {
        drop(temp);
        return Err(format!(
            "依赖 '{}' SHA-256 校验失败（期望 {sha_expected}，实际 {actual_sha}），已丢弃临时文件。",
            dep.id
        ));
    }

    let is_zip = is_zip_archive(temp.path(), &source_name)?;

    if dep_dir.exists() {
        let _ = fs::remove_dir_all(&dep_dir);
    }
    fs::create_dir_all(&dep_dir).map_err(|e| format!("无法创建依赖目录：{e}"))?;

    let (target_path, target_rel) = if is_zip {
        let (extract_dir, rel) = match dep.extract_to.as_deref() {
            Some(sub) => {
                let normalized = sub.replace('\\', "/");
                (dep_dir.join(&normalized), normalized)
            }
            None => (dep_dir.clone(), String::new()),
        };
        if let Err(err) = extract_zip_safely(temp.path(), &extract_dir) {
            let _ = fs::remove_dir_all(&dep_dir);
            return Err(err);
        }
        (extract_dir, rel)
    } else {
        let filename = derive_safe_filename(&source_name, &dep.id);
        let (dest, rel) = match dep.extract_to.as_deref() {
            Some(sub) => {
                let normalized = sub.replace('\\', "/");
                let sub_dir = dep_dir.join(&normalized);
                fs::create_dir_all(&sub_dir).map_err(|e| format!("创建依赖子目录失败：{e}"))?;
                (sub_dir.join(&filename), format!("{normalized}/{filename}"))
            }
            None => (dep_dir.join(&filename), filename),
        };
        if let Err(e) = temp.persist(&dest) {
            let _ = fs::remove_dir_all(&dep_dir);
            return Err(format!("保存依赖文件失败：{e}"));
        }
        (dest, rel)
    };

    let meta = VerifiedMeta {
        target_rel,
        size_bytes: downloaded_bytes,
    };
    let meta_bytes =
        serde_json::to_vec_pretty(&meta).map_err(|e| format!("序列化依赖校验标记失败：{e}"))?;
    atomic_write(&dep_dir.join(VERIFIED_FILE), &meta_bytes)?;

    Ok(target_path)
}

fn fetch_dependency_to_temp(
    dep: &DependencySpec,
    sources: &[String],
    proxy: &str,
    dev_registry_dir: Option<&Path>,
    out: &mut File,
) -> Result<(String, u64, String), String> {
    if let Some(repo_path) = dep
        .repo_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        validate_safe_rel_path(repo_path, "repoPath").map_err(|e| e.message)?;
        let normalized_rel = repo_path.replace('\\', "/");
        if let Some(local_repo) = dev_registry_dir {
            let base = fs::canonicalize(local_repo)
                .map_err(|e| format!("无法访问本地测试仓库：{e}"))?;
            let candidate = base.join(&normalized_rel);
            let canonical = fs::canonicalize(&candidate)
                .map_err(|e| format!("本地仓库缺少依赖文件 '{normalized_rel}'：{e}"))?;
            if !canonical.starts_with(&base) || !canonical.is_file() {
                return Err(format!("依赖路径 '{normalized_rel}' 无效或越界。"));
            }
            let mut file =
                File::open(&canonical).map_err(|e| format!("读取本地依赖文件失败：{e}"))?;
            let (sha, size) = copy_and_hash_limited(&mut file, out, MAX_DEPENDENCY_BYTES)?;
            return Ok((sha, size, normalized_rel));
        }

        let http = build_http_client(proxy, Policy::none())?;
        let mut last_err = String::from("未配置可用仓库源。");
        for source in sources {
            let url = format!(
                "https://raw.githubusercontent.com/{source}/main/registry/{normalized_rel}"
            );
            match download_url_to_file(&http, &url, out) {
                Ok((sha, size)) => return Ok((sha, size, normalized_rel)),
                Err(e) => {
                    last_err = format!("{source}: {e}");
                    reset_temp_file(out)?;
                }
            }
        }
        return Err(format!("从仓库下载依赖 '{}' 失败（{last_err}）。", dep.id));
    }

    if let Some(url_str) = dep.url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let parsed = Url::parse(url_str).map_err(|_| format!("依赖 '{}' 的下载链接无效。", dep.id))?;
        if parsed.scheme() != "https" || parsed.host().is_none() {
            return Err(format!("依赖 '{}' 仅允许使用 https:// 下载链接。", dep.id));
        }
        let policy = Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                attempt.error("重定向次数过多")
            } else if attempt.url().scheme() != "https" {
                attempt.error("拒绝重定向到非 HTTPS 链接")
            } else {
                attempt.follow()
            }
        });
        let http = build_http_client(proxy, policy)?;
        let (sha, size) = download_url_to_file(&http, parsed.as_str(), out)?;
        let name = parsed
            .path_segments()
            .and_then(|mut segs| segs.next_back())
            .unwrap_or(&dep.id)
            .to_string();
        return Ok((sha, size, name));
    }

    Err(format!("依赖 '{}' 未指定 repoPath 或 url 下载来源。", dep.id))
}

fn build_http_client(proxy: &str, redirect: Policy) -> Result<Client, String> {
    let mut builder = Client::builder()
        .redirect(redirect)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(300))
        .user_agent(concat!("OneManager/", env!("CARGO_PKG_VERSION")));
    match proxy.trim() {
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
    builder
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败：{e}"))
}

fn download_url_to_file(
    http: &Client,
    url: &str,
    out: &mut File,
) -> Result<(String, u64), String> {
    let mut response = http
        .get(url)
        .send()
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("网络下载失败（{}）", e.without_url()))?;
    if response
        .content_length()
        .is_some_and(|n| n > MAX_DEPENDENCY_BYTES)
    {
        return Err("依赖文件大小超出 512 MiB 上限。".into());
    }
    copy_and_hash_limited(&mut response, out, MAX_DEPENDENCY_BYTES)
}

fn reset_temp_file(file: &mut File) -> Result<(), String> {
    use std::io::{Seek, SeekFrom};
    file.set_len(0).map_err(|e| e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    Ok(())
}

fn copy_and_hash_limited(
    input: &mut impl Read,
    out: &mut File,
    limit: u64,
) -> Result<(String, u64), String> {
    let mut digest = Sha256::new();
    let mut buf = [0u8; 65536];
    let mut total = 0u64;
    loop {
        let n = input.read(&mut buf).map_err(|e| format!("读取依赖数据失败：{e}"))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > limit {
            return Err("依赖文件大小超出限制。".into());
        }
        digest.update(&buf[..n]);
        out.write_all(&buf[..n])
            .map_err(|e| format!("写入临时文件失败：{e}"))?;
    }
    out.flush().map_err(|e| format!("刷新临时文件失败：{e}"))?;
    Ok((hex_lower(&digest.finalize()), total))
}

fn hex_lower(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn is_zip_archive(path: &Path, source_name: &str) -> Result<bool, String> {
    if source_name.to_ascii_lowercase().ends_with(".zip") {
        return Ok(true);
    }
    let mut f = File::open(path).map_err(|e| format!("打开临时文件失败：{e}"))?;
    let mut header = [0u8; 4];
    let n = f.read(&mut header).map_err(|e| format!("读取文件头失败：{e}"))?;
    Ok(n == 4 && header == ZIP_MAGIC)
}

fn extract_zip_safely(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir).map_err(|e| format!("创建解压目录失败：{e}"))?;
    let canonical_root =
        fs::canonicalize(dest_dir).map_err(|e| format!("规范化解压目录失败：{e}"))?;
    let file = File::open(zip_path).map_err(|e| format!("打开 ZIP 文件失败：{e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("无效的 ZIP 压缩包：{e}"))?;

    let mut total_written = 0u64;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("读取 ZIP 条目失败：{e}"))?;
        let Some(rel) = entry.enclosed_name() else {
            return Err(format!("ZIP 压缩包包含非法越界路径：'{}'", entry.name()));
        };
        if rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return Err(format!("ZIP 压缩包包含非法路径组件：'{}'", entry.name()));
        }
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                return Err(format!("ZIP 压缩包禁止包含符号链接：'{}'", entry.name()));
            }
        }
        let target = canonical_root.join(&rel);
        if !target.starts_with(&canonical_root) {
            return Err(format!("ZIP 条目解压目标越界：'{}'", entry.name()));
        }
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| format!("创建解压子目录失败：{e}"))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建解压父目录失败：{e}"))?;
        }
        let mut out = File::create(&target).map_err(|e| format!("创建解压文件失败：{e}"))?;
        let mut buf = [0u8; 65536];
        loop {
            let n = entry
                .read(&mut buf)
                .map_err(|e| format!("解压 ZIP 内容失败：{e}"))?;
            if n == 0 {
                break;
            }
            total_written += n as u64;
            if total_written > MAX_EXTRACT_BYTES {
                return Err("ZIP 解压总大小超出 1 GiB 上限。".into());
            }
            out.write_all(&buf[..n])
                .map_err(|e| format!("写入解压文件失败：{e}"))?;
        }
    }
    Ok(())
}

fn derive_safe_filename(source_name: &str, fallback_id: &str) -> String {
    let candidate = source_name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(fallback_id)
        .trim();
    if !candidate.is_empty()
        && candidate != "."
        && candidate != ".."
        && candidate != VERIFIED_FILE
        && candidate.len() <= 128
        && candidate
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        candidate.to_string()
    } else {
        fallback_id.to_string()
    }
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let dir = path.parent().ok_or("无效的写入路径。")?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut temp = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    temp.write_all(bytes).map_err(|e| e.to_string())?;
    temp.as_file().sync_all().map_err(|e| e.to_string())?;
    temp.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

/// 构造注入给 Lua Runner 的 `runtime_paths` 映射表。
/// 除每个已就绪依赖的 `id -> local_path` 外，当依赖 `kind` 为 `onnxruntime` 或 `ocr-pack` 时，
/// 同时写入 `om-engine` 约定的 `"onnxruntime"` / `"ocr-pack"` 键名。
pub fn resolve_runtime_paths(data_dir: &Path, deps: &[DependencySpec]) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for status in inspect_dependencies(data_dir, deps) {
        if !status.ready {
            continue;
        }
        let Some(local_path) = status.local_path else {
            continue;
        };
        map.insert(status.id.clone(), local_path.clone());
        match status.kind {
            DependencyKind::Onnxruntime => {
                map.entry("onnxruntime".to_string()).or_insert(local_path);
            }
            DependencyKind::OcrPack => {
                map.entry("ocr-pack".to_string()).or_insert(local_path);
            }
            DependencyKind::OnnxModel | DependencyKind::Data => {}
        }
    }
    map
}

/// 扫描本地所有已缓存的共享运行库，供无特定插件上下文的工具（如调试工作台 OCR 预览）使用。
pub fn scan_cached_runtime_paths(data_dir: &Path) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for item in enumerate_cached_runtimes(data_dir) {
        let path = Path::new(&item.local_path);
        map.entry(item.id.clone())
            .or_insert_with(|| item.local_path.clone());
        if (path.is_file()
            && path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("onnxruntime.dll")))
            || (path.is_dir() && path.join("onnxruntime.dll").is_file())
        {
            map.entry("onnxruntime".to_string())
                .or_insert_with(|| item.local_path.clone());
        }
        if path.is_dir()
            && path.join("det.onnx").is_file()
            && path.join("rec.onnx").is_file()
            && path.join("keys.txt").is_file()
        {
            map.entry("ocr-pack".to_string())
                .or_insert_with(|| item.local_path.clone());
        }
    }
    map
}

fn enumerate_cached_runtimes(data_dir: &Path) -> Vec<CachedRuntime> {
    let root = runtimes_root(data_dir);
    let Ok(id_dirs) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut list = Vec::new();
    for id_entry in id_dirs.flatten() {
        if !id_entry.file_type().is_ok_and(|ft| ft.is_dir()) {
            continue;
        }
        let id = id_entry.file_name().to_string_lossy().into_owned();
        if !valid_dep_id(&id) {
            continue;
        }
        let Ok(sha_dirs) = fs::read_dir(id_entry.path()) else {
            continue;
        };
        for sha_entry in sha_dirs.flatten() {
            if !sha_entry.file_type().is_ok_and(|ft| ft.is_dir()) {
                continue;
            }
            let sha = sha_entry.file_name().to_string_lossy().into_owned();
            if normalize_sha256(&sha).is_err() {
                continue;
            }
            if let Some((target, size_bytes)) = read_verified_target(&sha_entry.path()) {
                list.push(CachedRuntime {
                    id: id.clone(),
                    sha256: sha.to_ascii_lowercase(),
                    local_path: target.to_string_lossy().into_owned(),
                    size_bytes,
                });
            }
        }
    }
    list.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.sha256.cmp(&b.sha256)));
    list
}

fn check_wgc_supported() -> bool {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

fn check_elevated() -> bool {
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let _owned = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut written = 0u32;
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut written,
        )
    }
    .is_ok();
    ok && elevation.TokenIsElevated != 0
}

/// 检测本机运行环境（Windows 简中 OCR、WGC、提权状态）与已缓存的共享运行库列表。
pub fn check_environment(data_dir: &Path) -> EnvironmentReport {
    EnvironmentReport {
        windows_ocr_zh_hans: windows_ocr_available("zh-Hans"),
        wgc_supported: check_wgc_supported(),
        elevated: check_elevated(),
        cached_runtimes: enumerate_cached_runtimes(data_dir),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tempfile::TempDir;
    use zip::{write::SimpleFileOptions, ZipWriter};

    fn make_zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            for (name, data) in entries {
                writer.start_file(*name, opts).unwrap();
                writer.write_all(data).unwrap();
            }
            writer.finish().unwrap();
        }
        buf.into_inner()
    }

    fn sha256_of(bytes: &[u8]) -> String {
        hex_lower(&Sha256::digest(bytes))
    }

    #[test]
    fn download_verify_share_cache_and_resolve_runtime_paths() {
        let data = TempDir::new().unwrap();
        let repo = TempDir::new().unwrap();
        let runtimes_repo = repo.path().join("runtimes");
        fs::create_dir_all(&runtimes_repo).unwrap();

        let ocr_zip = make_zip_bytes(&[
            ("det.onnx", b"fake-det"),
            ("rec.onnx", b"fake-rec"),
            ("keys.txt", b"a\nb\n"),
        ]);
        let ocr_sha = sha256_of(&ocr_zip);
        let ocr_src = runtimes_repo.join("ppocr-v4.zip");
        fs::write(&ocr_src, &ocr_zip).unwrap();

        let ort_bytes = b"fake-onnxruntime-dll-payload";
        let ort_sha = sha256_of(ort_bytes);
        let ort_src = runtimes_repo.join("onnxruntime.dll");
        fs::write(&ort_src, ort_bytes).unwrap();

        let ocr_dep = DependencySpec {
            id: "ppocr-v4-zh".into(),
            kind: DependencyKind::OcrPack,
            version: "4.0.0".into(),
            sha256: ocr_sha.clone(),
            size_bytes: ocr_zip.len() as u64,
            repo_path: Some("runtimes/ppocr-v4.zip".into()),
            url: None,
            extract_to: None,
            required: true,
        };
        let ort_dep = DependencySpec {
            id: "ort-1.20".into(),
            kind: DependencyKind::Onnxruntime,
            version: "1.20.0".into(),
            sha256: ort_sha.clone(),
            size_bytes: ort_bytes.len() as u64,
            repo_path: Some("runtimes/onnxruntime.dll".into()),
            url: None,
            extract_to: None,
            required: true,
        };

        // 初始状态未安装
        let initial = inspect_dependencies(data.path(), &[ocr_dep.clone(), ort_dep.clone()]);
        assert_eq!(initial.len(), 2);
        assert!(!initial[0].ready);
        assert!(!initial[1].ready);

        // 从本地测试仓库下载并校验
        let ocr_path = ensure_dependency(
            data.path(),
            &ocr_dep,
            &[],
            "",
            Some(repo.path()),
        )
        .unwrap();
        assert!(ocr_path.join("det.onnx").is_file());
        assert!(ocr_path.join("rec.onnx").is_file());
        assert!(ocr_path.join("keys.txt").is_file());

        let ort_path = ensure_dependency(
            data.path(),
            &ort_dep,
            &[],
            "",
            Some(repo.path()),
        )
        .unwrap();
        assert!(ort_path.is_file());
        assert_eq!(fs::read(&ort_path).unwrap(), ort_bytes);

        // 删除源文件后，第二个插件声明相同 id/sha256 仍直接复用共享缓存（不重复下载）
        fs::remove_file(&ocr_src).unwrap();
        let reused = ensure_dependency(data.path(), &ocr_dep, &[], "", Some(repo.path())).unwrap();
        assert_eq!(reused, ocr_path);

        // inspect_dependencies 均已就绪
        let ready = inspect_dependencies(data.path(), &[ocr_dep.clone(), ort_dep.clone()]);
        assert!(ready.iter().all(|s| s.ready && s.local_path.is_some()));

        // resolve_runtime_paths 同时注入原始 id 以及 onnxruntime / ocr-pack 约定键名
        let paths = resolve_runtime_paths(data.path(), &[ocr_dep, ort_dep]);
        assert_eq!(paths.get("ppocr-v4-zh").map(String::as_str), Some(ocr_path.to_string_lossy().as_ref()));
        assert_eq!(paths.get("ocr-pack").map(String::as_str), Some(ocr_path.to_string_lossy().as_ref()));
        assert_eq!(paths.get("ort-1.20").map(String::as_str), Some(ort_path.to_string_lossy().as_ref()));
        assert_eq!(paths.get("onnxruntime").map(String::as_str), Some(ort_path.to_string_lossy().as_ref()));

        // scan_cached_runtime_paths 也能自动发现两者
        let scanned = scan_cached_runtime_paths(data.path());
        assert!(scanned.contains_key("onnxruntime"));
        assert!(scanned.contains_key("ocr-pack"));

        // check_environment 列出 2 个共享缓存
        let report = check_environment(data.path());
        assert_eq!(report.cached_runtimes.len(), 2);
        assert!(report.cached_runtimes.iter().any(|r| r.id == "ppocr-v4-zh" && r.sha256 == ocr_sha));
        assert!(report.cached_runtimes.iter().any(|r| r.id == "ort-1.20" && r.sha256 == ort_sha));
    }

    #[test]
    fn rejects_tampered_sha256_and_cleans_up_temp_file() {
        let data = TempDir::new().unwrap();
        let repo = TempDir::new().unwrap();
        fs::create_dir_all(repo.path().join("runtimes")).unwrap();
        fs::write(repo.path().join("runtimes/bad.bin"), b"tampered-content").unwrap();

        let dep = DependencySpec {
            id: "bad-dep".into(),
            kind: DependencyKind::Data,
            version: "1.0.0".into(),
            sha256: "a".repeat(64),
            size_bytes: 16,
            repo_path: Some("runtimes/bad.bin".into()),
            url: None,
            extract_to: None,
            required: true,
        };

        let err = ensure_dependency(data.path(), &dep, &[], "", Some(repo.path())).unwrap_err();
        assert!(err.contains("SHA-256"), "unexpected error: {err}");

        let status = inspect_dependencies(data.path(), &[dep]);
        assert!(!status[0].ready);

        // runtimes 根目录下不应残留临时文件
        let leftovers: Vec<_> = fs::read_dir(runtimes_root(data.path()))
            .unwrap()
            .flatten()
            .collect();
        assert!(leftovers.is_empty(), "临时文件未清理：{leftovers:?}");
    }

    #[test]
    fn rejects_zip_slip_archive() {
        let data = TempDir::new().unwrap();
        let repo = TempDir::new().unwrap();
        fs::create_dir_all(repo.path().join("runtimes")).unwrap();

        let evil_zip = make_zip_bytes(&[("../escaped.txt", b"pwned")]);
        let evil_sha = sha256_of(&evil_zip);
        fs::write(repo.path().join("runtimes/evil.zip"), &evil_zip).unwrap();

        let dep = DependencySpec {
            id: "evil-zip".into(),
            kind: DependencyKind::Data,
            version: "1.0.0".into(),
            sha256: evil_sha,
            size_bytes: evil_zip.len() as u64,
            repo_path: Some("runtimes/evil.zip".into()),
            url: None,
            extract_to: None,
            required: true,
        };

        let err = ensure_dependency(data.path(), &dep, &[], "", Some(repo.path())).unwrap_err();
        assert!(err.contains("越界") || err.contains("非法"), "unexpected error: {err}");
        assert!(!runtimes_root(data.path()).join("evil-zip").join("escaped.txt").exists());
        assert!(!data.path().join("escaped.txt").exists());
    }

    #[test]
    fn supports_extract_to_subdirectory_and_rejects_non_https_url() {
        let data = TempDir::new().unwrap();
        let repo = TempDir::new().unwrap();
        fs::create_dir_all(repo.path().join("runtimes")).unwrap();

        let zip_bytes = make_zip_bytes(&[("dict.txt", b"hello")]);
        let sha = sha256_of(&zip_bytes);
        fs::write(repo.path().join("runtimes/dict.zip"), &zip_bytes).unwrap();

        let dep = DependencySpec {
            id: "demo-dict".into(),
            kind: DependencyKind::Data,
            version: "0.1.0".into(),
            sha256: sha.clone(),
            size_bytes: zip_bytes.len() as u64,
            repo_path: Some("runtimes/dict.zip".into()),
            url: None,
            extract_to: Some("sub/dict".into()),
            required: false,
        };

        let out_dir = ensure_dependency(data.path(), &dep, &[], "", Some(repo.path())).unwrap();
        assert!(out_dir.ends_with(Path::new("sub").join("dict")));
        assert_eq!(fs::read_to_string(out_dir.join("dict.txt")).unwrap(), "hello");

        let http_dep = DependencySpec {
            id: "insecure-dep".into(),
            kind: DependencyKind::Data,
            version: "0.1.0".into(),
            sha256: sha,
            size_bytes: 5,
            repo_path: None,
            url: Some("http://example.com/file.zip".into()),
            extract_to: None,
            required: false,
        };
        let err = ensure_dependency(data.path(), &http_dep, &[], "", None).unwrap_err();
        assert!(err.contains("https://"), "unexpected error: {err}");
    }
}
