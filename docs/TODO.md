# z-switch 开发代办

> 开发进度跟进清单。完成的项打勾并在「已完成」区留档；新想法先进「待评估」。
> 约定：`[ ]` 待办 · `[~]` 进行中 · `[x]` 已完成。

## 🔴 高优先级

- [ ] **本地路由：热切换时同步改写模型名**
      当前开启代理后，已落入 live 配置的模型名不会随切换更新，导致跨模型热切换不可用。（Codex 已统一为 responses 协议，不再有跨协议问题。）
- [ ] **本地路由：自动重试 / 故障转移**
      目前上游失败直接透传，无重试、无 failover。
- [ ] **补充可持续验证的真实供应商用例**
      代理路径、鉴权头、流式响应兼容性仍需用真实中转站长期验证。

## 🟡 中优先级

- [ ] **全局 env / 公共配置合并**（详见「已知限制」1）
      让部分 env 变量（Claude）/ 公共段（Codex）可跨供应商共享，而不是 per-provider 记忆。
- [ ] **首启引导 / 空状态优化**，降低新用户上手成本。

## 🟢 低优先级 / 打磨

- [x] 供应商卡片批量操作（批量测速「全部测速」/ 批量删除，见「未发布」）
- [ ] 深色主题细节走查
- [~] i18n：README 已增加英文简介，界面文案待做
- [ ] 模型列表拉取 / 连通性测试支持「模拟 CLI 请求」（目前仅真实测试支持，只放行官方客户端的中转站拉模型可能失败）

## ⚠️ 已知限制 / 待观察

1. **`env` / `config.toml` 内的第三方配置是 per-provider 记忆的，不是全局共享。**
   - Claude：`write_claude_live` 只替换顶层 `env` 键，其它顶层字段（如 `statusLine`、`hooks`、`permissions`）**始终保留**；但 `env` 内部是整体替换，插件写进 `env` 的变量只跟随「切换离开时激活的那张卡片」（靠 `backfill` 捕获）。
   - Codex：`config.toml` 按供应商整份文本存储 / 回写，插件写进去的 `[mcp_servers]` 等同样是 per-provider。
   - 影响：切到「插件安装前建的卡片」时，这些第三方配置会暂时不在 live（切回原卡片会恢复）。
   - 可能的解法：见「全局 env / 公共配置合并」。
   - 相关代码：`src-tauri/src/live.rs`（`write_claude_live` / `write_codex_live` / `backfill`）。

2. **配置文件解析失败时会中止写入**（设计如此，防止覆盖用户配置）。
   需确保 UI 能清晰地把该错误提示给用户。

## ✅ 已完成

- [x] 重写 README（徽章、功能表格、工作原理、安全隐私、目录等）
- [x] 新增 MIT `LICENSE`，保留 cc-switch 原始版权声明并致谢
- [x] 新增完整使用教程 `docs/USAGE.md`，修复应用内「文档」按钮地址
- [x] 配置 GitHub Actions 三平台发布流水线，发布首个版本 **v0.1.0**
- [x] 测速改为 **HTTP 层**探测（弃用纯 TCP，规避 TUN / 透明代理就地应答的「<1ms」失真）
- [x] 修复：恢复 Codex 后切第三方（开路由）不触发第三方请求（`current=None` 也走写 localhost 分支）
- [x] Claude **1M 长上下文**：Sonnet / Opus / Fable 可勾选，模型名追加 `[1M]` 标记
- [x] **应用到 Claude Code 插件**（VS Code 扩展 `~/.claude/config.json` 的 `primaryApiKey`）
- [x] **跳过 Claude Code 初次安装确认**（`~/.claude.json` 的 `hasCompletedOnboarding`）
- [x] 设置页**配置目录**快捷入口（打开 `~/.claude` / `~/.codex` / `~/.z-switch`）
- [x] **浏览器一键添加供应商**：`zswitch://import` 深链加固（确认弹窗 + http(s) 校验 + 密钥脱敏 + 同名不覆盖），附 `docs/DEEPLINK.md` 规范与 `docs/deeplink.html` 生成页
- [x] **Claude 桌面版随切换生效**（独立聊天 App，写 3p 网关 profile；代理跟随 / 直连两模式；仅 macOS/Windows，未装 App 时 no-op；schema 已用真机 dump 核对） — *待真机验证激活*
- [x] 同步更新 README / USAGE 文档至以上能力

### v0.3.1

- [x] **Codex 适配 responses-only**：上游移除 `wire_api = "chat"`，供应商与 `~/.codex/config.toml` 启动时自动迁移（写前备份），表单移除协议选项；推理强度支持 low ~ ultra
- [x] **Claude 5.x 模型**：默认模型与桌面版路由更新为 5.x（原生 1M），`[1M]` 标记仅旧模型需要
- [x] **macOS ad-hoc 签名**，修复 Apple Silicon 提示「已损坏」（#1），Release 说明补充 macOS / Windows 安装指引
- [x] **macOS 窗口圆角**：开启 `macOSPrivateApi`，修复透明窗口失效导致圆角外露出直角
- [x] 真实测试新增「**模拟 CLI 请求**」（Claude Code / Codex），适配只放行官方客户端的中转站
- [x] 关于页新增项目介绍、GitHub 仓库与 Releases 下载链接（打开 / 复制），自动更新失败时可手动下载
- [x] 移除 ztest.ai 验真预留；`npm audit fix`；CI Node 升级到 22
- [x] LICENSE 合并为标准 MIT 格式（GitHub 可识别），README 增加英文简介与 Star History

### v0.5.0（未发布）

- [x] **界面焕新**：主区拆为「当前生效」面板 + 其它供应商列表行；延迟改为信号格 + 毫秒 + 迷你趋势线（本次运行内最近 8 次，不落盘）；列表行次要操作悬停 / 聚焦时出现；顶栏合并「批量管理 / 全部测速 / 添加供应商」；状态栏路由开关改为「直连 | 本地路由」分段控件；侧栏默认 220px、客户端图标带识别色；强调色改为偏青的「真测青」，灰阶带青色偏，等宽字体随包内置 JetBrains Mono
- [x] **设置页与表单**：设置项改为分区分组列表（不再每行一张卡片），页签 / 表单模式 / 代理三选一统一为小号分段控件；API Key 写入变量改为标签右侧下拉；四档模型两列排布，`[1M]` 复选框仅在填入非 5.x 模型名时出现；确认类主按钮统一为墨色
- [x] **新 Logo**：断环 + 带滑块的 Z，源文件 `src-tauri/icons/zswitch-logo.svg`，`tauri icon` 生成全套图标，安装器图标改用 `icon.ico`
- [x] **CI**：新增 `check.yml`，push / PR 跑 `tsc + vite build`、`cargo clippy -D warnings`、`cargo test`
- [x] **代码审查修复（配置安全）**：
  - 启动时不再把 `current = None`（恢复原始 / 删除当前项后的刻意状态）改回官方账号，否则会把官方基线写进 live 覆盖刚恢复的配置
  - `providers.json` 解析失败时先备份到 `backups/` 再改用空数据，不再直接覆盖
  - 老 manifest 未补采 grok 快照时拒绝恢复 Grok（原来会删掉用户现有 `~/.grok/config.toml`）
  - Codex 回填：live `auth.json` 没有非空 `OPENAI_API_KEY` 时（如刚 `codex login`）保留卡片原密钥，不再用空值覆盖
  - 官方账号基线清理 `config.toml`：识别带行尾注释的 `model_provider`；只处理顶层，不再误删 `[profiles.*]` 里的 `model_provider`
  - 写 Codex 双文件 / 恢复原始时，回滚快照区分「文件不存在」与「读取失败」，避免误删 `auth.json`
  - 恢复 Codex 原始配置后的 wire_api 修正与 `.env` 清理改为 best-effort，不再让已完成的恢复返回错误
  - `manifest.json` 损坏但快照文件还在时自动重建清单（坏文件移至 `manifest.broken-*.json`）
  - 悬空 `order` 条目清理计入 changed；导入扫描复用 `toml_string`
  - 界面：生效面板补回「删除」入口；`[1M]` 复选框改按主版本号判断 5.x；API Key 下拉移出 label；单个删除同步清理运行期状态；延迟信号格加读屏文字
- [ ] *待真机验证*：Claude Code 经 env 代理访问官方账号；Claude 桌面版随切换生效
- [x] **供应商批量删除**：列表「批量管理」勾选后一次删除；官方账号与当前生效项不可勾选，后端整批校验（任一不合法整批拒绝），不改动电脑上的生效配置
- [x] **网络代理（Claude Code / Codex）**：全局默认（设置 → 常规）+ 供应商单独设置（跟随全局 / 自定义 / 不使用，单独设置优先，官方账号卡片也可设置）
  - 直连：Claude 注入 `settings.json` 的 `HTTPS_PROXY` 等 env（回填时剔除，不污染供应商数据；供应商 env 已有用户自己的代理变量时不注入）；Codex 写 `~/.codex/.env` 中 z-switch 托管区块（保留用户自己的行，空文件自动删除；无需代理时不改动该文件）
  - 本地路由：客户端 → 127.0.0.1 不走代理，由路由按上游供应商经代理转发
  - 测速 / 连通 / 拉模型 / 真实测试按供应商生效代理发送；切换后非阻断检测代理端口
  - 仅支持 HTTP(S) 代理（Claude Code 不支持 SOCKS）；Grok 暂不支持
  - 已真机验证：Codex 读取 `~/.codex/.env` 代理；*待真机验证*：Claude Code 经 env 代理访问官方账号
- [x] **修复：导入配置后切换供应商，导入卡片的地址与密钥被清空**
  - 原因：导入沿用文件里的「当前项」，但本机客户端配置并未改变；下次切换时把本机 live 回填进该卡片，覆盖了地址与密钥
  - 现在：本机正在使用的卡片保持为当前项（文件中没有则保留；同 id 但内容不同时，文件里那张改用新 id 保留）；本地路由开关 / 端口、开机自启、Claude 联动开关、全局网络代理、首次导入标记等本机环境设置保留本机值
  - 同时修复：在设置页导入后，设置页仍持有导入前的设置副本，之后任意修改会把旧设置整份写回
  - 导入时若本机正在使用的卡片与文件里同 id 卡片内容不同，弹窗让用户选择保留本机版本或使用导入版本（后者立即写入客户端配置，本机非空版本改用新 id 保留，写入失败自动回退为保留本机）；本机版本缺地址 / 密钥时默认使用导入版本，可用备份修复已被清空的卡片
