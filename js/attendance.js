let videoStream = null;
let capturedBase64 = null;
let corrVideoStream = null;
let corrCapturedBase64 = null;
let isWithinOfficeRadius = false;
let userLocationText = "Mendeteksi posisi...";
let mapsLocationUrl = "";

function getActiveUserRole() {
  const u =
    (typeof currentUser !== "undefined" && currentUser) ||
    (typeof window !== "undefined" && window.currentUser) ||
    null;
  return String((u && u.role) || "").trim().toUpperCase();
}

function isPicUser() {
  return getActiveUserRole() === "PIC";
}

function openAttendanceModal() {
  document.getElementById("attendanceModal").style.display = "flex";
  document.getElementById("attAlert").style.display = "none";
  checkOfficeRadius();
}

function closeAttendanceModal() {
  document.getElementById("attendanceModal").style.display = "none";
  if (videoStream) {
    videoStream.getTracks().forEach((t) => t.stop());
    videoStream = null;
  }
  capturedBase64 = null;
}

function checkOfficeRadius() {
  const locInput = document.getElementById("attLocation");
  const isPic = isPicUser();

  if (!navigator.geolocation) {
    isWithinOfficeRadius = false;
    userLocationText = isPic ? "PIC Luar Kantor (GPS tidak didukung browser)" : "GPS tidak didukung browser";
    locInput.value = isPic ? "PIC Luar Kantor (No GPS)" : "GPS tidak didukung browser";
    locInput.style.color = isPic ? "#fbbf24" : "#f87171";
    return;
  }

  navigator.geolocation.getCurrentPosition(
    (pos) => {
      const d = calculateDistance(pos.coords.latitude, pos.coords.longitude, OFFICE_LAT, OFFICE_LON);
      const distMeters = Math.round(d);
      mapsLocationUrl = `https://www.google.com/maps?q=${pos.coords.latitude},${pos.coords.longitude}`;
      isWithinOfficeRadius = d <= MAX_RADIUS_METERS;

      if (isWithinOfficeRadius) {
        userLocationText = `On Site - Dalam Kantor (${distMeters}m) - ${mapsLocationUrl}`;
        locInput.value = `On Site (${distMeters}m)`;
        locInput.style.color = "#38bdf8";
      } else if (isPic) {
        userLocationText = `PIC Luar Kantor (${distMeters}m) - ${mapsLocationUrl}`;
        locInput.value = `PIC Luar Kantor (${distMeters}m)`;
        locInput.style.color = "#fbbf24";
      } else {
        userLocationText = `Di Luar Kantor (${distMeters}m) - ${mapsLocationUrl}`;
        locInput.value = `Di Luar Kantor (${distMeters}m)`;
        locInput.style.color = "#f87171";
      }
    },
    () => {
      isWithinOfficeRadius = false;
      userLocationText = isPic ? "PIC Luar Kantor (GPS Gagal / Ditolak)" : "GPS Gagal / Ditolak";
      locInput.value = isPic ? "PIC Luar Kantor (GPS Gagal)" : "GPS Gagal / Ditolak";
      locInput.style.color = isPic ? "#fbbf24" : "#f87171";
    }
  );
}

function calculateDistance(lat1, lon1, lat2, lon2) {
  const R = 6371e3;
  const dLat = ((lat2 - lat1) * Math.PI) / 180;
  const dLon = ((lon2 - lon1) * Math.PI) / 180;
  const a =
    Math.sin(dLat / 2) ** 2 +
    Math.cos((lat1 * Math.PI) / 180) * Math.cos((lat2 * Math.PI) / 180) * Math.sin(dLon / 2) ** 2;
  return R * 2 * Math.atan2(Math.sqrt(a), Math.sqrt(1 - a));
}

function captureMediumFormatUnder1MB(videoEl, canvasEl) {
  const vw = videoEl.videoWidth || 640;
  const vh = videoEl.videoHeight || 480;
  const targetAspect = 4 / 5;
  let sx = 0;
  let sy = 0;
  let sw = vw;
  let sh = vh;

  if (vw / vh > targetAspect) {
    sw = Math.round(vh * targetAspect);
    sx = Math.round((vw - sw) / 2);
  } else {
    sh = Math.round(vw / targetAspect);
    sy = Math.round((vh - sh) / 2);
  }

  const outW = Math.min(720, sw);
  const outH = Math.round(outW / targetAspect);
  canvasEl.width = outW;
  canvasEl.height = outH;

  const ctx = canvasEl.getContext("2d");
  ctx.save();
  ctx.translate(outW, 0);
  ctx.scale(-1, 1);
  ctx.drawImage(videoEl, sx, sy, sw, sh, 0, 0, outW, outH);
  ctx.restore();

  const MAX_BYTES = 900 * 1024;
  let quality = 0.82;
  let dataUrl = canvasEl.toDataURL("image/jpeg", quality);
  while (Math.ceil((dataUrl.length - 22) * 0.75) > MAX_BYTES && quality > 0.35) {
    quality -= 0.08;
    dataUrl = canvasEl.toDataURL("image/jpeg", quality);
  }
  return dataUrl;
}

async function startCamera() {
  try {
    if (videoStream) videoStream.getTracks().forEach((t) => t.stop());
    videoStream = await navigator.mediaDevices.getUserMedia({
      video: { facingMode: "user", width: { ideal: 1080 }, height: { ideal: 1350 } }
    });
    const v = document.getElementById("cameraPreview");
    v.srcObject = videoStream;
    v.style.display = "block";
    document.getElementById("capturedImage").style.display = "none";
    document.getElementById("camPlaceholder").style.display = "none";
    document.getElementById("snapBtn").style.display = "block";
  } catch (err) {
    showCenterToast("Tidak dapat mengakses kamera: " + err.message + ". Pastikan izin kamera di browser aktif.", "Kamera Gagal", "error");
  }
}

function takeSnapshot() {
  const v = document.getElementById("cameraPreview");
  const c = document.getElementById("snapshotCanvas");
  capturedBase64 = captureMediumFormatUnder1MB(v, c);
  const img = document.getElementById("capturedImage");
  img.src = capturedBase64;
  img.style.display = "block";
  v.style.display = "none";
  document.getElementById("snapBtn").style.display = "none";
  if (videoStream) videoStream.getTracks().forEach((t) => t.stop());
}

async function submitAttendanceData(e) {
  e.preventDefault();
  const isPic = isPicUser();

  if (!isWithinOfficeRadius && !isPic) {
    return await showCenterToast("Absensi ditolak! Wajib On Site dalam radius 50m.", "Lokasi Di Luar Radius", "error");
  }
  if (!capturedBase64) {
    return await showCenterToast("Wajib ambil foto bukti terlebih dahulu!", "Foto Belum Diambil", "error");
  }

  const activeRole = getActiveUserRole() || "OPERATOR";
  const lokasiPayload =
    !isWithinOfficeRadius && isPic && !String(userLocationText).toLowerCase().includes("pic luar kantor")
      ? `PIC Luar Kantor${mapsLocationUrl ? " - " + mapsLocationUrl : ""}`
      : userLocationText;

  const btn = document.getElementById("btnSubAtt");
  btn.disabled = true;
  btn.innerText = "Mengirim...";
  try {
    const res = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({
        action: "submitAttendance",
        nama: currentUser.name,
        role: activeRole,
        statusAbsen: document.getElementById("attStatus").value,
        foto: capturedBase64,
        lokasi: lokasiPayload
      })
    });
    const json = await res.json();
    await showCenterToast(json.message, json.success ? "Presensi Berhasil" : "Presensi Gagal", json.success ? "success" : "error");
    if (json.success) closeAttendanceModal();
    if (typeof loadKpiDashboard === "function") loadKpiDashboard();
  } finally {
    btn.disabled = false;
    btn.innerText = "Kirim Presensi";
  }
}

function openCorrectionModal() {
  document.getElementById("correctionModal").style.display = "flex";
  document.getElementById("corrTanggal").valueAsDate = new Date();
}

function closeCorrectionModal() {
  document.getElementById("correctionModal").style.display = "none";
  if (corrVideoStream) {
    corrVideoStream.getTracks().forEach((t) => t.stop());
    corrVideoStream = null;
  }
  corrCapturedBase64 = null;
}

async function startCorrCamera() {
  try {
    if (corrVideoStream) corrVideoStream.getTracks().forEach((t) => t.stop());
    corrVideoStream = await navigator.mediaDevices.getUserMedia({
      video: { facingMode: "user", width: { ideal: 1080 }, height: { ideal: 1350 } }
    });
    const v = document.getElementById("corrCamPreview");
    v.srcObject = corrVideoStream;
    v.style.display = "block";
    document.getElementById("corrCapturedImg").style.display = "none";
    document.getElementById("corrCamPlaceholder").style.display = "none";
    document.getElementById("corrSnapBtn").style.display = "block";
  } catch (err) {
    showCenterToast("Tidak dapat mengakses kamera: " + err.message + ". Pastikan izin kamera di browser aktif.", "Kamera Gagal", "error");
  }
}

function takeCorrSnapshot() {
  const v = document.getElementById("corrCamPreview");
  const c = document.getElementById("corrCanvas");
  corrCapturedBase64 = captureMediumFormatUnder1MB(v, c);
  const img = document.getElementById("corrCapturedImg");
  img.src = corrCapturedBase64;
  img.style.display = "block";
  v.style.display = "none";
  document.getElementById("corrSnapBtn").style.display = "none";
  if (corrVideoStream) corrVideoStream.getTracks().forEach((t) => t.stop());
}

async function submitCorrectionData(e) {
  e.preventDefault();
  if (!corrCapturedBase64) {
    return await showCenterToast("Wajib ambil foto bukti terlebih dahulu!", "Foto Belum Diambil", "error");
  }

  const res = await fetch(API_URL, {
    method: "POST",
    body: JSON.stringify({
      action: "submitCorrection",
      nama: currentUser.name,
      tanggalRequest: document.getElementById("corrTanggal").value,
      jenisKoreksi: document.getElementById("corrJenis").value,
      jamRequest: document.getElementById("corrJam").value,
      alasan: document.getElementById("corrAlasan").value,
      foto: corrCapturedBase64
    })
  });
  const json = await res.json();
  await showCenterToast(json.message, "Pengajuan Koreksi", json.success ? "success" : "error");
  closeCorrectionModal();
}

async function loadPendingCorrections() {
  const tbody = document.getElementById("approvalTableBody");
  if (!tbody) return;
  const isPic = isPicUser();
  const res = await fetch(API_URL, { method: "POST", body: JSON.stringify({ action: "getPendingCorrections" }) });
  const json = await res.json();

  tbody.innerHTML =
    json.success && json.list.length
      ? json.list
          .map(
            (item) => `
          <tr>
            <td>${item.nama}</td>
            <td>${item.tanggal}</td>
            <td>${item.jenis}</td>
            <td>${item.jam}</td>
            <td>${item.alasan}</td>
            <td><a href="${item.foto}" target="_blank" style="color:#38bdf8;">Foto</a></td>
            <td>
              ${
                isPic
                  ? `<button class="btn btn-vermilion" style="padding:3px 8px; font-size:11px;" onclick="approveCorr(${item.rowIdx})">Accept</button>
                     <button class="btn btn-danger" style="padding:3px 8px; font-size:11px;" onclick="rejectCorr(${item.rowIdx})">Reject</button>`
                  : `<span style="font-size:11px; color:var(--text-muted);">View Only (PIC)</span>`
              }
            </td>
          </tr>`
          )
          .join("")
      : '<tr><td colspan="7" style="text-align:center; color:var(--text-muted);">Tidak ada koreksi pending.</td></tr>';
}

async function approveCorr(rowIdx) {
  if (!isPicUser()) {
    return showCenterToast("Hanya PIC yang dapat menyetujui koreksi absen.", "Akses Dibatasi", "error");
  }
  const res = await fetch(API_URL, { method: "POST", body: JSON.stringify({ action: "approveCorrection", rowIdx }) });
  const json = await res.json();
  await showCenterToast(json.message, "Approved", "success");
  loadPendingCorrections();
}

async function rejectCorr(rowIdx) {
  if (!isPicUser()) {
    return showCenterToast("Hanya PIC yang dapat menolak koreksi absen.", "Akses Dibatasi", "error");
  }
  const res = await fetch(API_URL, { method: "POST", body: JSON.stringify({ action: "rejectCorrection", rowIdx }) });
  const json = await res.json();
  await showCenterToast(json.message, "Rejected", "error");
  loadPendingCorrections();
}