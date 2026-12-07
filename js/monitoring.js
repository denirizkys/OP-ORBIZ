let patrolDraftState = {};
let hrEvidenceBase64 = "";

function openQcPatrolModal() {
  const prog = (kpiCache && kpiCache.progress) || {};
  const pTarget = prog.patrolTarget || 3;
  const pDone = prog.patrolsToday || 0;
  if (pDone >= pTarget) {
    return showCenterToast(`Seluruh target patroli QC hari ini (${pTarget}/${pTarget}) sudah selesai!`, "Patroli Tuntas", "success");
  }

  const now = new Date();
  const curDec = now.getHours() + now.getMinutes() / 60;
  const schedules = (kpiCache && kpiCache.schedules) || [];
  const liveNow = schedules.filter((s) => {
    const parsed = parseSlotHours(s.lsTime);
    const sDec = parsed ? parsed.sDec : Number(s.startHour || 0);
    const eDec = parsed ? parsed.eDec : Number(s.endHour) === 0 ? 24 : Number(s.endHour || 24);
    return curDec >= sDec - EARLY_OPEN_HOURS && curDec < eDec;
  });

  const listToRender =
    liveNow.length > 0
      ? liveNow.map((s, i) => ({ key: `S-${i}`, brand: s.brand, sesi: s.lsTime, studio: s.studio || "Studio Live" }))
      : DEFAULT_BRANDS.slice(0, 5).map((b, i) => ({ key: `D-${i}`, brand: b, sesi: "Sesi Aktif", studio: "Multi-View" }));

  patrolDraftState = {};
  listToRender.forEach((item) => {
    patrolDraftState[item.key] = { brand: item.brand, sesi: item.sesi, status: "AMAN", issue: "Audio Bocor / Kresek" };
  });

  const container = document.getElementById("patrolListContainer");
  container.innerHTML = listToRender
    .map(
      (item) => `
      <div class="patrol-row" id="prow-${item.key}">
        <div class="patrol-row-head">
          <div>
            <div style="font-weight: 600; color: #fff; font-size: 13.5px;">${item.brand}</div>
            <div style="font-family: var(--font-mono); font-size: 11px; color: var(--text-muted);">${item.sesi} &bull; ${item.studio}</div>
          </div>
          <div class="patrol-actions">
            <button type="button" id="btn-aman-${item.key}" class="btn btn-emerald active" style="padding: 5px 10px; font-size: 11.5px;" onclick="setPatrolStatus('${item.key}', 'AMAN')">🟢 Aman</button>
            <button type="button" id="btn-issue-${item.key}" class="btn btn-crimson" style="padding: 5px 10px; font-size: 11.5px;" onclick="setPatrolStatus('${item.key}', 'KENDALA')">🔴 Kendala</button>
          </div>
        </div>
        <div id="pissue-wrap-${item.key}" style="display: none; margin-top: 4px;">
          <select onchange="patrolDraftState['${item.key}'].issue = this.value" style="width: 100%; padding: 7px 10px; border-radius: 6px; border: 1px solid rgba(239, 68, 68, 0.5); background: #090e18; color: #fca5a5; font-size: 12px;">
            <option value="Audio Bocor / Kresek / Mati">Audio Bocor / Kresek / Mati</option>
            <option value="Visual Blur / Lag / Frame Drop">Visual Blur / Lag / Frame Drop</option>
            <option value="Framing Kamera / Lighting Gelap">Framing Kamera / Lighting Gelap</option>
            <option value="Host Pasif / Lupa CTA / Microsleep">Host Pasif / Lupa CTA / Microsleep</option>
            <option value="Koneksi Live Terputus / Reconnecting">Koneksi Live Terputus / Reconnecting</option>
          </select>
        </div>
      </div>`
    )
    .join("");

  if (typeof initAllCustomSelects === "function") {
    initAllCustomSelects(container);
  }
  document.getElementById("patrolAlert").style.display = "none";
  document.getElementById("qcPatrolModal").style.display = "flex";
}

function setPatrolStatus(key, status) {
  patrolDraftState[key].status = status;
  document.getElementById(`btn-aman-${key}`).classList.toggle("active", status === "AMAN");
  document.getElementById(`btn-issue-${key}`).classList.toggle("active", status === "KENDALA");
  document.getElementById(`pissue-wrap-${key}`).style.display = status === "KENDALA" ? "block" : "none";
}

async function submitQcPatrolData() {
  const btn = document.getElementById("btnSubPatrol");
  btn.disabled = true;
  btn.innerText = "Menyimpan...";
  const alerts = Object.values(patrolDraftState)
    .filter((x) => x.status === "KENDALA")
    .map((x) => ({ brand: x.brand, sesi: x.sesi, issue: x.issue, resolved: false }));

  const pTarget = (kpiCache && kpiCache.progress && kpiCache.progress.patrolTarget) || 3;
  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "submitQcPatrol",
        nama: currentUser.name,
        patrolTarget: pTarget,
        alerts
      })
    });
    const json = await res.json();
    if (json.success) {
      document.getElementById("qcPatrolModal").style.display = "none";
      await showCenterToast(json.message, "QC Patrol Tercatat", "success");
      if (typeof loadKpiDashboard === "function") loadKpiDashboard();
    } else {
      await showCenterToast(json.message, "Patroli QC", "error");
    }
  } finally {
    btn.disabled = false;
    btn.innerText = "Selesaikan Putaran Patroli";
  }
}

async function handleResolveQcAlert(rowIdx, alertIdx) {
  const res = await fetch(API_URL, {
    method: "POST",
    body: JSON.stringify({
      action: "resolveQcAlert",
      rowIdx,
      alertIdx,
      resolverName: currentUser.name
    })
  });
  const json = await res.json();
  await showCenterToast(json.message, "QC Alert Resolved", json.success ? "success" : "error");
  if (typeof loadKpiDashboard === "function") loadKpiDashboard();
}

function toggleHrMode(mode) {
  if (mode === "PRIMA") {
    document.getElementById("hrBrand").value = "ALL BRANDS (MULTI-VIEW)";
    document.getElementById("hrIssue").value = "Zero Violation - Semua Host Aktif, Enerjik & Sesuai SOP";
  } else {
    document.getElementById("hrBrand").value = "";
    document.getElementById("hrIssue").value = "";
  }
}

function openHostReportModal() {
  document.getElementById("hostReportModal").style.display = "flex";
  document.getElementById("hrAlert").style.display = "none";
  document.getElementById("hrTanggal").valueAsDate = new Date();
  if (typeof populateHostDropdown === "function") {
    populateHostDropdown(document.getElementById("hrHostSelect"));
  }
  document.getElementById("hrHostCustom").style.display = "none";
  hrEvidenceBase64 = "";
  document.getElementById("hrPreviewImg").style.display = "none";
  document.getElementById("hrPasteHint").style.display = "block";
}

function closeHostReportModal() {
  document.getElementById("hostReportModal").style.display = "none";
  document.getElementById("hostReportForm").reset();
  if (typeof initAllCustomSelects === "function") {
    initAllCustomSelects(document.getElementById("hostReportModal"));
  }
  hrEvidenceBase64 = "";
}

function previewHrFile(input) {
  if (input.files && input.files[0]) {
    const reader = new FileReader();
    reader.onload = function (e) {
      hrEvidenceBase64 = e.target.result;
      const img = document.getElementById("hrPreviewImg");
      img.src = hrEvidenceBase64;
      img.style.display = "block";
      document.getElementById("hrPasteHint").style.display = "none";
    };
    reader.readAsDataURL(input.files[0]);
  }
}

document.addEventListener("paste", function (e) {
  const hrModal = document.getElementById("hostReportModal");
  if (!hrModal || hrModal.style.display !== "flex") return;
  const items = (e.clipboardData || (e.originalEvent && e.originalEvent.clipboardData) || {}).items || [];
  for (const item of items) {
    if (item.type && item.type.indexOf("image") !== -1) {
      const blob = item.getAsFile();
      const reader = new FileReader();
      reader.onload = function (ev) {
        hrEvidenceBase64 = ev.target.result;
        const img = document.getElementById("hrPreviewImg");
        img.src = hrEvidenceBase64;
        img.style.display = "block";
        document.getElementById("hrPasteHint").style.display = "none";
      };
      reader.readAsDataURL(blob);
    }
  }
});

async function submitHostReportData(e) {
  e.preventDefault();
  const btn = document.getElementById("btnSubHr");
  btn.disabled = true;
  btn.innerText = "Mengunggah...";
  try {
    const hrHostVal = document.getElementById("hrHostSelect").value;
    const hrHostFinal = hrHostVal === "__custom__" ? document.getElementById("hrHostCustom").value.trim() : hrHostVal;
    const hrTarget = (kpiCache && kpiCache.progress && kpiCache.progress.hostReportTarget) || 2;
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "submitHostReport",
        monitoringName: currentUser.name,
        hostReportTarget: hrTarget,
        tanggal: document.getElementById("hrTanggal").value,
        host: hrHostFinal,
        brand: document.getElementById("hrBrand").value,
        liveSession: document.getElementById("hrSession").value,
        issue: document.getElementById("hrIssue").value,
        evidenceBase64: hrEvidenceBase64
      })
    });
    const json = await res.json();
    if (json.success) {
      await showCenterToast(json.message, "Host QC Report Tersimpan", "success");
      closeHostReportModal();
      if (typeof loadKpiDashboard === "function") loadKpiDashboard();
    } else {
      await showCenterToast(json.message, "Gagal Host QC Report", "error");
    }
  } catch (err) {
    await showCenterToast("Error koneksi: " + err.message, "Error Koneksi", "error");
  } finally {
    btn.disabled = false;
    btn.innerText = "Kirim Host QC Report";
  }
}

function openMonitoringModal() {
  const prog = (kpiCache && kpiCache.progress) || {};
  if (prog.zoneSessionCount > 0) {
    document.getElementById("monSesiJalan").value = prog.zoneSessionCount;
    document.getElementById("monSesiRekam").value = prog.zoneSessionCount;
  }
  if (typeof initAllCustomSelects === "function") {
    initAllCustomSelects(document.getElementById("monitoringModal"));
  }
  document.getElementById("monitoringModal").style.display = "flex";
}

async function submitMonitoringData(e) {
  e.preventDefault();
  const btn = document.getElementById("btnSubMon");
  btn.disabled = true;
  btn.innerText = "Menyimpan...";
  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "submitMonitoringReport",
        nama: currentUser.name,
        shift: document.getElementById("monShift").value,
        sesiBerjalan: document.getElementById("monSesiJalan").value,
        sesiTerekam: document.getElementById("monSesiRekam").value,
        statusRecord: document.getElementById("monStatusRecord").value,
        localPcPath: document.getElementById("monLocalPath").value,
        handoverNote: document.getElementById("monHandover").value,
        arsipVerified: document.getElementById("monArsipCheck").checked,
        detailTemuan: document.getElementById("monDetail").value
      })
    });
    const json = await res.json();
    document.getElementById("monitoringModal").style.display = "none";
    await showCenterToast(
      json.message,
      json.success ? "Archive Log Tersimpan" : "Info",
      json.success ? "success" : "error"
    );
    if (typeof loadKpiDashboard === "function") loadKpiDashboard();
  } finally {
    btn.disabled = false;
    btn.innerText = "Submit Archive Log";
  }
}