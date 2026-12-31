import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import { invoke, convertFileSrc } from "@tauri-apps/api/core";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { openPath } from "@tauri-apps/plugin-opener";
import type {
  CaseFilesResult,
  DossierFileInfo,
  DossierHit,
  ExportDocxPayload,
  HealthReport,
  IndexResult,
} from "../types/workspace";

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
    localServerMode?: boolean;
    desktopRevision?: number;
    state?: Record<string, unknown>;
    getDefaultState?: () => Record<string, unknown>;
    applyTheme?: (theme: string, persist?: boolean) => void;
    applyFontScale?: (scale: string, persist?: boolean) => void;
    updateBadges?: () => void;
    renderAll?: () => void;
    saveState?: (immediate?: boolean) => void;
    showToast?: (msg: string, type?: string, ms?: number) => void;
    openCaseFolder?: (caseId?: string) => Promise<void>;
    getCase?: (id: string) => { id: string; caseNo: string; title: string } | undefined;
    _desktopSyncNow?: (silent?: boolean) => Promise<void>;
    _desktopListCaseFiles?: (caseNo: string, title: string) => Promise<CaseFilesResult>;
    _desktopUploadCaseFile?: (payload: { caseNo: string; title: string; subfolder: string }) => Promise<{ ok: boolean; fileName?: string }>;
    _desktopIndexCase?: (caseNo: string, title: string) => Promise<IndexResult>;
    _desktopSearchDossier?: (q: string, caseKey: string) => Promise<{ ok: boolean; hits: DossierHit[] }>;
    _desktopExportDocx?: (payload: ExportDocxPayload) => Promise<boolean>;
    _tauriExportEncryptedBackup?: (passphrase: string) => Promise<boolean>;
    _tauriImportEncryptedBackup?: (passphrase: string) => Promise<boolean>;
    _tauriHealthCheck?: () => Promise<HealthReport>;
    _tauriAiChatProxy?: (model: string, messages: unknown[], anonymize?: boolean) => Promise<unknown>;
    _tauriCheckUpdate?: (manual?: boolean) => Promise<void>;
    openModal?: (title: string, html: string, width?: string) => void;
    closeModal?: () => void;
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && Boolean(window.__TAURI_INTERNALS__);
}

function updateDataBadge(dataDir: string): void {
  const dot = document.getElementById("d-drive-dot");
  const lbl = document.getElementById("d-drive-path-label");
  if (dot) {
    dot.className = "w-1.5 h-1.5 rounded-full bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.7)]";
  }
  if (lbl) {
    lbl.textContent = `${dataDir} · Tauri SQLite Pro`;
  }
}

export async function initTauriProBridge(): Promise<void> {
  if (!isTauriRuntime()) return;
  window.localServerMode = true;

  // Global uncaught error safety net (zero silent white-screen crashes)
  window.addEventListener("error", (ev) => {
    console.error("[Tauri Pro Error Boundary]", ev.error || ev.message);
    window.showToast?.(`检测到界面异常已自动拦截：${ev.message}`, "warning", 5000);
  });
  window.addEventListener("unhandledrejection", (ev) => {
    console.error("[Tauri Pro Promise Boundary]", ev.reason);
  });

  // 1. Native D:\ case files listing (converts local paths to WebView2 asset URLs for inline PDF/image preview)
  window._desktopListCaseFiles = async (caseNo: string, title: string): Promise<CaseFilesResult> => {
    const res = await invoke<CaseFilesResult>("dossier_list_files", { caseNo, title });
    res.files = res.files.map((f) => ({
      ...f,
      previewUrl: convertFileSrc(f.absPath),
    })) as DossierFileInfo[];
    return res;
  };

  // 2. Native OS streaming file picker & zero-Base64 archive
  window._desktopUploadCaseFile = async (payload) => {
    const selected = await openDialog({
      multiple: true,
      title: "选择要归档的案件卷宗原件（支持百页 PDF / DOCX / 图片 / 银行流水）",
      filters: [
        { name: "卷宗与证据", extensions: ["pdf", "docx", "txt", "md", "csv", "png", "jpg", "jpeg", "webp"] },
      ],
    });
    if (!selected) return { ok: false };
    const paths = Array.isArray(selected) ? selected : [selected];
    let lastName = "";
    for (const p of paths) {
      const info = await invoke<DossierFileInfo>("dossier_archive_file", {
        caseNo: payload.caseNo,
        title: payload.title,
        subfolder: payload.subfolder || "03_证据材料",
        sourcePath: p,
      });
      lastName = info.name;
    }
    return { ok: paths.length > 0, fileName: lastName };
  };

  // 3. Native Rust FTS5 indexing & cross-page search
  window._desktopIndexCase = async (caseNo: string, title: string): Promise<IndexResult> => {
    return invoke<IndexResult>("dossier_index_case", { caseNo, title });
  };

  window._desktopSearchDossier = async (q: string, caseKey: string) => {
    const hits = await invoke<DossierHit[]>("dossier_search_fts", { query: q, caseKey });
    return {
      ok: true,
      hits: hits.map((h) => ({ ...h, previewUrl: convertFileSrc(h.absPath) })),
    };
  };

  // 4. Pure-Rust formal OOXML .docx export with native Save dialog
  window._desktopExportDocx = async (payload: ExportDocxPayload): Promise<boolean> => {
    const defaultName = `${(payload.title || "法律文书").replace(/[\/:*?"<>|]/g, "_")}.docx`;
    const savePath = await saveDialog({
      title: "导出正式排版 Word (.docx) 文书",
      defaultPath: defaultName,
      filters: [{ name: "Word 文档 (.docx)", extensions: ["docx"] }],
    });
    if (!savePath) return false;
    await invoke("export_formal_docx", {
      savePath,
      title: payload.title || "法律文书",
      content: payload.content || "",
      header: payload.header || "",
      tableHeaders: payload.tableHeaders ?? null,
      tableRows: payload.tableRows ?? null,
    });
    return true;
  };

  // 5. Open case folder natively in Windows Explorer
  window.openCaseFolder = async (caseId?: string) => {
    const c = caseId ? window.getCase?.(caseId) : undefined;
    const res = await invoke<CaseFilesResult>("dossier_list_files", {
      caseNo: c?.caseNo || "",
      title: c?.title || "",
    });
    if (res.caseDir) await openPath(res.caseDir);
  };

  // 6. AES-256-GCM Encrypted Backup & Restore
  window._tauriExportEncryptedBackup = async (passphrase: string): Promise<boolean> => {
    const savePath = await saveDialog({
      title: "保存 AES-256 加密备份 (.lwenc)",
      defaultPath: `律师工作台加密备份_${new Date().toISOString().slice(0, 10)}.lwenc`,
      filters: [{ name: "加密备份 (.lwenc)", extensions: ["lwenc"] }],
    });
    if (!savePath) return false;
    await invoke("export_encrypted_backup", { savePath, passphrase });
    window.showToast?.("已导出 AES-256-GCM 加密备份文件", "success");
    return true;
  };

  window._tauriImportEncryptedBackup = async (passphrase: string): Promise<boolean> => {
    const filePath = await openDialog({
      multiple: false,
      title: "选择 AES-256 加密备份 (.lwenc)",
      filters: [{ name: "加密备份 (.lwenc)", extensions: ["lwenc"] }],
    });
    if (!filePath || Array.isArray(filePath)) return false;
    await invoke("import_encrypted_backup", { filePath, passphrase });
    const loaded = await invoke<{ ok: boolean; state: Record<string, unknown> | null; revision: number }>("db_load_state");
    if (loaded.state && window.getDefaultState) {
      const def = window.getDefaultState();
      window.state = {
        ...def,
        ...loaded.state,
        settings: { ...(def.settings as object), ...((loaded.state.settings as object) || {}) },
      };
      window.renderAll?.();
    }
    window.showToast?.("已解密并恢复加密备份数据", "success");
    return true;
  };

  // 6.5 In-app silent & manual Auto-Updater
  window._tauriCheckUpdate = (manual = true) => checkForAppUpdate(manual);
  window.setTimeout(() => { void checkForAppUpdate(false); }, 4000);

  // 7. Database health check & Rust DeepSeek proxy
  window._tauriHealthCheck = () => invoke<HealthReport>("db_health_check");
  window._tauriAiChatProxy = (model: string, messages: unknown[], anonymize = true) =>
    invoke("ai_chat_proxy", { req: { model, messages, anonymize } });

  // 8. Wire debounced persistence to Rust SQLite WAL normalized tables
  let syncTimer: number | undefined;
  const pushState = async (silent = true) => {
    if (!window.state) return;
    const res = await invoke<{ ok: boolean; revision: number; dataDir: string }>("db_save_full_state", {
      state: window.state,
    });
    if (res.ok) {
      window.desktopRevision = res.revision;
      updateDataBadge(res.dataDir);
      if (!silent) window.showToast?.("已写入本地 SQLite WAL 数据库", "success");
    }
  };

  window._desktopSyncNow = (silent = false) => pushState(silent);
  const origSave = window.saveState;
  window.saveState = (immediate = false) => {
    origSave?.(immediate);
    window.clearTimeout(syncTimer);
    syncTimer = window.setTimeout(() => {
      void pushState(true);
    }, immediate ? 40 : 280);
  };

  // 9. Hydrate initial state from SQLite WAL (with automatic legacy workspace.db migration)
  const initRes = await invoke<{
    ok: boolean;
    revision: number;
    dataDir: string;
    state: Record<string, unknown> | null;
  }>("db_load_state");
  if (initRes.ok) {
    updateDataBadge(initRes.dataDir);
    window.desktopRevision = initRes.revision;
    if (initRes.state && window.getDefaultState) {
      const def = window.getDefaultState();
      window.state = {
        ...def,
        ...initRes.state,
        settings: { ...(def.settings as object), ...((initRes.state.settings as object) || {}) },
      };
      const st = window.state.settings as { theme?: string; fontScale?: string } | undefined;
      window.applyTheme?.(st?.theme || "obsidian", false);
      window.applyFontScale?.(st?.fontScale || "large", false);
      window.updateBadges?.();
      window.renderAll?.();
    } else {
      await pushState(true);
    }
  }
}


export async function checkForAppUpdate(manual = false): Promise<void> {
  if (!isTauriRuntime()) return;
  try {
    if (manual) window.showToast?.("正在检查工作台最新版本...", "info", 2200);
    const update = await check();
    if (!update) {
      if (manual) window.showToast?.("当前已是最新版本", "success");
      return;
    }

    const ver = update.version;
    const notes = (update.body || "包含稳定性加固与功能升级，D 盘案件与卷宗数据将完整保留。").replace(/</g, "&lt;");
    const modalHtml = `
      <div class="space-y-4 text-[0.9rem]">
        <div class="p-3.5 rounded-xl bg-ivory-50 border border-brass-400/50">
          <div class="font-serif text-[1.05rem] font-semibold text-ink-900">发现工作台新版本 v${ver}</div>
          <p class="text-[0.83rem] text-ink-600 mt-1 whitespace-pre-wrap">${notes}</p>
        </div>
        <div id="updater-progress-wrap" class="hidden space-y-1.5">
          <div class="flex justify-between text-[0.8rem] text-ink-500">
            <span id="updater-status-text">正在下载更新包...</span>
            <span id="updater-pct" class="font-mono">0%</span>
          </div>
          <div class="h-2 rounded-full bg-ivory-200 overflow-hidden">
            <div id="updater-bar" class="h-full bg-brass-500 transition-all" style="width:0%"></div>
          </div>
        </div>
        <div class="flex justify-end gap-2 pt-1">
          <button type="button" onclick="closeModal()" class="px-4 py-2 rounded-lg border border-ivory-300 bg-white hover:bg-ivory-100">稍后更新</button>
          <button id="btn-install-update" type="button" class="px-5 py-2 rounded-lg bg-obsidian-900 text-brass-300 font-medium">立即下载并重启更新</button>
        </div>
      </div>`;
    window.openModal?.(`应用内自动更新 · v${ver}`, modalHtml, "max-w-lg");

    const btn = document.getElementById("btn-install-update") as HTMLButtonElement | null;
    if (btn) {
      btn.onclick = async () => {
        btn.disabled = true;
        btn.textContent = "正在更新...";
        const wrap = document.getElementById("updater-progress-wrap");
        const bar = document.getElementById("updater-bar");
        const pctEl = document.getElementById("updater-pct");
        const txtEl = document.getElementById("updater-status-text");
        if (wrap) wrap.classList.remove("hidden");

        let downloaded = 0;
        let total = 0;
        try {
          await update.downloadAndInstall((event) => {
            if (event.event === "Started") {
              total = event.data.contentLength || 0;
            } else if (event.event === "Progress") {
              downloaded += event.data.chunkLength;
              const pct = total > 0 ? Math.min(99, Math.round((downloaded / total) * 100)) : 50;
              if (bar) bar.style.width = `${pct}%`;
              if (pctEl) pctEl.textContent = `${pct}%`;
            } else if (event.event === "Finished") {
              if (bar) bar.style.width = "100%";
              if (pctEl) pctEl.textContent = "100%";
              if (txtEl) txtEl.textContent = "安装完成，正在自动重启工作台...";
            }
          });
          await relaunch();
        } catch (err) {
          btn.disabled = false;
          btn.textContent = "重试更新";
          window.showToast?.(`更新失败：${String(err)}`, "warning", 5000);
        }
      };
    }
  } catch (err) {
    // Silent when offline (e.g. courtroom without internet); notify only if user clicked manually
    if (manual) {
      window.showToast?.("暂时无法连接更新服务器（离线模式下不影响本地办案）", "info", 4000);
    }
  }
}
