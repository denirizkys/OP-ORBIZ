let modBrandGmvList = [];

function getActiveCheckInOrTodayDate() {
  const checkInDate =
    window.currentUser?.checkInDate ||
    window.todayAbsen?.tanggal ||
    window.kpiCache?.todayAbsen?.tanggal ||
    window.dashboardData?.todayAbsen?.tanggal ||
    "";
  if (/^\d{4}-\d{2}-\d{2}$/.test(String(checkInDate).trim())) {
    return String(checkInDate).trim();
  }
  return new Intl.DateTimeFormat("en-CA", {
    timeZone: "Asia/Jakarta",
    year: "numeric",
    month: "2-digit",
    day: "2-digit"
  }).format(new Date());
}

function syncGmvDateToToday() {
  const el = document.getElementById("modGmvTanggal");
  if (el) {
    el.value = getActiveCheckInOrTodayDate();
  }
}

function openModModal() {
  const prog = (typeof kpiCache !== "undefined" && kpiCache && kpiCache.progress) || {};
  const totalSesiEl = document.getElementById("modTotalSesi");
  if (totalSesiEl && prog.zoneSessionCount > 0) {
    totalSesiEl.value = prog.zoneSessionCount;
  }
  modBrandGmvList = [];
  renderModBrandGmvList();
  syncGmvDateToToday();
  if (typeof initAllCustomSelects === "function") {
    initAllCustomSelects(document.getElementById("modModal"));
  }
  document.getElementById("modModal").style.display = "flex";
  syncGmvDateToToday();
}

function addModBrandGmvRow() {
  const brandEl = document.getElementById("modGmvBrand");
  const platformEl = document.getElementById("modGmvPlatform");
  const sesiEl = document.getElementById("modGmvSesi");
  const tanggalEl = document.getElementById("modGmvTanggal");

  const brand = (brandEl?.value || "").trim();
  const platform = platformEl?.value || "TikTok";
  const sesi = (sesiEl?.value || "-").trim() || "-";
  const activeDate = getActiveCheckInOrTodayDate();
  const tanggal = (tanggalEl?.value || "").trim() || activeDate;

  if (tanggalEl) {
    tanggalEl.value = tanggal;
  }

  if (!brand) {
    return showCenterToast("Nama brand wajib diisi untuk klaim GMV!", "Brand Kosong", "error");
  }

  modBrandGmvList.push({
    tanggalSesi: tanggal,
    brand,
    platform,
    sesi,
    tanggal
  });

  if (brandEl) brandEl.value = "";
  syncGmvDateToToday();
  renderModBrandGmvList();
}

function removeModBrandGmvRow(idx) {
  modBrandGmvList.splice(idx, 1);
  renderModBrandGmvList();
}

function renderModBrandGmvList() {
  const container = document.getElementById("modGmvContainer");
  if (!container) return;
  if (!modBrandGmvList.length) {
    container.innerHTML = `<span style="color:var(--text-muted);">Belum ada brand yang di-claim (mendukung backfill tanggal H-1 / H-2 Shopee).</span>`;
    return;
  }
  container.innerHTML =
    `<div style="display:flex; flex-direction:column; gap:4px; margin-top:6px;">` +
    modBrandGmvList
      .map(
        (item, i) => `
        <div style="display:flex; justify-content:space-between; align-items:center; background:var(--surface-input); padding:6px 10px; border-radius:6px; border:1px solid var(--border-subtle);">
          <span>🛒 <strong>${item.brand}</strong> (${item.platform}) &bull; Sesi: ${item.sesi || "-"} &bull; Tgl: ${item.tanggalSesi || item.tanggal}</span>
          <button type="button" class="btn btn-danger" style="padding:2px 6px; font-size:10px;" onclick="removeModBrandGmvRow(${i})">Hapus</button>
        </div>`
      )
      .join("") +
    `</div>`;
}

async function submitGmvOwnershipLog(e) {
  if (e && typeof e.preventDefault === "function") e.preventDefault();
  const btn =
    document.getElementById("btnSimpanGmv") ||
    document.getElementById("btnSubMod") ||
    document.querySelector("#modModal button[type='submit']");
  const brandInput = document.getElementById("modGmvBrand");
  const platformSelect = document.getElementById("modGmvPlatform");
  const sesiInput = document.getElementById("modGmvSesi");
  const tanggalInput = document.getElementById("modGmvTanggal");

  const defaultDate = getActiveCheckInOrTodayDate();
  const directBrand = (brandInput?.value || "").trim();
  const directPlatform = (platformSelect?.value || "TikTok").trim();
  const directSesi = (sesiInput?.value || "-").trim() || "-";
  const directTanggal = (tanggalInput?.value || "").trim() || defaultDate;

  let items = [];
  if (Array.isArray(modBrandGmvList) && modBrandGmvList.length > 0) {
    items = modBrandGmvList.map((row) => ({
      tanggalSesi: String(row.tanggalSesi || row.tanggal || defaultDate).trim() || defaultDate,
      brand: String(row.brand || "").trim(),
      platform: String(row.platform || directPlatform || "TikTok").trim(),
      sesi: String(row.sesi || directSesi || "-").trim() || "-"
    }));
    if (directBrand) {
      items.push({
        tanggalSesi: directTanggal,
        brand: directBrand,
        platform: directPlatform,
        sesi: directSesi
      });
    }
  } else {
    items = [
      {
        tanggalSesi: directTanggal,
        brand: directBrand,
        platform: directPlatform,
        sesi: directSesi
      }
    ];
  }

  const filtered = items.filter((it) => Boolean(it.brand));
  if (filtered.length === 0) {
    await showCenterToast("Nama brand wajib diisi sebelum menyimpan.", "Perhatian", "error");
    return;
  }

  const prevText = btn ? btn.innerText : "Simpan Brand Log";
  if (btn) {
    btn.disabled = true;
    btn.innerText = "Menyimpan...";
  }

  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "saveGmvOwnershipLog",
        targetSheet: "GMV_Ownership_Log",
        nama: currentUser.name,
        namaMod: currentUser.name,
        tanggalSesi: filtered[0].tanggalSesi || defaultDate,
        items: filtered
      })
    });
    const json = await res.json();
    if (!json.success) {
      await showCenterToast(json.message || "Gagal menyimpan Brand Log.", "Info", "error");
      return;
    }

    if (Array.isArray(json.gmvOwnershipLogs)) {
      window.gmvOwnershipLogs = json.gmvOwnershipLogs;
      if (typeof window.applyServerGmvLogsIfPresent === "function") {
        window.applyServerGmvLogsIfPresent(json);
      }
    }

    if (Array.isArray(modBrandGmvList)) modBrandGmvList.length = 0;
    if (brandInput) brandInput.value = "";
    renderModBrandGmvList();
    syncGmvDateToToday();

    document.getElementById("modModal").style.display = "none";
    await showCenterToast(json.message || "Brand GMV Ownership Log tersimpan ke Sheet!", "Berhasil", "success");

    if (typeof loadKpiDashboard === "function") {
      await loadKpiDashboard();
    } else if (typeof window.renderGmvHistoryList === "function") {
      window.renderGmvHistoryList();
    }
  } catch (err) {
    await showCenterToast("Terjadi kesalahan jaringan: " + (err?.message || err), "Error", "error");
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.innerText = prevText || "Simpan Brand Log";
    }
  }
}

async function submitModData(e) {
  const sectionKey = typeof activeModSectionKey !== "undefined" ? activeModSectionKey : "readiness";
  if (sectionKey === "gmv") {
    return submitGmvOwnershipLog(e);
  }

  e.preventDefault();
  const btn = document.getElementById("btnSubMod");
  const defaultLabel =
    (typeof MOD_TAB_SECTION_MAP !== "undefined" &&
      MOD_TAB_SECTION_MAP[sectionKey] &&
      MOD_TAB_SECTION_MAP[sectionKey].submitLabel) ||
    "Simpan Live Readiness";

  const shiftVal = document.getElementById("modShift")?.value || "";
  const totalSesiVal = document.getElementById("modTotalSesi")?.value || "0";
  const statusStudioVal = document.getElementById("modStatusStudio")?.value || "Aman - Seluruh Studio dan Akun Aman";
  const detailStudioVal = document.getElementById("modDetailStudio")?.value.trim() || "-";
  const kondisiSkuVal = document.getElementById("modKondisiSku")?.value || "";
  const detailSkuVal = document.getElementById("modDetailSku")?.value.trim() || "-";
  const targetPenerimaVal = document.getElementById("handoverTarget")?.value.trim() || "";
  const pendingTaskVal = document.getElementById("handoverNote")?.value.trim() || "";
  const smoothNightVal = Boolean(document.getElementById("modSmoothNightCheck")?.checked);

  const actionMap = {
    readiness: "saveLiveReadiness",
    sku: "submitModReport",
    gmv: "saveGmvOwnershipLog",
    handover: "saveHandover"
  };

  const payload = {
    action: actionMap[sectionKey] || "saveLiveReadiness",
    targetSheet: sectionKey === "readiness" ? "Live_Readiness" : "MOD_Log",
    nama: currentUser.name,
    namaMod: currentUser.name,
    tanggal: getActiveCheckInOrTodayDate(),
    shift: shiftVal,
    shiftBertugas: shiftVal,
    totalSesi: totalSesiVal,
    totalSesiLive: totalSesiVal,
    statusStudio: statusStudioVal,
    detailStudio: detailStudioVal,
    detailKendalaStudio: detailStudioVal,
    statusPerf: statusStudioVal,
    kondisiSku: kondisiSkuVal,
    detailSku: detailSkuVal,
    brandGmvLog: modBrandGmvList,
    targetPenerima: targetPenerimaVal,
    pendingTask: pendingTaskVal,
    handoverTarget: targetPenerimaVal,
    handoverNote: pendingTaskVal,
    smoothNightOps: smoothNightVal
  };

  btn.disabled = true;
  btn.innerText = "Menyimpan...";

  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify(payload)
    });
    const json = await res.json();
    document.getElementById("modModal").style.display = "none";
    await showCenterToast(
      json.message || "Data Live Readiness berhasil disimpan ke sheet.",
      json.success ? "Live Readiness Tersimpan" : "Info",
      json.success ? "success" : "error"
    );
    if (typeof loadKpiDashboard === "function") loadKpiDashboard();
  } catch (err) {
    await showCenterToast(
      "Gagal menyimpan ke sheet: " + (err?.message || "Koneksi bermasalah"),
      "Error",
      "error"
    );
  } finally {
    btn.disabled = false;
    btn.innerText = defaultLabel;
  }
}

function openFacilityModal() {
  document.getElementById("facilityModal").style.display = "flex";
}

async function submitFacilityData(e) {
  e.preventDefault();
  const btn = document.getElementById("btnSubFac");
  btn.disabled = true;
  btn.innerText = "Mengirim...";
  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "submitFacilityReport",
        pelapor: currentUser.name,
        role: currentUser.role,
        lantai: document.getElementById("facLantai").value,
        area: document.getElementById("facArea").value,
        poin: document.getElementById("facPoin").value,
        temuan: document.getElementById("facTemuan").value,
        picPerbaikan: document.getElementById("facPic").value,
        targetSelesai: document.getElementById("facTarget").value
      })
    });
    const json = await res.json();
    document.getElementById("facilityModal").style.display = "none";
    await showCenterToast(
      json.message,
      json.success ? "Facility Report Tersimpan" : "Error",
      json.success ? "success" : "error"
    );
    if (typeof loadKpiDashboard === "function") loadKpiDashboard();
  } finally {
    btn.disabled = false;
    btn.innerText = "Kirim Facility Report";
  }
}

window.getActiveCheckInOrTodayDate = getActiveCheckInOrTodayDate;
window.syncGmvDateToToday = syncGmvDateToToday;
window.submitGmvOwnershipLog = submitGmvOwnershipLog;