/* ==========================================================================
   ORBIZ OPERATOR BANDUNG — STUDIO HUB
   Application Entrypoint: Custom Selects, KPI Dashboard, Alert Dock,
   Logbook & Export, Dialogs, and Operate Shell Navigation
   ========================================================================== */

import {
  API_URL,
  EARLY_OPEN_HOURS,
  DEFAULT_BRANDS,
  OFFICE_LAT,
  OFFICE_LON,
  MAX_RADIUS_METERS,
  renderAvatarHtml,
  parseSlotHours
} from "./config.js";
import { postApi } from "./api.js";
import {
  store,
  restoreSession,
  setCurrentUser,
  setKpiCache,
  setCachedLogbookRows
} from "./store.js";
import {
  registerAuthHooks,
  handleLogin,
  switchAuthMode,
  handleRegister,
  handleRecoverPassword,
  initUserWorkspace,
  handleLogout,
  openProfileModal,
  closeProfileModal,
  closeAllMediaMenus,
  toggleMediaMenu,
  triggerMediaPicker,
  openMediaLightbox,
  closeMediaLightbox,
  onSelectMediaFile,
  openImageCropper,
  closeImageCropper,
  setCropZoom,
  nudgeCropZoom,
  bindInteractiveCropperEvents,
  confirmAndUploadCroppedMedia
} from "./auth.js";

const SIDEBAR_STORAGE_KEY = "orbiz_sidebar_collapsed";

/* ==========================================================================
   ROLE & GEOFENCE HELPERS (PIC ALLOWED OUTSIDE OFFICE RADIUS)
   ========================================================================== */

export function isPicRole(user = store.currentUser) {
  return String((user && user.role) || "").trim().toUpperCase() === "PIC";
}

export function canPerformAttendance(isWithinOfficeRadius, user = store.currentUser) {
  if (isPicRole(user)) return true;
  return Boolean(isWithinOfficeRadius);
}

export function buildAttendanceLocationPayload(lat, lon, isWithinOfficeRadius, user = store.currentUser) {
  const hasCoords =
    typeof lat === "number" &&
    typeof lon === "number" &&
    !Number.isNaN(lat) &&
    !Number.isNaN(lon);
  const mapsUrl = hasCoords ? `https://www.google.com/maps?q=${lat},${lon}` : "";

  if (isWithinOfficeRadius) {
    return mapsUrl ? `On Site - Dalam Kantor - ${mapsUrl}` : "On Site - Dalam Kantor";
  }

  if (isPicRole(user)) {
    return mapsUrl
      ? `PIC Luar Kantor - Di Luar Radius - ${mapsUrl}`
      : "PIC Luar Kantor - Di Luar Radius";
  }

  return mapsUrl
    ? `Luar Kantor - Di Luar Radius - ${mapsUrl}`
    : "Luar Kantor - Di Luar Radius";
}

/* ==========================================================================
   CUSTOM SELECT SYNC
   ========================================================================== */

export function syncCustomSelect(selectEl) {
  if (!selectEl || selectEl.tagName !== "SELECT") return;
  let wrap =
    selectEl.parentElement && selectEl.parentElement.classList.contains("orbiz-select-wrap")
      ? selectEl.parentElement
      : null;

  if (!wrap) {
    wrap = document.createElement("div");
    wrap.className = "orbiz-select-wrap";
    if (selectEl.style.flex) wrap.style.flex = selectEl.style.flex;
    if (selectEl.style.minWidth) wrap.style.minWidth = selectEl.style.minWidth;
    if (String(selectEl.getAttribute("style") || "").includes("239, 68, 68")) {
      wrap.classList.add("danger-select");
    }
    selectEl.parentNode.insertBefore(wrap, selectEl);
    wrap.appendChild(selectEl);
    selectEl.classList.add("native-select-hidden");

    const trigger = document.createElement("button");
    trigger.type = "button";
    trigger.className = "orbiz-select-trigger";
    trigger.innerHTML = `<span class="orbiz-select-label"></span><svg class="orbiz-select-arrow" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"></polyline></svg>`;
    wrap.appendChild(trigger);

    const menu = document.createElement("div");
    menu.className = "orbiz-select-menu";
    wrap.appendChild(menu);

    trigger.addEventListener("click", function (e) {
      e.stopPropagation();
      const wasOpen = wrap.classList.contains("open");
      document.querySelectorAll(".orbiz-select-wrap.open").forEach((w) => {
        w.classList.remove("open");
        w.classList.remove("drop-up");
      });
      document
        .querySelectorAll(".bento-card.dropdown-active")
        .forEach((c) => c.classList.remove("dropdown-active"));

      if (!wasOpen) {
        const rect = trigger.getBoundingClientRect();
        const spaceBelow = window.innerHeight - rect.bottom;
        if (spaceBelow < 245 && rect.top > 245) {
          wrap.classList.add("drop-up");
        }
        wrap.classList.add("open");
        const parentCard = wrap.closest(".bento-card");
        if (parentCard) parentCard.classList.add("dropdown-active");
        const activeOpt = menu.querySelector(".orbiz-select-option.selected");
        if (activeOpt) activeOpt.scrollIntoView({ block: "nearest" });
      }
    });

    selectEl.addEventListener("change", function () {
      syncCustomSelect(selectEl);
    });
  }

  const labelEl = wrap.querySelector(".orbiz-select-label");
  const menuEl = wrap.querySelector(".orbiz-select-menu");
  const selectedOpt = selectEl.options[selectEl.selectedIndex];
  labelEl.textContent = selectedOpt ? selectedOpt.text : "-- Pilih --";

  menuEl.innerHTML = "";
  Array.from(selectEl.children).forEach((child) => {
    if (child.tagName === "OPTGROUP") {
      const grp = document.createElement("div");
      grp.className = "orbiz-select-group-label";
      grp.textContent = child.label;
      menuEl.appendChild(grp);
      Array.from(child.children).forEach((opt) => appendCustomOption(menuEl, selectEl, wrap, opt));
    } else if (child.tagName === "OPTION") {
      appendCustomOption(menuEl, selectEl, wrap, child);
    }
  });
}

function appendCustomOption(menuEl, selectEl, wrap, opt) {
  const item = document.createElement("div");
  item.className = "orbiz-select-option";
  if (opt.disabled) item.classList.add("disabled");
  if (opt.selected) item.classList.add("selected");
  item.textContent = opt.text;
  item.addEventListener("click", function (e) {
    e.stopPropagation();
    if (opt.disabled) return;
    selectEl.value = opt.value;
    wrap.classList.remove("open");
    syncCustomSelect(selectEl);
    selectEl.dispatchEvent(new Event("change", { bubbles: true }));
  });
  menuEl.appendChild(item);
}

export function initAllCustomSelects(root = document) {
  root.querySelectorAll("select").forEach((sel) => syncCustomSelect(sel));
}

const pendingSelectSyncs = new Set();
let selectSyncRafId = 0;

function scheduleCustomSelectSync(selectEl) {
  if (!selectEl || selectEl.tagName !== "SELECT") return;
  pendingSelectSyncs.add(selectEl);
  if (selectSyncRafId) return;
  selectSyncRafId = window.requestAnimationFrame(() => {
    selectSyncRafId = 0;
    pendingSelectSyncs.forEach((el) => syncCustomSelect(el));
    pendingSelectSyncs.clear();
  });
}

const selectObserver = new MutationObserver((mutations) => {
  mutations.forEach((m) => {
    if (m.target && m.target.tagName === "SELECT") {
      scheduleCustomSelectSync(m.target);
      return;
    }
    if (m.target && m.target.closest && m.target.closest(".orbiz-select-menu")) {
      return;
    }
    m.addedNodes.forEach((node) => {
      if (node.nodeType !== 1) return;
      if (node.tagName === "SELECT") {
        scheduleCustomSelectSync(node);
      } else if (node.firstElementChild && node.querySelectorAll) {
        node.querySelectorAll("select").forEach((s) => scheduleCustomSelectSync(s));
      }
    });
  });
});

document.addEventListener("click", function () {
  document.querySelectorAll(".orbiz-select-wrap.open").forEach((w) => {
    w.classList.remove("open");
    w.classList.remove("drop-up");
  });
  document
    .querySelectorAll(".bento-card.dropdown-active")
    .forEach((c) => c.classList.remove("dropdown-active"));
});

/* ==========================================================================
   ALERT DOCK & KPI DASHBOARD
   ========================================================================== */

export function renderDynamicAlertDock(json, role) {
  const dock = document.getElementById("dynamicAlertDock");
  if (!dock) return;
  let html = "";

  const alerts = json.activeQcAlerts || [];
  if (alerts.length > 0 && role !== "MONITORING") {
    html += alerts
      .map(
        (al) => `
      <div class="ops-alert-banner danger">
        <div style="flex: 1;">
          <div style="font-family: var(--font-mono); font-size: 11px; font-weight: 600; color: #b91c1c;">QC ALERT LIVE (${al.time}) &bull; DILAPORKAN ${String(al.reporter || "").toUpperCase()}</div>
          <div style="margin-top: 2px;"><strong>${al.brand}</strong> (${al.sesi}): ${al.issue}</div>
        </div>
        <button class="btn btn-vermilion" style="padding: 6px 12px; font-size: 11.5px; white-space: nowrap;" onclick="handleResolveQcAlert(${al.rowIdx}, ${al.alertIdx})">Sudah Diperbaiki</button>
      </div>
    `
      )
      .join("");
  }

  if (role === "PIC" || role === "MOD") {
    if (!json.hasTodaySchedule) {
      html += `
        <div class="ops-alert-banner danger">
          <div>
            <div style="font-family: var(--font-mono); font-size: 11px; font-weight: 600; color: #b91c1c;">JADWAL LIVE HARI INI BELUM DI-IMPORT</div>
            <div>Sistem berjalan di mode fallback standar (1:5). Segera import jadwal Excel hari ini agar auto-scaling misi aktif.</div>
          </div>
        </div>
      `;
    } else if (new Date().getHours() >= 18 && !json.hasTomorrowSchedule) {
      html += `
        <div class="ops-alert-banner warning">
          <div>
            <div style="font-family: var(--font-mono); font-size: 11px; font-weight: 600; color: #b45309;">PENGINGAT H-1: JADWAL BESOK BELUM DI-IMPORT</div>
            <div>Sudah melewati pukul 18:00 dan jadwal sesi untuk besok belum tersedia di database.</div>
          </div>
        </div>
      `;
    }
  }

  const rivals = Array.isArray(json.rivalChallenges) ? json.rivalChallenges : [];
  const activeUserName = String((store.currentUser && store.currentUser.name) || "").trim().toLowerCase();
  const visibleRivals = rivals.filter((c) => {
    if (role === "PIC") return true;
    const ch = String(c.challenger || "").trim().toLowerCase();
    const op = String(c.opponent || "").trim().toLowerCase();
    return ch === activeUserName || op === activeUserName;
  });
  if (visibleRivals.length > 0) {
    html += visibleRivals
      .slice(0, 2)
      .map((c) => {
        const isDone = c.status === "ANNOUNCED";
        return `
        <div class="ops-alert-banner ${isDone ? "" : "warning"}" style="${isDone ? "background:#f0fdf4;border-color:#bbf7d0;" : ""}">
          <div>
            <div style="font-family: var(--font-mono); font-size: 11px; font-weight: 700; color: ${isDone ? "#15803d" : "#b45309"};">
              1V1 RIVAL CHALLENGE &bull; ${isDone ? "HASIL DIUMUMKAN" : "AKTIF S/D " + c.endDate}
            </div>
            <div style="margin-top: 2px;">
              <strong>${c.challenger}</strong> (${c.challengerScore} ${c.metric}) vs <strong>${c.opponent}</strong> (${c.opponentScore} ${c.metric})
              ${isDone ? ` &mdash; Pemenang: <strong>${c.winner}</strong>` : ""}
            </div>
          </div>
        </div>`;
      })
      .join("");
  }

  dock.innerHTML = html;
}

export async function loadKpiDashboard() {
  const user = store.currentUser;
  if (!user) return;

  try {
    const json = await postApi("getKpiDashboard", { name: user.name });
    if (!json.success) return;
    json.userName = user.name;
    setKpiCache(json);

    let userChanged = false;
    if (json.photoUrl && json.photoUrl !== user.photoUrl) {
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
      userChanged = true;
    }
    if (json.bannerUrl && json.bannerUrl !== user.bannerUrl) {
      user.bannerUrl = json.bannerUrl;
      userChanged = true;
    }
    if (userChanged) {
      setCurrentUser(user, false);
    }

    const role = String(user.role || "OPERATOR").toUpperCase();
    renderDynamicAlertDock(json, role);

    const series = Array.isArray(json.dailyAnalytics?.series) ? json.dailyAnalytics.series : [];
    const todayDayNum = Number(json.dailyAnalytics?.todayDay || series.length || 1);
    const pastDays = series.filter((d) => Number(d.day || 0) <= todayDayNum);
    const presentDays = pastDays.filter((d) => d.hasAbsen).length;
    const attPctEl = document.getElementById("kpiAttendanceVal");
    if (attPctEl) {
      const pct = pastDays.length ? Math.round((presentDays / pastDays.length) * 100) : (json.todayAbsen?.checkIn ? 100 : 0);
      attPctEl.textContent = `${pct}%`;
    }
    const focusEl = document.getElementById("kpiFocusTimeVal");
    if (focusEl && json.todayAbsen?.durasiValid) {
      focusEl.textContent = `${json.todayAbsen.durasiValid}h`;
    }

    {
      const xp = Number(json.totalXP || 0);
      const lvl = Math.floor(xp / 500) + 1;
      const rem = xp % 500;
      const xpBadge = document.getElementById("xpHeaderBadge");
      const lvlText = document.getElementById("rpgLevelText");
      const xpText = document.getElementById("rpgXpText");
      const xpFill = document.getElementById("rpgXpFill");
      const scaleInfo = document.getElementById("shiftAutoScaleInfo");

      if (xpBadge) xpBadge.innerText = `${xp.toLocaleString("id-ID")} POIN`;
      if (lvlText) lvlText.innerText = `LEVEL ${lvl}`;
      if (xpText) xpText.innerText = `${rem} / 500 XP ke Level ${lvl + 1}`;
      if (xpFill) xpFill.style.width = `${(rem / 500) * 100}%`;

      const prog = json.progress || {};
      const zoneName = prog.shiftZone || "PAGI";
      const zoneSessions = prog.zoneSessionCount || 0;
      if (scaleInfo) {
        scaleInfo.innerText = json.hasTodaySchedule
          ? `ZONA: ${zoneName} • ${zoneSessions} SESI TERJADWAL • ${prog.activeOpsInZone || 1} OPERATOR AKTIF`
          : `MODE DEFAULT (JADWAL BELUM DI-IMPORT) • RASIO 1:5`;
      }

      const quests = [];
      let todayEarnedStd = 0;
      let todayEarnedBonus = 0;

      const LATE_FEATURE_ENABLED = false;

      if (!json.todayAbsen || !json.todayAbsen.checkIn) {
        quests.push({
          state: "pending",
          icon: "",
          title: "On-Time Check-In Shift",
          sub: LATE_FEATURE_ENABLED
            ? "Belum Check-In • Auto 5 Zona (Kalong ≤00:05 | Early ≤06:05 | Pagi ≤08:05 | Sore ≤15:05 | Late ≤18:05)"
            : "Belum Check-In • Auto 5 Zona (Fitur telat dinonaktifkan sementara)",
          badge: "0/1",
          unit: "Hadir"
        });
      } else if (!LATE_FEATURE_ENABLED || json.todayAbsen.isOnTime) {
        todayEarnedStd += 50;
        quests.push({
          state: "done",
          icon: "",
          title: "On-Time Check-In Shift",
          sub: LATE_FEATURE_ENABLED
            ? `${json.todayAbsen.shiftLabel} • Masuk pukul ${json.todayAbsen.checkIn} (Tepat Waktu)`
            : `${json.todayAbsen.shiftLabel} • Masuk pukul ${json.todayAbsen.checkIn} (Tercatat normal)`,
          badge: "1/1",
          unit: "Hadir"
        });
      } else {
        quests.push({
          state: "failed",
          icon: "",
          title: "On-Time Check-In Shift",
          sub: `${json.todayAbsen.shiftLabel} • Masuk pukul ${json.todayAbsen.checkIn} (Telat ${json.todayAbsen.lateMinutes}m dari batas ${json.todayAbsen.deadline})`,
          badge: "0/1",
          unit: "Hadir"
        });
      }

      if (role === "OPERATOR") {
        const targetStd = prog.opTargetSessions || 5;
        const sc = prog.sessionsToday || 0;
        const cl = prog.cleanSessionsToday || 0;
        const bk = prog.backupHostToday || 0;
        const list = prog.todaySessionList || [];

        const stdSessions = Math.min(targetStd, sc);
        const bonusSessions = Math.min(2, Math.max(0, sc - targetStd));
        const validBackup = Math.min(2, bk);

        const kawalXp = Math.round((stdSessions / targetStd) * 150);
        const cleanXp = Math.round((Math.min(targetStd, cl) / targetStd) * 50);
        todayEarnedStd += kawalXp + cleanXp;

        let bonusXp = bonusSessions * 25 + validBackup * 35;
        if (targetStd <= 3 && sc >= targetStd && cl >= targetStd && bonusXp === 0) {
          bonusXp += 50;
        }
        todayEarnedBonus += Math.min(70, bonusXp);

        const chipsText = list.length
          ? list.map((s) => `${s.brand} • ${s.sesi}${s.isBackup ? " (Backup)" : ""}`).join(" • ")
          : `Target otomatis: ${targetStd} sesi (${
              json.hasTodaySchedule ? "disesuaikan dari jadwal shift " + zoneName : "standar rasio 1:5"
            }).`;

        quests.push({
          state: sc >= targetStd ? "done" : "pending",
          icon: "",
          title: "Shift Warrior: Kawal Sesi Live",
          sub: chipsText,
          badge: `${stdSessions}/${targetStd}`,
          unit: "Sesi"
        });

        const cleanCount = Math.min(targetStd, cl);
        quests.push({
          state: sc >= targetStd && cleanCount >= targetStd ? "done" : "pending",
          icon: "",
          title: "Clean Broadcast: Audio & Visual Aman",
          sub:
            sc < targetStd
              ? `Kurang ${targetStd - sc} sesi lagi dengan status Audio & Visual Aman`
              : "Semua sesi target aman tanpa kendala teknis",
          badge: `${cleanCount}/${targetStd}`,
          unit: "Aman"
        });

        if (targetStd <= 3 && sc >= targetStd && cl >= targetStd) {
          quests.push({
            state: "done",
            icon: "",
            title: "Bonus Shift Kalong / Sepi: Perfect Clean",
            sub: `Menyelesaikan 100% (${targetStd}/${targetStd}) sesi jadwal tanpa kendala teknis (+50 XP)`,
            badge: "1/1",
            unit: "Bonus"
          });
        }

        if (bonusSessions > 0) {
          quests.push({
            state: "done",
            icon: "",
            title: "Bonus Sesi Ekstra",
            sub: `Menjalankan ${bonusSessions} sesi tambahan di atas target ${targetStd} sesi`,
            badge: `${bonusSessions}/2`,
            unit: "Ekstra"
          });
        }

        if (validBackup > 0) {
          quests.push({
            state: "done",
            icon: "",
            title: "Bonus Backup Host (Full Sesi)",
            sub: `Menggantikan host berhalangan/sakit di ${validBackup} sesi`,
            badge: `${validBackup}/2`,
            unit: "Backup"
          });
        }
      } else if (role === "MOD") {
        const modDone = Boolean(prog.modSubmitted);
        const readinessDone = Boolean(prog.readinessSubmitted || modDone);
        if (readinessDone) todayEarnedStd += 100;
        if (modDone) todayEarnedStd += 150;
        quests.push({
          state: readinessDone ? "done" : "pending",
          icon: "",
          title: "Check Live Readiness",
          sub: readinessDone
            ? "Kesiapan studio, perangkat & host sudah dicek hari ini."
            : "Belum diisi • Pastikan koneksi, audio/visual & host siap sebelum live",
          badge: readinessDone ? "1/1" : "0/1",
          unit: "Cek"
        });
        quests.push({
          state: modDone ? "done" : "pending",
          icon: "",
          title: "MOD Shift Report",
          sub: modDone
            ? "Laporan shift MOD sudah terisi hari ini."
            : `Belum diisi • Kawal ${zoneSessions || "seluruh"} sesi live shift ${zoneName}`,
          badge: modDone ? "1/1" : "0/1",
          unit: "Report"
        });
      } else if (role === "MONITORING") {
        const pTarget = prog.patrolTarget || 3;
        const pDone = Math.min(pTarget, prog.patrolsToday || 0);
        const monDone = Boolean(prog.monSubmitted);

        todayEarnedStd += Math.round((pDone / pTarget) * 60);
        if (monDone) todayEarnedStd += 140;

        quests.push({
          state: pDone >= pTarget ? "done" : "pending",
          icon: "",
          title: "Patroli QC Live",
          sub: `Patroli kualitas audio/visual studio (${pTarget}x putaran untuk ${zoneSessions || "reguler"} sesi shift ${zoneName})`,
          badge: `${pDone}/${pTarget}`,
          unit: "Putaran"
        });

        quests.push({
          state: monDone ? "done" : "pending",
          icon: "",
          title: "Screen Record",
          sub: monDone
            ? "Rekaman screen record seluruh sesi sudah terverifikasi."
            : "Belum diisi • Pastikan seluruh sesi live terekam utuh",
          badge: monDone ? "1/1" : "0/1",
          unit: "Rekam"
        });

        quests.push({
          state: monDone ? "done" : "pending",
          icon: "",
          title: "Database Screen Record",
          sub: monDone
            ? "Path folder arsip lokal PC sudah tersimpan di database."
            : "Belum diisi • Simpan path folder arsip rekaman lokal PC",
          badge: monDone ? "1/1" : "0/1",
          unit: "Arsip"
        });
      }

      const todayIso = String(json.todayDate || "");
      const userLower = String(user.name || "").trim().toLowerCase();

      // Aktivitas di luar misi utama: hanya muncul setelah ada pengisian hari ini
      if (role !== "OPERATOR" && (prog.sessionsToday || 0) > 0) {
        const runCnt = prog.sessionsToday || 0;
        todayEarnedBonus += runCnt * 15;
        quests.push({
          state: "done",
          icon: "",
          title: "Aktivitas Tambahan: Running Live",
          sub: `Menjalankan ${runCnt} sesi live di luar misi utama (+${runCnt * 15} XP)`,
          badge: `${runCnt}/${runCnt}`,
          unit: "Sesi"
        });
      }

      if (role !== "MOD" && prog.gmvSubmittedToday) {
        todayEarnedBonus += 15;
        quests.push({
          state: "done",
          icon: "",
          title: "Aktivitas Tambahan: Insert GMV",
          sub: "Data GMV & brand ownership tercatat hari ini (+15 XP)",
          badge: "1/1",
          unit: "GMV"
        });
      }

      const todaySkuCount = Array.isArray(json.skuArchives)
        ? json.skuArchives.filter((s) => String(s.tanggal || "").slice(0, 10) === todayIso && String(s.author || "").trim().toLowerCase() === userLower).length
        : 0;
      if (todaySkuCount > 0) {
        todayEarnedBonus += todaySkuCount * 15;
        quests.push({
          state: "done",
          icon: "",
          title: "Aktivitas Tambahan: Audit SKU",
          sub: `${todaySkuCount} laporan SKU tercatat hari ini (+${todaySkuCount * 15} XP)`,
          badge: `${todaySkuCount}/${todaySkuCount}`,
          unit: "SKU"
        });
      }

      const todayHandoverCount = Array.isArray(json.handoverArchives)
        ? json.handoverArchives.filter((h) => String(h.tanggal || "").slice(0, 10) === todayIso && String(h.author || "").trim().toLowerCase() === userLower).length
        : 0;
      if (todayHandoverCount > 0) {
        todayEarnedBonus += todayHandoverCount * 15;
        quests.push({
          state: "done",
          icon: "",
          title: "Aktivitas Tambahan: Handover",
          sub: `${todayHandoverCount} catatan handover tercatat hari ini (+${todayHandoverCount * 15} XP)`,
          badge: `${todayHandoverCount}/${todayHandoverCount}`,
          unit: "Handover"
        });
      }

      const totalToday = todayEarnedStd + todayEarnedBonus;

      const todayNotesCount = Array.isArray(json.personalNotes)
        ? json.personalNotes.filter((n) => String(n.tanggal || "") === todayIso).length
        : 0;
      if (todayNotesCount > 0) {
        quests.push({
          state: "done",
          icon: "",
          title: "Aktivitas Ekstra & Catatan Pribadi",
          sub: `${todayNotesCount} aktivitas/catatan ekstra tercatat hari ini (+${todayNotesCount * 10} XP)`,
          badge: `${todayNotesCount}/${todayNotesCount}`,
          unit: "Aktivitas"
        });
      }

      if (typeof window.syncLiveKpiToConsole === "function") {
        window.syncLiveKpiToConsole({
          json,
          role,
          quests,
          totalToday,
          xp
        });
      }
    }

    if (json.todayAbsen) {
      const absenSummary = document.getElementById("todayAbsenSummary");
      if (absenSummary) {
        absenSummary.innerHTML = `In: <strong style="color:#4f46e5">${json.todayAbsen.checkIn}</strong> (${json.todayAbsen.shiftZone}) | Out: <strong style="color:#d97706">${json.todayAbsen.checkOut || "-"}</strong> | Valid: <strong>${json.todayAbsen.durasiValid}j</strong>`;
      }
    }

    const mvpCard = document.getElementById("monthlyMvpCard");
    if (json.monthlyMvp && Array.isArray(json.monthlyMvp.winners) && json.monthlyMvp.winners.length > 0) {
      mvpCard.style.display = "block";
      document.getElementById("mvpPeriodTitle").innerText = `MVP Periode ${json.monthlyMvp.period}`;
      const medals = ["#1 MVP", "#2 RUNNER-UP", "#3 PODIUM"];
      document.getElementById("mvpPodiumContainer").innerHTML = json.monthlyMvp.winners
        .map(
          (w, idx) => `
        <div class="points-stat-box">
          <div style="font-family: var(--font-mono); font-size: 11px; font-weight: 700; color: var(--accent-primary);">${medals[idx] || "#" + (idx + 1)}</div>
          <div style="font-weight: 700; font-size: 14px; color: var(--text-white); margin-top: 4px;">${w.name}</div>
          <div class="tabular-num" style="font-size: 12.5px; font-weight: 700; color: var(--warning); margin-top: 4px;">
            ${Number(w.xp || 0).toLocaleString("id-ID")} XP
          </div>
          <div style="font-family: var(--font-mono); font-size: 11px; color: var(--text-muted); margin-top: 2px;">
            ${w.activityCount || 0} ${w.activityLabel || "Sesi"}
          </div>
        </div>
      `
        )
        .join("");
    } else if (mvpCard) {
      mvpCard.style.display = "none";
    }

    const lbBody = document.getElementById("leaderboardTableBody");
    const leaderboardList = Array.isArray(json.leaderboard) ? json.leaderboard : [];
    if (lbBody) {
      lbBody.innerHTML = leaderboardList
        .map((item, i) => {
          const rankBadge = i === 0 ? "#1" : i === 1 ? "#2" : i === 2 ? "#3" : `#${i + 1}`;
          const pts = Number(item.xp || 0);
          return `
          <tr style="${item.name === user.name ? "background: rgba(79, 70, 229, 0.08);" : ""}">
            <td class="tabular-num" style="font-weight: 700; color: ${i < 3 ? "#d97706" : "var(--text-muted)"};">${rankBadge}</td>
            <td>
              <div style="display: flex; align-items: center; gap: 9px;">
                ${renderAvatarHtml(item.name, item.photoUrl, "avatar-sm")}
                <span style="font-weight: 600; color: var(--text-white);">${item.name}</span>
              </div>
            </td>
            <td><span class="tabular-num" style="font-size: 11px; font-weight: 700; color: var(--accent-primary);">${item.role}</span></td>
            <td class="tabular-num" style="font-size: 11.5px; color: var(--text-secondary);">${item.activityCount || 0} ${item.activityLabel || ""}</td>
            <td class="tabular-num" style="text-align: right; font-weight: 700; color: var(--text-white);">${pts.toLocaleString("id-ID")} XP</td>
          </tr>
        `;
        })
        .join("");
    }

    {
      const schedSumBox = document.getElementById("importedScheduleSummary");
      const schedList = json.scheduleSummary || [];
      const clearBtn = document.getElementById("btnClearJadwal");
      if (schedSumBox && !schedList.length) {
        schedSumBox.innerHTML = `<span style="color: var(--text-muted);">Belum ada jadwal aktif (hari ini &amp; ke depan) yang ter-import.</span>`;
        if (clearBtn) clearBtn.style.display = "none";
      } else if (schedSumBox) {
        if (clearBtn) clearBtn.style.display = "inline-flex";
        const totalAll = schedList.reduce((acc, x) => acc + x.total, 0);
        schedSumBox.innerHTML =
          `<div style="font-family: var(--font-mono); font-size: 11px; color: var(--accent-primary); margin-bottom: 6px;">JADWAL TER-IMPORT (${schedList.length} HARI &bull; TOTAL ${totalAll} SESI)</div>` +
          schedList
            .map(
              (s) =>
                `<div style="font-size: 12px; color: var(--text-secondary); margin-bottom: 2px;">${s.tanggal} &bull; <strong>${s.total} Sesi</strong> (${s.checkedIn}/${s.total} Check-In)</div>`
            )
            .join("");
      }
    }

    renderPrdGamificationAndNotes(json);

    if (role === "PIC") {
      if (typeof window.loadPendingCorrections === "function") {
        window.loadPendingCorrections();
      }
      const allCrew = json.allUsers && json.allUsers.length ? json.allUsers : leaderboardList;
      const crewOptsHtml =
        `<option value="">-- Pilih Kru (${allCrew.length} Akun) --</option>` +
        allCrew
          .map(
            (u) =>
              `<option value="${u.name}">${u.name} (${u.role || "OPERATOR"} &bull; ${Number(u.totalXP || 0).toLocaleString("id-ID")} XP)</option>`
          )
          .join("");
      const rivalChSel = document.getElementById("picRivalChallengerSelect");
      const rivalOpSel = document.getElementById("picRivalOpponentSelect");
      const rivalMetricSel = document.getElementById("picRivalMetricSelect");
      if (rivalChSel) {
        rivalChSel.innerHTML = crewOptsHtml;
        syncCustomSelect(rivalChSel);
      }
      if (rivalOpSel) {
        rivalOpSel.innerHTML = crewOptsHtml;
        syncCustomSelect(rivalOpSel);
      }
      if (rivalMetricSel) {
        syncCustomSelect(rivalMetricSel);
      }
      const resetNameSel = document.getElementById("picResetNameSelect");
      if (resetNameSel) {
        resetNameSel.innerHTML =
          `<option value="">-- Pilih Nama Kru (${allCrew.length} Akun) --</option>` +
          allCrew
            .map(
              (u) =>
                `<option value="${u.name}">${u.name} — [${u.role}] (${Number(u.xp || 0).toLocaleString("id-ID")} XP)</option>`
            )
            .join("");
        syncCustomSelect(resetNameSel);
      }

      const resetRoleSel = document.getElementById("picResetRoleSelect");
      if (resetRoleSel) {
        resetRoleSel.value = "";
        syncCustomSelect(resetRoleSel);
      }

      const opSel = document.getElementById("glitchOperatorSelect");
      if (opSel) {
        opSel.innerHTML =
          '<option value="">-- Pilih Operator Terkait (Opsional) --</option>' +
          leaderboardList.map((c) => `<option value="${c.name}">${c.name} (${c.role})</option>`).join("");
        syncCustomSelect(opSel);
      }

      const otBody = document.getElementById("overtimeTableBody");
      if (otBody) {
        const pendingOt = Array.isArray(json.pendingOvertime) ? json.pendingOvertime : [];
        if (!pendingOt.length) {
          otBody.innerHTML =
            '<tr><td colspan="4" style="text-align:center; color:var(--text-muted);">Tidak ada jam over (&gt;8j) pending.</td></tr>';
        } else {
          otBody.innerHTML = pendingOt
            .map(
              (ot) => `
            <tr>
              <td style="font-weight:500;">${ot.nama}</td>
              <td class="tabular-num">${ot.tanggal}</td>
              <td class="tabular-num" style="color:var(--warning); font-weight:700;">${ot.durasiRaw}j</td>
              <td>
                <button class="btn btn-vermilion" style="padding:3px 8px; font-size:11px;" onclick="handleApproveOT(${ot.rowIdx}, 'APPROVED')">Approve</button>
                <button class="btn btn-danger" style="padding:3px 8px; font-size:11px;" onclick="handleApproveOT(${ot.rowIdx}, 'REJECTED')">Tolak</button>
              </td>
            </tr>
          `
            )
            .join("");
        }
      }
    }
  } catch (e) {
    console.error("KPI Load Error:", e);
  }
}

/* ==========================================================================
   LOGBOOK & EXPORT (EXCEL / PDF)
   ========================================================================== */

export async function loadOperatorLogbookData(operatorName) {
  const tbody = document.getElementById("logbookTableBody");
  if (!tbody) return;

  try {
    const json = await postApi("getLogbook", { name: operatorName });
    const rows = json.success && Array.isArray(json.logbook) ? json.logbook : [];
    setCachedLogbookRows(rows);
    tbody.innerHTML = rows.length
      ? rows
          .map(
            (item) => `
      <tr><td>${item.tanggal}</td><td>${item.tugas}</td><td class="tabular-num">${item.jam}</td><td class="tabular-num" style="color:var(--accent-primary); font-weight:600;">${item.durasi}</td></tr>
    `
          )
          .join("")
      : '<tr><td colspan="4" style="text-align:center; color:var(--text-muted);">Belum ada riwayat logbook.</td></tr>';
  } catch (err) {
    console.error("Logbook Load Error:", err);
  }
}

export function downloadLogbook(type) {
  const rows = store.cachedLogbookRows;
  const user = store.currentUser;
  if (!rows || !rows.length) {
    return showCenterToast("Belum ada data logbook untuk di-export.", "Data Kosong", "error");
  }
  const safeUser = String((user && user.name) || "Operator").replace(/[^a-zA-Z0-9]/g, "_");
  const dateStamp = new Date().toISOString().slice(0, 10);

  if (type === "excel") {
    const wsData = [
      ["Tanggal", "Tugas / Brand", "Jam", "Durasi"],
      ...rows.map((r) => [r.tanggal || "-", r.tugas || "-", r.jam || "-", r.durasi || "-"])
    ];
    const wb = window.XLSX.utils.book_new();
    const ws = window.XLSX.utils.aoa_to_sheet(wsData);
    window.XLSX.utils.book_append_sheet(wb, ws, "Logbook");
    window.XLSX.writeFile(wb, `Logbook_${safeUser}_${dateStamp}.xlsx`);
    showCenterToast("File Excel logbook berhasil diunduh.", "Export Excel Berhasil", "success");
  } else if (type === "pdf") {
    const { jsPDF } = window.jspdf;
    const doc = new jsPDF();
    doc.setFontSize(14);
    doc.text("ORBIZ BANDUNG — LOGBOOK OPERASIONAL", 14, 16);
    doc.setFontSize(10);
    doc.text(`Kru: ${(user && user.name) || "-"} | Dicetak: ${dateStamp}`, 14, 22);
    doc.autoTable({
      startY: 28,
      head: [["Tanggal", "Tugas / Brand", "Jam", "Durasi"]],
      body: rows.map((r) => [r.tanggal || "-", r.tugas || "-", r.jam || "-", r.durasi || "-"]),
      theme: "grid",
      headStyles: { fillColor: [79, 70, 229] }
    });
    doc.save(`Logbook_${safeUser}_${dateStamp}.pdf`);
    showCenterToast("File PDF logbook berhasil diunduh.", "Export PDF Berhasil", "success");
  }
}

/* ==========================================================================
   TOAST & CONFIRM DIALOGS
   ========================================================================== */

export function showModalAlert(id, msg, type) {
  return showCenterToast(msg, type === "error" ? "Perhatian" : "Informasi", type || "info");
}

export function showCenterToast(message, title = "Info", type = "success") {
  return new Promise((resolve) => {
    const c = document.getElementById("toastContainer");
    if (!c) {
      resolve(true);
      return;
    }
    c.classList.add("active");
    const t = document.createElement("div");
    t.className = `toast-card ${type}`;
    t.innerHTML = `
      <div>
        <div style="font-family: var(--font-display); font-weight: 700; font-size: 16px; color: ${
          type === "error" ? "#dc2626" : "var(--accent-primary)"
        }; margin-bottom: 6px; padding-bottom: 8px; border-bottom: 1px solid var(--border-subtle);">${title}</div>
        <div style="font-size: 13.5px; color: var(--text-secondary); line-height: 1.55;">${message}</div>
      </div>
      <button type="button" class="toast-btn">OK</button>
    `;
    const closeToast = () => {
      if (!t.parentNode) return;
      t.remove();
      if (c.children.length === 0) c.classList.remove("active");
      resolve(true);
    };
    t.querySelector("button").onclick = closeToast;
    c.appendChild(t);
    t.querySelector("button").focus();
  });
}

export function showCenterConfirm(message, title = "Konfirmasi Tindakan") {
  return new Promise((resolve) => {
    const modal = document.getElementById("confirmModal");
    if (!modal) {
      resolve(false);
      return;
    }
    document.getElementById("confirmModalTitle").innerText = title;
    document.getElementById("confirmModalMessage").innerText = message;
    modal.style.display = "flex";

    const cleanup = (result) => {
      modal.style.display = "none";
      resolve(result);
    };

    document.getElementById("confirmModalOk").onclick = () => cleanup(true);
    document.getElementById("confirmModalCancel").onclick = () => cleanup(false);
    document.getElementById("confirmModalClose").onclick = () => cleanup(false);
  });
}

/* ==========================================================================
   PRD GAMIFICATION (BADGES, 1V1 RIVAL) & PERSONAL NOTES
   ========================================================================== */

function escapePrdHtml(str) {
  return String(str || "")
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function renderPrdGamificationAndNotes(json) {
  const notesBox = document.getElementById("personalNotesList");
  if (!notesBox) return;
  const notes = Array.isArray(json?.personalNotes) ? json.personalNotes : [];
  notesBox.innerHTML = notes.length
    ? notes
        .map(
          (n) => `
        <article class="handover-note-card">
          <div class="handover-note-header">
            <div>
              <div class="handover-author-line">${escapePrdHtml(n.title)}</div>
              <div class="handover-date-line">${escapePrdHtml(n.category)} &bull; ${escapePrdHtml(n.tanggal)}</div>
            </div>
            <span class="handover-status-pill">+${Number(n.pointsAwarded || 10)} POIN</span>
          </div>
          ${n.note ? `<div class="handover-note-body">${escapePrdHtml(n.note)}</div>` : ""}
        </article>`
        )
        .join("")
    : `<div class="handover-note-card" style="text-align: center; color: var(--text-muted); font-size: 12.5px;">Belum ada catatan pribadi atau aktivitas ekstra.</div>`;
}

export async function submitPersonalNote(event) {
  if (event) event.preventDefault();
  if (!store.currentUser) return;
  const category = document.getElementById("personalNoteCategory")?.value || "PERSONAL_NOTE";
  const title = document.getElementById("personalNoteTitle")?.value.trim() || "";
  const note = document.getElementById("personalNoteBody")?.value.trim() || "";
  const btn = document.getElementById("btnSubmitPersonalNote");

  if (!title && !note) {
    return showCenterToast("Isi judul atau catatan aktivitas terlebih dahulu.", "Catatan Kosong", "error");
  }

  if (btn) {
    btn.disabled = true;
    btn.innerText = "Menyimpan...";
  }
  try {
    const res = await postApi("savePersonalNote", {
      nama: store.currentUser.name,
      role: store.currentUser.role,
      category,
      title,
      note
    });
    await showCenterToast(res.message, res.success ? "Poin Ditambahkan" : "Gagal", res.success ? "success" : "error");
    if (res.success) {
      document.getElementById("personalNoteForm")?.reset();
      if (typeof window.toggleOtherActivityComposer === "function") {
        window.toggleOtherActivityComposer(false);
      }
      loadKpiDashboard();
    }
  } catch (err) {
    await showCenterToast("Gagal terhubung: " + (err?.message || "Error"), "Error", "error");
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.innerText = "Simpan & Klaim +10 Poin";
    }
  }
}

const THEME_STORAGE_KEY = "orbiz_theme_mode";

function applyThemeMode(mode) {
  const isDark = mode === "dark";
  document.documentElement.setAttribute("data-theme", isDark ? "dark" : "light");
  const iconSvg = isDark
    ? `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><circle cx="12" cy="12" r="5"/><line x1="12" y1="1" x2="12" y2="3"/><line x1="12" y1="21" x2="12" y2="23"/><line x1="4.22" y1="4.22" x2="5.64" y2="5.64"/><line x1="18.36" y1="18.36" x2="19.78" y2="19.78"/><line x1="1" y1="12" x2="3" y2="12"/><line x1="21" y1="12" x2="23" y2="12"/><line x1="4.22" y1="19.78" x2="5.64" y2="18.36"/><line x1="18.36" y1="5.64" x2="19.78" y2="4.22"/></svg>`
    : `<svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2"><path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/></svg>`;
  document.querySelectorAll(".theme-toggle-btn").forEach((btn) => {
    btn.innerHTML = iconSvg;
    btn.setAttribute("aria-pressed", String(isDark));
  });
  if (typeof window.renderMonthlyAreaChart === "function") {
    window.renderMonthlyAreaChart();
  }
}

export function toggleThemeMode() {
  const current = document.documentElement.getAttribute("data-theme") === "dark" ? "dark" : "light";
  const next = current === "dark" ? "light" : "dark";
  applyThemeMode(next);
  try {
    localStorage.setItem(THEME_STORAGE_KEY, next);
  } catch {
    // Ignore storage error
  }
}

/* ==========================================================================
   OPERATE SHELL NAVIGATION & COLLAPSIBLE SIDEBAR
   ========================================================================== */

function initOperateShell() {
  const shell = document.getElementById("dashboardSection");
  const toggleBtn = document.getElementById("sidebarToggleBtn");

  try {
    const savedCollapsed = localStorage.getItem(SIDEBAR_STORAGE_KEY) === "1";
    store.ui.sidebarCollapsed = savedCollapsed;
    if (shell) {
      shell.classList.toggle("sidebar-collapsed", savedCollapsed);
      shell.setAttribute("data-sidebar", savedCollapsed ? "collapsed" : "expanded");
    }
    if (toggleBtn) {
      toggleBtn.setAttribute("aria-expanded", String(!savedCollapsed));
    }
  } catch {
    // Ignore localStorage restrictions
  }

  if (toggleBtn && shell) {
    toggleBtn.type = "button";
    toggleBtn.addEventListener("click", (e) => {
      e.preventDefault();
      e.stopPropagation();
      const nextCollapsed = !shell.classList.contains("sidebar-collapsed");
      shell.classList.toggle("sidebar-collapsed", nextCollapsed);
      shell.setAttribute("data-sidebar", nextCollapsed ? "collapsed" : "expanded");
      toggleBtn.setAttribute("aria-expanded", String(!nextCollapsed));
      store.ui.sidebarCollapsed = nextCollapsed;
      try {
        localStorage.setItem(SIDEBAR_STORAGE_KEY, nextCollapsed ? "1" : "0");
      } catch {
        // Ignore storage error
      }
    });
  }
}

/* ==========================================================================
   AUTH HOOKS & GLOBAL COMPATIBILITY BRIDGE
   ========================================================================== */

registerAuthHooks({
  loadKpiDashboard,
  loadOperatorLogbookData,
  showCenterToast
});

Object.assign(window, {
  API_URL,
  EARLY_OPEN_HOURS,
  DEFAULT_BRANDS,
  OFFICE_LAT,
  OFFICE_LON,
  MAX_RADIUS_METERS,
  isPicRole,
  canPerformAttendance,
  buildAttendanceLocationPayload,
  postApi,
  parseSlotHours,
  renderAvatarHtml,
  syncCustomSelect,
  initAllCustomSelects,
  renderDynamicAlertDock,
  loadKpiDashboard,
  loadOperatorLogbookData,
  downloadLogbook,
  showModalAlert,
  showCenterToast,
  showCenterConfirm,
  handleLogin,
  switchAuthMode,
  handleRegister,
  handleRecoverPassword,
  submitPersonalNote,
  toggleThemeMode,
  initUserWorkspace: () => {
    setKpiCache(null);
    if (typeof window.syncAbsenCardForUser === "function") {
      window.syncAbsenCardForUser({
        userName: store.currentUser && store.currentUser.name,
        todayAbsen: null,
        recentAbsen: []
      });
    }
    return initUserWorkspace();
  },
  handleLogout,
  openProfileModal,
  closeProfileModal,
  closeAllMediaMenus,
  toggleMediaMenu,
  triggerMediaPicker,
  openMediaLightbox,
  closeMediaLightbox,
  onSelectMediaFile,
  openImageCropper,
  closeImageCropper,
  setCropZoom,
  nudgeCropZoom,
  confirmAndUploadCroppedMedia,
  switchConsoleView: (tab, scrollId) => {
    if (typeof window.__consoleSwitchView === "function") {
      window.__consoleSwitchView(tab, scrollId);
    }
  }
});

if (!Object.getOwnPropertyDescriptor(window, "currentUser")) {
  Object.defineProperty(window, "currentUser", {
    configurable: true,
    get: () => store.currentUser,
    set: (val) => setCurrentUser(val, false)
  });
}

if (!Object.getOwnPropertyDescriptor(window, "kpiCache")) {
  Object.defineProperty(window, "kpiCache", {
    configurable: true,
    get: () => store.kpiCache,
    set: (val) => setKpiCache(val)
  });
}

/* ==========================================================================
   DOM BOOTSTRAP
   ========================================================================== */

function bootstrapApp() {
  try {
    applyThemeMode(localStorage.getItem(THEME_STORAGE_KEY) === "dark" ? "dark" : "light");
  } catch {
    applyThemeMode("light");
  }
  initAllCustomSelects();
  if (document.body) {
    selectObserver.observe(document.body, { childList: true, subtree: true });
  }
  bindInteractiveCropperEvents();
  initOperateShell();

  const restored = restoreSession();
  if (restored) {
    window.initUserWorkspace();
  }

  const hc = document.getElementById("runHostCustom");
  if (hc) {
    hc.addEventListener("input", () => {
      if (typeof window.evaluateSwitchHost === "function") {
        window.evaluateSwitchHost();
      }
    });
  }
}

if (document.readyState === "loading") {
  document.addEventListener("DOMContentLoaded", bootstrapApp);
} else {
  bootstrapApp();
}