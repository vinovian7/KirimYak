(() => {
  const tauri = window.__TAURI__;
  const invoke = tauri?.core?.invoke;
  const listen = tauri?.event?.listen;

  const els = {
    statusPill: document.getElementById("server-status-pill"),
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
    qrContainer: document.getElementById("qr-container"),
    sessionDetails: document.getElementById("session-details"),
    sessionUrl: document.getElementById("session-url-input"),
    copyUrlBtn: document.getElementById("copy-url-btn"),
    pinDisplay: document.getElementById("pin-display"),
    mdnsDisplay: document.getElementById("mdns-display"),
    tlsFpDisplay: document.getElementById("tls-fp-display"),
    bleStatusText: document.getElementById("ble-status-text"),
    bleScanBtn: document.getElementById("ble-scan-btn"),
    bleDevicesList: document.getElementById("ble-devices-list"),
    clipboardText: document.getElementById("host-clipboard-text"),
    sendClipboardBtn: document.getElementById("send-clipboard-btn"),
    syncOsCbBtn: document.getElementById("sync-os-cb-btn"),
    copyHostCbBtn: document.getElementById("copy-host-cb-btn"),
    activityLog: document.getElementById("activity-log"),
    clearLogsBtn: document.getElementById("clear-logs-btn"),
  };

  function appendLog(msg) {
    const item = document.createElement("div");
    item.className = "log-item";
    const time = new Date().toLocaleTimeString();
    item.textContent = `[${time}] ${msg}`;
    els.activityLog.prepend(item);
  }

  async function init() {
    if (!invoke) {
      appendLog("Mode pratinjau browser: jalankan via aplikasi desktop/mobile Tauri v2 untuk kontrol penuh.");
      return;
    }

    try {
      const defaults = await invoke("get_host_defaults");
      if (defaults.default_dir && !els.sharedDir.value) {
        els.sharedDir.value = defaults.default_dir;
      }
      els.ifaceSelect.innerHTML = "";
      for (const iface of defaults.interfaces || []) {
        const opt = document.createElement("option");
        opt.value = iface.ip;
        opt.textContent = `${iface.ip} (${iface.name})${iface.is_preferred_lan ? " ★" : ""}`;
        els.ifaceSelect.appendChild(opt);
      }
      if (defaults.ble_info) {
        els.bleStatusText.textContent = defaults.ble_info;
      }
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
            break;
          case "auth_failed":
            appendLog(`Percobaan login gagal dari: ${p.client_ip}`);
            break;
          case "file_downloaded":
            appendLog(`Unduh: ${p.path} (${p.bytes} B) oleh ${p.client_ip}`);
            break;
          case "zip_downloaded":
            appendLog(`Unduh Auto-ZIP (${p.items} item) oleh ${p.client_ip}`);
            break;
          case "file_uploaded":
            appendLog(`Unggah: ${p.path} (${p.bytes} B, SHA-256: ${p.sha256.slice(0, 12)}…)`);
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
    els.startBtn.classList.toggle("hidden", running);
    els.stopBtn.classList.toggle("hidden", !running);
    els.sessionDetails.classList.toggle("hidden", !running);
    els.statusPill.textContent = running ? "Sesi Aktif" : "Server Nonaktif";
    els.statusPill.className = running ? "pill pill-live" : "pill pill-idle";

    if (running && session) {
      els.qrContainer.innerHTML = session.qr_svg;
      els.sessionUrl.value = session.url;
      els.pinDisplay.textContent = session.pin || "Nonaktif";
      els.mdnsDisplay.textContent = session.mdns_url || "Nonaktif";
      els.tlsFpDisplay.textContent = session.tls_fingerprint_sha256 || "HTTP (Tanpa TLS)";
      els.bleStatusText.textContent = `${session.ble.adapter_info} • Beacon: ${session.ble.advertising_payload_hex}`;
    } else if (!running) {
      els.qrContainer.innerHTML = '<p class="muted">Sesi berakhir. Sertifikat sementara dan token telah dihapus.</p>';
    }
  }

  els.browseDirBtn.addEventListener("click", async () => {
    try {
      const selected = await tauri?.dialog?.open({
        directory: true,
        multiple: false,
        title: "Pilih Folder untuk Dibagikan",
      });
      if (selected) {
        els.sharedDir.value = selected;
      }
    } catch (err) {
      appendLog(`Dialog folder error: ${err}`);
    }
  });

  els.startBtn.addEventListener("click", async () => {
    if (!invoke) return;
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
    } catch (err) {
      appendLog(`Gagal memulai server: ${err}`);
    }
  });

  els.stopBtn.addEventListener("click", async () => {
    if (!invoke) return;
    try {
      await invoke("stop_sharing");
      setRunningUI(false);
    } catch (err) {
      appendLog(`Gagal menghentikan server: ${err}`);
    }
  });

  els.copyUrlBtn.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(els.sessionUrl.value);
      appendLog("URL sesi disalin ke clipboard.");
    } catch (_) {}
  });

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
      els.bleDevicesList.innerHTML = `<div class="ble-item muted">BLE scan: ${err}</div>`;
    }
  });

  els.sendClipboardBtn.addEventListener("click", async () => {
    if (!invoke) return;
    try {
      await invoke("set_shared_clipboard", { text: els.clipboardText.value });
      appendLog("Clipboard Host dikirim ke browser Client.");
    } catch (err) {
      appendLog(`Gagal kirim clipboard: ${err}`);
    }
  });

  els.syncOsCbBtn.addEventListener("click", async () => {
    try {
      const text = await tauri?.clipboardManager?.readText();
      if (typeof text === "string") {
        els.clipboardText.value = text;
        if (invoke) {
          await invoke("set_shared_clipboard", { text }).catch(() => {});
        }
      }
    } catch (err) {
      appendLog(`Gagal membaca clipboard OS: ${err}`);
    }
  });

  els.copyHostCbBtn.addEventListener("click", async () => {
    try {
      await tauri?.clipboardManager?.writeText(els.clipboardText.value);
      appendLog("Teks disalin ke clipboard OS.");
    } catch (err) {
      appendLog(`Gagal menulis clipboard OS: ${err}`);
    }
  });

  els.clearLogsBtn.addEventListener("click", () => {
    els.activityLog.innerHTML = "";
  });

  init();
})();
