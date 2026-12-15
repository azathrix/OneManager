use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::Value;
use std::{fs::File, io::Read, path::Path};

// 启动器的 UI 状态是可选信息。只接受已知资源包，不把配置文本当成启动参数。
fn read_config(path: &Path, encoded: bool) -> Option<Value> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut data = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > LIMIT {
        return None;
    }
    if encoded {
        data = STANDARD.decode(&data).ok()?;
        for byte in &mut data {
            *byte ^= 0x63;
        }
    }
    serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data)).ok()
}

fn argument(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "sd" => Some("-krqlv=sd"),
        "hd" => Some("-krqlv=hd"),
        "uhd" => Some("-krqlv=uhd"),
        _ => None,
    }
}

pub(super) fn launch_argument(directory: &Path) -> Option<&'static str> {
    if let Some(state) = directory
        .parent()
        .and_then(|root| read_config(&root.join("kr_game_cache/platform_ui_state.bin"), true))
    {
        let active = &state["activeGameScope"];
        let chosen = |game: &Value| argument(game["bundleName"].as_str()?);
        if active["gameIdentity"] == "Aki" {
            if let Some(arg) = chosen(active) {
                return Some(arg);
            }
        }
        if let Some(arg) = chosen(&state["recentGames"]["Aki"]) {
            return Some(arg);
        }
    }
    let manifest = read_config(&directory.join("launcherDownloadConfig.json"), false)?;
    let mut known = manifest["bundles"]
        .as_object()?
        .keys()
        .filter_map(|name| argument(name));
    let first = known.next()?;
    known.all(|arg| arg == first).then_some(first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn prefers_aki_settings_and_only_passes_known_quality_flags() {
        let folder = tempfile::tempdir().unwrap();
        let client = folder.path().join("game");
        let cache = folder.path().join("kr_game_cache");
        fs::create_dir(&client).unwrap();
        fs::create_dir(&cache).unwrap();
        let manifest = client.join("launcherDownloadConfig.json");
        assert_eq!(launch_argument(&client), None);
        fs::write(&manifest, "\u{feff}{\"bundles\":{\"SD\":{},\"other\":{}}}").unwrap();
        let state = cache.join("platform_ui_state.bin");
        fs::write(&state, "invalid").unwrap();
        assert_eq!(launch_argument(&client), Some("-krqlv=sd"));
        fs::write(&manifest, br#"{"bundles":{"sd":{},"hd":{}}}"#).unwrap();
        assert_eq!(launch_argument(&client), None);
        for (game, name, expected) in [
            ("Aki", "UHD", "-krqlv=uhd"),
            ("Other", "sd", "-krqlv=hd"),
            ("Aki", "hd -extra", "-krqlv=hd"),
        ] {
            let json = serde_json::json!({
                "activeGameScope":{"gameIdentity":game,"bundleName":name},
                "recentGames":{"Aki":{"bundleName":"hd"}}
            });
            let bytes: Vec<_> = json.to_string().bytes().map(|n| n ^ 0x63).collect();
            fs::write(&state, STANDARD.encode(bytes)).unwrap();
            assert_eq!(launch_argument(&client), Some(expected));
        }
    }
}
