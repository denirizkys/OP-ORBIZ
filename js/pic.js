async function handleResetRolePoints(mode = "role") {
  const isByName = mode === "name";
  const selectEl = document.getElementById(isByName ? "picResetNameSelect" : "picResetRoleSelect");
  const btn = document.getElementById(isByName ? "btnPicResetName" : "btnPicResetRole");
  const defaultBtnLabel = isByName ? "Reset Kru ke 0" : "Reset Role ke 0";
  const targetValue = selectEl ? selectEl.value : "";

  if (!targetValue) {
    return showCenterToast(
      isByName ? "Pilih nama kru terlebih dahulu!" : "Pilih target role terlebih dahulu!",
      "Belum Dipilih",
      "error"
    );
  }

  const selectedText = selectEl.options[selectEl.selectedIndex].text;
  const ok = await showCenterConfirm(
    `Yakin ingin me-reset poin untuk "${selectedText}" menjadi 0 XP? Data XP sebelumnya akan diarsipkan otomatis ke Season_Archive.`,
    isByName ? "Konfirmasi Reset Poin Kru" : "Konfirmasi Reset Poin Massal"
  );
  if (!ok) return;

  btn.disabled = true;
  btn.innerText = "Mereset...";
  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "resetRolePoints",
        resetMode: mode,
        targetRole: targetValue,
        picName: currentUser.name
      })
    });
    const json = await res.json();
    await showCenterToast(
      json.message,
      json.success ? "Reset Poin Berhasil" : "Gagal Reset",
      json.success ? "success" : "error"
    );
    if (typeof loadKpiDashboard === "function") loadKpiDashboard();
  } finally {
    btn.disabled = false;
    btn.innerText = defaultBtnLabel;
  }
}

function normalizeExcelDate(rawVal, fallbackDate) {
  if (rawVal === undefined || rawVal === null || String(rawVal).trim() === "") return fallbackDate;
  if (typeof rawVal === "number") {
    const utcDays = Math.floor(rawVal - 25569);
    const d = new Date(utcDays * 86400 * 1000);
    return d.toISOString().slice(0, 10);
  }
  const str = String(rawVal).trim();
  if (/^\d{4}-\d{2}-\d{2}/.test(str)) return str.slice(0, 10);
  const slashMatch = str.match(/^(\d{1,2})[\/\-](\d{1,2})[\/\-](\d{2,4})/);
  if (slashMatch) {
    let d = slashMatch[1].padStart(2, "0");
    let m = slashMatch[2].padStart(2, "0");
    const y = slashMatch[3].length === 2 ? "20" + slashMatch[3] : slashMatch[3];
    if (Number(m) > 12) {
      const tmp = d;
      d = m;
      m = tmp;
    }
    return `${y}-${m}-${d}`;
  }
  const parsed = new Date(str);
  if (!isNaN(parsed.getTime())) {
    const y = parsed.getFullYear();
    const m = String(parsed.getMonth() + 1).padStart(2, "0");
    const d = String(parsed.getDate()).padStart(2, "0");
    return `${y}-${m}-${d}`;
  }
  return fallbackDate;
}

function handleUploadJadwalExcel() {
  const fileInput = document.getElementById("picExcelInput");
  const file = fileInput.files[0];
  if (!file) return showCenterToast("Pilih file Excel/CSV jadwal terlebih dahulu!", "File Belum Dipilih", "error");
  const btn = document.getElementById("btnImportJadwal");
  btn.disabled = true;
  btn.innerText = "Membaca...";

  const reader = new FileReader();
  reader.onload = async function (e) {
    try {
      const wb = XLSX.read(new Uint8Array(e.target.result), { type: "array" });
      const json = XLSX.utils.sheet_to_json(wb.Sheets[wb.SheetNames[0]], { defval: "" });
      let lastDate = new Date().toISOString().slice(0, 10);
      let lastDay = "";

      const mapped = json
        .map((r) => {
          const dt = normalizeExcelDate(r["Date"] || r["Tanggal"], lastDate);
          lastDate = dt;
          const dayVal = String(r["Day"] || r["Hari"] || lastDay).trim();
          if (dayVal) lastDay = dayVal;

          return {
            tanggal: dt,
            day: dayVal,
            lsTime: String(r["LS Time"] || r["Jam"] || r["Sesi"] || "").trim(),
            duration: String(r["Duration"] || r["Durasi"] || "").trim(),
            brand: String(r["Brand"] || "").trim(),
            platform: String(r["Platform"] || "").trim(),
            host: String(r["Host"] || "").trim(),
            dresscode: String(r["Dresscode"] || "").trim(),
            studio: String(r["Studio"] || "").trim()
          };
        })
        .filter((item) => item.lsTime && item.brand);

      if (!mapped.length) {
        await showCenterToast("Tidak ditemukan baris jadwal valid (pastikan ada kolom Date, LS Time, dan Brand).", "Format Tidak Sesuai", "error");
        return;
      }

      const replaceAll = document.getElementById("replaceJadwalCheck").checked;
      const res = await fetch(API_URL, {
        method: "POST",
        body: JSON.stringify({ action: "importJadwalBatch", rows: mapped, replaceAll })
      });
      const out = await res.json();
      fileInput.value = "";
      document.getElementById("replaceJadwalCheck").checked = false;
      await showCenterToast(out.message, out.success ? "Import Jadwal Selesai" : "Gagal Import", out.success ? "success" : "error");
      if (typeof loadKpiDashboard === "function") loadKpiDashboard();
    } catch (err) {
      await showCenterToast("Gagal membaca file: " + err.message, "Error Import", "error");
    } finally {
      btn.disabled = false;
      btn.innerText = "Import Jadwal";
    }
  };
  reader.readAsArrayBuffer(file);
}

async function handleClearJadwal() {
  const confirmed = await showCenterConfirm(
    "Yakin ingin menghapus seluruh jadwal yang sedang ter-import di sheet Jadwal_Live?",
    "Hapus Semua Jadwal Aktif"
  );
  if (!confirmed) return;

  const btn = document.getElementById("btnClearJadwal");
  btn.disabled = true;
  btn.innerText = "Menghapus...";
  try {
    const res = await fetch(API_URL, { method: "POST", body: JSON.stringify({ action: "clearActiveJadwal" }) });
    const out = await res.json();
    await showCenterToast(out.message, out.success ? "Jadwal Dihapus" : "Gagal", out.success ? "success" : "error");
    if (typeof loadKpiDashboard === "function") loadKpiDashboard();
  } catch (err) {
    await showCenterToast("Gagal terhubung: " + err.message, "Error", "error");
  } finally {
    btn.disabled = false;
    btn.innerText = "Hapus Jadwal";
  }
}

async function submitGlitchData() {
  const res = await fetch(API_URL, {
    method: "POST",
    body: JSON.stringify({
      action: "submitAuditGlitch",
      brand: document.getElementById("glitchBrand").value,
      sesi: document.getElementById("glitchSesi").value,
      operator: document.getElementById("glitchOperatorSelect").value,
      kategori: document.getElementById("glitchKategori").value,
      keterangan: document.getElementById("glitchKeterangan").value,
      picName: currentUser.name
    })
  });
  const out = await res.json();
  await showCenterToast(out.message, out.success ? "Audit Glitch" : "Error", out.success ? "success" : "error");
  if (typeof loadKpiDashboard === "function") loadKpiDashboard();
}

async function handleApproveOT(rowIdx, decision) {
  const res = await fetch(API_URL, {
    method: "POST",
    body: JSON.stringify({ action: "approveOvertime", rowIdx, decision })
  });
  const out = await res.json();
  await showCenterToast(out.message, "Overtime Approval", out.success ? "success" : "error");
  if (typeof loadKpiDashboard === "function") loadKpiDashboard();
}

async function handleCreateRivalChallenge() {
  const challenger = document.getElementById("picRivalChallengerSelect")?.value || "";
  const opponent = document.getElementById("picRivalOpponentSelect")?.value || "";
  const metric = document.getElementById("picRivalMetricSelect")?.value || "XP";
  const btn = document.getElementById("btnCreateRivalChallenge");

  if (!challenger || !opponent || challenger === opponent) {
    return showCenterToast("Pilih 2 kru yang berbeda untuk duel 1v1.", "Pilihan Tidak Valid", "error");
  }

  if (btn) {
    btn.disabled = true;
    btn.innerText = "Membuat Duel...";
  }
  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "createRivalChallenge",
        challenger,
        opponent,
        metric,
        picName: currentUser.name
      })
    });
    const out = await res.json();
    await showCenterToast(out.message, out.success ? "Duel 1v1 Dimulai" : "Gagal", out.success ? "success" : "error");
    if (out.success && typeof loadKpiDashboard === "function") loadKpiDashboard();
  } catch (err) {
    await showCenterToast("Gagal terhubung: " + err.message, "Error", "error");
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.innerText = "Mulai Duel 1v1";
    }
  }
}