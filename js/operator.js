let scheduledHostForCheck = "";

function populateBrandDropdown(selectEl, extraBrand = "") {
  const schedules = (kpiCache && kpiCache.schedules) || [];
  const brandSet = new Set();

  if (schedules.length > 0) {
    schedules.forEach((s) => {
      const b = String(s.brand || "").trim().toUpperCase();
      if (b) brandSet.add(b);
    });
  } else {
    DEFAULT_BRANDS.forEach((b) => brandSet.add(b));
  }

  if (extraBrand) {
    brandSet.add(String(extraBrand).trim().toUpperCase());
  }

  const brands = Array.from(brandSet).sort((a, b) => a.localeCompare(b));
  selectEl.innerHTML =
    '<option value="">-- Pilih Brand --</option>' +
    brands.map((b) => `<option value="${b}">${b}</option>`).join("") +
    '<option value="__custom__">+ Input Manual (Brand Baru)...</option>';
}

function populateSesiDropdown(filterBrand = "") {
  const now = new Date();
  const curDec = now.getHours() + now.getMinutes() / 60;
  const schedules = (kpiCache && kpiCache.schedules) || [];
  const sesiSel = document.getElementById("runSesiSelect");

  const defaultSlots = [
    "00:00 - 02:00", "06:00 - 08:00", "08:00 - 10:00", "09:00 - 11:00", "10:00 - 12:00",
    "11:00 - 13:00", "12:00 - 14:00", "13:00 - 15:00", "14:00 - 16:00",
    "15:00 - 17:00", "16:00 - 18:00", "17:00 - 19:00", "18:00 - 20:00",
    "19:00 - 21:00", "20:00 - 22:00", "21:00 - 23:00", "22:00 - 00:00"
  ];

  const slotSet = new Set();
  if (schedules.length > 0) {
    const filtered =
      filterBrand && filterBrand !== "__custom__"
        ? schedules.filter((s) => String(s.brand || "").trim().toUpperCase() === filterBrand.toUpperCase())
        : schedules;
    const source = filtered.length > 0 ? filtered : schedules;
    source.forEach((s) => {
      if (s.lsTime) slotSet.add(String(s.lsTime).trim());
    });
  } else {
    defaultSlots.forEach((sl) => slotSet.add(sl));
  }

  const slots = Array.from(slotSet).sort((a, b) => {
    const pa = parseSlotHours(a);
    const pb = parseSlotHours(b);
    return (pa ? pa.sDec : 0) - (pb ? pb.sDec : 0);
  });

  sesiSel.innerHTML =
    '<option value="">-- Pilih Sesi Berjalan --</option>' +
    slots
      .map((slot) => {
        const parsed = parseSlotHours(slot);
        const sDec = parsed ? parsed.sDec : 0;
        const eDec = parsed ? parsed.eDec : 24;
        const expired = curDec >= eDec;
        const notStarted = curDec < sDec - EARLY_OPEN_HOURS;
        if (expired) return `<option value="${slot}" disabled>🔒 ${slot} (Sesi Berakhir)</option>`;
        if (notStarted) return `<option value="${slot}" disabled>⏳ ${slot} (Belum Mulai)</option>`;
        return `<option value="${slot}">🟢 ${slot} (LIVE - Buka)</option>`;
      })
      .join("") +
    '<option value="__custom__">+ Input Manual (Sesi Khusus)...</option>';
}

function populateHostDropdown(selectEl, extraHost = "") {
  const hostSet = new Set();
  const invalidHosts = ["-", "host", "host 1", "host 2", "tba", "tbd", "none", "kosong", "n/a"];

  if (kpiCache && Array.isArray(kpiCache.hosts)) {
    kpiCache.hosts.forEach((h) => {
      const clean = String(h || "").trim().toUpperCase();
      if (clean && !invalidHosts.includes(clean.toLowerCase())) hostSet.add(clean);
    });
  }

  if (kpiCache && Array.isArray(kpiCache.schedules)) {
    kpiCache.schedules.forEach((s) => {
      String(s.host || "")
        .split(/[,/&]/)
        .forEach((p) => {
          const clean = p.trim().toUpperCase();
          if (clean && !invalidHosts.includes(clean.toLowerCase())) hostSet.add(clean);
        });
    });
  }

  if (extraHost && extraHost !== "-") {
    String(extraHost)
      .split(/[,/&]/)
      .forEach((p) => {
        const clean = p.trim().toUpperCase();
        if (clean && !invalidHosts.includes(clean.toLowerCase())) hostSet.add(clean);
      });
  }

  const hosts = Array.from(hostSet).sort((a, b) => a.localeCompare(b));
  selectEl.innerHTML =
    '<option value="">-- Pilih Host --</option>' +
    hosts.map((h) => `<option value="${h}">${h}</option>`).join("") +
    '<option value="__custom__">+ Input Host Baru...</option>';
}

function openRunningModal() {
  document.getElementById("runNama").value = currentUser.name;
  document.getElementById("runningModal").style.display = "flex";
  document.getElementById("runningAlert").style.display = "none";
  scheduledHostForCheck = "";
  document.getElementById("switchHostGroup").style.display = "none";
  document.getElementById("runSwitchHost").value = "";
  document.getElementById("runBrandCustom").style.display = "none";
  document.getElementById("runSesiCustom").style.display = "none";
  document.getElementById("runHostCustom").style.display = "none";

  populateBrandDropdown(document.getElementById("runBrandSelect"));
  populateSesiDropdown();
  populateHostDropdown(document.getElementById("runHostSelect"));

  const now = new Date();
  const curDec = now.getHours() + now.getMinutes() / 60;
  const schedWrap = document.getElementById("scheduledSelectWrap");
  const schedSel = document.getElementById("runScheduledSelect");
  const schedules = (kpiCache && kpiCache.schedules) || [];
  const liveWindow = schedules.filter((s) => {
    const parsed = parseSlotHours(s.lsTime);
    const sDec = parsed ? parsed.sDec : Number(s.startHour);
    const eDec = parsed ? parsed.eDec : Number(s.endHour) === 0 ? 24 : Number(s.endHour);
    return curDec >= sDec - EARLY_OPEN_HOURS && curDec < eDec;
  });

  if (schedules.length > 0) {
    schedWrap.style.display = "block";
    schedSel.innerHTML =
      '<option value="">-- Pilih Jadwal LIVE Aktif --</option>' +
      liveWindow
        .map((s) => {
          if (s.checkedInBy) {
            return `<option value="${s.id}" disabled>🔒 [DIAMBIL: ${s.checkedInBy}] ${s.lsTime} - ${s.brand} (${s.studio})</option>`;
          }
          return `<option value="${s.id}">🟢 [LIVE] ${s.lsTime} - ${s.brand} (${s.studio})</option>`;
        })
        .join("");
  } else {
    schedWrap.style.display = "none";
  }

  const hc = document.getElementById("runHostCustom");
  if (hc && !hc.dataset.boundSwitch) {
    hc.addEventListener("input", evaluateSwitchHost);
    hc.dataset.boundSwitch = "1";
  }
}

function onRunBrandChange(el) {
  checkBrandCustom(el);
  if (!document.getElementById("runScheduledSelect").value) {
    populateSesiDropdown(el.value);
  }
}

function autoFillFromSchedule(el) {
  const id = el.value;
  scheduledHostForCheck = "";
  document.getElementById("switchHostGroup").style.display = "none";
  document.getElementById("runSwitchHost").value = "";
  if (!id || !kpiCache) {
    populateSesiDropdown(document.getElementById("runBrandSelect").value);
    return;
  }

  const s = kpiCache.schedules.find((x) => String(x.id) === String(id));
  if (!s) return;

  const brandUpper = String(s.brand || "").trim().toUpperCase();
  const bSel = document.getElementById("runBrandSelect");
  populateBrandDropdown(bSel, brandUpper);
  bSel.value = brandUpper;
  if (typeof syncCustomSelect === "function") syncCustomSelect(bSel);
  document.getElementById("runBrandCustom").style.display = "none";

  const pSel = document.getElementById("runPlatform");
  pSel.value = s.platform || "TikTok";
  if (typeof syncCustomSelect === "function") syncCustomSelect(pSel);

  const hSel = document.getElementById("runHostSelect");
  populateHostDropdown(hSel, s.host || "");
  const primaryHost = s.host ? s.host.split(/[,/&]/)[0].trim().toUpperCase() : "";
  scheduledHostForCheck = s.host || "";
  if (primaryHost) {
    hSel.value = primaryHost;
    if (typeof syncCustomSelect === "function") syncCustomSelect(hSel);
    document.getElementById("runHostCustom").style.display = "none";
  }

  populateSesiDropdown(brandUpper);
  const sSel = document.getElementById("runSesiSelect");
  const foundSesi = Array.from(sSel.options).some((o) => o.value === s.lsTime);
  if (foundSesi) {
    sSel.value = s.lsTime;
    if (typeof syncCustomSelect === "function") syncCustomSelect(sSel);
    document.getElementById("runSesiCustom").style.display = "none";
  } else {
    sSel.value = "__custom__";
    if (typeof syncCustomSelect === "function") syncCustomSelect(sSel);
    const sCust = document.getElementById("runSesiCustom");
    sCust.style.display = "block";
    sCust.value = s.lsTime;
  }
}

function checkHostCustom(el) {
  const c = document.getElementById("runHostCustom");
  c.style.display = el.value === "__custom__" ? "block" : "none";
  c.required = el.value === "__custom__";
  evaluateSwitchHost();
}

function evaluateSwitchHost() {
  const hSel = document.getElementById("runHostSelect");
  const actualHost = hSel.value === "__custom__" ? document.getElementById("runHostCustom").value.trim() : hSel.value.trim();
  const swGroup = document.getElementById("switchHostGroup");
  const swInput = document.getElementById("runSwitchHost");

  if (
    scheduledHostForCheck &&
    scheduledHostForCheck !== "-" &&
    actualHost &&
    scheduledHostForCheck.toLowerCase() !== actualHost.toLowerCase()
  ) {
    swGroup.style.display = "block";
    swInput.value = `Jadwal: ${scheduledHostForCheck} -> Aktual: ${actualHost}`;
  } else {
    swGroup.style.display = "none";
    swInput.value = "";
  }
}

function closeRunningModal() {
  document.getElementById("runningModal").style.display = "none";
  document.getElementById("runningForm").reset();
  scheduledHostForCheck = "";
  document.getElementById("switchHostGroup").style.display = "none";
  document.getElementById("runSwitchHost").value = "";
  document.getElementById("runBrandCustom").style.display = "none";
  document.getElementById("runSesiCustom").style.display = "none";
  document.getElementById("runHostCustom").style.display = "none";
  if (typeof initAllCustomSelects === "function") initAllCustomSelects(document.getElementById("runningModal"));
}

function checkBrandCustom(el) {
  const c = document.getElementById("runBrandCustom");
  c.style.display = el.value === "__custom__" ? "block" : "none";
  c.required = el.value === "__custom__";
}

function checkSesiCustom(el) {
  const c = document.getElementById("runSesiCustom");
  c.style.display = el.value === "__custom__" ? "block" : "none";
  c.required = el.value === "__custom__";
}

async function submitRunningData(event) {
  event.preventDefault();
  const btn = document.getElementById("btnSubmitRun");
  btn.disabled = true;
  btn.innerText = "Menyimpan...";

  const bVal = document.getElementById("runBrandSelect").value;
  const brand = bVal === "__custom__" ? document.getElementById("runBrandCustom").value : bVal;
  const sVal = document.getElementById("runSesiSelect").value;
  const sesi = sVal === "__custom__" ? document.getElementById("runSesiCustom").value : sVal;
  const hVal = document.getElementById("runHostSelect").value;
  const host = hVal === "__custom__" ? document.getElementById("runHostCustom").value.trim() : hVal;

  const payload = {
    action: "saveRunningLive",
    idJadwal: document.getElementById("runScheduledSelect").value || "",
    nama: currentUser.name,
    brand,
    platform: document.getElementById("runPlatform").value,
    sesi,
    host,
    switchHost: document.getElementById("runSwitchHost").value || "-",
    audio: document.querySelector('input[name="runAudio"]:checked').value,
    visual: document.querySelector('input[name="runVisual"]:checked').value,
    issue: document.getElementById("runIssue").value || "Tidak ada"
  };

  try {
    const response = await fetch(API_URL, { method: "POST", body: JSON.stringify(payload) });
    const res = await response.json();
    if (res.success) {
      await showCenterToast(res.message, "Check-In Live Berhasil", "success");
      closeRunningModal();
      if (typeof loadKpiDashboard === "function") loadKpiDashboard();
      if (typeof loadOperatorLogbookData === "function") loadOperatorLogbookData(currentUser.name);
    } else {
      await showCenterToast(res.message, "Check-In Ditolak", "error");
    }
  } catch (err) {
    await showCenterToast("Terjadi kesalahan koneksi.", "Error Koneksi", "error");
  } finally {
    btn.disabled = false;
    btn.innerText = "Check-In Sesi Live";
  }
}

function openBackupHostModal() {
  const list = (kpiCache && kpiCache.progress && kpiCache.progress.todaySessionList) || [];
  if (!list.length) {
    showCenterToast("Kamu belum Check-In sesi live hari ini. Input Sesi Siaran terlebih dahulu!", "Belum Ada Sesi", "error");
    return;
  }
  const sel = document.getElementById("bkSessionSelect");
  sel.innerHTML = list.map((s) => `<option value="${s.brand}|||${s.sesi}">${s.brand} • ${s.sesi}</option>`).join("");
  document.getElementById("bkAlert").style.display = "none";
  document.getElementById("backupHostModal").style.display = "flex";
}

async function submitBackupHostData(e) {
  e.preventDefault();
  const btn = document.getElementById("btnSubBk");
  btn.disabled = true;
  btn.innerText = "Menyimpan...";
  const [brand, sesi] = document.getElementById("bkSessionSelect").value.split("|||");

  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "logBackupHost",
        nama: currentUser.name,
        brand,
        sesi,
        jenisBackup: document.getElementById("bkJenis").value,
        alasan: document.getElementById("bkAlasan").value
      })
    });
    const json = await res.json();
    if (json.success) {
      document.getElementById("backupHostModal").style.display = "none";
      await showCenterToast(json.message, "Backup Host Tercatat", "success");
      if (typeof loadKpiDashboard === "function") loadKpiDashboard();
    } else {
      await showCenterToast(json.message, "Gagal Backup Host", "error");
    }
  } finally {
    btn.disabled = false;
    btn.innerText = "Simpan Log Backup";
  }
}