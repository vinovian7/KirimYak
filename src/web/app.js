(() => {
  const state = {
    token: null,
    currentPath: "",
    entries: [],
    selected: new Set(),
    eventSource: null,
  };

  const els = {
    tlsPill: document.getElementById("tls-pill"),
    themeBtn: document.getElementById("theme-btn"),
    logoutBtn: document.getElementById("logout-btn"),
    subtitle: document.getElementById("session-subtitle"),
    authView: document.getElementById("auth-view"),
    authForm: document.getElementById("auth-form"),
    pinInput: document.getElementById("pin-input"),
    authError: document.getElementById("auth-error"),
    workspaceView: document.getElementById("workspace-view"),
    navBtns: Array.from(document.querySelectorAll(".web-nav-btn")),
    panels: Array.from(document.querySelectorAll(".web-panel")),
    breadcrumbs: document.getElementById("breadcrumbs"),
    fileList: document.getElementById("file-list"),
    searchInput: document.getElementById("search-input"),
    sortSelect: document.getElementById("sort-select"),
    selectAll: document.getElementById("select-all-checkbox"),
    zipBtn: document.getElementById("zip-btn"),
    selectedCount: document.getElementById("selected-count"),
    refreshBtn: document.getElementById("refresh-btn"),
    mkdirBtn: document.getElementById("mkdir-btn"),
    fileInput: document.getElementById("file-input"),
    folderInput: document.getElementById("folder-input"),
    dropzone: document.getElementById("dropzone"),
    progressWrap: document.getElementById("upload-progress-wrap"),
    progressFill: document.getElementById("upload-progress-fill"),
    progressText: document.getElementById("upload-progress-text"),
    clipboardText: document.getElementById("clipboard-text"),
    clipboardCopyBtn: document.getElementById("clipboard-copy-btn"),
    clipboardSendBtn: document.getElementById("clipboard-send-btn"),
    clipboardMeta: document.getElementById("clipboard-meta"),
    speedSize: document.getElementById("web-speed-size"),
    runSpeedBtn: document.getElementById("web-run-speed-btn"),
    speedProgress: document.getElementById("web-speed-progress"),
    speedFill: document.getElementById("web-speed-fill"),
    speedStatus: document.getElementById("web-speed-status"),
    metricPing: document.getElementById("web-metric-ping"),
    metricJitter: document.getElementById("web-metric-jitter"),
    metricDlMbs: document.getElementById("web-metric-dl-mbs"),
    metricDlMbps: document.getElementById("web-metric-dl-mbps"),
    metricUlMbs: document.getElementById("web-metric-ul-mbs"),
    metricUlMbps: document.getElementById("web-metric-ul-mbps"),
    toast: document.getElementById("toast"),
  };

  function applyTheme(theme) {
    document.documentElement.setAttribute("data-theme", theme);
    localStorage.setItem("kirimyak_web_theme", theme);
    els.themeBtn.textContent = theme === "dark" ? "Terang" : "Gelap";
  }

  els.themeBtn.addEventListener("click", () => {
    const cur = document.documentElement.getAttribute("data-theme") || "light";
    applyTheme(cur === "dark" ? "light" : "dark");
  });

  for (const btn of els.navBtns) {
    btn.addEventListener("click", () => {
      const target = btn.dataset.webtab;
      for (const b of els.navBtns) b.classList.toggle("is-active", b.dataset.webtab === target);
      for (const p of els.panels) p.classList.toggle("is-active", p.id === `webtab-${target}`);
    });
  }

  function showToast(msg) {
    els.toast.textContent = msg;
    els.toast.classList.remove("hidden");
    clearTimeout(showToast._timer);
    showToast._timer = setTimeout(() => els.toast.classList.add("hidden"), 3600);
  }

  function formatBytes(bytes) {
    if (!bytes) return "0 B";
    const units = ["B", "KB", "MB", "GB", "TB"];
    const i = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
    return `${(bytes / Math.pow(1024, i)).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
  }

  function authHeaders() {
    return state.token ? { Authorization: `Bearer ${state.token}` } : {};
  }

  async function apiFetch(url, options = {}) {
    const headers = { ...authHeaders(), ...(options.headers || {}) };
    const res = await fetch(url, { ...options, headers, credentials: "same-origin" });
    if (res.status === 401) {
      enterAuthView();
      throw new Error("Sesi tidak valid atau telah berakhir.");
    }
    if (!res.ok) {
      let msg = `HTTP ${res.status}`;
      try {
        const body = await res.json();
        if (body.error) msg = body.error;
      } catch (_) {}
      throw new Error(msg);
    }
    return res;
  }

  function enterAuthView() {
    state.token = null;
    if (state.eventSource) {
      state.eventSource.close();
      state.eventSource = null;
    }
    els.workspaceView.classList.add("hidden");
    els.logoutBtn.classList.add("hidden");
    els.authView.classList.remove("hidden");
  }

  async function enterWorkspace() {
    els.authView.classList.add("hidden");
    els.workspaceView.classList.remove("hidden");
    els.logoutBtn.classList.remove("hidden");
    try {
      const res = await apiFetch("/api/session");
      const info = await res.json();
      els.subtitle.textContent = `${info.device_name || "Host"} • Folder: ${info.root_name}`;
    } catch (_) {}
    await loadDirectory("");
    connectClipboardEvents();
  }

  async function init() {
    applyTheme(localStorage.getItem("kirimyak_web_theme") || "light");

    const params = new URLSearchParams(window.location.search);
    const urlToken = params.get("token");
    if (urlToken) {
      state.token = urlToken;
      window.history.replaceState({}, document.title, window.location.pathname);
    }

    const healthRes = await fetch("/api/health");
    const health = await healthRes.json();
    els.tlsPill.textContent = health.tls ? "HTTPS Ephemeral" : "Mode Cepat (HTTP)";
    els.tlsPill.className = health.tls ? "pill pill-ok" : "pill pill-neutral";

    if (!health.pin_required && state.token) {
      try {
        await fetch("/api/auth", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({ token: state.token }),
        });
        await enterWorkspace();
        return;
      } catch (_) {}
    }

    try {
      const check = await fetch("/api/session", {
        headers: authHeaders(),
        credentials: "same-origin",
      });
      if (check.ok) {
        await enterWorkspace();
        return;
      }
    } catch (_) {}

    enterAuthView();
  }

  els.authForm.addEventListener("submit", async (e) => {
    e.preventDefault();
    els.authError.classList.add("hidden");
    const pin = els.pinInput.value.trim();
    try {
      const res = await fetch("/api/auth", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        credentials: "same-origin",
        body: JSON.stringify({ token: state.token, pin }),
      });
      const data = await res.json();
      if (!res.ok) throw new Error(data.error || "PIN atau token salah");
      state.token = data.token;
      els.pinInput.value = "";
      await enterWorkspace();
    } catch (err) {
      els.authError.textContent = err.message;
      els.authError.classList.remove("hidden");
    }
  });

  els.logoutBtn.addEventListener("click", async () => {
    await fetch("/api/auth/logout", { method: "POST", credentials: "same-origin" });
    enterAuthView();
  });

  async function loadDirectory(relPath) {
    state.currentPath = relPath;
    state.selected.clear();
    els.selectAll.checked = false;
    updateSelectionUI();

    const res = await apiFetch(`/api/files?path=${encodeURIComponent(relPath)}`);
    const data = await res.json();
    state.entries = data.entries || [];
    renderBreadcrumbs(data.root_name, data.current_path);
    renderFileList();
  }

  function renderBreadcrumbs(rootName, currentPath) {
    els.breadcrumbs.innerHTML = "";
    const makeCrumb = (label, target) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "crumb-btn";
      btn.textContent = label;
      btn.onclick = () => loadDirectory(target);
      return btn;
    };

    els.breadcrumbs.appendChild(makeCrumb(rootName || "Root", ""));
    if (!currentPath) return;

    let acc = "";
    for (const part of currentPath.split("/").filter(Boolean)) {
      acc = acc ? `${acc}/${part}` : part;
      const sep = document.createElement("span");
      sep.textContent = "/";
      sep.className = "muted";
      els.breadcrumbs.appendChild(sep);
      els.breadcrumbs.appendChild(makeCrumb(part, acc));
    }
  }

  function updateSelectionUI() {
    const count = state.selected.size;
    els.selectedCount.textContent = String(count);
    els.zipBtn.classList.toggle("hidden", count === 0);
  }

  function renderFileList() {
    const query = els.searchInput.value.trim().toLowerCase();
    const filtered = state.entries.filter((item) =>
      item.name.toLowerCase().includes(query)
    );
    const sortMode = els.sortSelect.value;
    const compareNames = (a, b) =>
      a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true });

    filtered.sort((a, b) => {
      if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;

      switch (sortMode) {
        case "name-desc":
          return compareNames(b, a);
        case "modified-desc":
        case "modified-asc": {
          const aTime = a.modified ? Date.parse(a.modified) : NaN;
          const bTime = b.modified ? Date.parse(b.modified) : NaN;
          if (Number.isNaN(aTime) || Number.isNaN(bTime)) {
            if (Number.isNaN(aTime) !== Number.isNaN(bTime)) {
              return Number.isNaN(aTime) ? 1 : -1;
            }
            return compareNames(a, b);
          }
          const difference = sortMode === "modified-desc" ? bTime - aTime : aTime - bTime;
          return difference || compareNames(a, b);
        }
        case "size-desc":
          return b.size - a.size || compareNames(a, b);
        case "size-asc":
          return a.size - b.size || compareNames(a, b);
        case "name-asc":
        default:
          return compareNames(a, b);
      }
    });

    els.fileList.innerHTML = "";
    if (filtered.length === 0) {
      const empty = document.createElement("p");
      empty.className = "muted";
      empty.textContent = query
        ? "Tidak ada file atau folder yang cocok."
        : "Folder ini kosong.";
      els.fileList.appendChild(empty);
      return;
    }

    for (const item of filtered) {
      const row = document.createElement("div");
      const isSelected = state.selected.has(item.path);
      row.className = isSelected ? "file-row is-selected" : "file-row";

      const cb = document.createElement("input");
      cb.type = "checkbox";
      cb.className = "file-check";
      cb.checked = isSelected;
      cb.onchange = () => {
        if (cb.checked) state.selected.add(item.path);
        else state.selected.delete(item.path);
        row.classList.toggle("is-selected", cb.checked);
        updateSelectionUI();
      };

      const main = document.createElement("div");
      main.className = "file-main";
      main.onclick = () => {
        if (item.is_dir) loadDirectory(item.path);
        else triggerDownload(item.path);
      };

      const nameEl = document.createElement("div");
      nameEl.className = "file-name";
      nameEl.textContent = `${item.is_dir ? "📁" : "📄"} ${item.name}`;

      const metaEl = document.createElement("div");
      metaEl.className = "file-meta";
      metaEl.textContent = item.is_dir
        ? "Folder"
        : `${formatBytes(item.size)} • ${item.mime_type}`;

      main.appendChild(nameEl);
      main.appendChild(metaEl);

      const actions = document.createElement("div");
      actions.className = "file-actions";

      if (item.is_dir) {
        const zipOne = document.createElement("button");
        zipOne.type = "button";
        zipOne.className = "btn btn-ghost btn-sm";
        zipOne.textContent = "ZIP";
        zipOne.onclick = () => downloadZip([item.path]);
        actions.appendChild(zipOne);
      } else {
        const hashBtn = document.createElement("button");
        hashBtn.type = "button";
        hashBtn.className = "btn btn-ghost btn-sm";
        hashBtn.textContent = "SHA-256";
        hashBtn.onclick = async () => {
          try {
            const res = await apiFetch(`/api/checksum?path=${encodeURIComponent(item.path)}`);
            const data = await res.json();
            showToast(`SHA-256 (${item.name}): ${data.sha256.slice(0, 16)}…`);
          } catch (err) {
            showToast(err.message);
          }
        };

        const dlBtn = document.createElement("button");
        dlBtn.type = "button";
        dlBtn.className = "btn btn-primary btn-sm";
        dlBtn.textContent = "Unduh";
        dlBtn.onclick = () => triggerDownload(item.path);

        actions.appendChild(hashBtn);
        actions.appendChild(dlBtn);
      }

      row.appendChild(cb);
      row.appendChild(main);
      row.appendChild(actions);
      els.fileList.appendChild(row);
    }
  }

  function triggerDownload(relPath) {
    const tok = state.token ? `&token=${encodeURIComponent(state.token)}` : "";
    window.location.href = `/api/download?path=${encodeURIComponent(relPath)}${tok}`;
  }

  async function downloadZip(paths) {
    try {
      showToast("Membuat paket ZIP berkecepatan tinggi…");
      const res = await apiFetch("/api/download-zip", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ paths, compression: "store" }),
      });
      const blob = await res.blob();
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = "KirimYak-bundle.zip";
      document.body.appendChild(a);
      a.click();
      a.remove();
      URL.revokeObjectURL(url);
    } catch (err) {
      showToast(`Gagal membuat ZIP: ${err.message}`);
    }
  }

  function uploadFiles(files, preserveFolders = false) {
    if (!files || files.length === 0) return;
    const form = new FormData();
    for (const f of files) {
      if (preserveFolders && f.webkitRelativePath) {
        form.append("relpath", f.webkitRelativePath);
      }
      form.append("file", f, f.name);
    }

    els.dropzone.classList.add("is-uploading");
    els.progressWrap.classList.remove("hidden");
    els.progressFill.style.width = "0%";
    els.progressText.textContent = "0%";

    const startedAt = performance.now();
    const xhr = new XMLHttpRequest();
    const tok = state.token ? `&token=${encodeURIComponent(state.token)}` : "";
    xhr.open("POST", `/api/upload?path=${encodeURIComponent(state.currentPath)}${tok}`);
    xhr.withCredentials = true;

    xhr.upload.onprogress = (e) => {
      if (e.lengthComputable) {
        const pct = Math.round((e.loaded / e.total) * 100);
        const secs = Math.max(0.05, (performance.now() - startedAt) / 1000);
        const mbs = (e.loaded / (1024 * 1024) / secs).toFixed(1);
        els.progressFill.style.width = `${pct}%`;
        els.progressText.textContent = `${pct}% • ${mbs} MB/s (${formatBytes(e.loaded)})`;
      }
    };

    xhr.onload = async () => {
      els.dropzone.classList.remove("is-uploading");
      els.progressWrap.classList.add("hidden");
      if (xhr.status >= 200 && xhr.status < 300) {
        const data = JSON.parse(xhr.responseText);
        const count = data.uploaded?.length || 0;
        showToast(`Berhasil unggah ${count} item dengan verifikasi SHA-256.`);
        await loadDirectory(state.currentPath);
      } else {
        showToast(`Upload gagal (${xhr.status})`);
      }
    };

    xhr.onerror = () => {
      els.dropzone.classList.remove("is-uploading");
      els.progressWrap.classList.add("hidden");
      showToast("Koneksi terputus saat mengunggah.");
    };

    xhr.send(form);
  }

  function connectClipboardEvents() {
    if (state.eventSource) state.eventSource.close();
    const tok = state.token ? `?token=${encodeURIComponent(state.token)}` : "";
    const es = new EventSource(`/api/clipboard/events${tok}`, { withCredentials: true });
    es.addEventListener("clipboard", (ev) => {
      try {
        const entry = JSON.parse(ev.data);
        if (document.activeElement !== els.clipboardText) {
          els.clipboardText.value = entry.text || "";
        }
        els.clipboardMeta.textContent = entry.text
          ? `Terakhir diperbarui oleh ${entry.source} (#${entry.sequence})`
          : "Belum ada teks clipboard.";
      } catch (_) {}
    });
    state.eventSource = es;
  }

  // --- Web Client Speed Test ---
  els.runSpeedBtn.addEventListener("click", async () => {
    const mb = Math.max(4, Math.min(128, Number(els.speedSize.value) || 32));
    els.runSpeedBtn.disabled = true;
    els.speedProgress.classList.remove("hidden");
    els.speedFill.style.width = "10%";
    els.speedStatus.textContent = "Mengukur Ping & Jitter…";

    try {
      const rtts = [];
      for (let i = 0; i < 5; i += 1) {
        const t0 = performance.now();
        await apiFetch("/api/speedtest/ping");
        rtts.push(performance.now() - t0);
      }
      const pingMs = rtts.reduce((a, b) => a + b, 0) / rtts.length;
      let jitterSum = 0;
      for (let i = 1; i < rtts.length; i += 1) {
        jitterSum += Math.abs(rtts[i] - rtts[i - 1]);
      }
      const jitterMs = rtts.length > 1 ? jitterSum / (rtts.length - 1) : 0;
      els.metricPing.textContent = `${pingMs.toFixed(1)} ms`;
      els.metricJitter.textContent = `Jitter: ${jitterMs.toFixed(2)} ms`;

      // Download Benchmark
      els.speedFill.style.width = "35%";
      els.speedStatus.textContent = `Menguji Unduh (${mb} MB)…`;
      const dlStart = performance.now();
      const dlRes = await apiFetch(`/api/speedtest/download?mb=${mb}`);
      const reader = dlRes.body.getReader();
      let dlBytes = 0;
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        dlBytes += value.byteLength;
      }
      const dlSecs = Math.max(0.001, (performance.now() - dlStart) / 1000);
      const dlMbs = dlBytes / (1024 * 1024) / dlSecs;
      const dlMbps = (dlBytes * 8) / (dlSecs * 1_000_000);
      els.metricDlMbs.textContent = `${dlMbs.toFixed(1)} MB/s`;
      els.metricDlMbps.textContent = `${dlMbps.toFixed(1)} Mbps`;

      // Upload Benchmark
      els.speedFill.style.width = "70%";
      els.speedStatus.textContent = `Menguji Unggah (${mb} MB)…`;
      const ulBytes = mb * 1024 * 1024;
      const ulPayload = new Uint8Array(ulBytes);
      const ulResult = await new Promise((resolve, reject) => {
        const xhr = new XMLHttpRequest();
        const tok = state.token ? `?token=${encodeURIComponent(state.token)}` : "";
        const ulStart = performance.now();
        xhr.open("POST", `/api/speedtest/upload${tok}`);
        xhr.withCredentials = true;
        if (state.token) xhr.setRequestHeader("Authorization", `Bearer ${state.token}`);
        xhr.upload.onprogress = (e) => {
          if (e.lengthComputable) {
            const p = 70 + Math.round((e.loaded / e.total) * 30);
            els.speedFill.style.width = `${p}%`;
          }
        };
        xhr.onload = () => {
          if (xhr.status >= 200 && xhr.status < 300) {
            const secs = Math.max(0.001, (performance.now() - ulStart) / 1000);
            resolve({
              mbs: ulBytes / (1024 * 1024) / secs,
              mbps: (ulBytes * 8) / (secs * 1_000_000),
            });
          } else {
            reject(new Error(`HTTP ${xhr.status}`));
          }
        };
        xhr.onerror = () => reject(new Error("Upload test failed"));
        xhr.send(ulPayload);
      });

      els.metricUlMbs.textContent = `${ulResult.mbs.toFixed(1)} MB/s`;
      els.metricUlMbps.textContent = `${ulResult.mbps.toFixed(1)} Mbps`;
      els.speedFill.style.width = "100%";
      showToast(`Uji selesai: Unduh ${dlMbs.toFixed(1)} MB/s • Unggah ${ulResult.mbs.toFixed(1)} MB/s`);
    } catch (err) {
      showToast(`Uji kecepatan gagal: ${err.message}`);
    } finally {
      els.runSpeedBtn.disabled = false;
      els.speedProgress.classList.add("hidden");
    }
  });

  els.searchInput.addEventListener("input", renderFileList);
  els.sortSelect.addEventListener("change", renderFileList);

  els.selectAll.addEventListener("change", () => {
    if (els.selectAll.checked) {
      for (const e of state.entries) state.selected.add(e.path);
    } else {
      state.selected.clear();
    }
    updateSelectionUI();
    renderFileList();
  });

  els.zipBtn.addEventListener("click", () => downloadZip(Array.from(state.selected)));
  els.refreshBtn.addEventListener("click", () => loadDirectory(state.currentPath));

  els.mkdirBtn.addEventListener("click", async () => {
    const name = window.prompt("Nama folder baru:");
    if (!name || !name.trim()) return;
    const rel = state.currentPath ? `${state.currentPath}/${name.trim()}` : name.trim();
    try {
      await apiFetch("/api/mkdir", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ path: rel }),
      });
      await loadDirectory(state.currentPath);
      showToast(`Folder "${name.trim()}" dibuat.`);
    } catch (err) {
      showToast(err.message);
    }
  });

  els.fileInput.addEventListener("change", () => {
    uploadFiles(els.fileInput.files, false);
    els.fileInput.value = "";
  });

  els.folderInput.addEventListener("change", () => {
    uploadFiles(els.folderInput.files, true);
    els.folderInput.value = "";
  });

  els.dropzone.addEventListener("dragover", (e) => {
    e.preventDefault();
    els.dropzone.classList.add("drag-over");
  });
  els.dropzone.addEventListener("dragleave", () => els.dropzone.classList.remove("drag-over"));
  els.dropzone.addEventListener("drop", (e) => {
    e.preventDefault();
    els.dropzone.classList.remove("drag-over");
    uploadFiles(e.dataTransfer.files, false);
  });

  els.clipboardSendBtn.addEventListener("click", async () => {
    try {
      await apiFetch("/api/clipboard", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ text: els.clipboardText.value }),
      });
      showToast("Clipboard dikirim ke Host!");
    } catch (err) {
      showToast(err.message);
    }
  });

  els.clipboardCopyBtn.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(els.clipboardText.value);
      showToast("Teks disalin ke clipboard perangkat ini.");
    } catch (_) {
      els.clipboardText.select();
      document.execCommand("copy");
      showToast("Teks disalin.");
    }
  });

  init().catch((err) => showToast(err.message));
})();
