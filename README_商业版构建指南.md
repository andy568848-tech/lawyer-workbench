# 衡律 · 执业律师个人工作台 V6.0 Pro（商业级 Tauri + 应用内一键热更新）

本工程采用 **Tauri v2（Rust 后端 + Windows 原生 WebView2）+ TypeScript + SQLite WAL/FTS5 + 官方签名自动更新器（Updater）**，实现**零黑框、零 Python 依赖、零乱码、打开软件一键热更新**。

---

## 一、云端一键出包 + 应用内自动热更新配置步骤（方案一）

### 第 1 步：创建 GitHub 仓库并推送源码
- 在 GitHub 新建仓库并将本解压目录内所有文件推送至 `main` 分支。
- **关于仓库可见性说明**：本仓库**只包含通用程序源码，不含任何案件、客户或卷宗数据**（你的执业数据永远只存在本机 `D:\LawyerWorkbenchData`）。
  - 若希望工作台打开后直接**免登录一键热更新**，建议将源码仓库设为 **Public**（GitHub Releases 的 `latest.json` 下载链接无需鉴权即可被桌面端读取）；
  - 若坚持设为 **Private**，首次构建同样会自动产出 `.exe` 安装包，可在 Actions 页面手动下载更新。

### 第 2 步：配置签名密钥（一次性操作，开启「一键热更新」）
Tauri 官方要求所有热更新包必须经过 Ed25519 数字签名校验，防止被篡改：
1. 在任意装有 Node.js 的电脑上双击 **`generate_updater_keys.bat`**（或在终端执行 `npx @tauri-apps/cli signer generate -w updater_private.key`），会生成私钥 `updater_private.key` 和公钥 `updater_private.key.pub`（已配置 `.gitignore`，不会误提交）。
2. 打开 GitHub 仓库 → **Settings** → **Secrets and variables** → **Actions** → **New repository secret**，添加以下 2 个密钥：
   - `TAURI_SIGNING_PRIVATE_KEY`：粘贴 `updater_private.key` 的全部内容
   - `TAURI_UPDATER_PUBKEY`：粘贴 `updater_private.key.pub` 的全部内容
   - （若生成密钥时设置了密码，再添一个 `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`；留空回车则无需添加）

> **提示**：即便你暂时没配密钥就直接推送，工作流也会自动降级编译出普通 `.exe` 安装包，绝不报错卡死；配好密钥后自动升级为签名热更新模式。

### 第 3 步：首次安装与后续「零手动」热更新体验
1. 推送后等待约 5–8 分钟，在 GitHub 仓库右侧 **Releases**（或 Actions 产物）下载 **`律师个人工作台_6.0.0_x64-setup.exe`** 安装到电脑。
2. **以后每次升级新版本**（比如升到 `6.1.0`）：
   - 只需修改版本号并把更新后的代码推到 `main` 分支；
   - 云端自动编译、数字签名并发布新 Release 与 `latest.json`；
   - 你下次打开电脑上的工作台，4 秒后自动弹窗提示「发现新版本 v6.1.0」（也可随时点侧边栏左上角 **「检查更新」**），点击 **「立即下载并重启更新」**，进度条走完自动重启，D 盘历史案件、卷宗与配置原封不动保留。
   - **离线法庭/无网环境**：自动静默跳过检查，完全不影响正常办案。

---

## 二、历史数据自动平滑迁移
首次打开商业版 `.exe` 时，会自动检测 `D:\LawyerWorkbenchData\workspace.db`（旧版 Python SQLite 数据库），无损迁移至新的规范化数据库 `workspace_pro.db`，原有案卷文件夹与旧库均保持不动。
