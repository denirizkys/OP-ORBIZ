let modBrandGmvList = [];

function openModModal() {
  const prog = (kpiCache && kpiCache.progress) || {};
  if (prog.zoneSessionCount > 0) {
    document.getElementById("modTotalSesi").value = prog.zoneSessionCount;
  }
  modBrandGmvList = [];
  renderModBrandGmvList();
  if (typeof initAllCustomSelects === "function") {
    initAllCustomSelects(document.getElementById("modModal"));
  }
  document.getElementById("modModal").style.display = "flex";
}

function addModBrandGmvRow() {
  const brand = document.getElementById("modGmvBrand").value.trim();
  const platform = document.getElementById("modGmvPlatform").value;
  const tanggal = document.getElementById("modGmvTanggal").value || new Date().toISOString().slice(0, 10);
  if (!brand) {
    return showCenterToast("Nama brand wajib diisi untuk klaim GMV!", "Brand Kosong", "error");
  }
  modBrandGmvList.push({ brand, platform, tanggal });
  document.getElementById("modGmvBrand").value = "";
  renderModBrandGmvList();
}

function removeModBrandGmvRow(idx) {
  modBrandGmvList.splice(idx, 1);
  renderModBrandGmvList();
}

function renderModBrandGmvList() {
  const container = document.getElementById("modGmvContainer");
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
          <span>🛒 <strong>${item.brand}</strong> (${item.platform}) &bull; Tgl: ${item.tanggal}</span>
          <button type="button" class="btn btn-danger" style="padding:2px 6px; font-size:10px;" onclick="removeModBrandGmvRow(${i})">Hapus</button>
        </div>`
      )
      .join("") +
    `</div>`;
}

async function submitModData(e) {
  e.preventDefault();
  const btn = document.getElementById("btnSubMod");
  btn.disabled = true;
  btn.innerText = "Menyimpan...";
  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "submitModReport",
        nama: currentUser.name,
        shift: document.getElementById("modShift").value,
        brandGmvLog: modBrandGmvList,
        totalSesi: document.getElementById("modTotalSesi").value,
        statusPerf: document.getElementById("modStatusPerf").value,
        kondisiSku: document.getElementById("modKondisiSku").value,
        detailSku: document.getElementById("modDetailSku").value,
        statusHost: document.getElementById("modStatusHost").value,
        detailHost: document.getElementById("modDetailHost").value,
        handoverTarget: document.getElementById("handoverTarget").value,
        handoverNote: document.getElementById("handoverNote").value,
        smoothNightOps: document.getElementById("modSmoothNightCheck").checked
      })
    });
    const json = await res.json();
    document.getElementById("modModal").style.display = "none";
    await showCenterToast(
      json.message,
      json.success ? "MOD Report & Handover Tersimpan" : "Info",
      json.success ? "success" : "error"
    );
    if (typeof loadKpiDashboard === "function") loadKpiDashboard();
  } finally {
    btn.disabled = false;
    btn.innerText = "Submit MOD & Handover Report";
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