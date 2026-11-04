//! 阶段 2：切换时写 live 配置。移植 cc-switch 的安全机制。
//! - Claude：把 env 合并进 ~/.claude/settings.json，保留用户其它顶层字段。
//! - Codex：先写 auth.json 再写 config.toml，config 失败则回滚 auth（双文件原子）。
//! - 写前备份到 ~/.z-switch/backups/。
//! - 切换前 backfill：把当前 live 配置回写给旧 provider，避免用户手改丢失。
use serde_json::{Map, Value};
use std::fs;
use std::path::Path;

use crate::config;
use crate::store::{self, Provider};

const CLAUDE_RELAY_ENV_KEYS: &[&str] = &[
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_MODEL",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL",
    "ANTHROPIC_DEFAULT_SONNET_MODEL",
    "ANTHROPIC_DEFAULT_OPUS_MODEL",
    "ANTHROPIC_DEFAULT_FABLE_MODEL",
];

/// 读取 JSON 文件为对象。
/// - 文件不存在 / 空文件 → 空对象（正常首次写入）。
/// - 存在但**解析失败或非对象** → 返回 Err（B1：中止写入，绝不覆盖，防止丢失用户其它字段）。
fn read_obj(path: &Path) -> Result<Map<String, Value>, String> {
    match fs::read_to_string(path) {
        Ok(s) => {
            if s.trim().is_empty() {
                return Ok(Map::new());
            }
            let v: Value = serde_json::from_str(&s).map_err(|e| {
                format!(
                    "现有文件 {} 不是合法 JSON，已中止写入以防丢失你的其它配置：{e}",
                    path.display()
                )
            })?;
            match v {
                Value::Object(m) => Ok(m),
                _ => Err(format!(
                    "现有文件 {} 不是 JSON 对象，已中止写入以防覆盖",
                    path.display()
                )),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(format!("读取 {} 失败: {e}", path.display())),
    }
}

/// 写前备份：把现有文件复制到 ~/.z-switch/backups/{tag}-{纳秒}.bak
pub(crate) fn backup_file(path: &Path, tag: &str) {
    if !path.exists() {
        return;
    }
    let dir = config::get_app_config_dir().join("backups");
    if fs::create_dir_all(&dir).is_err() {
        return;
    }
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let dest = dir.join(format!("{tag}-{ts}.bak"));
    let _ = fs::copy(path, dest);
}

/// 在恢复原始配置或解除 z-switch 管理前，保留当前 live 文件。
pub fn backup_current_app(app: &str) {
    match app {
        "claude" => backup_file(&config::get_claude_settings_path(), "claude-settings"),
        "codex" => {
            backup_file(&config::get_codex_auth_path(), "codex-auth");
            backup_file(&config::get_codex_config_path(), "codex-config");
            backup_file(&config::get_codex_env_path(), "codex-env");
        }
        "grok" => backup_file(&config::get_grok_config_path(), "grok-config"),
        _ => {}
    }
}

// ---------- Claude ----------

/// 读取当前 live settings.json 的 env（backfill 用，best-effort：解析失败则跳过不报错）
fn read_claude_live_env() -> Option<Value> {
    let path = config::get_claude_settings_path();
    read_obj(&path).ok().and_then(|o| o.get("env").cloned())
}

fn sanitize_claude_official_env(env: &Value) -> Value {
    let mut object = env.as_object().cloned().unwrap_or_default();
    for key in CLAUDE_RELAY_ENV_KEYS {
        object.remove(*key);
    }
    Value::Object(object)
}

/// 把 provider 的 env 写进 settings.json，保留其它顶层字段。
/// 若现有文件无法解析，read_obj 会返回 Err → 中止，绝不覆盖。
fn write_claude_live(env: &Value, backup: bool) -> Result<(), String> {
    let path = config::get_claude_settings_path();
    let mut settings = read_obj(&path)?;
    if backup {
        backup_file(&path, "claude-settings");
    }
    settings.insert("env".into(), env.clone());
    config::write_json_file(&path, &Value::Object(settings))
}

/// 写入干净的官方账号基线，**即使现有文件已损坏也绝不失败**。
/// - 写前先备份现有文件（含非法 JSON / 损坏 toml）。
/// - Claude：能解析则只清掉中转 env、保留其它顶层字段；不能解析则硬重置为 `{"env":{}}`。
/// - Codex：整份覆盖写官方 auth 快照 + 无中转的 config（本来就不依赖解析旧文件）。
/// - 网络代理：先清掉 `managed` 中 z-switch 注入过的旧值，再按 `proxy` 注入。
pub fn write_official_baseline(
    app: &str,
    backup: bool,
    proxy: Option<&str>,
    managed: &[String],
) -> Result<(), String> {
    match app {
        "claude" => {
            let path = config::get_claude_settings_path();
            if backup {
                backup_file(&path, "claude-settings");
            }
            match read_obj(&path) {
                Ok(mut settings) => {
                    let env = settings
                        .get("env")
                        .cloned()
                        .unwrap_or_else(|| Value::Object(Map::new()));
                    let mut env = sanitize_claude_official_env(&env);
                    crate::netproxy::strip_claude_env(&mut env, managed);
                    crate::netproxy::inject_claude_env(&mut env, proxy);
                    settings.insert("env".into(), env);
                    config::write_json_file(&path, &Value::Object(settings))
                }
                Err(_) => {
                    // 损坏文件：硬重置为最小合法官方配置（坏文件已备份）。
                    let mut env = Value::Object(Map::new());
                    crate::netproxy::inject_claude_env(&mut env, proxy);
                    config::write_json_file(&path, &serde_json::json!({ "env": env }))
                }
            }
        }
        "codex" => {
            let auth = crate::official::codex_auth_for_restore()?;
            // 空 config = 官方默认（无 model_provider / base_url）。
            write_codex_live_with_env(&auth, "", backup, proxy)
        }
        other => Err(format!("未知应用: {other}")),
    }
}

// ---------- Codex ----------

/// 读取当前 live 的 auth.json + config.toml（backfill 用）
fn read_codex_live() -> (Option<Value>, Option<String>) {
    let auth_path = config::get_codex_auth_path();
    let cfg_path = config::get_codex_config_path();
    let auth = fs::read_to_string(&auth_path)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok());
    let cfg = fs::read_to_string(&cfg_path).ok();
    (auth, cfg)
}

/// 读文件做回滚快照：不存在 → None；其它读取错误必须报错而不是当成「原本没有」，
/// 否则回滚分支会把一个确实存在的文件删掉。
pub(crate) fn read_for_rollback(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("读取 {} 失败: {e}", path.display())),
    }
}

/// 双文件原子写：先 auth.json 后 config.toml，config 失败回滚 auth。
fn write_codex_live(auth: &Value, config_text: &str, backup: bool) -> Result<(), String> {
    let auth_path = config::get_codex_auth_path();
    let cfg_path = config::get_codex_config_path();
    if backup {
        backup_file(&auth_path, "codex-auth");
        backup_file(&cfg_path, "codex-config");
    }

    let old_auth = read_for_rollback(&auth_path)?;
    config::write_json_file(&auth_path, auth)?;

    if let Err(e) = config::write_text_file(&cfg_path, config_text) {
        // 回滚 auth.json 到写入前
        match old_auth {
            Some(bytes) => {
                let _ = config::atomic_write(&auth_path, &bytes);
            }
            None => {
                let _ = fs::remove_file(&auth_path);
            }
        }
        return Err(format!("写入 config.toml 失败，已回滚 auth.json：{e}"));
    }
    Ok(())
}

/// 先按网络代理更新 `~/.codex/.env` 托管区块，再双文件写 auth/config；后者失败则回滚 .env。
fn write_codex_live_with_env(
    auth: &Value,
    config_text: &str,
    backup: bool,
    proxy: Option<&str>,
) -> Result<(), String> {
    let undo = crate::netproxy::write_codex_env(proxy, backup)?;
    if let Err(e) = write_codex_live(auth, config_text, backup) {
        crate::netproxy::undo_codex_env(undo);
        return Err(e);
    }
    Ok(())
}

/// 移除当前第三方 model_provider 及其配置表，保留 MCP、沙箱、历史等公共配置。
/// 官方账号使用 Codex 内置 OpenAI provider，不应该携带中转 base_url。
fn sanitize_codex_official_config(config_text: &str) -> String {
    /// 取 TOML 标量的裸值：去掉引号与行尾注释（`"relay" # 备注` → `relay`）。
    fn toml_scalar(value: &str) -> &str {
        let value = value.trim();
        if let Some(rest) = value.strip_prefix('"') {
            rest.split('"').next().unwrap_or("")
        } else if let Some(rest) = value.strip_prefix('\'') {
            rest.split('\'').next().unwrap_or("")
        } else {
            value.split('#').next().unwrap_or("").trim()
        }
    }
    fn model_provider_value(line: &str) -> Option<&str> {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            return None;
        }
        let (key, value) = trimmed.split_once('=')?;
        (key.trim() == "model_provider").then(|| toml_scalar(value))
    }

    // 只认顶层（第一个 [table] 之前）的 model_provider；[profiles.*] 里的是别的含义。
    let provider_id = config_text
        .lines()
        .take_while(|line| !line.trim().starts_with('['))
        .find_map(model_provider_value)
        .map(str::to_string)
        .filter(|value| !value.is_empty() && value != "openai");

    let mut result = Vec::new();
    let mut skip_provider_table = false;
    let mut top_level = true;
    for line in config_text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            top_level = false;
            let section = trimmed[1..trimmed.len() - 1].replace(['"', '\''], "");
            skip_provider_table = provider_id.as_ref().is_some_and(|id| {
                let provider_section = format!("model_providers.{id}");
                section == provider_section || section.starts_with(&(provider_section + "."))
            });
            if skip_provider_table {
                continue;
            }
        }
        if skip_provider_table {
            continue;
        }
        if top_level && model_provider_value(trimmed).is_some() {
            continue;
        }
        result.push(line);
    }

    while result.last().is_some_and(|line| line.trim().is_empty()) {
        result.pop();
    }
    if result.is_empty() {
        String::new()
    } else {
        result.join("\n") + "\n"
    }
}

/// Codex 已于 2026-02 移除 `wire_api = "chat"`（openai/codex#10157），且启动时会校验
/// 全部 `[model_providers.*]`：残留一处 chat 就会让所有命令报错。把每个 chat 改写为
/// responses，其余文本（含缩进与行尾）原样保留；没有需要改的返回 None。
pub fn migrate_codex_wire_api(config_text: &str) -> Option<String> {
    fn is_chat_wire_api(line: &str) -> bool {
        let Some((key, value)) = line.trim().split_once('=') else {
            return false;
        };
        let value = value.split('#').next().unwrap_or("").trim();
        key.trim() == "wire_api" && value.trim_matches(['"', '\'']) == "chat"
    }

    let mut changed = false;
    let mut out = String::with_capacity(config_text.len());
    for line in config_text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        if is_chat_wire_api(body) {
            let indent = &body[..body.len() - body.trim_start().len()];
            out.push_str(indent);
            out.push_str("wire_api = \"responses\"");
            out.push_str(&line[body.len()..]);
            changed = true;
        } else {
            out.push_str(line);
        }
    }
    changed.then_some(out)
}

/// 修正当前 `~/.codex/config.toml` 里残留的 `wire_api = "chat"`，返回是否改动了文件。
pub fn repair_codex_live_wire_api(backup: bool) -> Result<bool, String> {
    let path = config::get_codex_config_path();
    let Ok(text) = fs::read_to_string(&path) else {
        return Ok(false);
    };
    let Some(migrated) = migrate_codex_wire_api(&text) else {
        return Ok(false);
    };
    if backup {
        backup_file(&path, "codex-config");
    }
    config::write_text_file(&path, &migrated)?;
    Ok(true)
}

/// 官方卡片首次出现时，从 live 中提取非敏感、非中转的公共配置。
/// 只填充空白种子，避免每次启动时被当前中转配置覆盖。`managed` 为 z-switch 注入过的网络代理地址，不收进卡片。
pub fn hydrate_official_provider(app: &str, provider: &mut Provider, managed: &[String]) -> bool {
    if !store::is_official_provider(provider) {
        return false;
    }
    match app {
        "claude" => {
            let current = provider
                .settings_config
                .get("env")
                .and_then(Value::as_object);
            if current.is_some_and(|env| !env.is_empty()) {
                return false;
            }
            let Some(live) = read_claude_live_env() else {
                return false;
            };
            let mut sanitized = sanitize_claude_official_env(&live);
            crate::netproxy::strip_claude_env(&mut sanitized, managed);
            if sanitized.as_object().is_none_or(|env| env.is_empty()) {
                return false;
            }
            provider.settings_config = serde_json::json!({ "env": sanitized });
            true
        }
        "codex" => {
            let current = provider
                .settings_config
                .get("config")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !current.trim().is_empty() {
                return false;
            }
            let (_, live_config) = read_codex_live();
            let sanitized = sanitize_codex_official_config(live_config.as_deref().unwrap_or(""));
            if sanitized.trim().is_empty() {
                return false;
            }
            provider.settings_config = serde_json::json!({ "auth": {}, "config": sanitized });
            true
        }
        _ => false,
    }
}

// ---------- Grok ----------

/// 读取当前 live 的 ~/.grok/config.toml 文本（backfill / 导入用）。
fn read_grok_live() -> Option<String> {
    fs::read_to_string(config::get_grok_config_path()).ok()
}

/// 单文件写：整份 config.toml 原样落盘（写前备份）。
/// Grok 无「官方账号」概念，不做 sanitize；停止管理走 original 快照恢复。
fn write_grok_live(config_text: &str, backup: bool) -> Result<(), String> {
    let path = config::get_grok_config_path();
    if backup {
        backup_file(&path, "grok-config");
    }
    config::write_text_file(&path, config_text)
}

// ---------- 对外统一入口 ----------

/// 把目标 provider 写进 live 配置。`proxy` 为该供应商生效的网络代理
/// （本地路由模式下客户端只连 127.0.0.1，调用方传 None）。
pub fn write_live(
    app: &str,
    provider: &Provider,
    backup: bool,
    proxy: Option<&str>,
) -> Result<(), String> {
    let official = store::is_official_provider(provider);
    match app {
        "claude" => {
            let mut env = provider
                .settings_config
                .get("env")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            if official {
                env = sanitize_claude_official_env(&env);
            }
            crate::netproxy::inject_claude_env(&mut env, proxy);
            write_claude_live(&env, backup)
        }
        "codex" => {
            let auth = if official {
                crate::official::codex_auth_for_restore()?
            } else {
                provider
                    .settings_config
                    .get("auth")
                    .cloned()
                    .unwrap_or_else(|| Value::Object(Map::new()))
            };
            let mut cfg = provider
                .settings_config
                .get("config")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if official {
                cfg = sanitize_codex_official_config(&cfg);
            }
            if let Some(migrated) = migrate_codex_wire_api(&cfg) {
                cfg = migrated;
            }
            write_codex_live_with_env(&auth, &cfg, backup, proxy)
        }
        "grok" => {
            let cfg = provider
                .settings_config
                .get("config")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            write_grok_live(cfg, backup)
        }
        other => Err(format!("未知应用: {other}")),
    }
}

/// 切换前 backfill：把当前 live 配置回写进旧 provider 的 settings_config，
/// 避免用户在配置文件里的手改在切换时丢失。`managed` 为 z-switch 注入过的
/// 网络代理地址，回写时剔除（代理由 meta.proxy / 全局设置管理，不进 env）。
pub fn backfill(app: &str, provider: &mut Provider, managed: &[String]) {
    let official = store::is_official_provider(provider);
    let obj = match provider.settings_config.as_object_mut() {
        Some(o) => o,
        None => return,
    };
    match app {
        "claude" => {
            if let Some(env) = read_claude_live_env() {
                let mut env = if official {
                    sanitize_claude_official_env(&env)
                } else {
                    env
                };
                crate::netproxy::strip_claude_env(&mut env, managed);
                obj.insert("env".into(), env);
            }
        }
        "codex" => {
            let (auth, cfg) = read_codex_live();
            if official {
                if let Err(error) = crate::official::capture_codex_current() {
                    eprintln!("[z-switch] 保存 Codex 官方登录态失败：{error}");
                }
                obj.insert("auth".into(), serde_json::json!({}));
            } else if let Some(auth) = auth {
                // live 里没有非空的 OPENAI_API_KEY（例如用户刚 `codex login`，auth.json 被
                // 改写成 OAuth 材料）时保留卡片原有密钥，不能用空值把中转站密钥覆盖掉。
                let live_key = auth
                    .get("OPENAI_API_KEY")
                    .and_then(Value::as_str)
                    .filter(|key| !key.trim().is_empty())
                    .map(|key| Value::String(key.to_string()));
                let key = live_key
                    .or_else(|| {
                        obj.get("auth")
                            .and_then(|stored| stored.get("OPENAI_API_KEY"))
                            .cloned()
                    })
                    .unwrap_or(Value::String(String::new()));
                obj.insert("auth".into(), serde_json::json!({ "OPENAI_API_KEY": key }));
            }
            if let Some(cfg) = cfg {
                obj.insert(
                    "config".into(),
                    Value::String(if official {
                        sanitize_codex_official_config(&cfg)
                    } else {
                        cfg
                    }),
                );
            }
        }
        "grok" => {
            if let Some(cfg) = read_grok_live() {
                obj.insert("config".into(), Value::String(cfg));
            }
        }
        _ => {}
    }
}

/// 只改写 live 中的网络代理（不重写供应商其它配置）：先清掉 `managed` 中的旧值，
/// 再注入 `proxy`。用于修改全局默认 / 当前卡片代理设置后就地生效；内容不变则不写。
pub fn apply_proxy_live(
    app: &str,
    managed: &[String],
    proxy: Option<&str>,
    backup: bool,
) -> Result<(), String> {
    match app {
        "claude" => {
            let path = config::get_claude_settings_path();
            let mut settings = read_obj(&path)?;
            let original = settings
                .get("env")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new()));
            let mut env = original.clone();
            crate::netproxy::strip_claude_env(&mut env, managed);
            crate::netproxy::inject_claude_env(&mut env, proxy);
            if env == original {
                return Ok(());
            }
            if backup {
                backup_file(&path, "claude-settings");
            }
            settings.insert("env".into(), env);
            config::write_json_file(&path, &Value::Object(settings))
        }
        "codex" => crate::netproxy::write_codex_env(proxy, backup).map(|_| ()),
        _ => Ok(()),
    }
}

// ---------- 首次导入：从现有 live 配置反向生成 Provider ----------

/// 从 config.toml 文本里取 `base_url = "..."` 的主机名，做个可读的名字回退。
fn host_of(url: &str) -> Option<String> {
    let s = url.split("://").last()?;
    let host = s.split('/').next()?.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

/// 读取当前 `~/.claude/settings.json` 的 env，若存在有效 base_url 则生成一个 Provider。
/// 返回 None 表示无可导入内容（文件缺失/无 env/无 base_url）。`managed` 同 `backfill`，不收进卡片。
pub fn import_claude(managed: &[String]) -> Option<Provider> {
    let mut env = read_claude_live_env()?;
    crate::netproxy::strip_claude_env(&mut env, managed);
    let env_obj = env.as_object()?;
    let base = env_obj.get("ANTHROPIC_BASE_URL").and_then(|v| v.as_str());
    // 没有 base_url 视为无意义（可能是官方直连或空配置），不导入
    let base = base?;
    if base.trim().is_empty() {
        return None;
    }
    let key_field = if env_obj.contains_key("ANTHROPIC_API_KEY") {
        "ANTHROPIC_API_KEY"
    } else {
        "ANTHROPIC_AUTH_TOKEN"
    };
    let name = host_of(base).unwrap_or_else(|| "导入的 Claude 供应商".to_string());
    Some(Provider {
        id: "imported-current".to_string(),
        name,
        category: Some("imported".into()),
        settings_config: serde_json::json!({ "env": env.clone() }),
        meta: serde_json::json!({ "apiKeyField": key_field, "imported": true }),
        failover: serde_json::json!({ "enabled": false }),
    })
}

/// 读取当前 `~/.codex/{auth.json,config.toml}`，若存在有效 config 则生成一个 Provider。
pub fn import_codex() -> Option<Provider> {
    let (auth, cfg) = read_codex_live();
    let cfg = cfg?;
    if cfg.trim().is_empty() {
        return None;
    }
    let cfg = migrate_codex_wire_api(&cfg).unwrap_or(cfg);
    // 从 config.toml 抓 base_url / wire_api 做元数据与命名（best-effort 正则式扫描）
    let base = crate::store::toml_string(&cfg, "base_url");
    // 没有第三方 base_url 说明当前是 Codex 官方登录/默认配置，交给内置
    // 官方账号卡片管理，绝不能把 OAuth auth.json 导入普通供应商。
    let base = Some(base).filter(|value| !value.trim().is_empty())?;
    let wire = Some(crate::store::toml_string(&cfg, "wire_api"))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "responses".to_string());
    let name = host_of(&base).unwrap_or_else(|| "导入的 Codex 供应商".to_string());
    let key = auth
        .as_ref()
        .and_then(|value| value.get("OPENAI_API_KEY"))
        .cloned()
        .unwrap_or(Value::String(String::new()));
    Some(Provider {
        id: "imported-current".to_string(),
        name,
        category: Some("imported".into()),
        settings_config: serde_json::json!({
            "auth": { "OPENAI_API_KEY": key },
            "config": cfg
        }),
        meta: serde_json::json!({ "wireApi": wire, "imported": true }),
        failover: serde_json::json!({ "enabled": false }),
    })
}

/// 读取当前 `~/.grok/config.toml`，若存在有效 models_base_url 则生成一个 Provider。
/// 返回 None 表示无可导入内容（文件缺失 / 无 base_url）。
pub fn import_grok() -> Option<Provider> {
    let cfg = read_grok_live()?;
    if cfg.trim().is_empty() {
        return None;
    }
    // 从 [endpoints] 抓 models_base_url 做命名；无 base_url 视为无意义配置。
    let base = Some(crate::store::toml_string(&cfg, "models_base_url"))
        .filter(|value| !value.trim().is_empty())?;
    let name = host_of(&base).unwrap_or_else(|| "导入的 Grok 供应商".to_string());
    Some(Provider {
        id: "imported-current".to_string(),
        name,
        category: Some("imported".into()),
        settings_config: serde_json::json!({ "config": cfg }),
        meta: serde_json::json!({ "imported": true }),
        failover: serde_json::json!({ "enabled": false }),
    })
}

#[cfg(test)]
mod official_config_tests {
    use super::*;

    #[test]
    fn official_codex_config_removes_relay_table_and_keeps_common_sections() {
        let input = r#"model_provider = "custom"
model = "gpt-5"

[model_providers.custom]
name = "Relay"
base_url = "https://relay.example/v1"
wire_api = "responses"

[mcp_servers.docs]
command = "docs"
"#;
        let output = sanitize_codex_official_config(input);
        assert!(!output.contains("model_provider ="));
        assert!(!output.contains("relay.example"));
        assert!(output.contains("model = \"gpt-5\""));
        assert!(output.contains("[mcp_servers.docs]"));
    }

    #[test]
    fn official_codex_config_handles_comments_and_profile_tables() {
        // 行尾注释不能让 provider id 识别失败；[profiles.*] 里的 model_provider 不是顶层选择器，要保留
        let input = r#"model_provider = "relay" # 我的中转
model = "gpt-5"

[model_providers.relay]
base_url = "https://relay.example/v1"

[profiles.work]
model_provider = "openai"
"#;
        let output = sanitize_codex_official_config(input);
        assert!(!output.contains("relay.example"));
        assert!(!output.contains("model_provider = \"relay\""));
        assert!(output.contains("[profiles.work]\nmodel_provider = \"openai\""));
        assert!(output.contains("model = \"gpt-5\""));
    }

    #[test]
    fn official_claude_env_only_removes_relay_owned_fields() {
        let output = sanitize_claude_official_env(&serde_json::json!({
            "ANTHROPIC_BASE_URL": "https://relay.example",
            "ANTHROPIC_AUTH_TOKEN": "secret",
            "API_TIMEOUT_MS": "600000"
        }));
        assert!(output.get("ANTHROPIC_BASE_URL").is_none());
        assert!(output.get("ANTHROPIC_AUTH_TOKEN").is_none());
        assert_eq!(output["API_TIMEOUT_MS"], "600000");
    }

    #[test]
    fn codex_wire_api_chat_is_migrated_in_every_provider_table() {
        let input = "model_provider = \"custom\"\r\n\
                     [model_providers.custom]\r\n\
                     wire_api = \"chat\"\r\n\
                     [model_providers.old]\n  wire_api='chat' # legacy\nname = \"chat\"\n";
        let output = migrate_codex_wire_api(input).expect("含 chat 时应改写");
        assert_eq!(
            output,
            "model_provider = \"custom\"\r\n\
             [model_providers.custom]\r\n\
             wire_api = \"responses\"\r\n\
             [model_providers.old]\n  wire_api = \"responses\"\nname = \"chat\"\n"
        );
    }

    #[test]
    fn codex_wire_api_responses_is_left_untouched() {
        assert!(migrate_codex_wire_api("wire_api = \"responses\"\n").is_none());
        assert!(migrate_codex_wire_api("").is_none());
    }
}

#[cfg(test)]
mod official_baseline_tests {
    use super::*;
    use std::sync::MutexGuard;

    struct TestHome {
        path: std::path::PathBuf,
        previous: Option<std::ffi::OsString>,
        _lock: MutexGuard<'static, ()>,
    }

    impl TestHome {
        fn new() -> Self {
            let lock = config::TEST_HOME_LOCK
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let path = std::env::temp_dir().join(format!(
                "z-switch-official-baseline-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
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
    fn official_baseline_rewrites_corrupt_claude_settings() {
        let _home = TestHome::new();
        let path = config::get_claude_settings_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{not-json").unwrap();

        write_official_baseline("claude", true, None, &[]).unwrap();

        let restored: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(restored.get("env").and_then(Value::as_object).is_some());
        assert!(restored["env"].get("ANTHROPIC_BASE_URL").is_none());
    }

    #[test]
    fn official_baseline_keeps_non_relay_fields_when_claude_parseable() {
        let _home = TestHome::new();
        let path = config::get_claude_settings_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            br#"{"env":{"ANTHROPIC_BASE_URL":"https://relay","API_TIMEOUT_MS":"1"},"keep":true}"#,
        )
        .unwrap();

        write_official_baseline("claude", false, None, &[]).unwrap();

        let restored: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(restored["keep"], true);
        assert!(restored["env"].get("ANTHROPIC_BASE_URL").is_none());
        assert_eq!(restored["env"]["API_TIMEOUT_MS"], "1");
    }

    #[test]
    fn grok_write_live_and_import_round_trip() {
        let _home = TestHome::new();
        let toml = "[endpoints]\nmodels_base_url = \"https://relay.example/v1\"\n\n\
                    [model.\"grok-4.5\"]\nmodel = \"grok-4.5\"\napi_key = \"sk-test\"\n";
        let provider = Provider {
            id: "relay".into(),
            name: "Relay".into(),
            category: Some("custom".into()),
            settings_config: serde_json::json!({ "config": toml }),
            meta: serde_json::json!({}),
            failover: serde_json::json!({}),
        };

        // 写 live → ~/.grok/config.toml 内容与 settings_config.config 一致。
        write_live("grok", &provider, false, None).unwrap();
        let on_disk = fs::read_to_string(config::get_grok_config_path()).unwrap();
        assert_eq!(on_disk, toml);

        // 反向导入 → 从 models_base_url 生成一张可用的候选卡。
        let imported = import_grok().expect("应能从现有 grok 配置导入");
        assert_eq!(
            imported.settings_config.get("config").and_then(Value::as_str),
            Some(toml)
        );
        assert_eq!(imported.name, "relay.example");
    }

    #[test]
    fn grok_import_skips_config_without_base_url() {
        let _home = TestHome::new();
        let path = config::get_grok_config_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        // 无 models_base_url = 无意义配置，不应导入。
        fs::write(&path, b"[models]\ndefault = \"grok-4.5\"\n").unwrap();
        assert!(import_grok().is_none());
    }

    #[test]
    fn codex_live_chat_is_repaired_with_backup() {
        let _home = TestHome::new();
        let path = config::get_codex_config_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "[model_providers.custom]\nwire_api = \"chat\"\n").unwrap();

        assert!(repair_codex_live_wire_api(true).unwrap());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "[model_providers.custom]\nwire_api = \"responses\"\n"
        );
        let backups = fs::read_dir(config::get_app_config_dir().join("backups"))
            .unwrap()
            .count();
        assert_eq!(backups, 1);
        // 已修正后再跑不应重复改写。
        assert!(!repair_codex_live_wire_api(true).unwrap());
    }

    const PROXY: &str = "http://127.0.0.1:7890";

    fn relay(settings_config: Value) -> Provider {
        Provider {
            id: "relay".into(),
            name: "Relay".into(),
            category: Some("custom".into()),
            settings_config,
            meta: serde_json::json!({}),
            failover: serde_json::json!({}),
        }
    }

    #[test]
    fn claude_proxy_is_injected_and_not_backfilled_into_provider() {
        let _home = TestHome::new();
        let mut provider = relay(serde_json::json!({
            "env": { "ANTHROPIC_BASE_URL": "https://relay", "ANTHROPIC_AUTH_TOKEN": "sk" }
        }));
        write_live("claude", &provider, false, Some(PROXY)).unwrap();
        let path = config::get_claude_settings_path();
        let live: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(live["env"]["HTTPS_PROXY"], PROXY);
        assert_eq!(live["env"]["http_proxy"], PROXY);

        backfill("claude", &mut provider, &[PROXY.to_string()]);
        let env = &provider.settings_config["env"];
        assert!(env.get("HTTPS_PROXY").is_none() && env.get("http_proxy").is_none());
        assert_eq!(env["ANTHROPIC_BASE_URL"], "https://relay");

        // 就地改代理：换新值，旧值被清掉，其它字段不动；再改为不使用则全部移除。
        let other = "http://10.0.0.2:3128";
        apply_proxy_live("claude", &[PROXY.to_string()], Some(other), false).unwrap();
        let live: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(live["env"]["HTTP_PROXY"], other);
        assert_eq!(live["env"]["ANTHROPIC_AUTH_TOKEN"], "sk");
        apply_proxy_live("claude", &[other.to_string()], None, false).unwrap();
        let live: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(live["env"].get("HTTP_PROXY").is_none());
    }

    #[test]
    fn official_baseline_replaces_previous_injected_proxy() {
        let _home = TestHome::new();
        let path = config::get_claude_settings_path();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            format!(r#"{{"env":{{"HTTPS_PROXY":"{PROXY}","http_proxy":"http://mine:1"}}}}"#),
        )
        .unwrap();
        write_official_baseline("claude", false, None, &[PROXY.to_string()]).unwrap();
        let live: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(live["env"].get("HTTPS_PROXY").is_none());
        assert_eq!(live["env"]["http_proxy"], "http://mine:1");
    }

    #[test]
    fn codex_proxy_goes_to_env_block_and_keeps_user_lines() {
        let _home = TestHome::new();
        let env_path = config::get_codex_env_path();
        fs::create_dir_all(env_path.parent().unwrap()).unwrap();
        fs::write(&env_path, "OPENAI_ORG=me\n").unwrap();
        let provider = relay(serde_json::json!({
            "auth": { "OPENAI_API_KEY": "sk" },
            "config": "model_provider = \"relay\"\n"
        }));

        write_live("codex", &provider, false, Some(PROXY)).unwrap();
        let text = fs::read_to_string(&env_path).unwrap();
        assert!(text.starts_with("OPENAI_ORG=me\n"));
        assert!(text.contains(&format!("HTTPS_PROXY='{PROXY}'")));

        write_live("codex", &provider, false, None).unwrap();
        assert_eq!(fs::read_to_string(&env_path).unwrap(), "OPENAI_ORG=me\n");
    }
}
