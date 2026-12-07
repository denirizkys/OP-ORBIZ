/* ==========================================================================
   ORBIZ OPERATOR BANDUNG — STUDIO HUB
   Centralized API Client for Google Apps Script Endpoint
   ========================================================================== */

import { API_URL } from "./config.js";

/**
 * Custom error for HTTP, network, or malformed JSON failures in postApi.
 */
export class ApiError extends Error {
  /**
   * @param {string} message
   * @param {{ status?: number, action?: string, rawBody?: string, cause?: unknown }} [meta]
   */
  constructor(message, meta = {}) {
    super(message);
    this.name = "ApiError";
    this.status = meta.status ?? 0;
    this.action = meta.action ?? "";
    this.rawBody = meta.rawBody ?? "";
    if (meta.cause !== undefined) {
      this.cause = meta.cause;
    }
  }
}

/**
 * Send a POST request to the Orbiz Google Apps Script backend.
 * Uses a simple POST body (without custom application/json Content-Type header)
 * so Google Apps Script avoids CORS preflight rejections.
 *
 * @template T
 * @param {string} action - Backend action name (e.g. "login", "getKpiDashboard").
 * @param {Record<string, unknown>} [payload={}] - Additional payload fields.
 * @param {{ signal?: AbortSignal, timeoutMs?: number }} [options={}]
 * @returns {Promise<T>}
 */
export async function postApi(action, payload = {}, options = {}) {
  if (!action || typeof action !== "string") {
    throw new ApiError("Parameter action wajib berupa string yang valid.", { action: String(action || "") });
  }

  const timeoutMs = typeof options.timeoutMs === "number" && options.timeoutMs > 0 ? options.timeoutMs : 30000;
  const controller = new AbortController();
  let timeoutId = null;

  if (options.signal) {
    if (options.signal.aborted) {
      controller.abort(options.signal.reason);
    } else {
      options.signal.addEventListener("abort", () => controller.abort(options.signal.reason), { once: true });
    }
  }

  if (timeoutMs > 0) {
    timeoutId = setTimeout(() => {
      controller.abort(new Error(`Request timeout (${timeoutMs}ms)`));
    }, timeoutMs);
  }

  let response;
  try {
    response = await fetch(API_URL, {
      method: "POST",
      body: JSON.stringify({ action, ...(payload || {}) }),
      signal: controller.signal
    });
  } catch (networkErr) {
    const isAbort = networkErr && networkErr.name === "AbortError";
    throw new ApiError(
      isAbort
        ? `Permintaan "${action}" dibatalkan atau melewati batas waktu.`
        : `Gagal terhubung ke server (${networkErr?.message || "Network Error"}).`,
      { action, cause: networkErr }
    );
  } finally {
    if (timeoutId) clearTimeout(timeoutId);
  }

  let rawText = "";
  try {
    rawText = await response.text();
  } catch (readErr) {
    throw new ApiError(`Gagal membaca respons server untuk "${action}".`, {
      status: response.status,
      action,
      cause: readErr
    });
  }

  if (!response.ok) {
    throw new ApiError(
      `Server mengembalikan status HTTP ${response.status}${response.statusText ? ` (${response.statusText})` : ""} saat menjalankan "${action}".`,
      { status: response.status, action, rawBody: rawText }
    );
  }

  if (!rawText || !rawText.trim()) {
    throw new ApiError(`Respons server kosong saat menjalankan "${action}".`, {
      status: response.status,
      action,
      rawBody: rawText
    });
  }

  let parsed;
  try {
    parsed = JSON.parse(rawText);
  } catch (parseErr) {
    throw new ApiError(`Format respons server tidak valid (bukan JSON) untuk "${action}".`, {
      status: response.status,
      action,
      rawBody: rawText,
      cause: parseErr
    });
  }

  if (parsed === null || typeof parsed !== "object") {
    throw new ApiError(`Struktur JSON tidak sesuai untuk "${action}".`, {
      status: response.status,
      action,
      rawBody: rawText
    });
  }

  return parsed;
}
