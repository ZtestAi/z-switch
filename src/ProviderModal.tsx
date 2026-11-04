import { useState } from "react";
import type { AppType, Provider } from "./types";
import { fetchModels, speedtest, testConnectivity } from "./api";
import {
  buildClaudeProvider,
  buildCodexProvider,
  buildGrokProvider,
  CODEX_REASONING_EFFORTS,
  type CodexReasoningEffort,
  inferClaudeKeyField,
  needsV1Suffix,
  hasClaudeOneMMarker,
  stripClaudeOneMMarker,
  setClaudeOneMMarker,
} from "./providerFactory";
import {
  AlertIcon,
  BoltIcon,
  CheckIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  CloseIcon,
  DownloadIcon,
  LinkIcon,
  PlusIcon,
  TrashIcon,
} from "./Icons";
import { ModelPicker } from "./ModelPicker";
import {
  draftEffectiveProxy,
  proxyDraftOf,
  ProxyField,
  settingOfDraft,
  supportsNetworkProxy,
  type ProxyDraft,
} from "./NetworkProxy";

function slug(s: string): string {
  const t = s.trim().toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  return t || `custom-${Date.now().toString(36)}`;
}

function uniqueId(base: string, existing: string[], keep?: string): string {
  if (base === keep) return base;
  let id = base;
  let n = 2;
  while (existing.includes(id)) id = `${base}-${n++}`;
  return id;
}

interface SecretInputProps {
  value: string;
  onChange: (value: string) => void;
}

function SecretInput({ value, onChange }: SecretInputProps) {
  const [visible, setVisible] = useState(false);
  return (
    <div className="secret-input">
      <input
        className="mono"
        type={visible ? "text" : "password"}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        placeholder="sk-…"
        autoComplete="off"
      />
      <button
        type="button"
        className="secret-toggle"
        aria-pressed={visible}
        onClick={() => setVisible((current) => !current)}
      >
        {visible ? "隐藏" : "显示"}
      </button>
    </div>
  );
}

interface ActionStatusProps {
  tone: "success" | "warning" | "danger";
  title: string;
  detail: string;
}

function ActionStatus({ tone, title, detail }: ActionStatusProps) {
  return (
    <div className={`action-status ${tone}`} role="status">
      <span className="action-status-icon">{tone === "success" ? <CheckIcon /> : <AlertIcon />}</span>
      <span className="action-status-copy">
        <strong>{title}</strong>
        <span>{detail}</span>
      </span>
    </div>
  );
}

// Claude 表单直接管理的 env 键（其余进「自定义 env」）
const CLAUDE_KNOWN = new Set([
  "ANTHROPIC_BASE_URL",
  "ANTHROPIC_AUTH_TOKEN",
  "ANTHROPIC_API_KEY",
  "ANTHROPIC_MODEL",
  "ANTHROPIC_DEFAULT_HAIKU_MODEL",
  "ANTHROPIC_DEFAULT_SONNET_MODEL",
  "ANTHROPIC_DEFAULT_OPUS_MODEL",
  "ANTHROPIC_DEFAULT_FABLE_MODEL",
  "API_TIMEOUT_MS",
  "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
  "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
]);

interface Row {
  key: string;
  value: string;
}

interface Props {
  app: AppType;
  initial?: Provider;
  existingIds: string[];
  /** 全局默认网络代理（已规范化；未设置为 null） */
  globalProxy: string | null;
  onClose: () => void;
  onSave: (p: Provider) => void;
}

export default function ProviderModal({ app, initial, existingIds, globalProxy, onClose, onSave }: Props) {
  const editing = !!initial;
  const initEnv: Record<string, any> = (initial?.settingsConfig as any)?.env ?? {};
  const initCfg: any = (initial?.settingsConfig as any) ?? {};
  const initConfigText: string = initCfg.config ?? "";

  const [name, setName] = useState(initial?.name ?? "");
  const [baseUrl, setBaseUrl] = useState(
    initEnv.ANTHROPIC_BASE_URL ??
      (initConfigText
        ? initConfigText.match(/(?:models_base_url|base_url)\s*=\s*"([^"]+)"/)?.[1] ?? ""
        : ""),
  );
  const [keyField, setKeyField] = useState<"ANTHROPIC_AUTH_TOKEN" | "ANTHROPIC_API_KEY">(
    (initial?.meta as any)?.apiKeyField ?? (initEnv.ANTHROPIC_API_KEY != null ? "ANTHROPIC_API_KEY" : "ANTHROPIC_AUTH_TOKEN"),
  );
  const [apiKey, setApiKey] = useState(
    initEnv.ANTHROPIC_AUTH_TOKEN ??
      initEnv.ANTHROPIC_API_KEY ??
      initCfg.auth?.OPENAI_API_KEY ??
      (initConfigText ? initConfigText.match(/api_key\s*=\s*"([^"]+)"/)?.[1] ?? "" : ""),
  );
  const [model, setModel] = useState(
    initEnv.ANTHROPIC_MODEL ??
      (initConfigText ? initConfigText.match(/^model\s*=\s*"([^"]+)"/m)?.[1] ?? "" : ""),
  );
  const [haiku, setHaiku] = useState(initEnv.ANTHROPIC_DEFAULT_HAIKU_MODEL ?? "");
  const [sonnet, setSonnet] = useState(initEnv.ANTHROPIC_DEFAULT_SONNET_MODEL ?? "");
  const [opus, setOpus] = useState(initEnv.ANTHROPIC_DEFAULT_OPUS_MODEL ?? "");
  const [fable, setFable] = useState(initEnv.ANTHROPIC_DEFAULT_FABLE_MODEL ?? "");

  // Claude 高级
  const [apiTimeout, setApiTimeout] = useState(
    initEnv.API_TIMEOUT_MS != null ? String(initEnv.API_TIMEOUT_MS) : "",
  );
  const [maxOutput, setMaxOutput] = useState(
    initEnv.CLAUDE_CODE_MAX_OUTPUT_TOKENS != null ? String(initEnv.CLAUDE_CODE_MAX_OUTPUT_TOKENS) : "",
  );
  const [disableNon, setDisableNon] = useState(!!initEnv.CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC);
  const [rows, setRows] = useState<Row[]>(
    Object.entries(initEnv)
      .filter(([k]) => !CLAUDE_KNOWN.has(k))
      .map(([k, v]) => ({ key: k, value: String(v) })),
  );

  // Codex
  const [effort, setEffort] = useState<CodexReasoningEffort>(
    (initConfigText.match(/model_reasoning_effort\s*=\s*"([^"]+)"/)?.[1] as any) ?? "high",
  );
  const [disableRespStore, setDisableRespStore] = useState(
    initConfigText ? /disable_response_storage\s*=\s*true/.test(initConfigText) : true,
  );
  const [requiresAuth, setRequiresAuth] = useState(
    initConfigText ? /requires_openai_auth\s*=\s*true/.test(initConfigText) : false,
  );
  const [ctxWindow, setCtxWindow] = useState(
    initConfigText.match(/(?:model_context_window|context_window)\s*=\s*(\d+)/)?.[1] ??
      (app === "grok" ? "500000" : ""),
  );

  const [showAdv, setShowAdv] = useState(false);
  const [proxyDraft, setProxyDraft] = useState<ProxyDraft>(() => proxyDraftOf(initial));
  const proxySupported = supportsNetworkProxy(app);
  // 测试工具与 CLI 走同一条线路
  const testProxy = proxySupported ? draftEffectiveProxy(proxyDraft, globalProxy) : null;
  const [jsonMode, setJsonMode] = useState(false);
  const [jsonText, setJsonText] = useState(() => JSON.stringify(initial?.settingsConfig ?? {}, null, 2));
  const [error, setError] = useState<string | null>(null);

  const [fetchedModels, setFetchedModels] = useState<string[]>([]);
  const [fetching, setFetching] = useState(false);
  const [fetchMsg, setFetchMsg] = useState<string | null>(null);
  const [fetchState, setFetchState] = useState<"idle" | "success" | "error">("idle");

  // 一键获取区：连通测试 + 测速状态
  const [conn, setConn] = useState<"idle" | "testing" | "ok" | "fail" | "unauth">("idle");
  const [connMsg, setConnMsg] = useState<string | null>(null);
  const [speed, setSpeed] = useState<{ ms?: number; loading?: boolean; err?: boolean }>({});
  const [inferHint, setInferHint] = useState<string | null>(null);
  const [v1Hint, setV1Hint] = useState(false);

  // baseUrl 变化时的智能推断（填一个补一片）：不打断用户，仅在能判断时静默修正 + 给提示
  function onBaseUrlChange(v: string) {
    setBaseUrl(v);
    setConn("idle");
    setConnMsg(null);
    setFetchedModels([]);
    setFetchMsg(null);
    setFetchState("idle");
    if (app === "codex" || app === "grok") {
      // Codex / Grok 无 key 字段推断，但地址通常需以 /v1 结尾 → 非阻断提醒。
      setInferHint(null);
      setV1Hint(needsV1Suffix(v));
      return;
    }
    setV1Hint(false);
    const kf = inferClaudeKeyField(v);
    if (kf && kf !== keyField) {
      setKeyField(kf);
      setInferHint(`地址含 /anthropic，已自动选 ${kf}`);
      return;
    }
    setInferHint(null);
  }

  // 一键补全 /v1 后缀
  function applyV1Suffix() {
    setBaseUrl(baseUrl.replace(/\/+$/, "") + "/v1");
    setV1Hint(false);
  }

  // 识别 Claude 5.x 模型名：claude-<family>-5[-minor…] 或 claude-5[-minor]-<family>。
  // 只看 claude- 后第一个数字段的主版本，避免把 4-5 / 3-5 里的 5 当成 5.x。
  function isClaude5Model(name: string): boolean {
    const m = /^claude-(?:[a-z]+-)?(\d+)(?=[-.]|$)/i.exec(name.trim());
    return m != null && Number(m[1]) >= 5;
  }

  // sonnet/opus/fable 三档：输入框显示裸模型名，[1M] 由独立复选框控制（照 ccsw）。
  // haiku 与主模型不支持 1M，不渲染此复选框。
  // Claude 5.x 原生 1M，复选框只在填了非 5.x 模型名（或已勾选）时出现。
  function renderOneMRow(
    label: string,
    placeholder: string,
    value: string,
    setValue: (v: string) => void,
  ) {
    const oneM = hasClaudeOneMMarker(value);
    const bare = stripClaudeOneMMarker(value);
    const showOneM = oneM || (bare.trim() !== "" && !isClaude5Model(bare));
    return (
      <div className="lvl-row">
        <span className="lvl">{label}</span>
        <ModelPicker
          value={bare}
          models={fetchedModels}
          ariaLabel={`${label} 默认模型`}
          placeholder={placeholder}
          onChange={(v) => setValue(oneM ? setClaudeOneMMarker(v, true) : stripClaudeOneMMarker(v))}
        />
        {showOneM && (
          <label className="onem-toggle" title="给模型名追加 [1M] 后缀以启用长上下文，仅 4.6 等旧模型需要；Claude 5.x 原生 1M，无需勾选">
            <input
              type="checkbox"
              checked={oneM}
              onChange={(e) => setValue(setClaudeOneMMarker(value, e.target.checked))}
            />
            1M
          </label>
        )}
      </div>
    );
  }

  async function doTestConn() {
    if (!baseUrl.trim()) return;
    setConn("testing");
    setConnMsg(null);
    try {
      const r = await testConnectivity(baseUrl, apiKey, testProxy);
      if (r.status === "ok") {
        setConn("ok");
        setConnMsg(r.ms != null ? `${r.detail} · ${r.ms}ms` : r.detail);
      } else if (r.status === "unauthorized") {
        setConn("unauth");
        setConnMsg(r.detail);
      } else {
        setConn("fail");
        setConnMsg(r.detail);
      }
    } catch (e) {
      setConn("fail");
      setConnMsg(String(e));
    }
  }

  async function doSpeedtest() {
    if (!baseUrl.trim()) return;
    setSpeed({ loading: true });
    try {
      const ms = await speedtest(baseUrl, testProxy);
      setSpeed({ ms });
    } catch {
      setSpeed({ err: true });
    }
  }

  async function doFetchModels() {
    setFetching(true);
    setFetchMsg(null);
    setFetchState("idle");
    try {
      const models = await fetchModels(baseUrl, apiKey, (initial?.meta as any)?.modelsUrl, testProxy);
      setFetchedModels(models);
      setFetchState("success");
      setFetchMsg(`已载入 ${models.length} 个模型，可在模型输入框中搜索或选择。`);
    } catch (e) {
      setFetchedModels([]);
      setFetchState("error");
      setFetchMsg(String(e));
    } finally {
      setFetching(false);
    }
  }

  function renderTestTools() {
    const missingEndpoint = !baseUrl.trim();
    const missingCredentials = !apiKey.trim();
    const credentialActionDisabled = missingEndpoint || missingCredentials;

    return (
      <>
        <div className="fetch-bar">
          <button
            className={"fetch-btn" + (conn === "ok" ? " ok" : conn === "fail" ? " fail" : conn === "unauth" ? " warn" : "")}
            onClick={doTestConn}
            disabled={conn === "testing" || credentialActionDisabled}
            title={credentialActionDisabled ? "请先填写 Base URL 和 API Key" : "测试地址与密钥是否可用"}
          >
            {conn === "testing" ? "测试中…" : conn === "ok" ? <><CheckIcon />已连通</> : conn === "unauth" ? <><AlertIcon />Key 无效</> : conn === "fail" ? <><AlertIcon />不通</> : <><LinkIcon />测试连通</>}
          </button>
          <button
            className="fetch-btn live"
            onClick={doFetchModels}
            disabled={fetching || credentialActionDisabled}
            title={credentialActionDisabled ? "请先填写 Base URL 和 API Key" : "从供应商拉取模型列表"}
          >
            {fetching ? "拉取中…" : <><DownloadIcon />拉取模型</>}
          </button>
          <button
            className="fetch-btn"
            onClick={doSpeedtest}
            disabled={speed.loading || missingEndpoint}
            title={missingEndpoint ? "请先填写 Base URL" : "测试端点网络延迟"}
          >
            {speed.loading ? "测速中…" : speed.err ? <><BoltIcon />超时</> : speed.ms != null ? <><BoltIcon />{speed.ms < 1 ? "<1ms" : `${Math.round(speed.ms)}ms`}</> : <><BoltIcon />测速</>}
          </button>
        </div>
        {(connMsg || fetchMsg) && (
          <div className="action-feedback">
            {connMsg && (
              <ActionStatus
                tone={conn === "ok" ? "success" : conn === "unauth" ? "warning" : "danger"}
                title={conn === "ok" ? "连接可用" : conn === "unauth" ? "API Key 被拒绝" : "无法连接"}
                detail={connMsg}
              />
            )}
            {fetchMsg && (
              <ActionStatus
                tone={fetchState === "success" ? "success" : "danger"}
                title={fetchState === "success" ? "模型列表已更新" : "模型拉取失败"}
                detail={fetchMsg}
              />
            )}
          </div>
        )}
      </>
    );
  }

  const proxyField = proxySupported ? (
    <ProxyField
      app={app}
      value={proxyDraft}
      onChange={(next) => {
        setProxyDraft(next);
        setError(null);
        setConn("idle");
        setConnMsg(null);
        setSpeed({});
      }}
      globalProxy={globalProxy}
    />
  ) : null;

  function handleSave() {
    if (!name.trim()) {
      setError("请填写名称");
      return;
    }
    const base = editing ? initial!.id : slug(name);
    const id = uniqueId(base, existingIds, initial?.id);

    const proxyResult = proxySupported ? settingOfDraft(proxyDraft) : { setting: null };
    if ("error" in proxyResult) {
      setError("网络代理：" + proxyResult.error);
      return;
    }

    let provider: Provider;
    if (jsonMode) {
      try {
        provider = {
          id,
          name: name.trim(),
          category: initial?.category ?? "custom",
          settingsConfig: JSON.parse(jsonText),
          meta: { ...(initial?.meta ?? {}) },
        };
      } catch (e) {
        setError("JSON 解析失败：" + String(e));
        return;
      }
    } else if (app === "claude") {
      const extraEnv: Record<string, string | number> = {};
      if (apiTimeout.trim()) extraEnv.API_TIMEOUT_MS = apiTimeout.trim();
      if (maxOutput.trim()) extraEnv.CLAUDE_CODE_MAX_OUTPUT_TOKENS = maxOutput.trim();
      if (disableNon) extraEnv.CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC = 1;
      for (const r of rows) {
        const k = r.key.trim();
        if (k && !CLAUDE_KNOWN.has(k)) extraEnv[k] = r.value;
      }
      provider = buildClaudeProvider(
        { id, name: name.trim(), category: initial?.category ?? "custom", baseUrl, apiKeyField: keyField, model, haiku, sonnet, opus, fable, extraEnv },
        apiKey,
      );
    } else if (app === "grok") {
      provider = buildGrokProvider(
        {
          id,
          name: name.trim(),
          category: initial?.category ?? "custom",
          baseUrl,
          model,
          contextWindow: ctxWindow.trim() ? Number(ctxWindow.trim()) : undefined,
        },
        apiKey,
      );
    } else {
      provider = buildCodexProvider(
        {
          id,
          name: name.trim(),
          category: initial?.category ?? "custom",
          baseUrl,
          model,
          reasoningEffort: effort,
          disableResponseStorage: disableRespStore,
          requiresOpenaiAuth: requiresAuth,
          contextWindow: ctxWindow.trim() ? Number(ctxWindow.trim()) : undefined,
        },
        apiKey,
      );
    }
    if (proxySupported) {
      // 表单模式的 build*Provider 会生成新 meta：网络代理在这里统一合并（跟随全局 = 不存字段）
      const meta: Record<string, unknown> = { ...(provider.meta ?? {}) };
      delete meta.proxy;
      if (proxyResult.setting) meta.proxy = proxyResult.setting;
      provider = { ...provider, meta };
    }
    onSave(provider);
  }

  return (
    <div className="overlay" onMouseDown={onClose}>
      <div className="modal provider-modal" onMouseDown={(e) => e.stopPropagation()}>
        <div className="modal-head">
          <h3>{editing ? "编辑供应商" : "添加供应商"} · {app === "claude" ? "Claude Code" : app === "grok" ? "Grok" : "Codex"}</h3>
          <button className="x" onClick={onClose} aria-label="关闭"><CloseIcon /></button>
        </div>

        <div className="modal-body">
          <div className="mode-tabs">
            <button className={jsonMode ? "" : "on"} onClick={() => setJsonMode(false)}>表单</button>
            <button className={jsonMode ? "on" : ""} onClick={() => setJsonMode(true)}>JSON</button>
          </div>

          {jsonMode ? (
            <>
              <div className="field">
                <label>settingsConfig（{app === "claude" ? "{ env }" : app === "grok" ? "{ config }" : "{ auth, config }"}）</label>
                <textarea className="mono" value={jsonText} onChange={(e) => setJsonText(e.target.value)} style={{ minHeight: 220 }} />
                <div className="hint">保存时原子写入，切换时保留 settings.json 中你的其它字段。</div>
              </div>
              {proxyField}
            </>
          ) : (
            <>
              <div className="field">
                <label>名称 <span className="req">必填</span></label>
                <input value={name} onChange={(e) => setName(e.target.value)} placeholder="例如 DeepSeek" />
              </div>
              <div className="field">
                <label>
                  Base URL <span className="req">必填</span>
                  <span className="desc">中转站接口地址，常以 /v1 或 /anthropic 结尾</span>
                </label>
                <input className="mono" value={baseUrl} onChange={(e) => onBaseUrlChange(e.target.value)} placeholder="https://…" />
                {inferHint && <div className="hint inline-hint" style={{ color: "var(--accent-text)" }}><CheckIcon />{inferHint}</div>}
                {v1Hint && (
                  <div className="hint inline-hint" style={{ color: "var(--warning)" }}>
                    <AlertIcon />
                    {app === "grok" ? "Grok" : "Codex"} 供应商地址通常需以 /v1 结尾
                    <button type="button" className="hint-action" onClick={applyV1Suffix}>点此补全</button>
                  </div>
                )}
              </div>

              {app === "claude" ? (
                <>
                  <div className="field">
                    {/* 不用 <label> 包 select，否则点「API Key」文字会聚焦到下拉而不是密钥框 */}
                    <div className="label-row">
                      <span>API Key</span>
                      {/* 写入哪个环境变量：绝大多数中转站用 AUTH_TOKEN，放在标签右侧的小下拉里，不抢主流程 */}
                      <select
                        className="label-select mono"
                        value={keyField}
                        onChange={(e) => setKeyField(e.target.value as "ANTHROPIC_AUTH_TOKEN" | "ANTHROPIC_API_KEY")}
                        aria-label="API Key 写入的环境变量"
                        title="写入 settings.json env 的变量名"
                      >
                        <option value="ANTHROPIC_AUTH_TOKEN">ANTHROPIC_AUTH_TOKEN</option>
                        <option value="ANTHROPIC_API_KEY">ANTHROPIC_API_KEY</option>
                      </select>
                    </div>
                    <SecretInput value={apiKey} onChange={setApiKey} />
                  </div>
                  {renderTestTools()}
                  <div className="field">
                    <label>主模型</label>
                    <ModelPicker
                      value={model}
                      models={fetchedModels}
                      ariaLabel="主模型"
                      onChange={setModel}
                    />
                  </div>
                  <div className="field">
                    <label>
                      各档默认模型
                      <span className="desc">按级别覆盖，可留空</span>
                    </label>
                    <div className="lvl-grid">
                      <div className="lvl-row">
                        <span className="lvl">Haiku</span>
                        <ModelPicker
                          value={haiku}
                          models={fetchedModels}
                          ariaLabel="Haiku 默认模型"
                          placeholder="轻量 / 快速"
                          onChange={setHaiku}
                        />
                      </div>
                      {renderOneMRow("Sonnet", "默认主力", sonnet, setSonnet)}
                      {renderOneMRow("Opus", "复杂任务", opus, setOpus)}
                      {renderOneMRow("Fable", "自主任务", fable, setFable)}
                    </div>
                  </div>
                </>
              ) : app === "grok" ? (
                <>
                  <div className="field">
                    <label>API Key（api_key）</label>
                    <SecretInput value={apiKey} onChange={setApiKey} />
                  </div>
                  {renderTestTools()}
                  <div className="field">
                    <label>模型</label>
                    <ModelPicker
                      value={model}
                      models={fetchedModels}
                      ariaLabel="Grok 模型"
                      placeholder="如 grok-4.5"
                      onChange={setModel}
                    />
                    <div className="hint">写入 [models].default / web_search 与 [model."模型"] 表。</div>
                  </div>
                </>
              ) : (
                <>
                  <div className="field">
                    <label>
                      API Key（OPENAI_API_KEY）
                    </label>
                    <SecretInput value={apiKey} onChange={setApiKey} />
                  </div>
                  {renderTestTools()}
                  <div className="field">
                    <label>模型</label>
                    <ModelPicker
                      value={model}
                      models={fetchedModels}
                      ariaLabel="Codex 模型"
                      onChange={setModel}
                    />
                    <div className="hint">Codex 仅支持 Responses 协议（wire_api = "responses"），中转站需提供 /v1/responses 接口。</div>
                  </div>
                </>
              )}

              {proxyField}

              <button className="adv-toggle" onClick={() => setShowAdv((v) => !v)}>
                {showAdv ? <ChevronDownIcon /> : <ChevronRightIcon />}高级选项
              </button>

              {showAdv && app === "claude" && (
                <div className="adv">
                  <div className="grid2">
                    <div className="field">
                      <label>API_TIMEOUT_MS</label>
                      <input className="mono" value={apiTimeout} onChange={(e) => setApiTimeout(e.target.value)} placeholder="如 3000000" />
                    </div>
                    <div className="field">
                      <label>MAX_OUTPUT_TOKENS</label>
                      <input className="mono" value={maxOutput} onChange={(e) => setMaxOutput(e.target.value)} placeholder="如 6000" />
                    </div>
                  </div>
                  <div className="set-row" style={{ boxShadow: "none", marginBottom: 10 }}>
                    <div>
                      <div className="l">禁用非必要流量</div>
                      <div className="d">CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC</div>
                    </div>
                    <button type="button" className={"switch" + (disableNon ? " on" : "")} role="switch" aria-checked={disableNon} aria-label="禁用非必要流量" onClick={() => setDisableNon((v) => !v)} />
                  </div>
                  <div className="field">
                    <label>自定义 env（其它环境变量）</label>
                    <div className="hint" style={{ marginBottom: 8 }}>
                      `env` 内的变量按供应商保存，切换时整体替换：插件或手工写进 settings.json `env` 的变量会跟随「切换离开时生效的那张卡片」，切到别的卡片后暂时不生效，切回即恢复。需要跨供应商共用的变量请在每张卡片里都填一份。
                    </div>
                    {rows.map((r, i) => (
                      <div className="kv-row" key={i}>
                        <input className="mono" placeholder="KEY" value={r.key}
                          onChange={(e) => setRows((rs) => rs.map((x, j) => (j === i ? { ...x, key: e.target.value } : x)))} />
                        <input className="mono" placeholder="value" value={r.value}
                          onChange={(e) => setRows((rs) => rs.map((x, j) => (j === i ? { ...x, value: e.target.value } : x)))} />
                        <button className="card-icon-btn danger-ghost" onClick={() => setRows((rs) => rs.filter((_, j) => j !== i))} aria-label={`删除第 ${i + 1} 行`}><TrashIcon /></button>
                      </div>
                    ))}
                    <button className="adv-toggle" onClick={() => setRows((rs) => [...rs, { key: "", value: "" }])}><PlusIcon />添加一行</button>
                  </div>
                </div>
              )}

              {showAdv && app === "codex" && (
                <div className="adv">
                  <div className="field">
                    <label>model_reasoning_effort</label>
                    <div className="seg-mini">
                      {CODEX_REASONING_EFFORTS.map((v) => (
                        <button key={v} className={effort === v ? "on" : ""} onClick={() => setEffort(v)}>{v}</button>
                      ))}
                    </div>
                    <div className="hint">可用档位取决于模型，模型不支持的档位会被 Codex 拒绝；不确定时用 high。</div>
                  </div>
                  <div className="set-row" style={{ boxShadow: "none", marginBottom: 8 }}>
                    <div>
                      <div className="l">disable_response_storage</div>
                      <div className="d">不在服务端保存响应（默认开）</div>
                    </div>
                    <button type="button" className={"switch" + (disableRespStore ? " on" : "")} role="switch" aria-checked={disableRespStore} aria-label="禁用响应存储" onClick={() => setDisableRespStore((v) => !v)} />
                  </div>
                  <div className="set-row" style={{ boxShadow: "none", marginBottom: 10 }}>
                    <div>
                      <div className="l">requires_openai_auth</div>
                      <div className="d">仅特殊兼容站点需要；普通 API Key 中转请关闭</div>
                    </div>
                    <button type="button" className={"switch" + (requiresAuth ? " on" : "")} role="switch" aria-checked={requiresAuth} aria-label="使用 OpenAI 认证" onClick={() => setRequiresAuth((v) => !v)} />
                  </div>
                  <div className="field">
                    <label>model_context_window（可选）</label>
                    <input className="mono" value={ctxWindow} onChange={(e) => setCtxWindow(e.target.value)} placeholder="如 262144" />
                  </div>
                </div>
              )}

              {showAdv && app === "grok" && (
                <div className="adv">
                  <div className="field">
                    <label>context_window（可选）</label>
                    <input className="mono" value={ctxWindow} onChange={(e) => setCtxWindow(e.target.value)} placeholder="如 500000" />
                  </div>
                </div>
              )}
            </>
          )}

          {error && <div className="hint" style={{ color: "var(--danger)" }}>{error}</div>}
        </div>

        <div className="modal-foot">
          <span />
          <div style={{ display: "flex", gap: 8 }}>
            <button className="btn" onClick={onClose}>取消</button>
            <button className="btn accent" onClick={handleSave}>{editing ? "保存" : "保存并添加"}</button>
          </div>
        </div>
      </div>
    </div>
  );
}
