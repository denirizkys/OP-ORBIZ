/* ==========================================================================
   ORBIZ OPERATOR BANDUNG — STUDIO HUB
   Authentication, Workspace Initialization, Profile, Banner & Image Cropper
   ========================================================================== */

import { renderAvatarHtml } from "./config.js";
import { postApi } from "./api.js";
import {
  store,
  setCurrentUser,
  clearSession,
  resetCropState,
  resetTransientStates
} from "./store.js";

const workspaceHooks = {
  loadKpiDashboard: null,
  loadOperatorLogbookData: null,
  showCenterToast: null
};

let cropperEventsBound = false;

/**
 * Register UI & data callbacks from app.js to keep module imports acyclic.
 * @param {{ loadKpiDashboard?: Function, loadOperatorLogbookData?: Function, showCenterToast?: Function }} hooks
 */
export function registerAuthHooks(hooks = {}) {
  Object.assign(workspaceHooks, hooks);
}

function notifyToast(message, title, type) {
  const fn = workspaceHooks.showCenterToast || window.showCenterToast;
  if (typeof fn === "function") return fn(message, title, type);
  return Promise.resolve(true);
}

function refreshKpi() {
  const fn = workspaceHooks.loadKpiDashboard || window.loadKpiDashboard;
  if (typeof fn === "function") return fn();
  return Promise.resolve();
}

function refreshLogbook(name) {
  const fn = workspaceHooks.loadOperatorLogbookData || window.loadOperatorLogbookData;
  if (typeof fn === "function") return fn(name);
  return Promise.resolve();
}

function resetAbsenCardForActiveUser(user) {
  const nameEl = document.getElementById("absenOperatorName");
  if (nameEl) {
    nameEl.textContent = String((user && user.name) || "OPERATOR").toUpperCase();
  }

  const inEl = document.getElementById("absenCheckInTime");
  const outEl = document.getElementById("absenCheckOutTime");
  const inPhotoEl = document.getElementById("absenCheckInPhoto");
  const inEmptyEl = document.getElementById("absenCheckInPhotoEmpty");
  const outPhotoEl = document.getElementById("absenCheckOutPhoto");
  const outEmptyEl = document.getElementById("absenCheckOutPhotoEmpty");

  if (inEl) inEl.textContent = "--:--";
  if (outEl) outEl.textContent = "--:--";

  if (inPhotoEl && inEmptyEl) {
    inPhotoEl.removeAttribute("src");
    inPhotoEl.style.display = "none";
    inEmptyEl.style.display = "block";
  }
  if (outPhotoEl && outEmptyEl) {
    outPhotoEl.removeAttribute("src");
    outPhotoEl.style.display = "none";
    outEmptyEl.style.display = "block";
  }

  if (typeof window.resetLiveFocusTimer === "function") {
    window.resetLiveFocusTimer();
  }
}

/**
 * Authenticate operator via backend and persist 8-hour session.
 * @param {SubmitEvent} [event]
 */
export async function handleLogin(event) {
  if (event) event.preventDefault();
  const user = document.getElementById("usernameInput").value.trim();
  const pass = document.getElementById("passwordInput").value.trim();
  const errElem = document.getElementById("loginError");
  const btn = document.getElementById("btnLoginSubmit");

  if (!user || !pass) {
    errElem.style.color = "#f87171";
    errElem.innerText = "Username & password wajib diisi!";
    return;
  }

  btn.disabled = true;
  btn.innerText = "Memverifikasi...";
  errElem.style.color = "#7dd3fc";
  errElem.innerText = "Memproses login...";

  try {
    const res = await postApi("login", { username: user, password: pass });
    if (res.success) {
      errElem.innerText = "";
      resetTransientStates();
      setCurrentUser(res, true);
      initUserWorkspace();
    } else {
      errElem.style.color = "#f87171";
      errElem.innerText = res.message || "Autentikasi gagal.";
    }
  } catch (err) {
    errElem.style.color = "#f87171";
    errElem.innerText = "Gagal terhubung: " + (err?.message || "Unknown error");
  } finally {
    btn.disabled = false;
    btn.innerText = "Masuk ke Konsol";
  }
}

export function switchAuthMode(mode = "login") {
  const loginForm = document.getElementById("loginForm");
  const regForm = document.getElementById("registerForm");
  const recForm = document.getElementById("recoveryForm");
  const errElem = document.getElementById("loginError");
  if (errElem) errElem.innerText = "";

  if (loginForm) loginForm.classList.toggle("is-hidden", mode !== "login");
  if (regForm) regForm.classList.toggle("is-hidden", mode !== "register");
  if (recForm) recForm.classList.toggle("is-hidden", mode !== "recover");
}

export async function handleRegister(event) {
  if (event) event.preventDefault();
  const nama = document.getElementById("regNameInput")?.value.trim() || "";
  const username = document.getElementById("regUsernameInput")?.value.trim() || "";
  const password = document.getElementById("regPasswordInput")?.value.trim() || "";
  const recoveryCode = document.getElementById("regRecoveryInput")?.value.trim() || "";
  const role = document.getElementById("regRoleSelect")?.value || "OPERATOR";
  const errElem = document.getElementById("loginError");
  const btn = document.getElementById("btnRegisterSubmit");

  if (!nama || username.length < 3 || password.length < 4 || recoveryCode.length < 3) {
    if (errElem) {
      errElem.style.color = "#f87171";
      errElem.innerText = "Lengkapi nama, username (min 3), password (min 4), dan kode pemulihan (min 3).";
    }
    return;
  }

  if (btn) {
    btn.disabled = true;
    btn.innerText = "Mendaftarkan...";
  }
  try {
    const res = await postApi("registerAccount", { nama, username, password, recoveryCode, role });
    if (errElem) {
      errElem.style.color = res.success ? "#16a34a" : "#f87171";
      errElem.innerText = res.message || (res.success ? "Akun berhasil dibuat." : "Gagal mendaftar.");
    }
    if (res.success) {
      const uIn = document.getElementById("usernameInput");
      if (uIn) uIn.value = username;
      document.getElementById("registerForm")?.reset();
      switchAuthMode("login");
      if (errElem) {
        errElem.style.color = "#16a34a";
        errElem.innerText = res.message;
      }
    }
  } catch (err) {
    if (errElem) {
      errElem.style.color = "#f87171";
      errElem.innerText = "Gagal terhubung: " + (err?.message || "Unknown error");
    }
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.innerText = "Buat Akun";
    }
  }
}

export async function handleRecoverPassword(event) {
  if (event) event.preventDefault();
  const username = document.getElementById("recUsernameInput")?.value.trim() || "";
  const recoveryCode = document.getElementById("recCodeInput")?.value.trim() || "";
  const newPassword = document.getElementById("recNewPasswordInput")?.value.trim() || "";
  const errElem = document.getElementById("loginError");
  const btn = document.getElementById("btnRecoverSubmit");

  if (!username || !recoveryCode || newPassword.length < 4) {
    if (errElem) {
      errElem.style.color = "#f87171";
      errElem.innerText = "Isi username, kode pemulihan/nama, dan password baru (min 4 karakter).";
    }
    return;
  }

  if (btn) {
    btn.disabled = true;
    btn.innerText = "Memproses...";
  }
  try {
    const res = await postApi("recoverPassword", { username, recoveryCode, newPassword });
    if (errElem) {
      errElem.style.color = res.success ? "#16a34a" : "#f87171";
      errElem.innerText = res.message || (res.success ? "Password diperbarui." : "Gagal reset password.");
    }
    if (res.success) {
      const uIn = document.getElementById("usernameInput");
      if (uIn) uIn.value = username;
      document.getElementById("recoveryForm")?.reset();
      switchAuthMode("login");
      if (errElem) {
        errElem.style.color = "#16a34a";
        errElem.innerText = res.message;
      }
    }
  } catch (err) {
    if (errElem) {
      errElem.style.color = "#f87171";
      errElem.innerText = "Gagal terhubung: " + (err?.message || "Unknown error");
    }
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.innerText = "Reset Password";
    }
  }
}

/**
 * Reveal workspace shell and configure role-based cards & navigation items.
 */
export function initUserWorkspace() {
  const user = store.currentUser;
  if (!user) return;

  resetAbsenCardForActiveUser(user);

  const loginSection = document.getElementById("loginSection");
  const dashboardSection = document.getElementById("dashboardSection");
  if (loginSection) loginSection.style.display = "none";
  if (dashboardSection) {
    dashboardSection.classList.remove("is-hidden");
    dashboardSection.style.display = "";
  }

  const welcomeEl = document.getElementById("welcomeText");
  if (welcomeEl) welcomeEl.innerText = "Halo, " + user.name + "!";

  const headerAvatarEl = document.getElementById("headerAvatarContainer");
  if (headerAvatarEl) {
    headerAvatarEl.innerHTML = renderAvatarHtml(user.name, user.photoUrl, "avatar-lg");
  }

  const sidebarAvatarEl = document.getElementById("sidebarAvatarContainer");
  if (sidebarAvatarEl) {
    sidebarAvatarEl.innerHTML = renderAvatarHtml(user.name, user.photoUrl, "avatar-sm");
  }

  const topbarAvatarEl = document.getElementById("topbarAvatarContainer");
  if (topbarAvatarEl) {
    topbarAvatarEl.innerHTML = renderAvatarHtml(user.name, user.photoUrl, "avatar-sm");
  }

  const role = String(user.role || "OPERATOR").toUpperCase();
  const roleBadgeEl = document.getElementById("roleBadgeText");
  if (roleBadgeEl) roleBadgeEl.innerText = "ROLE: " + role;

  const sidebarUserName = document.getElementById("sidebarUserName");
  if (sidebarUserName) sidebarUserName.innerText = user.name || "Operator";

  const sidebarUserRole = document.getElementById("sidebarUserRole");
  if (sidebarUserRole) sidebarUserRole.innerText = role;

  const rpgDeck = document.getElementById("rpgQuestDeck");
  if (rpgDeck) rpgDeck.style.display = "block";

  const xpHeaderBadge = document.getElementById("xpHeaderBadge");
  if (xpHeaderBadge) {
    xpHeaderBadge.innerText =
      role === "PIC"
        ? "GAME MASTER"
        : `${Number(user.totalXP || 0).toLocaleString("id-ID")} POIN`;
  }

  // PRD RBA: Semua role dapat mengakses seluruh fitur operasional kecuali PIC Control System
  const allRoles = ["OPERATOR", "MOD", "MONITORING", "PIC"];
  const cardOp = document.getElementById("cardRoleOperator");
  const cardMod = document.getElementById("cardRoleMOD");
  const cardMon = document.getElementById("cardRoleMonitoring");
  const cardSched = document.getElementById("sharedScheduleUploadCard");
  const picSection = document.getElementById("picApprovalSection");

  const hasAccess = allRoles.includes(role);
  if (cardOp) cardOp.style.display = hasAccess ? "block" : "none";
  if (cardMod) cardMod.style.display = hasAccess ? "block" : "none";
  if (cardMon) cardMon.style.display = hasAccess ? "block" : "none";
  if (cardSched) cardSched.style.display = hasAccess ? "block" : "none";

  document.querySelectorAll("[data-roles]").forEach((el) => {
    const allowed = String(el.getAttribute("data-roles") || "")
      .split(",")
      .map((r) => r.trim().toUpperCase())
      .filter(Boolean);
    el.style.display = allowed.length === 0 || allowed.includes(role) ? "" : "none";
  });

  if (picSection) {
    if (role === "PIC") {
      picSection.style.display = "block";
      if (typeof window.loadPendingCorrections === "function") {
        window.loadPendingCorrections();
      }
    } else {
      picSection.style.display = "none";
    }
  }

  refreshKpi();
  refreshLogbook(user.name);
}

/**
 * Clear session & transient buffers, then reload console back to login screen.
 */
export function handleLogout() {
  if (typeof window.resetLiveFocusTimer === "function") {
    window.resetLiveFocusTimer();
  }
  resetTransientStates();
  clearSession();
  location.reload();
}

/* ==========================================================================
   PROFILE MODAL, BANNER MEDIA MENU & LIGHTBOX
   ========================================================================== */

export function syncProfileHeroMedia() {
  const user = store.currentUser;
  if (!user) return;

  const previewAvatar = document.getElementById("profPreviewAvatar");
  if (previewAvatar) {
    previewAvatar.innerHTML = renderAvatarHtml(user.name, user.photoUrl, "avatar-xl");
  }

  const bannerImg = document.getElementById("profBannerImg");
  const btnViewBanner = document.getElementById("btnViewBannerItem");
  const btnViewAvatar = document.getElementById("btnViewAvatarItem");

  if (bannerImg) {
    if (user.bannerUrl) {
      bannerImg.src = user.bannerUrl;
      bannerImg.style.display = "block";
      if (btnViewBanner) btnViewBanner.style.display = "flex";
    } else {
      bannerImg.src = "";
      bannerImg.style.display = "none";
      if (btnViewBanner) btnViewBanner.style.display = "none";
    }
  }

  if (btnViewAvatar) {
    btnViewAvatar.style.display = user.photoUrl ? "flex" : "none";
  }
}

export function openProfileModal() {
  const user = store.currentUser;
  if (!user) return;

  closeAllMediaMenus();
  const profAlert = document.getElementById("profAlert");
  if (profAlert) profAlert.style.display = "none";

  const role = String(user.role || "OPERATOR").toUpperCase();
  const nameEl = document.getElementById("profUserName");
  const roleEl = document.getElementById("profUserRole");
  if (nameEl) nameEl.innerText = user.name;
  if (roleEl) roleEl.innerText = `ROLE: ${role}`;
  syncProfileHeroMedia();

  const kpi = store.kpiCache;
  const prog = (kpi && kpi.progress) || {};
  const xp = Number((kpi && kpi.totalXP) ?? user.totalXP ?? 0);
  const lb = Array.isArray(kpi?.leaderboard) ? kpi.leaderboard : [];
  const rankIdx = lb.findIndex((item) => String(item.name || "").trim().toLowerCase() === String(user.name || "").trim().toLowerCase());
  const rankLabel = rankIdx >= 0 ? `#${rankIdx + 1} / ${lb.length}` : "-";
  const actTitle =
    role === "OPERATOR"
      ? "RUNNING BULAN INI"
      : role === "MOD"
        ? "SHIFT REPORT BULAN INI"
        : "QC / ARSIP BULAN INI";
  const actVal =
    role === "OPERATOR"
      ? `${prog.monthRunningCount || 0} Sesi (${prog.monthCleanCount || 0} Clean)`
      : role === "MOD"
        ? `${prog.monthModCount || 0} Laporan`
        : `${prog.monthMonCount || 0} Aktivitas`;

  const statsGrid = document.getElementById("profStatsGrid");
  if (statsGrid) {
    statsGrid.innerHTML = `
      <div class="points-stat-box">
        <div class="points-stat-label">RANKING SAAT INI</div>
        <div class="points-stat-val" style="color: #4f46e5;">${rankLabel}</div>
      </div>
      <div class="points-stat-box">
        <div class="points-stat-label">TOTAL POIN BULAN INI</div>
        <div class="points-stat-val" style="color: #fbbf24;">${xp.toLocaleString("id-ID")} XP</div>
      </div>
      <div class="points-stat-box">
        <div class="points-stat-label">${actTitle}</div>
        <div class="points-stat-val" style="color: #38bdf8;">${actVal}</div>
      </div>
    `;
  }

  const modal = document.getElementById("profileModal");
  if (modal) modal.style.display = "flex";
}

export function closeProfileModal() {
  closeAllMediaMenus();
  const modal = document.getElementById("profileModal");
  if (modal) modal.style.display = "none";
}

export function closeAllMediaMenus(e) {
  if (
    e &&
    e.target &&
    (e.target.closest(".btn-banner-menu") ||
      e.target.closest(".btn-avatar-menu") ||
      e.target.closest(".media-action-popover"))
  ) {
    return;
  }
  document.querySelectorAll(".media-action-popover").forEach((el) => el.classList.remove("open"));
}

export function toggleMediaMenu(event, menuId) {
  event.stopPropagation();
  const target = document.getElementById(menuId);
  if (!target) return;
  const wasOpen = target.classList.contains("open");
  document.querySelectorAll(".media-action-popover").forEach((el) => el.classList.remove("open"));
  if (!wasOpen) target.classList.add("open");
}

export function triggerMediaPicker(mediaType) {
  closeAllMediaMenus();
  const inputId = mediaType === "banner" ? "profBannerFileInput" : "profAvatarFileInput";
  const inp = document.getElementById(inputId);
  if (!inp) return;
  inp.value = "";
  inp.click();
}

export function openMediaLightbox(mediaTypeOrSrc, customTitle) {
  const user = store.currentUser;
  closeAllMediaMenus();

  let url = "";
  let title = customTitle || "Preview";

  if (mediaTypeOrSrc === "banner" || mediaTypeOrSrc === "avatar") {
    if (!user) return;
    url = mediaTypeOrSrc === "banner" ? user.bannerUrl : user.photoUrl;
    title =
      mediaTypeOrSrc === "banner"
        ? `Banner Profil — ${user.name}`
        : `Foto Profil — ${user.name}`;
  } else {
    url = String(mediaTypeOrSrc || "");
  }

  if (!url) return;

  const hiResUrl = url.replace(/=s\d+(-c)?$/, "=s1000");
  document.getElementById("lightboxTitle").innerText = title;
  document.getElementById("lightboxPreviewImg").src = hiResUrl;
  document.getElementById("mediaLightboxModal").style.display = "flex";
}

export function closeMediaLightbox() {
  document.getElementById("mediaLightboxModal").style.display = "none";
  document.getElementById("lightboxPreviewImg").src = "";
}

/* ==========================================================================
   INTERACTIVE IMAGE CROPPER (DRAG, ZOOM SLIDER, +/- BUTTONS, WHEEL, PINCH)
   ========================================================================== */

export function onSelectMediaFile(input, mediaType) {
  if (!input.files || !input.files[0]) return;
  const file = input.files[0];
  const reader = new FileReader();
  reader.onload = function (e) {
    const img = new Image();
    img.onload = function () {
      openImageCropper(img, mediaType);
    };
    img.src = e.target.result;
  };
  reader.readAsDataURL(file);
  input.value = "";
}

function getCropViewportRect(stageW, stageH, mediaType) {
  if (mediaType === "banner") {
    const boxW = Math.min(stageW - 28, 370);
    const boxH = Math.round(boxW * (5 / 16));
    return { x: (stageW - boxW) / 2, y: (stageH - boxH) / 2, w: boxW, h: boxH };
  }
  const boxSize = Math.min(stageW - 48, stageH - 36, 196);
  return { x: (stageW - boxSize) / 2, y: (stageH - boxSize) / 2, w: boxSize, h: boxSize };
}

function clampCropOffsets(stageW, stageH) {
  const crop = store.crop;
  if (!crop.img) return;
  const rect = getCropViewportRect(stageW, stageH, crop.type);
  const drawnW = crop.img.width * crop.scale;
  const drawnH = crop.img.height * crop.scale;
  const maxOffsetX = Math.max(0, (drawnW - rect.w) / 2);
  const maxOffsetY = Math.max(0, (drawnH - rect.h) / 2);
  crop.offsetX = Math.max(-maxOffsetX, Math.min(maxOffsetX, crop.offsetX));
  crop.offsetY = Math.max(-maxOffsetY, Math.min(maxOffsetY, crop.offsetY));
}

export function renderCropperCanvas() {
  const wrap = document.getElementById("cropperStageWrap");
  const canvas = document.getElementById("cropperCanvas");
  const crop = store.crop;
  if (!wrap || !canvas || !crop.img) return;

  const dpr = window.devicePixelRatio || 1;
  const stageW = wrap.clientWidth || 390;
  const stageH = wrap.clientHeight || 250;
  if (canvas.width !== Math.round(stageW * dpr) || canvas.height !== Math.round(stageH * dpr)) {
    canvas.width = Math.round(stageW * dpr);
    canvas.height = Math.round(stageH * dpr);
  }

  const ctx = canvas.getContext("2d");
  ctx.save();
  ctx.scale(dpr, dpr);
  ctx.clearRect(0, 0, stageW, stageH);

  clampCropOffsets(stageW, stageH);

  const drawnW = crop.img.width * crop.scale;
  const drawnH = crop.img.height * crop.scale;
  const imgX = (stageW - drawnW) / 2 + crop.offsetX;
  const imgY = (stageH - drawnH) / 2 + crop.offsetY;

  ctx.drawImage(crop.img, imgX, imgY, drawnW, drawnH);

  const rect = getCropViewportRect(stageW, stageH, crop.type);
  ctx.fillStyle = "rgba(5, 8, 15, 0.68)";
  ctx.beginPath();
  ctx.rect(0, 0, stageW, stageH);
  if (crop.type === "avatar") {
    ctx.arc(rect.x + rect.w / 2, rect.y + rect.h / 2, rect.w / 2, 0, Math.PI * 2, true);
  } else {
    ctx.rect(rect.x + rect.w, rect.y, -rect.w, rect.h);
  }
  ctx.fill();

  ctx.strokeStyle = "#38bdf8";
  ctx.lineWidth = 2;
  if (crop.type === "avatar") {
    ctx.beginPath();
    ctx.arc(rect.x + rect.w / 2, rect.y + rect.h / 2, rect.w / 2, 0, Math.PI * 2);
    ctx.stroke();
  } else {
    ctx.strokeRect(rect.x, rect.y, rect.w, rect.h);
  }

  ctx.restore();
}

export function openImageCropper(img, mediaType) {
  bindInteractiveCropperEvents();
  const crop = store.crop;
  crop.type = mediaType;
  crop.img = img;
  crop.offsetX = 0;
  crop.offsetY = 0;

  document.getElementById("cropperModalTitle").innerText =
    mediaType === "banner" ? "Crop Banner Profil (16:5)" : "Crop Foto Profil (1:1)";
  document.getElementById("imageCropperModal").style.display = "flex";

  requestAnimationFrame(() => {
    const wrap = document.getElementById("cropperStageWrap");
    const stageW = wrap.clientWidth || 390;
    const stageH = wrap.clientHeight || 250;
    const rect = getCropViewportRect(stageW, stageH, mediaType);

    const coverScale = Math.max(rect.w / img.width, rect.h / img.height);
    crop.minScale = coverScale;
    crop.scale = coverScale;

    const slider = document.getElementById("cropZoomSlider");
    slider.min = coverScale.toFixed(4);
    slider.max = (coverScale * 3.5).toFixed(4);
    slider.step = (coverScale * 0.01).toFixed(5);
    slider.value = coverScale.toFixed(4);
    const zoomPct = document.getElementById("cropZoomPercent");
    if (zoomPct) zoomPct.innerText = "100%";

    renderCropperCanvas();
  });
}

export function closeImageCropper() {
  document.getElementById("imageCropperModal").style.display = "none";
  resetCropState();
}

export function setCropZoom(newScale) {
  const crop = store.crop;
  if (!crop.img) return;
  const maxScale = crop.minScale * 3.5;
  crop.scale = Math.max(crop.minScale, Math.min(maxScale, newScale));
  const slider = document.getElementById("cropZoomSlider");
  if (slider) slider.value = crop.scale;
  const pct = Math.round((crop.scale / crop.minScale) * 100);
  const pctEl = document.getElementById("cropZoomPercent");
  if (pctEl) pctEl.innerText = pct + "%";
  renderCropperCanvas();
}

export function nudgeCropZoom(factorDelta) {
  const crop = store.crop;
  if (!crop.img) return;
  setCropZoom(crop.scale + crop.minScale * factorDelta);
}

export function bindInteractiveCropperEvents() {
  if (cropperEventsBound) return;
  const wrap = document.getElementById("cropperStageWrap");
  if (!wrap) return;
  cropperEventsBound = true;

  wrap.addEventListener("mousedown", (e) => {
    const crop = store.crop;
    if (!crop.img) return;
    crop.isDragging = true;
    crop.dragStartX = e.clientX - crop.offsetX;
    crop.dragStartY = e.clientY - crop.offsetY;
  });

  window.addEventListener("mousemove", (e) => {
    const crop = store.crop;
    if (!crop.isDragging || !crop.img) return;
    crop.offsetX = e.clientX - crop.dragStartX;
    crop.offsetY = e.clientY - crop.dragStartY;
    renderCropperCanvas();
  });

  window.addEventListener("mouseup", () => {
    store.crop.isDragging = false;
  });

  wrap.addEventListener(
    "wheel",
    (e) => {
      const crop = store.crop;
      if (!crop.img) return;
      e.preventDefault();
      const step = crop.minScale * (e.deltaY < 0 ? 0.1 : -0.1);
      setCropZoom(crop.scale + step);
    },
    { passive: false }
  );

  wrap.addEventListener(
    "touchstart",
    (e) => {
      const crop = store.crop;
      if (!crop.img) return;
      if (e.touches.length === 1) {
        crop.isDragging = true;
        crop.dragStartX = e.touches[0].clientX - crop.offsetX;
        crop.dragStartY = e.touches[0].clientY - crop.offsetY;
      } else if (e.touches.length === 2) {
        crop.isDragging = false;
        const dx = e.touches[0].clientX - e.touches[1].clientX;
        const dy = e.touches[0].clientY - e.touches[1].clientY;
        crop.pinchStartDist = Math.hypot(dx, dy);
        crop.pinchStartScale = crop.scale;
      }
    },
    { passive: true }
  );

  wrap.addEventListener(
    "touchmove",
    (e) => {
      const crop = store.crop;
      if (!crop.img) return;
      e.preventDefault();
      if (e.touches.length === 1 && crop.isDragging) {
        crop.offsetX = e.touches[0].clientX - crop.dragStartX;
        crop.offsetY = e.touches[0].clientY - crop.dragStartY;
        renderCropperCanvas();
      } else if (e.touches.length === 2 && crop.pinchStartDist > 0) {
        const dx = e.touches[0].clientX - e.touches[1].clientX;
        const dy = e.touches[0].clientY - e.touches[1].clientY;
        const dist = Math.hypot(dx, dy);
        setCropZoom(crop.pinchStartScale * (dist / crop.pinchStartDist));
      }
    },
    { passive: false }
  );

  wrap.addEventListener("touchend", () => {
    store.crop.isDragging = false;
    store.crop.pinchStartDist = 0;
  });
}

export async function confirmAndUploadCroppedMedia() {
  const crop = store.crop;
  const user = store.currentUser;
  if (!crop.img || !user) return;

  const wrap = document.getElementById("cropperStageWrap");
  const stageW = wrap.clientWidth || 390;
  const stageH = wrap.clientHeight || 250;
  const rect = getCropViewportRect(stageW, stageH, crop.type);

  const drawnW = crop.img.width * crop.scale;
  const drawnH = crop.img.height * crop.scale;
  const imgX = (stageW - drawnW) / 2 + crop.offsetX;
  const imgY = (stageH - drawnH) / 2 + crop.offsetY;

  const sx = (rect.x - imgX) / crop.scale;
  const sy = (rect.y - imgY) / crop.scale;
  const sw = rect.w / crop.scale;
  const sh = rect.h / crop.scale;

  const outCanvas = document.createElement("canvas");
  if (crop.type === "banner") {
    outCanvas.width = 960;
    outCanvas.height = 300;
  } else {
    outCanvas.width = 360;
    outCanvas.height = 360;
  }
  const outCtx = outCanvas.getContext("2d");
  outCtx.drawImage(crop.img, sx, sy, sw, sh, 0, 0, outCanvas.width, outCanvas.height);

  const croppedBase64 = outCanvas.toDataURL("image/jpeg", 0.88);
  const mediaType = crop.type;

  const btn = document.getElementById("btnConfirmCropUpload");
  btn.disabled = true;
  btn.innerText = "Menyimpan...";

  try {
    const json = await postApi("uploadProfilePhoto", {
      mediaType,
      name: user.name,
      photoBase64: croppedBase64
    });

    if (json.success) {
      if (mediaType === "banner") {
        user.bannerUrl = json.bannerUrl || json.photoUrl;
      } else {
        user.photoUrl = json.photoUrl;
        const headerAvatar = document.getElementById("headerAvatarContainer");
        if (headerAvatar) {
          headerAvatar.innerHTML = renderAvatarHtml(user.name, user.photoUrl, "avatar-lg");
        }
        const sidebarAvatar = document.getElementById("sidebarAvatarContainer");
        if (sidebarAvatar) {
          sidebarAvatar.innerHTML = renderAvatarHtml(user.name, user.photoUrl, "avatar-sm");
        }
        const topbarAvatar = document.getElementById("topbarAvatarContainer");
        if (topbarAvatar) {
          topbarAvatar.innerHTML = renderAvatarHtml(user.name, user.photoUrl, "avatar-sm");
        }
      }

      setCurrentUser(user, false);
      syncProfileHeroMedia();
      closeImageCropper();
      await notifyToast(
        json.message,
        mediaType === "banner" ? "Banner Diperbarui" : "Foto Profil Diperbarui",
        "success"
      );
      refreshKpi();
    } else {
      await notifyToast(json.message || "Gagal menyimpan foto.", "Gagal Menyimpan", "error");
    }
  } catch (err) {
    await notifyToast("Gagal mengunggah gambar: " + (err?.message || "Error"), "Error Koneksi", "error");
  } finally {
    btn.disabled = false;
    btn.innerText = "Simpan";
  }
}