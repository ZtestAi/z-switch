//! 首次运行时保存 Claude/Codex 原始配置，并提供可重复的一键恢复。
//! 原始快照独立于供应商列表和普通导出，避免删除供应商时丢失恢复基线。
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use crate::{config, live};

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: u32,
    captured_at: u64,
    claude_settings_existed: bool,
    codex_auth_existed: bool,
    codex_config_existed: bool,
    /// 老 manifest 无此字段 → 反序列化默认 false（视为首启时无 grok 配置）。
    #[serde(default)]
    grok_config_existed: bool,
    /// 是否已处理过 grok 快照。用于区分「老 manifest（grok 支持之前生成）」
    /// 与「首启时确实没有 grok 配置」——前者需要升级补采，后者不需要。
    #[serde(default)]
    grok_captured: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OriginalConfigStatus {
    pub captured: bool,
    pub captured_at: Option<u64>,
    pub claude_had_config: bool,
    pub codex_had_config: bool,
    pub grok_had_config: bool,
}

fn dir() -> PathBuf {
    config::get_app_config_dir().join("original")
}

fn manifest_path() -> PathBuf {
    dir().join("manifest.json")
}

fn snapshot_path(name: &str) -> PathBuf {
    dir().join(name)
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn capture_file(source: &Path, snapshot_name: &str) -> Result<bool, String> {
    if !source.exists() {
        return Ok(false);
    }
    let bytes = fs::read(source).map_err(|e| format!("读取 {} 失败: {e}", source.display()))?;
    config::atomic_write(&snapshot_path(snapshot_name), &bytes)?;
    Ok(true)
}

fn load_manifest() -> Result<Manifest, String> {
    config::read_json_file(&manifest_path())
}

fn to_status(manifest: &Manifest) -> OriginalConfigStatus {
    OriginalConfigStatus {
        captured: true,
        captured_at: Some(manifest.captured_at),
        claude_had_config: manifest.claude_settings_existed,
        codex_had_config: manifest.codex_auth_existed || manifest.codex_config_existed,
        grok_had_config: manifest.grok_config_existed,
    }
}

/// 仅在快照不存在时创建一次。返回 true 表示本次刚刚创建。
pub fn capture_once() -> Result<bool, String> {
    if manifest_path().exists() {
        match load_manifest() {
            Ok(_) => return Ok(false),
            Err(e) => {
                rebuild_manifest_from_snapshots(&e)?;
                return Ok(false);
            }
        }
    }

    let manifest = Manifest {
        version: 1,
        captured_at: now_millis(),
        claude_settings_existed: capture_file(
            &config::get_claude_settings_path(),
            "claude-settings.json",
        )?,
        codex_auth_existed: capture_file(&config::get_codex_auth_path(), "codex-auth.json")?,
        codex_config_existed: capture_file(&config::get_codex_config_path(), "codex-config.toml")?,
        grok_config_existed: capture_file(&config::get_grok_config_path(), "grok-config.toml")?,
        grok_captured: true,
    };
    config::write_json_file(&manifest_path(), &manifest)?;
    Ok(true)
}

/// manifest.json 损坏但快照文件还在：把坏文件挪到一边，按现存快照重建清单。
/// 否则每次启动都会报「保存原始配置失败」，首启导入永远不跑，原始配置也永远恢复不了。
/// 快照文件是否存在就是首启时该配置是否存在（capture_file 只在源文件存在时落盘），
/// 所以重建是忠实的。一个快照都没有时不敢重建（无法区分「首启确实没配置」和「快照丢了」）。
fn rebuild_manifest_from_snapshots(parse_error: &str) -> Result<(), String> {
    const SNAPSHOTS: [&str; 4] = [
        "claude-settings.json",
        "codex-auth.json",
        "codex-config.toml",
        "grok-config.toml",
    ];
    if !SNAPSHOTS.iter().any(|name| snapshot_path(name).exists()) {
        return Err(format!("原始配置清单损坏且没有快照文件: {parse_error}"));
    }
    let broken = dir().join(format!("manifest.broken-{}.json", now_millis()));
    fs::rename(manifest_path(), &broken)
        .map_err(|e| format!("移走损坏的 manifest 失败: {e}"))?;
    eprintln!(
        "[z-switch] 原始配置清单损坏（{parse_error}），已移至 {}，按现存快照重建",
        broken.display()
    );
    let grok_snapshot = snapshot_path("grok-config.toml").exists();
    let manifest = Manifest {
        version: 1,
        captured_at: now_millis(),
        claude_settings_existed: snapshot_path("claude-settings.json").exists(),
        codex_auth_existed: snapshot_path("codex-auth.json").exists(),
        codex_config_existed: snapshot_path("codex-config.toml").exists(),
        grok_config_existed: grok_snapshot,
        grok_captured: grok_snapshot,
    };
    config::write_json_file(&manifest_path(), &manifest)
}

/// 升级补采：老装机的 manifest 早在 grok 支持之前生成，不含 grok 快照。
/// 在 grok 首次被 z-switch 覆盖前，把当前 ~/.grok/config.toml 收进原始快照，
/// 作为该客户端的恢复基线。只做一次（grok_captured 标志），且只在 manifest 已存在时
/// （全新安装由 capture_once 一次性处理，会直接把 grok_captured 置 true）。
pub fn capture_grok_if_missing() -> Result<(), String> {
    let Ok(mut manifest) = load_manifest() else {
        return Ok(()); // 无 manifest：留给 capture_once 处理
    };
    if manifest.grok_captured {
        return Ok(());
    }
    manifest.grok_config_existed =
        capture_file(&config::get_grok_config_path(), "grok-config.toml")?;
    manifest.grok_captured = true;
    config::write_json_file(&manifest_path(), &manifest)
}

pub fn status() -> OriginalConfigStatus {
    match load_manifest() {
        Ok(manifest) => to_status(&manifest),
        Err(_) => OriginalConfigStatus {
            captured: false,
            captured_at: None,
            claude_had_config: false,
            codex_had_config: false,
            grok_had_config: false,
        },
    }
}

fn apply_file(destination: &Path, snapshot_name: &str, existed: bool) -> Result<(), String> {
    if existed {
        let snapshot = snapshot_path(snapshot_name);
        let bytes = fs::read(&snapshot)
            .map_err(|e| format!("读取原始快照 {} 失败: {e}", snapshot.display()))?;
        config::atomic_write(destination, &bytes)
    } else if destination.exists() {
        fs::remove_file(destination)
            .map_err(|e| format!("移除 {} 失败: {e}", destination.display()))
    } else {
        Ok(())
    }
}

/// 恢复指定应用的原始文件。恢复前仍会写一份常规时间戳备份。
pub fn restore_app(app: &str) -> Result<(), String> {
    let manifest = load_manifest().map_err(|_| "尚未保存本机原始配置".to_string())?;
    live::backup_current_app(app);

    match app {
        "claude" => apply_file(
            &config::get_claude_settings_path(),
            "claude-settings.json",
            manifest.claude_settings_existed,
        ),
        "codex" => {
            let auth_path = config::get_codex_auth_path();
            let config_path = config::get_codex_config_path();
            let old_auth = live::read_for_rollback(&auth_path)?;

            apply_file(&auth_path, "codex-auth.json", manifest.codex_auth_existed)?;
            if let Err(error) = apply_file(
                &config_path,
                "codex-config.toml",
                manifest.codex_config_existed,
            ) {
                match old_auth {
                    Some(bytes) => {
                        let _ = config::atomic_write(&auth_path, &bytes);
                    }
                    None => {
                        let _ = fs::remove_file(&auth_path);
                    }
                }
                return Err(format!("恢复 config.toml 失败，auth.json 已回滚：{error}"));
            }
            // 两个文件已经恢复完成，后面的修补是 best-effort：失败只记日志，
            // 不能返回 Err，否则调用方会以为没恢复、不更新 current，store 与 live 就对不上了。
            // 原始配置可能来自 Codex 移除 chat 协议之前，恢复后顺带修正，否则 Codex 无法启动。
            // 恢复前已整体备份过，这里不再重复备份。
            if let Err(e) = live::repair_codex_live_wire_api(false) {
                eprintln!("[z-switch] 恢复 Codex 原始配置后修正 wire_api 失败: {e}");
            }
            // 原始配置不含 z-switch 注入的网络代理：移除 ~/.codex/.env 托管区块，保留用户自己的行。
            if let Err(e) = crate::netproxy::write_codex_env(None, false) {
                eprintln!("[z-switch] 恢复 Codex 原始配置后清理 .env 代理区块失败: {e}");
            }
            Ok(())
        }
        "grok" => {
            // 老 manifest 还没补采 grok 快照时 grok_config_existed 是默认 false，
            // 照着恢复会把用户现有的 ~/.grok/config.toml 删掉，必须拒绝。
            if !manifest.grok_captured {
                return Err("尚未保存 Grok 原始配置（升级后首次启动才会补采）".to_string());
            }
            apply_file(
                &config::get_grok_config_path(),
                "grok-config.toml",
                manifest.grok_config_existed,
            )
        }
        other => Err(format!("未知应用: {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestHome {
        path: PathBuf,
        previous: Option<std::ffi::OsString>,
        _lock: std::sync::MutexGuard<'static, ()>,
    }

    impl TestHome {
        fn new() -> Self {
            // 与其它改 Z_SWITCH_TEST_HOME 的测试串行，避免并发污染 home。
            let lock = config::TEST_HOME_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let path = std::env::temp_dir().join(format!(
                "z-switch-original-test-{}-{}",
                std::process::id(),
                now_millis()
            ));
            fs::create_dir_all(&path).unwrap();
            let previous = std::env::var_os("Z_SWITCH_TEST_HOME");
            std::env::set_var("Z_SWITCH_TEST_HOME", &path);
            Self {
                path,
                previous,
                _lock: lock,
            }
        }
    }

    impl Drop for TestHome {
        fn drop(&mut self) {
            match &self.previous {
                Some(value) => std::env::set_var("Z_SWITCH_TEST_HOME", value),
                None => std::env::remove_var("Z_SWITCH_TEST_HOME"),
            }
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    #[test]
    fn capture_once_restores_exact_files_and_original_absence() {
        let _home = TestHome::new();
        let claude_path = config::get_claude_settings_path();
        fs::create_dir_all(claude_path.parent().unwrap()).unwrap();
        fs::write(
            &claude_path,
            b"{\"env\":{\"KEY\":\"original\"},\"keep\":true}",
        )
        .unwrap();

        assert!(capture_once().unwrap());
        assert!(!capture_once().unwrap());
        assert!(status().captured);
        assert!(status().claude_had_config);
        assert!(!status().codex_had_config);

        fs::write(&claude_path, b"changed").unwrap();
        let codex_auth = config::get_codex_auth_path();
        let codex_config = config::get_codex_config_path();
        fs::create_dir_all(codex_auth.parent().unwrap()).unwrap();
        fs::write(&codex_auth, b"created later").unwrap();
        fs::write(&codex_config, b"created later").unwrap();

        restore_app("claude").unwrap();
        restore_app("codex").unwrap();

        assert_eq!(
            fs::read(&claude_path).unwrap(),
            b"{\"env\":{\"KEY\":\"original\"},\"keep\":true}"
        );
        assert!(!codex_auth.exists());
        assert!(!codex_config.exists());
    }

    #[test]
    fn restore_grok_refuses_before_grok_snapshot_is_captured() {
        let _home = TestHome::new();
        let dir = dir();
        fs::create_dir_all(&dir).unwrap();
        // 老 manifest：没有 grok 字段 → grok_captured 默认 false
        fs::write(
            manifest_path(),
            br#"{"version":1,"capturedAt":1,"claudeSettingsExisted":false,
                 "codexAuthExisted":false,"codexConfigExisted":false}"#,
        )
        .unwrap();
        let grok_path = config::get_grok_config_path();
        fs::create_dir_all(grok_path.parent().unwrap()).unwrap();
        fs::write(&grok_path, b"[endpoints]\nmodels_base_url = \"https://x/v1\"\n").unwrap();

        // 不能把用户现有的 grok 配置当成「首启不存在」删掉
        assert!(restore_app("grok").is_err());
        assert!(grok_path.exists());
    }

    #[test]
    fn corrupt_manifest_is_rebuilt_from_existing_snapshots() {
        let _home = TestHome::new();
        let claude_path = config::get_claude_settings_path();
        fs::create_dir_all(claude_path.parent().unwrap()).unwrap();
        fs::write(&claude_path, b"{\"env\":{\"KEY\":\"original\"}}").unwrap();
        assert!(capture_once().unwrap());

        // manifest 被截断损坏，但快照文件还在
        fs::write(manifest_path(), b"{\"version\":1,\"captured").unwrap();
        assert!(!capture_once().unwrap());
        let status = status();
        assert!(status.captured);
        assert!(status.claude_had_config);
        assert!(!status.codex_had_config);
        assert!(fs::read_dir(dir())
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry.file_name().to_string_lossy().starts_with("manifest.broken-")));

        // 重建后仍能恢复
        fs::write(&claude_path, b"changed").unwrap();
        restore_app("claude").unwrap();
        assert_eq!(fs::read(&claude_path).unwrap(), b"{\"env\":{\"KEY\":\"original\"}}");
    }

    #[test]
    fn grok_backfill_captures_existing_config_from_old_manifest() {
        let _home = TestHome::new();
        // 模拟老装机：manifest 早于 grok 支持生成，不含 grok 字段。
        let dir = dir();
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            manifest_path(),
            br#"{"version":1,"capturedAt":1,"claudeSettingsExisted":false,
                 "codexAuthExisted":false,"codexConfigExisted":false}"#,
        )
        .unwrap();
        assert!(!status().grok_had_config);

        // 用户本机已有 grok 配置 → 升级补采应把它收进快照并标记已处理。
        let grok_path = config::get_grok_config_path();
        fs::create_dir_all(grok_path.parent().unwrap()).unwrap();
        fs::write(&grok_path, b"[endpoints]\nmodels_base_url = \"https://x/v1\"\n").unwrap();

        capture_grok_if_missing().unwrap();
        assert!(status().grok_had_config);

        // 二次调用应幂等（已 captured，不再重采）：删掉现有文件后仍报已保存。
        fs::remove_file(&grok_path).unwrap();
        capture_grok_if_missing().unwrap();
        assert!(status().grok_had_config);

        // 恢复应写回补采时的快照内容。
        restore_app("grok").unwrap();
        assert_eq!(
            fs::read_to_string(&grok_path).unwrap(),
            "[endpoints]\nmodels_base_url = \"https://x/v1\"\n"
        );
    }
}
