(() => {
  const tauri = window.__TAURI__;
  const invoke = tauri?.core?.invoke;
  const listen = tauri?.event?.listen;

  const appState = {
    isAndroid: false,
    pickerPath: "",
    pickerParent: null,
    localPath: "",
    localParent: null,
    remotePath: "",
    peerConnected: false,
    activeSession: null,
    speedHistory: [],
  };

  const els = {
    viewTitle: document.getElementById("view-title"),
    deviceModeLabel: document.getElementById("device-mode-label"),
    statusPill: document.getElementById("server-status-pill"),
    peerStatusPill: document.getElementById("peer-status-pill"),
    themeToggleBtn: document.getElementById("theme-toggle-btn"),
    navBtns: Array.from(document.querySelectorAll(".nav-btn")),
    tabPanels: Array.from(document.querySelectorAll(".tab-panel")),
    storageBanner: document.getElementById("storage-permission-banner"),
    grantStorageBtn: document.getElementById("grant-storage-btn"),
    refreshNetBtn: document.getElementById("refresh-net-btn"),
    sharedDir: document.getElementById("shared-dir-input"),
    browseDirBtn: document.getElementById("browse-dir-btn"),
    ifaceSelect: document.getElementById("interface-select"),
    portInput: document.getElementById("port-input"),
    timeoutInput: document.getElementById("timeout-input"),
    customPinInput: document.getElementById("custom-pin-input"),
    tlsToggle: document.getElementById("tls-toggle"),
    pinToggle: document.getElementById("pin-toggle"),
    mdnsToggle: document.getElementById("mdns-toggle"),
    startBtn: document.getElementById("start-btn"),
    stopBtn: document.getElementById("stop-btn"),
    adbStatusText: document.getElementById("adb-status-text"),
    adbReverseBtn: document.getElementById("adb-reverse-btn"),
    adbReverseResult: document.getElementById("adb-reverse-result"),
    qrContainer: document.getElementById("qr-container"),
    sessionDetails: document.getElementById("session-details"),
    sessionUrl: document.getElementById("session-url-input"),
    copyUrlBtn: document.getElementById("copy-url-btn"),
    pinDisplay: document.getElementById("pin-display"),
    mdnsDisplay: document.getElementById("mdns-display"),
    tlsFpDisplay: document.getElementById("tls-fp-display"),
    refreshClientsBtn: document.getElementById("refresh-clients-btn"),
    connectedClientsList: document.getElementById("connected-clients-list"),
    // P2P
    scanPeersBtn: document.getElementById("scan-peers-btn"),
    p2pExposeSelfBtn: document.getElementById("p2p-expose-self-btn"),
    adbForwardBtn: document.getElementById("adb-forward-btn"),
    nearbyPeersList: document.getElementById("nearby-peers-list"),
    peerUrlInput: document.getElementById("peer-url-input"),
    peerPinInput: document.getElementById("peer-pin-input"),
    peerConnectBtn: document.getElementById("peer-connect-btn"),
    peerDisconnectBtn: document.getElementById("peer-disconnect-btn"),
    peerConnectionMsg: document.getElementById("peer-connection-msg"),
    p2pPanes: document.querySelector(".p2p-panes"),
    p2pShowRemoteBtn: document.getElementById("p2p-show-remote-btn"),
    p2pShowLocalBtn: document.getElementById("p2p-show-local-btn"),
    remotePeerSubtitle: document.getElementById("remote-peer-subtitle"),
    remoteRefreshBtn: document.getElementById("remote-refresh-btn"),
    remoteUpBtn: document.getElementById("remote-up-btn"),
    remotePathInput: document.getElementById("remote-path-input"),
    remoteFileList: document.getElementById("remote-file-list"),
    localRefreshBtn: document.getElementById("local-refresh-btn"),
    localUpBtn: document.getElementById("local-up-btn"),
    localPathInput: document.getElementById("local-path-input"),
    localFileList: document.getElementById("local-file-list"),
    // Speed Test
    speedUrlInput: document.getElementById("speed-url-input"),
    speedPinInput: document.getElementById("speed-pin-input"),
    speedSizeSelect: document.getElementById("speed-size-select"),
    runSpeedtestBtn: document.getElementById("run-speedtest-btn"),
    speedProgressWrap: document.getElementById("speed-progress-wrap"),
    speedStatusText: document.getElementById("speed-status-text"),
    metricPing: document.getElementById("metric-ping"),
    metricJitter: document.getElementById("metric-jitter"),
    metricDlMbs: document.getElementById("metric-dl-mbs"),
    metricDlMbps: document.getElementById("metric-dl-mbps"),
    metricUlMbs: document.getElementById("metric-ul-mbs"),
    metricUlMbps: document.getElementById("metric-ul-mbps"),
    speedHistoryList: document.getElementById("speed-history-list"),
    clearSpeedHistoryBtn: document.getElementById("clear-speed-history-btn"),
    // Clipboard & Activity
    bleStatusText: document.getElementById("ble-status-text"),
    bleScanBtn: document.getElementById("ble-scan-btn"),
    bleDevicesList: document.getElementById("ble-devices-list"),
    clipboardText: document.getElementById("host-clipboard-text"),
    sendClipboardBtn: document.getElementById("send-clipboard-btn"),
    syncOsCbBtn: document.getElementById("sync-os-cb-btn"),
    copyHostCbBtn: document.getElementById("copy-host-cb-btn"),
    activityLog: document.getElementById("activity-log"),
    clearLogsBtn: document.getElementById("clear-logs-btn"),
    // Picker Modal
    pickerModal: document.getElementById("folder-picker-modal"),
    pickerCloseBtn: document.getElementById("picker-close-btn"),
    pickerCancelBtn: document.getElementById("picker-cancel-btn"),
    pickerSelectBtn: document.getElementById("picker-select-btn"),
    pickerUpBtn: document.getElementById("picker-up-btn"),
    pickerQuickPaths: document.getElementById("picker-quick-paths"),
    pickerCurrentPath: document.getElementById("picker-current-path"),
    pickerStats: document.getElementById("picker-stats"),
    pickerSubdirs: document.getElementById("picker-subdirs"),
    toast: document.getElementById("host-toast"),
  };

  const TAB_TITLES = {
    share: "Berbagi Cepat (Host)",
    p2p: "Peer-to-Peer (Akses Storage Dua Arah)",
    speed: "Uji Kecepatan Transfer",
    activity: "Clipboard, BLE & Log Aktivitas",
  };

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

  function appendLog(msg) {
    const item = document.createElement("div");
    item.className = "log-item";
    const time = new Date().toLocaleTimeString();
    item.textContent = `[${time}] ${msg}`;
    els.activityLog.prepend(item);
  }

  function applyTheme(theme) {
    document.documentElement.setAttribute("data-theme", theme);
    localStorage.setItem("kirimyak_theme", theme);
    els.themeToggleBtn.textContent = theme === "dark" ? "Mode Terang" : "Mode Gelap";
  }

  function switchTab(tabId) {
    for (const btn of els.navBtns) {
      btn.classList.toggle("is-active", btn.dataset.tab === tabId);
    }
    for (const panel of els.tabPanels) {
      panel.classList.toggle("is-active", panel.id === `tab-${tabId}`);
    }
    els.viewTitle.textContent = TAB_TITLES[tabId] || "KirimYak";
  }

  for (const btn of els.navBtns) {
    btn.addEventListener("click", () => switchTab(btn.dataset.tab));
  }

  els.themeToggleBtn.addEventListener("click", () => {
    const cur = document.documentElement.getAttribute("data-theme") || "light";
    applyTheme(cur === "dark" ? "light" : "dark");
  });

  function renderInterfaces(interfaces, adbAvailable, adbDevices) {
    els.ifaceSelect.innerHTML = "";
    const tagMap = {
      cable: "Kabel/USB",
      wifi: "Wi-Fi",
      lan: "LAN",
      virtual: "Virtual",
      loopback: "Lokal",
    };
    for (const iface of interfaces || []) {
      const opt = document.createElement("option");
      opt.value = iface.ip;
      const badge = tagMap[iface.transport] || "LAN";
      opt.textContent = `[${badge}] ${iface.ip} — ${iface.name}${iface.is_preferred_lan ? " ★" : ""}`;
      els.ifaceSelect.appendChild(opt);
    }

    if (appState.isAndroid) {
      els.adbStatusText.textContent = "Di Android, gunakan USB Tethering atau Wi-Fi/Hotspot; kabel ADB dikontrol dari PC.";
      els.adbReverseBtn.disabled = true;
      els.adbForwardBtn.disabled = true;
    } else if (!adbAvailable) {
      els.adbStatusText.textContent = "ADB tidak terdeteksi — gunakan kabel LAN / USB Tethering langsung.";
    } else if (!adbDevices?.length) {
      els.adbStatusText.textContent = "ADB siap. Sambungkan HP via kabel USB (USB Debugging aktif).";
    } else {
      const names = adbDevices.map((d) => `${d.model} (${d.state})`).join(", ");
      els.adbStatusText.textContent = `USB Terdeteksi: ${names}`;
    }
  }

  function updateDeviceLabel() {
    const formFactor = window.innerWidth < 760 ? "Tampilan Mobile" : "Tampilan Desktop";
    const osLabel = appState.isAndroid ? "Android" : "Desktop";
    els.deviceModeLabel.textContent = `Perangkat: ${osLabel} • ${formFactor} (${window.innerWidth}px)`;
  }

  async function init() {
    applyTheme(localStorage.getItem("kirimyak_theme") || "light");
    updateDeviceLabel();
    window.addEventListener("resize", updateDeviceLabel);

    if (!invoke) {
      appendLog("Mode pratinjau browser: jalankan via aplikasi desktop/mobile Tauri v2.");
      return;
    }

    try {
      const defaults = await invoke("get_host_defaults");
      appState.isAndroid = Boolean(defaults.is_android);
      updateDeviceLabel();

      if (defaults.default_dir && !els.sharedDir.value) {
        els.sharedDir.value = defaults.default_dir;
      }
      renderInterfaces(defaults.interfaces, defaults.adb_available, defaults.adb_devices);
      if (defaults.ble_info) {
        els.bleStatusText.textContent = defaults.ble_info;
      }
      refreshStoragePermissionBanner();
      await loadLocalExplorer(defaults.default_dir || null);
    } catch (err) {
      appendLog(`Gagal memuat info jaringan: ${err}`);
    }

    if (listen) {
      await listen("kirimyak://event", (ev) => {
        const p = ev.payload;
        if (!p) return;
        switch (p.kind) {
          case "started":
            appendLog(`Server aktif (${p.tls ? "HTTPS" : "HTTP"}) di ${p.url}`);
            break;
          case "auth_succeeded":
            appendLog(`Perangkat terautentikasi: ${p.client_ip}`);
            refreshConnectedClients();
            break;
          case "client_connected":
            appendLog(`Client terdeteksi: ${p.client?.device_name} (${p.client?.role})`);
            refreshConnectedClients();
            break;
          case "auth_failed":
            appendLog(`Percobaan login gagal dari: ${p.client_ip}`);
            break;
          case "file_downloaded":
            appendLog(`Unduh: ${p.path} (${formatBytes(p.bytes)}) oleh ${p.client_ip}`);
            break;
          case "zip_downloaded":
            appendLog(`Unduh Auto-ZIP (${p.items} item) oleh ${p.client_ip}`);
            break;
          case "file_uploaded":
            appendLog(`Unggah: ${p.path} (${formatBytes(p.bytes)}, SHA-256: ${p.sha256.slice(0, 12)}…)`);
            break;
          case "clipboard_updated":
            els.clipboardText.value = p.entry?.text || "";
            appendLog(`Clipboard diperbarui oleh ${p.entry?.source}`);
            break;
          case "stopped":
            setRunningUI(false);
            appendLog(`Sesi dihentikan: ${p.reason}`);
            break;
        }
      });
    }
  }

  function setRunningUI(running, session = null) {
    appState.activeSession = running ? session : null;
    els.startBtn.classList.toggle("hidden", running);
    els.stopBtn.classList.toggle("hidden", !running);
    els.sessionDetails.classList.toggle("hidden", !running);
    els.statusPill.textContent = running ? "Host Aktif" : "Host Nonaktif";
    els.statusPill.className = running ? "pill pill-live" : "pill pill-idle";

    if (running && session) {
      els.qrContainer.innerHTML = session.qr_svg;
      els.sessionUrl.value = session.url;
      els.pinDisplay.textContent = session.pin || "Nonaktif";
      els.mdnsDisplay.textContent = session.mdns_url || "Nonaktif";
      els.tlsFpDisplay.textContent = session.tls_fingerprint_sha256 || "HTTP Mode (Kecepatan Maksimal)";
      els.bleStatusText.textContent = `${session.ble.adapter_info} • Beacon: ${session.ble.advertising_payload_hex}`;
      if (window.innerWidth < 1024) {
        document.getElementById("qr-section-card")?.scrollIntoView({ behavior: "smooth", block: "nearest" });
      }
    } else if (!running) {
      els.qrContainer.innerHTML = '<p class="muted">Sesi berakhir. Sertifikat sementara dan token telah dihapus.</p>';
      els.adbReverseResult.classList.add("hidden");
      els.connectedClientsList.innerHTML = '<div class="muted small">Belum ada client terhubung.</div>';
    }
    els.p2pExposeSelfBtn.textContent = running ? "Storage Saya Aktif ✓" : "Bagikan Storage Saya";
  }

  async function refreshConnectedClients() {
    if (!invoke || !appState.activeSession) return;
    try {
      const clients = await invoke("get_connected_clients");
      els.connectedClientsList.innerHTML = "";
      if (!clients.length) {
        els.connectedClientsList.innerHTML = '<div class="muted small">Belum ada client terhubung.</div>';
        return;
      }
      for (const c of clients) {
        const row = document.createElement("div");
        row.className = "ble-item";
        const badge = c.role === "app" ? "KirimYak App" : "Browser";
        row.innerHTML = `<strong>${c.device_name}</strong> <span class="muted small">• ${badge} • ${c.ip}</span>`;
        els.connectedClientsList.appendChild(row);
      }
    } catch (_) {}
  }

  els.refreshClientsBtn.addEventListener("click", refreshConnectedClients);

  function refreshStoragePermissionBanner() {
    const bridge = window.KirimYakAndroid;
    if (!bridge || typeof bridge.hasStoragePermission !== "function") {
      els.storageBanner.classList.toggle("hidden", !appState.isAndroid);
      return;
    }
    const granted = Boolean(bridge.hasStoragePermission());
    els.storageBanner.classList.toggle("hidden", granted);
  }

  function handleResumeRefresh() {
    refreshStoragePermissionBanner();
    if (!els.pickerModal.classList.contains("hidden")) {
      loadFolderPicker(appState.pickerPath || null);
    }
  }

  window.addEventListener("focus", handleResumeRefresh);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) handleResumeRefresh();
  });

  els.grantStorageBtn.addEventListener("click", () => {
    const bridge = window.KirimYakAndroid;
    if (typeof bridge?.requestStoragePermission === "function") {
      bridge.requestStoragePermission();
    } else {
      showToast("Tidak dapat membuka pengaturan izin penyimpanan Android.");
    }
  });

  els.refreshNetBtn.addEventListener("click", async () => {
    if (!invoke) return;
    try {
      const [interfaces, adbAvail, adbDevs] = await invoke("refresh_network_and_cable");
      renderInterfaces(interfaces, adbAvail, adbDevs);
      showToast("Daftar jaringan & perangkat USB diperbarui.");
    } catch (err) {
      showToast(`Gagal segarkan jaringan: ${err}`);
    }
  });

  // --- Folder Picker Modal ---
  async function openFolderPickerModal(startPath) {
    if (!invoke) return;
    els.pickerModal.classList.remove("hidden");
    await loadFolderPicker(startPath || els.sharedDir.value.trim() || null);
  }

  async function loadFolderPicker(targetPath) {
    try {
      const listing = await invoke("list_host_directories", { path: targetPath || null });
      appState.pickerPath = listing.current_path;
      appState.pickerParent = listing.parent_path || null;
      els.pickerCurrentPath.value = listing.current_path;
      els.pickerUpBtn.disabled = !listing.parent_path;
      els.pickerStats.textContent = `${listing.subdirs.length} subfolder • ${listing.file_count} file terbaca`;

      els.pickerQuickPaths.innerHTML = "";
      for (const qp of listing.quick_paths || []) {
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "btn btn-ghost btn-sm";
        btn.textContent = qp.label;
        btn.onclick = () => loadFolderPicker(qp.path);
        els.pickerQuickPaths.appendChild(btn);
      }

      els.pickerSubdirs.innerHTML = "";
      if (!listing.subdirs.length) {
        const empty = document.createElement("div");
        empty.className = "muted small";
        empty.textContent = "Tidak ada subfolder di direktori ini.";
        els.pickerSubdirs.appendChild(empty);
      } else {
        for (const sub of listing.subdirs) {
          const item = document.createElement("button");
          item.type = "button";
          item.className = "picker-item";
          item.textContent = `📁 ${sub.name}`;
          item.onclick = () => loadFolderPicker(sub.path);
          els.pickerSubdirs.appendChild(item);
        }
      }
    } catch (err) {
      els.pickerStats.textContent = `Gagal membuka folder: ${err}`;
    }
  }

  els.pickerCloseBtn.addEventListener("click", () => els.pickerModal.classList.add("hidden"));
  els.pickerCancelBtn.addEventListener("click", () => els.pickerModal.classList.add("hidden"));
  els.pickerUpBtn.addEventListener("click", () => {
    if (appState.pickerParent) loadFolderPicker(appState.pickerParent);
  });
  els.pickerSelectBtn.addEventListener("click", () => {
    if (appState.pickerPath) els.sharedDir.value = appState.pickerPath;
    els.pickerModal.classList.add("hidden");
  });

  els.browseDirBtn.addEventListener("click", async () => {
    if (appState.isAndroid || window.KirimYakAndroid) {
      await openFolderPickerModal(els.sharedDir.value.trim());
      return;
    }
    try {
      const selected = await tauri?.dialog?.open({
        directory: true,
        multiple: false,
        title: "Pilih Folder untuk Dibagikan",
      });
      if (selected) els.sharedDir.value = selected;
    } catch (_) {
      await openFolderPickerModal(els.sharedDir.value.trim());
    }
  });

  // --- Host Start / Stop ---
  els.startBtn.addEventListener("click", async () => {
    if (!invoke) return;
    if (appState.isAndroid || window.KirimYakAndroid) {
      const bridge = window.KirimYakAndroid;
      if (typeof bridge?.hasStoragePermission === "function" && !bridge.hasStoragePermission()) {
        showToast('Aktifkan izin "Akses semua file" terlebih dahulu.');
        bridge.requestStoragePermission?.();
        refreshStoragePermissionBanner();
        return;
      }
    }
    try {
      const session = await invoke("start_sharing", {
        req: {
          shared_dir: els.sharedDir.value.trim(),
          bind_ip: els.ifaceSelect.value || null,
          port: Number(els.portInput.value) || 8443,
          enable_tls: els.tlsToggle.checked,
          enable_pin: els.pinToggle.checked,
          custom_pin: els.customPinInput.value.trim() || null,
          enable_mdns: els.mdnsToggle.checked,
          idle_timeout_secs: Number(els.timeoutInput.value) || 0,
        },
      });
      setRunningUI(true, session);
      showToast("Host aktif! Siap menerima koneksi.");
    } catch (err) {
      showToast(`Gagal memulai server: ${err}`);
      appendLog(`Gagal memulai server: ${err}`);
    }
  });

  els.stopBtn.addEventListener("click", async () => {
    if (!invoke) return;
    try {
      await invoke("stop_sharing");
      setRunningUI(false);
      showToast("Sesi berbagi dihentikan.");
    } catch (err) {
      appendLog(`Gagal menghentikan server: ${err}`);
    }
  });

  els.copyUrlBtn.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(els.sessionUrl.value);
      showToast("URL sesi disalin.");
    } catch (_) {}
  });

  // --- USB ADB Cable Bridge ---
  els.adbReverseBtn.addEventListener("click", async () => {
    if (!invoke) return;
    const port = appState.activeSession?.port || Number(els.portInput.value) || 8443;
    const tls = appState.activeSession ? appState.activeSession.tls_enabled : els.tlsToggle.checked;
    const token = appState.activeSession?.token || null;
    try {
      const res = await invoke("enable_usb_cable_bridge", {
        serial: null,
        mode: "reverse",
        localPort: port,
        remotePort: port,
        tls,
        token,
      });
      els.adbReverseResult.textContent = res.message;
      els.adbReverseResult.classList.remove("hidden");
      if (res.url) els.sessionUrl.value = res.url;
      showToast(res.adb_available ? "Jalur kabel USB (ADB) aktif!" : res.message);
      appendLog(res.message);
    } catch (err) {
      showToast(`USB ADB gagal: ${err}`);
    }
  });

  els.adbForwardBtn.addEventListener("click", async () => {
    if (!invoke) return;
    const port = Number(els.portInput.value) || 8443;
    try {
      const res = await invoke("enable_usb_cable_bridge", {
        serial: null,
        mode: "forward",
        localPort: port,
        remotePort: port,
        tls: false,
        token: null,
      });
      if (res.url) els.peerUrlInput.value = res.url;
      els.peerConnectionMsg.textContent = res.message;
      showToast(res.message);
    } catch (err) {
      els.peerConnectionMsg.textContent = `USB Forward gagal: ${err}`;
    }
  });

  // --- P2P Discovery & Dual Storage Explorer ---
  els.p2pShowRemoteBtn.addEventListener("click", () => {
    els.p2pPanes.classList.remove("show-local");
    els.p2pShowRemoteBtn.className = "btn btn-primary btn-sm";
    els.p2pShowLocalBtn.className = "btn btn-ghost btn-sm";
  });
  els.p2pShowLocalBtn.addEventListener("click", () => {
    els.p2pPanes.classList.add("show-local");
    els.p2pShowLocalBtn.className = "btn btn-primary btn-sm";
    els.p2pShowRemoteBtn.className = "btn btn-ghost btn-sm";
  });

  els.p2pExposeSelfBtn.addEventListener("click", () => {
    if (appState.activeSession) {
      showToast(`Storage perangkat ini sudah aktif di ${appState.activeSession.ip}:${appState.activeSession.port}`);
      return;
    }
    els.startBtn.click();
  });

  els.scanPeersBtn.addEventListener("click", async () => {
    if (!invoke) return;
    els.nearbyPeersList.innerHTML = '<div class="muted small">Memindai perangkat Host &amp; Client via UDP + mDNS…</div>';
    try {
      const peers = await invoke("discover_peers", { timeoutMs: 2200 });
      els.nearbyPeersList.innerHTML = "";
      if (!peers.length) {
        els.nearbyPeersList.innerHTML = '<div class="muted small">Belum ada peer terdeteksi di jaringan. Pastikan kedua perangkat di Wi-Fi/Hotspot/Kabel yang sama.</div>';
        return;
      }
      for (const peer of peers) {
        const chip = document.createElement("div");
        chip.className = "peer-chip";
        const info = document.createElement("div");
        const isHost = peer.role === "host" && peer.port > 0;
        const roleLabel = isHost ? "Host Siap" : "Client Terdeteksi";
        const transportLabel = (peer.transport || "wifi").toUpperCase();
        info.innerHTML = `<strong>${peer.device_name}</strong><div class="muted small">${roleLabel} • ${transportLabel} • ${peer.ip}${isHost ? `:${peer.port}` : ""} (${peer.discovery_source})</div>`;
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = isHost ? "btn btn-primary btn-sm" : "btn btn-ghost btn-sm";
        btn.textContent = isHost ? "Pilih" : "Client";
        btn.onclick = () => {
          if (!isHost) {
            showToast(`${peer.device_name} terdeteksi sebagai Client. Tekan "Bagikan Storage Saya" di perangkat tersebut untuk mengakses storagenya.`);
            return;
          }
          els.peerUrlInput.value = peer.url;
          if (!peer.pin_required) {
            els.peerPinInput.value = "";
          }
          els.peerPinInput.focus();
        };
        chip.appendChild(info);
        chip.appendChild(btn);
        els.nearbyPeersList.appendChild(chip);
      }
    } catch (err) {
      els.nearbyPeersList.innerHTML = `<div class="muted small">Gagal memindai: ${err}</div>`;
    }
  });

  function setPeerConnectedUI(connected, session = null) {
    appState.peerConnected = connected;
    els.peerStatusPill.classList.toggle("hidden", !connected);
    els.peerDisconnectBtn.classList.toggle("hidden", !connected);
    els.remoteRefreshBtn.disabled = !connected;
    els.remoteUpBtn.disabled = !connected;

    if (connected && session) {
      els.peerStatusPill.textContent = `Peer: ${session.device_name}`;
      els.peerStatusPill.className = "pill pill-live";
      els.remotePeerSubtitle.textContent = `${session.device_name} (${session.root_name})`;
      els.peerConnectionMsg.textContent = `Terhubung ke ${session.base_url}`;
    } else {
      els.remotePeerSubtitle.textContent = "Belum terhubung ke perangkat peer";
      els.remoteFileList.innerHTML = '<div class="muted small">Hubungkan ke Peer untuk menjelajahi dan mengunduh file dari storagenya.</div>';
      els.remotePathInput.value = "/";
    }
  }

  els.peerConnectBtn.addEventListener("click", async () => {
    if (!invoke) return;
    const url = els.peerUrlInput.value.trim();
    const pin = els.peerPinInput.value.trim() || null;
    if (!url) {
      showToast("Masukkan URL atau IP Peer terlebih dahulu.");
      return;
    }
    els.peerConnectionMsg.textContent = "Menghubungkan…";
    try {
      const info = await invoke("connect_peer", { url, pin });
      setPeerConnectedUI(true, info);
      await loadRemotePeerDir("");
      showToast(`Terhubung ke ${info.device_name}`);
    } catch (err) {
      els.peerConnectionMsg.textContent = `Gagal terhubung: ${err}`;
      showToast(`Gagal terhubung: ${err}`);
    }
  });

  els.peerDisconnectBtn.addEventListener("click", async () => {
    if (!invoke) return;
    await invoke("disconnect_peer");
    setPeerConnectedUI(false);
    els.peerConnectionMsg.textContent = "Koneksi Peer diputus.";
  });

  async function loadRemotePeerDir(relPath) {
    if (!invoke || !appState.peerConnected) return;
    try {
      const listing = await invoke("peer_list_files", { path: relPath });
      appState.remotePath = listing.current_path || "";
      els.remotePathInput.value = `/${appState.remotePath}`;
      els.remoteUpBtn.disabled = !appState.remotePath;

      els.remoteFileList.innerHTML = "";
      if (!listing.entries.length) {
        els.remoteFileList.innerHTML = '<div class="muted small">Folder peer ini kosong.</div>';
        return;
      }

      for (const item of listing.entries) {
        const row = document.createElement("div");
        row.className = "explorer-row";

        const main = document.createElement("div");
        main.className = "explorer-main";
        main.innerHTML = `<div><strong>${item.is_dir ? "📁" : "📄"} ${item.name}</strong></div><div class="muted small">${item.is_dir ? "Folder" : formatBytes(item.size)}</div>`;
        if (item.is_dir) {
          main.onclick = () => loadRemotePeerDir(item.path);
        }

        row.appendChild(main);
        if (!item.is_dir) {
          const dlBtn = document.createElement("button");
          dlBtn.type = "button";
          dlBtn.className = "btn btn-primary btn-sm";
          dlBtn.textContent = "Ambil";
          dlBtn.onclick = async () => {
            dlBtn.disabled = true;
            dlBtn.textContent = "Mengunduh…";
            try {
              const dest = appState.localPath || els.sharedDir.value.trim() || null;
              const res = await invoke("peer_download_file", {
                remotePath: item.path,
                localDestDir: dest,
              });
              showToast(`Diterima ${res.file_name} (${res.mib_per_sec.toFixed(1)} MB/s)`);
              appendLog(`P2P Ambil: ${res.file_name} (${formatBytes(res.bytes)}, ${res.mbps.toFixed(1)} Mbps)`);
              await loadLocalExplorer(appState.localPath || null);
            } catch (err) {
              showToast(`Gagal unduh: ${err}`);
            } finally {
              dlBtn.disabled = false;
              dlBtn.textContent = "Ambil";
            }
          };
          row.appendChild(dlBtn);
        }
        els.remoteFileList.appendChild(row);
      }
    } catch (err) {
      els.remoteFileList.innerHTML = `<div class="muted small">Error: ${err}</div>`;
    }
  }

  els.remoteRefreshBtn.addEventListener("click", () => loadRemotePeerDir(appState.remotePath));
  els.remoteUpBtn.addEventListener("click", () => {
    const parts = appState.remotePath.split("/").filter(Boolean);
    parts.pop();
    loadRemotePeerDir(parts.join("/"));
  });

  async function loadLocalExplorer(path) {
    if (!invoke) return;
    try {
      const listing = await invoke("list_host_directories", { path: path || null });
      appState.localPath = listing.current_path;
      appState.localParent = listing.parent_path || null;
      els.localPathInput.value = listing.current_path;
      els.localUpBtn.disabled = !listing.parent_path;

      els.localFileList.innerHTML = "";
      for (const dir of listing.subdirs) {
        const row = document.createElement("div");
        row.className = "explorer-row";
        const main = document.createElement("div");
        main.className = "explorer-main";
        main.innerHTML = `<strong>📁 ${dir.name}</strong><div class="muted small">Folder</div>`;
        main.onclick = () => loadLocalExplorer(dir.path);
        row.appendChild(main);
        els.localFileList.appendChild(row);
      }

      for (const f of listing.files || []) {
        const row = document.createElement("div");
        row.className = "explorer-row";
        const main = document.createElement("div");
        main.className = "explorer-main";
        main.innerHTML = `<strong>📄 ${f.name}</strong><div class="muted small">${formatBytes(f.size)}</div>`;
        row.appendChild(main);

        const pushBtn = document.createElement("button");
        pushBtn.type = "button";
        pushBtn.className = "btn btn-ghost btn-sm";
        pushBtn.textContent = "Kirim →";
        pushBtn.onclick = async () => {
          if (!appState.peerConnected) {
            showToast("Hubungkan ke Peer terlebih dahulu.");
            return;
          }
          pushBtn.disabled = true;
          pushBtn.textContent = "Mengirim…";
          try {
            const res = await invoke("peer_upload_file", {
              localFilePath: f.path,
              remoteDir: appState.remotePath || "",
            });
            showToast(`Terkirim ${res.file_name} (${res.mib_per_sec.toFixed(1)} MB/s)`);
            appendLog(`P2P Kirim: ${res.file_name} (${formatBytes(res.bytes)}, ${res.mbps.toFixed(1)} Mbps)`);
            await loadRemotePeerDir(appState.remotePath);
          } catch (err) {
            showToast(`Gagal kirim: ${err}`);
          } finally {
            pushBtn.disabled = false;
            pushBtn.textContent = "Kirim →";
          }
        };
        row.appendChild(pushBtn);
        els.localFileList.appendChild(row);
      }

      if (!listing.subdirs.length && !(listing.files || []).length) {
        els.localFileList.innerHTML = '<div class="muted small">Folder lokal ini kosong.</div>';
      }
    } catch (err) {
      els.localFileList.innerHTML = `<div class="muted small">Gagal memuat folder lokal: ${err}</div>`;
    }
  }

  els.localRefreshBtn.addEventListener("click", () => loadLocalExplorer(appState.localPath));
  els.localUpBtn.addEventListener("click", () => {
    if (appState.localParent) loadLocalExplorer(appState.localParent);
  });

  // --- Speed Test Benchmark ---
  els.runSpeedtestBtn.addEventListener("click", async () => {
    if (!invoke) return;
    const payloadMb = Number(els.speedSizeSelect.value) || 32;
    const targetUrl = els.speedUrlInput.value.trim() || null;
    const pin = els.speedPinInput.value.trim() || null;

    els.runSpeedtestBtn.disabled = true;
    els.speedProgressWrap.classList.remove("hidden");
    els.speedStatusText.textContent = `Menguji ${payloadMb} MB (Ping, Unduh, Unggah)…`;

    try {
      const res = await invoke("run_speedtest_benchmark", {
        targetUrl,
        pin,
        payloadMb,
      });

      els.metricPing.textContent = `${res.ping_ms.toFixed(1)} ms`;
      els.metricJitter.textContent = `Jitter: ${res.jitter_ms.toFixed(2)} ms`;
      els.metricDlMbs.textContent = `${res.download_mib_s.toFixed(1)} MB/s`;
      els.metricDlMbps.textContent = `${res.download_mbps.toFixed(1)} Mbps`;
      els.metricUlMbs.textContent = `${res.upload_mib_s.toFixed(1)} MB/s`;
      els.metricUlMbps.textContent = `${res.upload_mbps.toFixed(1)} Mbps`;

      const record = `[${new Date().toLocaleTimeString()}] ${res.target_url} (${res.payload_mb} MB) • Ping ${res.ping_ms.toFixed(1)} ms • DL ${res.download_mib_s.toFixed(1)} MB/s (${res.download_mbps.toFixed(0)} Mbps) • UL ${res.upload_mib_s.toFixed(1)} MB/s (${res.upload_mbps.toFixed(0)} Mbps)`;
      appState.speedHistory.unshift(record);
      els.speedHistoryList.innerHTML = "";
      for (const item of appState.speedHistory) {
        const div = document.createElement("div");
        div.className = "log-item";
        div.textContent = item;
        els.speedHistoryList.appendChild(div);
      }
      showToast(`Selesai! DL ${res.download_mib_s.toFixed(1)} MB/s • UL ${res.upload_mib_s.toFixed(1)} MB/s`);
    } catch (err) {
      showToast(`Uji kecepatan gagal: ${err}`);
    } finally {
      els.runSpeedtestBtn.disabled = false;
      els.speedProgressWrap.classList.add("hidden");
    }
  });

  els.clearSpeedHistoryBtn.addEventListener("click", () => {
    appState.speedHistory = [];
    els.speedHistoryList.innerHTML = '<div class="muted small">Belum ada riwayat pengujian.</div>';
  });

  // --- BLE & Clipboard & Logs ---
  els.bleScanBtn.addEventListener("click", async () => {
    if (!invoke) return;
    els.bleDevicesList.innerHTML = '<div class="ble-item muted">Memindai perangkat BLE…</div>';
    try {
      const devices = await invoke("scan_ble_peers", { durationMs: 2500 });
      els.bleDevicesList.innerHTML = "";
      if (!devices.length) {
        els.bleDevicesList.innerHTML = '<div class="ble-item muted">Tidak ada perangkat BLE terdeteksi.</div>';
        return;
      }
      for (const dev of devices) {
        const el = document.createElement("div");
        el.className = "ble-item";
        el.textContent = `${dev.is_kirimyak_peer ? "★ [KirimYak] " : ""}${dev.name || "Unknown BLE"} (${dev.id}) RSSI: ${dev.rssi ?? "n/a"}`;
        els.bleDevicesList.appendChild(el);
      }
    } catch (err) {
      els.bleDevicesList.innerHTML = `<div class="ble-item muted">${err}</div>`;
    }
  });

  els.sendClipboardBtn.addEventListener("click", async () => {
    if (!invoke) return;
    try {
      await invoke("set_shared_clipboard", { text: els.clipboardText.value });
      showToast("Clipboard dikirim ke Client.");
    } catch (err) {
      showToast(`Gagal kirim clipboard: ${err}`);
    }
  });

  els.syncOsCbBtn.addEventListener("click", async () => {
    try {
      const text = await tauri?.clipboardManager?.readText();
      if (typeof text === "string") {
        els.clipboardText.value = text;
        if (invoke && appState.activeSession) {
          await invoke("set_shared_clipboard", { text }).catch(() => {});
        }
        showToast("Teks ditempel dari clipboard OS.");
      }
    } catch (err) {
      appendLog(`Gagal membaca clipboard OS: ${err}`);
    }
  });

  els.copyHostCbBtn.addEventListener("click", async () => {
    try {
      await tauri?.clipboardManager?.writeText(els.clipboardText.value);
      showToast("Teks disalin ke clipboard OS.");
    } catch (err) {
      appendLog(`Gagal menulis clipboard OS: ${err}`);
    }
  });

  els.clearLogsBtn.addEventListener("click", () => {
    els.activityLog.innerHTML = "";
  });

  init();
})();
