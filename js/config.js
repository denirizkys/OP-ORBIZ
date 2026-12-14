/* ==========================================================================
   ORBIZ OPERATOR BANDUNG — STUDIO HUB
   Application Configuration & Pure Utility Helpers
   ========================================================================== */

// Backend Rust (Turso). Ganti dengan URL deploy kamu; path /api wajib.
export const API_URL = "https://op-orbiz-backend-production.up.railway.app/api";

export const EARLY_OPEN_HOURS = 0.25;

export const DEFAULT_BRANDS = [
  "ASTRA OTOSHOP",
  "BATISTE",
  "DAHUA",
  "KCS",
  "KISPRAY",
  "MOIST DIANE",
  "MOMYPOKO NEW BORN",
  "MUTOUCH X ERA",
  "PCI",
  "PLOSSA",
  "PSL JAKARTA",
  "TOTAL ENERGIES",
  "YAYANG"
];

export const SESSION_DURATION = 8 * 60 * 60 * 1000;

export const OFFICE_LAT = -6.933553408107115;
export const OFFICE_LON = 107.6289128485318;
export const MAX_RADIUS_METERS = 50;

/**
 * Derive 1–2 uppercase initials from a crew member's name.
 * @param {string} name
 * @returns {string}
 */
export function getInitials(name) {
  const parts = String(name || "U").trim().split(/\s+/);
  if (parts.length === 1) {
    return parts[0].substring(0, 2).toUpperCase();
  }
  return (parts[0][0] + parts[1][0]).toUpperCase();
}

/**
 * Render an avatar <img> with automatic initials fallback on load error.
 * @param {string} name
 * @param {string} [photoUrl]
 * @param {string} [sizeClass="avatar-sm"]
 * @returns {string}
 */
export function renderAvatarHtml(name, photoUrl, sizeClass = "avatar-sm") {
  const initials = getInitials(name);
  const safeName = String(name || "Operator")
    .replace(/&/g, "&amp;")
    .replace(/"/g, "&quot;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;");
  const safeSize = String(sizeClass || "avatar-sm").replace(/[^a-zA-Z0-9_-]/g, "");

  if (photoUrl) {
    const safeUrl = String(photoUrl)
      .replace(/&/g, "&amp;")
      .replace(/"/g, "&quot;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;");
    return `<img src="${safeUrl}" alt="${safeName}" class="avatar-circle ${safeSize}" onerror="this.outerHTML='<span class=\\'avatar-circle ${safeSize}\\'>${initials}</span>'">`;
  }
  return `<span class="avatar-circle ${safeSize}">${initials}</span>`;
}

/**
 * Parse a live session range (e.g. "19:00 - 21:00" or "22.00 - 00.00")
 * into decimal start/end hours.
 * @param {string} slot
 * @returns {{ sDec: number, eDec: number } | null}
 */
export function parseSlotHours(slot) {
  const parts = String(slot || "").split("-");
  if (parts.length < 2) return null;

  const sParts = parts[0].trim().replace(".", ":").split(":");
  const eParts = parts[1].trim().replace(".", ":").split(":");
  const sDec = Number(sParts[0]) + Number(sParts[1] || 0) / 60;
  let eDec = Number(eParts[0]) + Number(eParts[1] || 0) / 60;
  if (eDec === 0) eDec = 24;

  if (Number.isNaN(sDec) || Number.isNaN(eDec)) return null;
  return { sDec, eDec };
}