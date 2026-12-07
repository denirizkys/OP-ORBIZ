/* ==========================================================================
   ORBIZ OPERATOR BANDUNG — STUDIO HUB
   Centralized Application State & Transient Modal / Camera Store
   ========================================================================== */

import { SESSION_DURATION } from "./config.js";

const SESSION_KEY = "orbiz_session";
const SESSION_TIME_KEY = "orbiz_session_time";

function createDefaultCropState() {
  return {
    type: "avatar",
    img: null,
    scale: 1,
    minScale: 1,
    offsetX: 0,
    offsetY: 0,
    isDragging: false,
    dragStartX: 0,
    dragStartY: 0,
    pinchStartDist: 0,
    pinchStartScale: 1
  };
}

function createDefaultCameraState() {
  return {
    attendance: {
      videoStream: null,
      capturedBase64: null
    },
    correction: {
      videoStream: null,
      capturedBase64: null
    },
    location: {
      isWithinOfficeRadius: false,
      userLocationText: "Mendeteksi posisi...",
      mapsLocationUrl: ""
    }
  };
}

function createDefaultModalState() {
  return {
    scheduledHostForCheck: "",
    patrolDraftState: {},
    modBrandGmvList: [],
    hrEvidenceBase64: ""
  };
}

/**
 * Centralized reactive store for workspace, dashboard cache, modals, and camera.
 */
export const store = {
  currentUser: null,
  kpiCache: null,
  cachedLogbookRows: [],
  ui: {
    sidebarCollapsed: false,
    activeView: "dashboard"
  },
  modals: createDefaultModalState(),
  camera: createDefaultCameraState(),
  crop: createDefaultCropState()
};

const listeners = new Set();

/**
 * Notify all state subscribers of a state slice update.
 * @param {string} slice
 */
function notify(slice) {
  listeners.forEach((fn) => {
    try {
      fn(store, slice);
    } catch (err) {
      console.error("Store subscriber error:", err);
    }
  });
}

/**
 * Subscribe to store changes. Returns an unsubscribe function.
 * @param {(state: typeof store, slice: string) => void} listener
 * @returns {() => void}
 */
export function subscribe(listener) {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/**
 * Restore active session from localStorage if within SESSION_DURATION.
 * Clears expired or corrupted storage entries automatically.
 * @returns {Record<string, unknown> | null}
 */
export function restoreSession() {
  try {
    const rawUser = localStorage.getItem(SESSION_KEY);
    const rawTime = localStorage.getItem(SESSION_TIME_KEY);
    if (!rawUser || !rawTime) return null;

    const savedAt = Number.parseInt(rawTime, 10);
    if (!Number.isFinite(savedAt) || Date.now() - savedAt >= SESSION_DURATION) {
      clearSession();
      return null;
    }

    const parsed = JSON.parse(rawUser);
    if (!parsed || typeof parsed !== "object") {
      clearSession();
      return null;
    }

    store.currentUser = parsed;
    notify("currentUser");
    return store.currentUser;
  } catch {
    clearSession();
    return null;
  }
}

/**
 * Save authenticated user into store and localStorage.
 * @param {Record<string, unknown>} user
 * @param {boolean} [refreshTimestamp=true]
 */
export function setCurrentUser(user, refreshTimestamp = true) {
  store.currentUser = user || null;
  try {
    if (store.currentUser) {
      localStorage.setItem(SESSION_KEY, JSON.stringify(store.currentUser));
      if (refreshTimestamp || !localStorage.getItem(SESSION_TIME_KEY)) {
        localStorage.setItem(SESSION_TIME_KEY, Date.now().toString());
      }
    } else {
      localStorage.removeItem(SESSION_KEY);
      localStorage.removeItem(SESSION_TIME_KEY);
    }
  } catch (err) {
    console.warn("Gagal menyinkronkan sesi ke localStorage:", err);
  }
  notify("currentUser");
}

/**
 * Remove current user session from store and localStorage.
 */
export function clearSession() {
  store.currentUser = null;
  try {
    localStorage.removeItem(SESSION_KEY);
    localStorage.removeItem(SESSION_TIME_KEY);
  } catch {
    // Ignore storage errors on cleanup
  }
  notify("currentUser");
}

/**
 * Update cached KPI dashboard payload.
 * @param {Record<string, unknown> | null} data
 */
export function setKpiCache(data) {
  store.kpiCache = data || null;
  notify("kpiCache");
}

/**
 * Update cached logbook rows for table rendering & PDF/Excel export.
 * @param {Array<Record<string, unknown>>} rows
 */
export function setCachedLogbookRows(rows) {
  store.cachedLogbookRows = Array.isArray(rows) ? rows : [];
  notify("cachedLogbookRows");
}

/**
 * Stop active MediaStream tracks and clear captured image buffer for a camera slot.
 * @param {"attendance" | "correction"} [slot="attendance"]
 */
export function resetCameraSlot(slot = "attendance") {
  const target = store.camera[slot];
  if (!target) return;

  if (target.videoStream) {
    target.videoStream.getTracks().forEach((track) => track.stop());
    target.videoStream = null;
  }
  target.capturedBase64 = null;
  notify("camera");
}

/**
 * Update geolocation status for attendance validation.
 * @param {{ isWithinOfficeRadius?: boolean, userLocationText?: string, mapsLocationUrl?: string }} patch
 */
export function setLocationState(patch) {
  Object.assign(store.camera.location, patch);
  notify("location");
}

/**
 * Reset interactive image cropper state after closing or completing upload.
 */
export function resetCropState() {
  store.crop = createDefaultCropState();
  notify("crop");
}

/**
 * Reset all transient modal, camera, and cropper buffers (e.g. on logout).
 */
export function resetTransientStates() {
  resetCameraSlot("attendance");
  resetCameraSlot("correction");
  store.camera.location = createDefaultCameraState().location;
  store.modals = createDefaultModalState();
  store.crop = createDefaultCropState();
  notify("reset");
}
