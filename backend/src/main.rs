#![allow(dead_code)]
#![recursion_limit = "512"]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, Datelike, NaiveDate, Timelike, Utc};
use chrono_tz::Asia::Jakarta;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tower_http::cors::{Any, CorsLayer};
use tower_http::trace::TraceLayer;
use tracing::{error, info, warn};
use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;

// ============================================================================
// KONSTANTA DOMAIN ORBIZ (SESUAI code_gs_updated_6_3.txt & index_3.html)
// ============================================================================
const FOLDER_ID: &str = "1x6NDPiYdNnKrOUO6MHnAjQcA3HreiiG2";
const SPREADSHEET_ID: &str = "1H1FiK76-nodUyKHkiNWf8T2dTVDaW3npqiFMa3F5ZaI";
const SPREADSHEET_USERS_ID: &str = "1Q4BVY_mDqTAT-ysCNSRjidj0Dk1WTtPFM8U7lxVDeMc";
const SPREADSHEET_RUNNING_LIVE_ID: &str = "1_ZJ-pco77QRak1RxkHMvVfxnzxemgb_OsOt9lSBA9CA";

const SHEET_ATTENDANCE: &str = "Absen";
const SHEET_CORRECTION: &str = "Attendance_Correction";
const SHEET_LOGBOOK: &str = "Logbook";
const SHEET_USERS: &str = "Users";
const SHEET_RUNNING_LIVE: &str = "Database Running Live";
const SHEET_JADWAL: &str = "Jadwal_Live";
const SHEET_MOD_LOG: &str = "MOD_Log";
const SHEET_LIVE_READINESS: &str = "Live_Readiness";
const SHEET_MON_LOG: &str = "Monitoring_Log";
const SHEET_GLITCH: &str = "Audit_Glitch";
const SHEET_QC_PATROL: &str = "QC_Patrol";
const SHEET_SEASON_ARCHIVE: &str = "Season_Archive";
const SHEET_HANDOVER_ARCHIVE: &str = "Handover_Archive";
const SHEET_GMV_OWNERSHIP: &str = "GMV_Ownership_Log";
const SHEET_SKU_REPORT: &str = "SKU_Report";

const EARLY_OPEN_HOURS: f64 = 0.25;
const LATE_FEATURE_ENABLED: bool = false;

#[derive(Clone)]
struct AppState {
    db: libsql::Connection,
    remote: Option<(String, String)>,
    turso_client: Option<reqwest::Client>,
    http: Client,
    sheets_bridge_url: Option<String>,
    sheets_bridge_token: Option<String>,
}

/// Koneksi per-request. Koneksi HTTP ke Turso yang dipakai terus-menerus ditutup oleh server
/// saat menganggur, sehingga request berikutnya gagal ("connection closed before message
/// completed"). Karena itu tiap request / siklus sync membuka koneksi baru.
struct DbHandle {
    _database: Option<libsql::Database>,
    conn: libsql::Connection,
}
impl std::ops::Deref for DbHandle {
    type Target = libsql::Connection;
    fn deref(&self) -> &libsql::Connection {
        &self.conn
    }
}
async fn open_db(state: &AppState) -> DbHandle {
    if let Some((url, token)) = &state.remote {
        for _ in 0..3 {
            if let Ok(d) = libsql::Builder::new_remote(url.clone(), token.clone()).build().await {
                if let Ok(c) = d.connect() {
                    return DbHandle { _database: Some(d), conn: c };
                }
            }
        }
    }
    DbHandle { _database: None, conn: state.db.clone() }
}

/// Jalankan satu perintah tulis dengan koneksi baru + retry (untuk worker sync).
async fn exec_retry(state: &AppState, sql: &str) -> Result<(), String> {
    let mut last = String::new();
    for attempt in 0..3 {
        let db = open_db(state).await;
        match db.execute(sql, ()).await {
            Ok(_) => return Ok(()),
            Err(e) => {
                last = e.to_string();
                tokio::time::sleep(std::time::Duration::from_millis(300 * (attempt + 1))).await;
            }
        }
    }
    Err(last)
}

// ============================================================================
// PAYLOAD REQUEST DARI FRONTEND
// ============================================================================
// Frontend sering mengirim angka/boolean sebagai string (nilai input form), mis. "4" atau "true".
// Apps Script menoleransinya, jadi backend juga harus.
fn lenient_value<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Option::<Value>::deserialize(d)
}
fn lenient_f64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
    Ok(match lenient_value(d)? {
        Some(Value::Number(n)) => n.as_f64(),
        Some(Value::String(t)) => t.trim().replace(',', ".").parse::<f64>().ok(),
        Some(Value::Bool(b)) => Some(if b { 1.0 } else { 0.0 }),
        _ => None,
    })
}
fn lenient_i64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(lenient_f64(d)?.map(|f| f.round() as i64))
}
fn lenient_usize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<usize>, D::Error> {
    Ok(lenient_f64(d)?.filter(|f| *f >= 0.0).map(|f| f.round() as usize))
}
fn lenient_bool<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<bool>, D::Error> {
    Ok(match lenient_value(d)? {
        Some(Value::Bool(b)) => Some(b),
        Some(Value::Number(n)) => Some(n.as_f64().unwrap_or(0.0) != 0.0),
        Some(Value::String(t)) => match t.trim().to_lowercase().as_str() {
            "true" | "yes" | "ya" | "1" | "on" => Some(true),
            "false" | "no" | "tidak" | "0" | "off" | "" => Some(false),
            _ => None,
        },
        _ => None,
    })
}

#[derive(Debug, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct ApiRequest {
    action: String,
    username: Option<String>,
    password: Option<String>,
    user_id: Option<String>,
    nama: Option<String>,
    name: Option<String>,
    user_name: Option<String>,
    role: Option<String>,
    tanggal: Option<String>,
    tanggal_request: Option<String>,
    tanggal_sesi: Option<String>,
    jenis: Option<String>,
    jenis_koreksi: Option<String>,
    jam: Option<String>,
    jam_request: Option<String>,
    alasan: Option<String>,
    foto: Option<String>,
    foto_bukti: Option<String>,
    bukti_url: Option<String>,
    image: Option<String>,
    status_absen: Option<String>,
    lokasi: Option<String>,
    id: Option<String>,
    handover_id: Option<String>,
    sku_id: Option<String>,
    entry_id: Option<String>,
    id_correction: Option<String>,
    #[serde(default, deserialize_with = "lenient_usize")]
    row_idx: Option<usize>,
    #[serde(default, deserialize_with = "lenient_usize")]
    alert_idx: Option<usize>,
    resolver_name: Option<String>,
    target_penerima: Option<String>,
    target: Option<String>,
    pending_task: Option<String>,
    note: Option<String>,
    catatan: Option<String>,
    detail_sku: Option<String>,
    brand: Option<String>,
    brand_name: Option<String>,
    claim_brand: Option<String>,
    status_sku: Option<String>,
    kondisi_sku: Option<String>,
    platform: Option<String>,
    sesi: Option<String>,
    host: Option<String>,
    audio: Option<String>,
    visual: Option<String>,
    issue: Option<String>,
    switch_host: Option<String>,
    id_jadwal: Option<String>,
    jenis_backup: Option<String>,
    shift: Option<String>,
    shift_bertugas: Option<String>,
    shift_aktif: Option<String>,
    #[serde(default, deserialize_with = "lenient_f64")]
    total_sesi: Option<f64>,
    #[serde(default, deserialize_with = "lenient_f64")]
    total_sesi_live: Option<f64>,
    status_studio: Option<String>,
    status_host: Option<String>,
    detail_studio: Option<String>,
    detail_host: Option<String>,
    detail_kendala_studio: Option<String>,
    kondisi_sku_field: Option<String>,
    #[serde(default, deserialize_with = "lenient_bool")]
    set_etalase_bonus: Option<bool>,
    #[serde(default, deserialize_with = "lenient_bool")]
    smooth_night_ops: Option<bool>,
    #[serde(default, deserialize_with = "lenient_bool")]
    done: Option<bool>,
    #[serde(default, deserialize_with = "lenient_bool")]
    reported: Option<bool>,
    #[serde(default, deserialize_with = "lenient_bool")]
    sudah_reported: Option<bool>,
    status: Option<String>,
    status_penyelesaian: Option<String>,
    #[serde(default, deserialize_with = "lenient_i64")]
    created_at: Option<i64>,
    date_label: Option<String>,
    month_key: Option<String>,
    items: Option<Vec<GmvItemInput>>,
    claims: Option<Vec<Value>>,
    brands: Option<Vec<Value>>,
    alerts: Option<Vec<Value>>,
    #[serde(default, deserialize_with = "lenient_i64")]
    patrol_target: Option<i64>,
    #[serde(default, deserialize_with = "lenient_i64")]
    host_report_target: Option<i64>,
    #[serde(default, deserialize_with = "lenient_i64")]
    sesi_berjalan: Option<i64>,
    #[serde(default, deserialize_with = "lenient_i64")]
    sesi_terekam: Option<i64>,
    status_record: Option<String>,
    #[serde(default, deserialize_with = "lenient_bool")]
    arsip_verified: Option<bool>,
    local_pc_path: Option<String>,
    handover_note: Option<String>,
    detail_temuan: Option<String>,
    live_session: Option<String>,
    evidence_base64: Option<String>,
    monitoring_name: Option<String>,
    lantai: Option<String>,
    area: Option<String>,
    poin: Option<String>,
    temuan: Option<String>,
    pic_perbaikan: Option<String>,
    target_selesai: Option<String>,
    pelapor: Option<String>,
    #[serde(default, deserialize_with = "lenient_bool")]
    replace_all: Option<bool>,
    rows: Option<Vec<ScheduleImportRow>>,
    operator: Option<String>,
    kategori: Option<String>,
    keterangan: Option<String>,
    pic_name: Option<String>,
    target_role: Option<String>,
    decision: Option<String>,
    photo_base64: Option<String>,
    media_type: Option<String>,
    recovery_code: Option<String>,
    new_password: Option<String>,
    title: Option<String>,
    category: Option<String>,
    challenger: Option<String>,
    opponent: Option<String>,
    metric: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
struct GmvItemInput {
    tanggal_sesi: Option<String>,
    tanggal: Option<String>,
    brand: Option<String>,
    platform: Option<String>,
    sesi: Option<String>,
}

#[derive(Debug, Deserialize, Serialize, Default)]
#[serde(rename_all = "camelCase")]
struct ScheduleImportRow {
    tanggal: Option<String>,
    day: Option<String>,
    ls_time: Option<String>,
    duration: Option<String>,
    brand: Option<String>,
    platform: Option<String>,
    host: Option<String>,
    dresscode: Option<String>,
    studio: Option<String>,
}

// ============================================================================
// ENTRYPOINT UTAMA
// ============================================================================
/// Thread utama Windows hanya punya stack 1 MB (Linux 8 MB), dan build debug membuat future async
/// sangat besar -> STATUS_STACK_OVERFLOW. Runtime dijalankan di thread berstack besar, dan worker
/// Tokio juga diberi stack lebih besar.
fn main() {
    let handle = std::thread::Builder::new()
        .name("orbiz-main".to_string())
        .stack_size(128 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_stack_size(16 * 1024 * 1024)
                .build()
                .expect("Gagal membuat runtime Tokio")
                .block_on(async_main())
        })
        .expect("Gagal membuat thread utama");
    if handle.join().is_err() {
        std::process::exit(1);
    }
}

async fn async_main() {
    dotenvy::dotenv().ok();
    tracing_subscriber::fmt()
        .with_env_filter(
            std::env::var("RUST_LOG").unwrap_or_else(|_| "orbiz_operator_backend=info,tower_http=info".to_string()),
        )
        .init();

    let db_path = std::env::var("TURSO_DB_PATH").unwrap_or_else(|_| "orbiz_op.db".to_string());
    let turso_url = env_clean("TURSO_DATABASE_URL").unwrap_or_default();
    let turso_token = env_clean("TURSO_AUTH_TOKEN").unwrap_or_default();
    for name in ["TURSO_DATABASE_URL", "TURSO_AUTH_TOKEN", "GOOGLE_SHEETS_BRIDGE_URL", "GOOGLE_SHEETS_BRIDGE_TOKEN"] {
        match env_clean(name) {
            Some(v) => info!("env {}: terisi ({} karakter)", name, v.chars().count()),
            None => warn!("env {}: KOSONG / tidak terbaca oleh container", name),
        }
    }

    let remote_cfg = if !turso_url.is_empty() && !turso_token.is_empty() {
        Some((turso_url.clone(), turso_token.clone()))
    } else {
        None
    };
    let db = if !turso_url.is_empty() && !turso_token.is_empty() {
        let remote = libsql::Builder::new_remote(turso_url, turso_token)
            .build()
            .await
            .expect("Gagal menghubungkan ke Turso remote database");
        remote.connect().expect("Gagal membuka koneksi Turso remote")
    } else {
        if std::env::var("REQUIRE_TURSO").map(|v| v == "1").unwrap_or(false) {
            panic!("TURSO_DATABASE_URL / TURSO_AUTH_TOKEN belum diisi. Di server produksi backend menolak berjalan dengan database lokal (datanya akan hilang saat restart).");
        }
        warn!("Turso remote TIDAK dikonfigurasi: memakai database lokal '{}' (hanya untuk pengembangan).", db_path);
        let local = libsql::Builder::new_local(&db_path)
            .build()
            .await
            .expect("Gagal menginisialisasi database SQLite/libSQL lokal");
        local.connect().expect("Gagal membuka koneksi database lokal")
    };

    init_schema(&db).await.expect("Gagal menginisialisasi skema tabel Turso/libSQL");

    let state = Arc::new(AppState {
        db,
        turso_client: remote_cfg.as_ref().map(|_| {
            reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(30))
                // Tutup koneksi menganggur lebih cepat daripada server Turso, agar tidak memakai koneksi basi.
                .pool_idle_timeout(std::time::Duration::from_secs(4))
                .pool_max_idle_per_host(4)
                .build()
                .expect("Gagal membuat HTTP client Turso")
        }),
        remote: remote_cfg,
        http: Client::builder()
            .timeout(std::time::Duration::from_secs(90))
            .build()
            .expect("Gagal membuat HTTP client"),
        sheets_bridge_url: env_clean("GOOGLE_SHEETS_BRIDGE_URL"),
        sheets_bridge_token: env_clean("GOOGLE_SHEETS_BRIDGE_TOKEN"),
    });

    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods(Any)
        .allow_headers(Any);

    let app = Router::new()
        .route("/health", get(health_handler))
        .route("/diag", get(diag_handler))
        .route("/api", post(dispatch_handler))
        .with_state(state.clone())
        .layer(DefaultBodyLimit::max(15 * 1024 * 1024))
        .layer(tower_http::compression::CompressionLayer::new())
        .layer(cors)
        .layer(TraceLayer::new_for_http());

    if state.sheets_bridge_url.is_some() {
        if std::env::var("SYNC_BASELINE").map(|v| v == "1").unwrap_or(false) {
            info!("SYNC_BASELINE=1: mencatat kondisi Turso saat ini sebagai 'sudah tersinkron' tanpa mengirim ke sheet");
            for t in SYNC_TABLES {
                if let Err(e) = Box::pin(sync_table(&state, t, false)).await {
                    error!("Baseline sync gagal untuk {}: {}", t, e);
                }
            }
        }
        tokio::spawn(sync_worker(state.clone()));
    } else {
        warn!("GOOGLE_SHEETS_BRIDGE_URL belum diatur: mirror ke spreadsheet DINONAKTIFKAN dan upload foto akan gagal.");
    }

    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(8080);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));
    info!("OP-ORBIZ Rust Backend listening on http://{}", addr);

    let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
    axum::serve(listener, app).await.unwrap();
}

async fn health_handler() -> Json<Value> {
    Json(json!({
        "status": "ok",
        "service": "orbiz-operator-backend",
        "timezone": "Asia/Jakarta",
        "timestamp": now_jakarta().to_rfc3339(),
        "sheets": {
            "folder_id": FOLDER_ID,
            "main_spreadsheet_id": SPREADSHEET_ID,
            "users_spreadsheet_id": SPREADSHEET_USERS_ID,
            "running_live_spreadsheet_id": SPREADSHEET_RUNNING_LIVE_ID
        }
    }))
}

/// Baca env var: buang spasi dan tanda kutip pembungkus (kesalahan umum saat mengisi dashboard hosting).
fn env_clean(name: &str) -> Option<String> {
    let raw = std::env::var(name).ok()?;
    let mut v = raw.trim();
    for q in ['"', '\''] {
        if v.len() >= 2 && v.starts_with(q) && v.ends_with(q) {
            v = v[1..v.len() - 1].trim();
        }
    }
    if v.is_empty() { None } else { Some(v.to_string()) }
}

/// Bulan terakhir yang sudah dipastikan ditangani oleh pengecekan reset bulanan (lihat dashboard).
static MONTH_CHECKED: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

const BUILD_TAG: &str = "2026-12-15-batch3";

/// Diagnosis (dilindungi ?token=<GOOGLE_SHEETS_BRIDGE_TOKEN>): database mana yang dibaca backend ini.
async fn diag_handler(
    State(state): State<Arc<AppState>>,
    axum::extract::Query(q): axum::extract::Query<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let expected = state.sheets_bridge_token.clone().unwrap_or_default();
    if expected.is_empty() || q.get("token").map(|t| t.as_str()) != Some(expected.as_str()) {
        return (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" })));
    }
    let db = open_db(&state).await;
    let users = match db.query("SELECT COUNT(*) FROM users", ()).await {
        Ok(mut r) => match r.next().await {
            Ok(Some(row)) => row.get::<i64>(0).unwrap_or(-1),
            _ => -1,
        },
        Err(_) => -1,
    };
    let hashed = match db.query("SELECT COUNT(*) FROM users WHERE password LIKE '$argon2%'", ()).await {
        Ok(mut r) => match r.next().await {
            Ok(Some(row)) => row.get::<i64>(0).unwrap_or(-1),
            _ => -1,
        },
        Err(_) => -1,
    };
    let host = state
        .remote
        .as_ref()
        .map(|(u, _)| u.replace("libsql://", "").replace("https://", ""));
    (
        StatusCode::OK,
        Json(json!({
            "build": BUILD_TAG,
            "mode": if state.remote.is_some() { "remote" } else { "local" },
            "db_host": host,
            "users": users,
            "users_hashed": hashed
        })),
    )
}

async fn dispatch_handler(
    State(state): State<Arc<AppState>>,
    body: axum::body::Bytes,
) -> (StatusCode, Json<Value>) {
    // Frontend mengirim body tanpa header Content-Type JSON (menghindari preflight CORS),
    // jadi body diparse manual dan tidak bergantung pada content-type.
    let mut req: ApiRequest = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "success": false, "message": format!("Body request bukan JSON valid: {}", e) })),
            );
        }
    };
    let action = req.action.trim().to_string();

    if let Err(msg) = offload_photos(&state, &action, &mut req).await {
        error!("Upload foto gagal untuk '{}': {}", action, msg);
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({ "success": false, "message": format!("Gagal mengunggah foto: {}", msg) })),
        );
    }

    let db = open_db(&state).await;
    let res = match action.as_str() {
        "login" => handle_login(&db, req).await,
        "registerAccount" => handle_register_account(&db, req).await,
        "recoverPassword" => handle_recover_password(&db, req).await,
        "uploadProfilePhoto" => handle_upload_profile_photo(&db, req).await,
        "getKpiDashboard" | "getDashboardData" | "loadKpiDashboard" => {
            handle_get_kpi_dashboard(&state, &db, req).await
        }
        "saveRunningLive" => handle_save_running_live(&db, req).await,
        "logBackupHost" => handle_log_backup_host(&db, req).await,
        "submitAttendance" | "processAbsen" => handle_process_absen(&db, req).await,
        "getLogbook" => handle_get_logbook(&db, req).await,
        "submitCorrection" => handle_submit_correction(&db, req).await,
        "getPendingCorrections" => handle_get_pending_corrections(&db).await,
        "approveCorrection" => handle_approve_correction(&db, req).await,
        "rejectCorrection" => handle_reject_correction(&db, req).await,
        "saveLiveReadiness" => handle_save_live_readiness(&db, req).await,
        "submitModReport" => handle_submit_mod_report(&db, req).await,
        "saveGmvOwnershipLog" | "submitGmvOwnership" => handle_save_gmv_ownership_log(&db, req).await,
        "saveHandover" => handle_save_handover(&db, req).await,
        "toggleHandover" => handle_toggle_handover(&db, req).await,
        "deleteHandover" => handle_delete_handover(&db, req).await,
        "saveSkuReport" | "toggleSkuReport" | "deleteSkuReport" => {
            handle_sku_report_action(&db, req).await
        }
        "submitMonitoringReport" => handle_submit_monitoring_report(&db, req).await,
        "submitQcPatrol" => handle_submit_qc_patrol(&db, req).await,
        "resolveQcAlert" => handle_resolve_qc_alert(&db, req).await,
        "importJadwalBatch" => handle_import_jadwal_batch(&db, req).await,
        "clearActiveJadwal" => handle_clear_active_jadwal(&db).await,
        "submitAuditGlitch" => handle_submit_audit_glitch(&db, req).await,
        "approveOvertime" => handle_approve_overtime(&db, req).await,
        "resetRolePoints" => handle_reset_role_points(&db, req).await,
        "savePersonalNote" => handle_save_personal_note(&db, req).await,
        "createRivalChallenge" => handle_create_rival_challenge(&db, req).await,
        other => Ok(json!({
            "success": false,
            "message": format!("Aksi tidak dikenal: {}", other)
        })),
    };

    // Mirror ke Google Sheets: hanya setelah aksi BERHASIL, lewat antrean (sync_dirty).
    if let Ok(payload) = &res {
        let ok = payload.get("success").and_then(|v| v.as_bool()).unwrap_or(true);
        let tables = tables_for_action(&action);
        if ok && !tables.is_empty() {
            if let Err(e) = mark_dirty(&db, tables).await {
                error!("Gagal menandai antrean sync untuk '{}': {}", action, e);
            }
        }
    }

    match res {
        Ok(payload) => (StatusCode::OK, Json(payload)),
        Err(e) => {
            error!("Error pada action '{}': {}", action, e);
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "success": false,
                    "message": format!("Error Server: {}", e)
                })),
            )
        }
    }
}

// ============================================================================
// BATCH SELECT: banyak query dalam SATU permintaan HTTP (Hrana pipeline) + koneksi dipakai ulang.
// Library libsql membuka koneksi baru untuk setiap query dan menjalankannya berurutan, sehingga
// dashboard (±20 query) harus menunggu ±20 perjalanan jaringan. Di sini semuanya dikirim sekaligus.
// ============================================================================
#[derive(Clone, Debug)]
enum Cell {
    Null,
    Int(i64),
    Real(f64),
    Text(String),
}

struct MemRow(Vec<Cell>);

trait FromCell: Sized {
    fn from_cell(c: &Cell) -> Result<Self, libsql::Error>;
}
impl FromCell for String {
    fn from_cell(c: &Cell) -> Result<Self, libsql::Error> {
        match c {
            Cell::Text(t) => Ok(t.clone()),
            Cell::Null => Err(libsql::Error::NullValue),
            _ => Err(libsql::Error::InvalidColumnType),
        }
    }
}
impl FromCell for i64 {
    fn from_cell(c: &Cell) -> Result<Self, libsql::Error> {
        match c {
            Cell::Int(i) => Ok(*i),
            Cell::Real(f) => Ok(*f as i64),
            Cell::Null => Err(libsql::Error::NullValue),
            _ => Err(libsql::Error::InvalidColumnType),
        }
    }
}
impl FromCell for f64 {
    fn from_cell(c: &Cell) -> Result<Self, libsql::Error> {
        match c {
            Cell::Real(f) => Ok(*f),
            Cell::Int(i) => Ok(*i as f64),
            Cell::Null => Err(libsql::Error::NullValue),
            _ => Err(libsql::Error::InvalidColumnType),
        }
    }
}
impl MemRow {
    fn get<T: FromCell>(&self, idx: i32) -> Result<T, libsql::Error> {
        match self.0.get(idx as usize) {
            Some(c) => T::from_cell(c),
            None => Err(libsql::Error::InvalidColumnIndex),
        }
    }
}

struct MemRows {
    it: std::vec::IntoIter<MemRow>,
}
impl MemRows {
    async fn next(&mut self) -> Result<Option<MemRow>, libsql::Error> {
        Ok(self.it.next())
    }
}

fn turso_http_base(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    if let Some(rest) = u.strip_prefix("libsql://").or_else(|| u.strip_prefix("wss://")) {
        format!("https://{}", rest)
    } else if let Some(rest) = u.strip_prefix("ws://") {
        format!("http://{}", rest)
    } else {
        u.to_string()
    }
}

fn cell_from_json(v: &Value) -> Cell {
    match v.get("type").and_then(|t| t.as_str()) {
        Some("integer") => Cell::Int(
            v.get("value")
                .and_then(|x| x.as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| x.as_i64()))
                .unwrap_or(0),
        ),
        Some("float") => Cell::Real(v.get("value").and_then(|x| x.as_f64()).unwrap_or(0.0)),
        Some("text") => Cell::Text(v.get("value").and_then(|x| x.as_str()).unwrap_or("").to_string()),
        _ => Cell::Null,
    }
}

fn parse_pipeline(txt: &str, n: usize) -> Result<Vec<MemRows>, libsql::Error> {
    let v: Value = serde_json::from_str(txt)
        .map_err(|e| libsql::Error::Misuse(format!("balasan Turso bukan JSON: {}", e)))?;
    let results = v
        .get("results")
        .and_then(|r| r.as_array())
        .ok_or_else(|| libsql::Error::Misuse("balasan Turso tanpa 'results'".to_string()))?;
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let item = results
            .get(i)
            .ok_or_else(|| libsql::Error::Misuse("balasan Turso kurang lengkap".to_string()))?;
        if item.get("type").and_then(|t| t.as_str()) == Some("error") {
            let msg = item
                .get("error")
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .unwrap_or("error tak dikenal");
            return Err(libsql::Error::Misuse(format!("query ke-{} gagal: {}", i, msg)));
        }
        let rows_json = item
            .get("response")
            .and_then(|r| r.get("result"))
            .and_then(|r| r.get("rows"))
            .and_then(|r| r.as_array())
            .cloned()
            .unwrap_or_default();
        let rows: Vec<MemRow> = rows_json
            .iter()
            .map(|row| MemRow(row.as_array().map(|cells| cells.iter().map(cell_from_json).collect()).unwrap_or_default()))
            .collect();
        out.push(MemRows { it: rows.into_iter() });
    }
    Ok(out)
}

/// Jalankan satu query lewat koneksi libsql biasa dan simpan hasilnya di memori (mode lokal / cadangan).
async fn mem_query(db: &libsql::Connection, sql: &str, args: Vec<String>) -> Result<MemRows, libsql::Error> {
    let params: Vec<libsql::Value> = args.into_iter().map(libsql::Value::Text).collect();
    let mut rows = db.query(sql, libsql::params_from_iter(params)).await?;
    let ncols = rows.column_count();
    let mut out = Vec::new();
    while let Some(r) = rows.next().await? {
        let mut cells = Vec::with_capacity(ncols as usize);
        for i in 0..ncols {
            cells.push(match r.get_value(i)? {
                libsql::Value::Null => Cell::Null,
                libsql::Value::Integer(n) => Cell::Int(n),
                libsql::Value::Real(f) => Cell::Real(f),
                libsql::Value::Text(t) => Cell::Text(t),
                libsql::Value::Blob(_) => Cell::Null,
            });
        }
        out.push(MemRow(cells));
    }
    Ok(MemRows { it: out.into_iter() })
}

/// Semua SELECT dikirim dalam satu permintaan HTTP ke Turso. Tanpa Turso remote (mode lokal), dijalankan berurutan.
async fn select_batch(
    state: &AppState,
    db: &libsql::Connection,
    stmts: Vec<(&str, Vec<String>)>,
) -> Result<Vec<MemRows>, libsql::Error> {
    if let (Some((url, token)), Some(client)) = (&state.remote, &state.turso_client) {
        let mut reqs: Vec<Value> = stmts
            .iter()
            .map(|(sql, args)| {
                json!({
                    "type": "execute",
                    "stmt": {
                        "sql": sql,
                        "args": args.iter().map(|a| json!({"type": "text", "value": a})).collect::<Vec<_>>()
                    }
                })
            })
            .collect();
        reqs.push(json!({ "type": "close" }));
        let body = json!({ "requests": reqs }).to_string();
        let endpoint = format!("{}/v2/pipeline", turso_http_base(url));

        let mut last = String::new();
        for attempt in 0..3u64 {
            match client
                .post(&endpoint)
                .bearer_auth(token)
                .header("Content-Type", "application/json")
                .body(body.clone())
                .send()
                .await
            {
                Ok(resp) => {
                    let status = resp.status();
                    match resp.text().await {
                        Ok(txt) if status.is_success() => return parse_pipeline(&txt, stmts.len()),
                        Ok(txt) => last = format!("HTTP {}: {}", status, txt.chars().take(200).collect::<String>()),
                        Err(e) => last = e.to_string(),
                    }
                }
                Err(e) => last = e.to_string(),
            }
            tokio::time::sleep(std::time::Duration::from_millis(150 * (attempt + 1))).await;
        }
        return Err(libsql::Error::Misuse(format!("batch ke Turso gagal: {}", last)));
    }

    let mut out = Vec::with_capacity(stmts.len());
    for (sql, args) in stmts {
        out.push(mem_query(db, sql, args).await?);
    }
    Ok(out)
}

// ============================================================================
// SKEMA DATABASE TURSO / LIBSQL
// ============================================================================
async fn init_schema(db: &libsql::Connection) -> Result<(), libsql::Error> {
    let statements = [
        "CREATE TABLE IF NOT EXISTS users (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            nama TEXT NOT NULL,
            username TEXT NOT NULL UNIQUE,
            password TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'OPERATOR',
            total_xp INTEGER NOT NULL DEFAULT 0,
            photo_url TEXT NOT NULL DEFAULT '',
            banner_url TEXT NOT NULL DEFAULT ''
        )",
        "CREATE TABLE IF NOT EXISTS absen (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            tanggal TEXT NOT NULL,
            nama TEXT NOT NULL,
            jam_masuk TEXT NOT NULL DEFAULT '',
            foto_masuk TEXT NOT NULL DEFAULT '',
            jam_keluar TEXT NOT NULL DEFAULT '',
            foto_keluar TEXT NOT NULL DEFAULT '',
            durasi_label TEXT NOT NULL DEFAULT '',
            maps_link TEXT NOT NULL DEFAULT '',
            lokasi_status TEXT NOT NULL DEFAULT '',
            overtime_status TEXT NOT NULL DEFAULT ''
        )",
        "CREATE TABLE IF NOT EXISTS attendance_correction (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            id_correction TEXT NOT NULL,
            timestamp_iso TEXT NOT NULL,
            nama TEXT NOT NULL,
            tanggal_request TEXT NOT NULL,
            jenis_koreksi TEXT NOT NULL,
            jam_request TEXT NOT NULL,
            alasan TEXT NOT NULL,
            foto_bukti TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'Pending'
        )",
        "CREATE TABLE IF NOT EXISTS logbook (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            tanggal TEXT NOT NULL,
            nama TEXT NOT NULL,
            tugas TEXT NOT NULL,
            jam TEXT NOT NULL,
            durasi TEXT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS jadwal_live (
            id_jadwal TEXT PRIMARY KEY,
            tanggal TEXT NOT NULL,
            day_name TEXT NOT NULL DEFAULT '',
            ls_time TEXT NOT NULL,
            start_hour REAL NOT NULL DEFAULT 0,
            end_hour REAL NOT NULL DEFAULT 24,
            duration TEXT NOT NULL DEFAULT '',
            brand TEXT NOT NULL,
            platform TEXT NOT NULL DEFAULT '',
            host TEXT NOT NULL DEFAULT '',
            dresscode TEXT NOT NULL DEFAULT '',
            studio TEXT NOT NULL DEFAULT '',
            checked_in_by TEXT NOT NULL DEFAULT ''
        )",
        "CREATE TABLE IF NOT EXISTS database_running_live (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            tanggal TEXT NOT NULL,
            waktu_check_in TEXT NOT NULL,
            nama TEXT NOT NULL,
            brand TEXT NOT NULL,
            platform TEXT NOT NULL,
            sesi TEXT NOT NULL,
            host TEXT NOT NULL,
            audio_output TEXT NOT NULL,
            visual_output TEXT NOT NULL,
            issue TEXT NOT NULL DEFAULT 'Tidak ada',
            switch_host TEXT NOT NULL DEFAULT '-',
            backup_host TEXT NOT NULL DEFAULT '-'
        )",
        "CREATE TABLE IF NOT EXISTS live_readiness (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp_iso TEXT NOT NULL,
            tanggal TEXT NOT NULL,
            shift_bertugas TEXT NOT NULL,
            nama_mod TEXT NOT NULL,
            total_sesi_live INTEGER NOT NULL DEFAULT 0,
            status_studio TEXT NOT NULL,
            detail_kendala_studio TEXT NOT NULL DEFAULT '-'
        )",
        "CREATE TABLE IF NOT EXISTS mod_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp_iso TEXT NOT NULL,
            tanggal TEXT NOT NULL,
            shift TEXT NOT NULL,
            nama_mod TEXT NOT NULL,
            total_sesi INTEGER NOT NULL DEFAULT 0,
            kondisi_sku TEXT NOT NULL DEFAULT '-',
            detail_sku TEXT NOT NULL DEFAULT '-',
            status_host TEXT NOT NULL DEFAULT '',
            detail_report_host TEXT NOT NULL DEFAULT '-',
            xp_earned INTEGER NOT NULL DEFAULT 0
        )",
        "CREATE TABLE IF NOT EXISTS gmv_ownership_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp_iso TEXT NOT NULL,
            tanggal_sesi TEXT NOT NULL,
            nama_mod TEXT NOT NULL,
            brand TEXT NOT NULL,
            platform TEXT NOT NULL DEFAULT 'TikTok',
            sesi TEXT NOT NULL DEFAULT '-',
            status_klaim TEXT NOT NULL DEFAULT 'Claimed'
        )",
        "CREATE TABLE IF NOT EXISTS handover_archive (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            entry_id TEXT NOT NULL,
            timestamp_iso TEXT NOT NULL,
            tanggal TEXT NOT NULL,
            shift TEXT NOT NULL DEFAULT '-',
            nama_mod TEXT NOT NULL,
            target_penerima TEXT NOT NULL DEFAULT '',
            pending_task TEXT NOT NULL,
            status_handover TEXT NOT NULL DEFAULT 'Belum Selesai',
            created_at_ms INTEGER NOT NULL DEFAULT 0
        )",
        "CREATE TABLE IF NOT EXISTS sku_report (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            entry_id TEXT NOT NULL,
            timestamp_iso TEXT NOT NULL,
            tanggal TEXT NOT NULL,
            shift TEXT NOT NULL DEFAULT '-',
            nama_pelapor TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'OPERATOR',
            brand TEXT NOT NULL DEFAULT '',
            status_sku TEXT NOT NULL DEFAULT 'Aman',
            catatan TEXT NOT NULL DEFAULT '-',
            status_penyelesaian TEXT NOT NULL DEFAULT 'Belum Selesai',
            created_at_ms INTEGER NOT NULL DEFAULT 0
        )",
        "CREATE TABLE IF NOT EXISTS monitoring_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp_iso TEXT NOT NULL,
            tanggal TEXT NOT NULL,
            shift TEXT NOT NULL,
            nama_monitoring TEXT NOT NULL,
            sesi_berjalan INTEGER NOT NULL DEFAULT 0,
            sesi_terekam INTEGER NOT NULL DEFAULT 0,
            status_record TEXT NOT NULL,
            arsip_verified TEXT NOT NULL DEFAULT 'NO',
            local_pc_path TEXT NOT NULL DEFAULT '-',
            handover_note TEXT NOT NULL DEFAULT '-',
            detail_temuan TEXT NOT NULL DEFAULT '-',
            xp_earned INTEGER NOT NULL DEFAULT 0
        )",
        "CREATE TABLE IF NOT EXISTS qc_patrol (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp_iso TEXT NOT NULL,
            tanggal TEXT NOT NULL,
            nama_monitoring TEXT NOT NULL,
            putaran INTEGER NOT NULL DEFAULT 1,
            summary TEXT NOT NULL DEFAULT '',
            alerts_json TEXT NOT NULL DEFAULT '[]'
        )",
        "CREATE TABLE IF NOT EXISTS audit_glitch (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp_iso TEXT NOT NULL,
            tanggal TEXT NOT NULL,
            brand TEXT NOT NULL,
            sesi TEXT NOT NULL,
            operator_terkait TEXT NOT NULL,
            kategori_error TEXT NOT NULL,
            keterangan TEXT NOT NULL,
            dicatat_oleh TEXT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS season_archive (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            timestamp_iso TEXT NOT NULL,
            reset_by TEXT NOT NULL,
            target_reset TEXT NOT NULL,
            jumlah_kru INTEGER NOT NULL DEFAULT 0,
            ranking_snapshot TEXT NOT NULL DEFAULT '',
            top3_json TEXT NOT NULL DEFAULT ''
        )",
        "CREATE TABLE IF NOT EXISTS app_meta (
            meta_key TEXT PRIMARY KEY,
            meta_val TEXT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS sync_dirty (
            table_name TEXT PRIMARY KEY,
            marked_at TEXT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS sync_hash (
            table_name TEXT NOT NULL,
            row_id TEXT NOT NULL,
            hash TEXT NOT NULL,
            PRIMARY KEY (table_name, row_id)
        )",
        "CREATE TABLE IF NOT EXISTS personal_notes (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            tanggal TEXT NOT NULL,
            nama TEXT NOT NULL,
            role TEXT NOT NULL DEFAULT 'OPERATOR',
            category TEXT NOT NULL DEFAULT 'PERSONAL_NOTE',
            title TEXT NOT NULL,
            note TEXT NOT NULL,
            points_awarded INTEGER NOT NULL DEFAULT 10,
            created_at TEXT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS rival_challenges (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            challenger TEXT NOT NULL,
            opponent TEXT NOT NULL,
            metric TEXT NOT NULL DEFAULT 'XP',
            start_date TEXT NOT NULL,
            end_date TEXT NOT NULL,
            status TEXT NOT NULL DEFAULT 'ACTIVE',
            winner TEXT NOT NULL DEFAULT '',
            created_by TEXT NOT NULL,
            created_at TEXT NOT NULL
        )",
    ];

    for sql in statements {
        db.execute(sql, ()).await?;
    }
    let _ = db
        .execute("ALTER TABLE users ADD COLUMN recovery_code TEXT NOT NULL DEFAULT ''", ())
        .await;

    Ok(())
}

// ============================================================================
// HELPER WAKTU GMT+7 (ASIA/JAKARTA) & NAMA KRU
// ============================================================================
fn now_jakarta() -> DateTime<chrono_tz::Tz> {
    Utc::now().with_timezone(&Jakarta)
}

fn today_jakarta_str() -> String {
    now_jakarta().format("%Y-%m-%d").to_string()
}

fn normalize_person_name(raw: &str) -> String {
    raw.replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn is_same_person_name(a: &str, b: &str) -> bool {
    let na = normalize_person_name(a);
    let nb = normalize_person_name(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb {
        return true;
    }
    let wa: Vec<&str> = na.split(' ').collect();
    let wb: Vec<&str> = nb.split(' ').collect();
    let (shorter, longer) = if wa.len() <= wb.len() { (&wa, &wb) } else { (&wb, &wa) };
    if shorter.len() >= 2 {
        return shorter.iter().enumerate().all(|(idx, w)| longer.get(idx) == Some(w));
    }
    if shorter.len() == 1 && shorter[0].chars().count() >= 3 {
        return longer.first() == shorter.first();
    }
    false
}

fn format_date_clean(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    let date_part = s.split('T').next().unwrap_or(s).split(' ').next().unwrap_or(s);
    if let Ok(d) = NaiveDate::parse_from_str(date_part, "%Y-%m-%d") {
        return d.format("%Y-%m-%d").to_string();
    }
    if let Ok(d) = NaiveDate::parse_from_str(date_part, "%Y/%m/%d") {
        return d.format("%Y-%m-%d").to_string();
    }
    if let Ok(d) = NaiveDate::parse_from_str(date_part, "%d-%m-%Y") {
        return d.format("%Y-%m-%d").to_string();
    }
    if let Ok(d) = NaiveDate::parse_from_str(date_part, "%d/%m/%Y") {
        return d.format("%Y-%m-%d").to_string();
    }
    date_part.chars().take(10).collect()
}

fn format_time_clean(raw: &str) -> String {
    let s = raw.trim();
    if s.is_empty() {
        return String::new();
    }
    for token in s.split(|c: char| !c.is_ascii_digit() && c != ':') {
        let parts: Vec<&str> = token.split(':').filter(|p| !p.is_empty()).collect();
        if parts.len() >= 2 {
            if let (Ok(h), Ok(m)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
                let sec = parts.get(2).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
                if h <= 29 && m <= 59 && sec <= 59 {
                    return format!("{:02}:{:02}:{:02}", h, m, sec);
                }
            }
        }
    }
    s.to_string()
}

fn format_short_time_hm(raw: &str) -> String {
    let clean = format_time_clean(raw);
    if clean.is_empty() {
        return String::new();
    }
    let parts: Vec<&str> = clean.split(':').collect();
    if parts.len() >= 2 {
        if let (Ok(h), Ok(m)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
            return format!("{:02}:{:02}", h, m);
        }
    }
    clean
}

fn parse_time_hms(raw: &str) -> Option<(u32, u32, u32)> {
    let clean = format_time_clean(raw);
    let parts: Vec<&str> = clean.split(':').collect();
    if parts.len() < 2 {
        return None;
    }
    let h = parts[0].parse::<u32>().ok()?;
    let m = parts[1].parse::<u32>().ok()?;
    let s = parts.get(2).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
    if h <= 29 && m <= 59 && s <= 59 {
        Some((h, m, s))
    } else {
        None
    }
}

fn parse_slot_hours(slot: &str) -> Option<(f64, f64)> {
    let mut parts = slot.split('-');
    let start_str = parts.next()?.trim().replace('.', ":");
    let end_str = parts.next()?.trim().replace('.', ":");

    let parse_dec = |val: &str| -> Option<f64> {
        let mut sp = val.split(':');
        let h = sp.next()?.trim().parse::<f64>().ok()?;
        let m = sp.next().unwrap_or("0").trim().parse::<f64>().ok()?;
        Some(h + (m / 60.0))
    };

    let s_dec = parse_dec(&start_str)?;
    let mut e_dec = parse_dec(&end_str)?;
    if e_dec == 0.0 {
        e_dec = 24.0;
    }
    Some((s_dec, e_dec))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ShiftZoneInfo {
    zone: String,
    shift_label: String,
    is_on_time: bool,
    late_minutes: i64,
    deadline: String,
    min_h: f64,
    max_h: f64,
}

fn detect_shift_zone(time_str: &str, schedule_start_hours: &[f64]) -> ShiftZoneInfo {
    let Some((h, m, _)) = parse_time_hms(time_str) else {
        return ShiftZoneInfo {
            zone: "PAGI".to_string(),
            shift_label: "Shift Pagi (08.00 - 17.00)".to_string(),
            is_on_time: !LATE_FEATURE_ENABLED,
            late_minutes: 0,
            deadline: "08:05".to_string(),
            min_h: 8.0,
            max_h: 17.0,
        };
    };

    let dec = (h as f64) + (m as f64) / 60.0;

    if dec >= 23.0 || dec < 4.0 {
        let first_start = schedule_start_hours
            .iter()
            .copied()
            .filter(|&sh| (0.0..9.0).contains(&sh))
            .fold(0.0_f64, f64::min);
        let deadline_dec = first_start + (5.0 / 60.0);
        let dh = deadline_dec.floor() as u32;
        let dm = ((deadline_dec % 1.0) * 60.0).round() as u32;
        let actual_dec = if dec >= 23.0 { dec - 24.0 } else { dec };
        let diff_min = ((actual_dec - deadline_dec) * 60.0).round() as i64;
        return ShiftZoneInfo {
            zone: "KALONG".to_string(),
            shift_label: "Shift Kalong (00.00 - 09.00)".to_string(),
            is_on_time: !LATE_FEATURE_ENABLED || diff_min <= 0,
            late_minutes: if !LATE_FEATURE_ENABLED || diff_min <= 0 { 0 } else { diff_min },
            deadline: format!("{:02}:{:02}", dh, dm),
            min_h: 0.0,
            max_h: 9.0,
        };
    }

    if (4.0..7.0).contains(&dec) {
        let diff_min = ((dec - (6.0 + 5.0 / 60.0)) * 60.0).round() as i64;
        return ShiftZoneInfo {
            zone: "EARLY".to_string(),
            shift_label: "Shift Early (06.00 - 14.00)".to_string(),
            is_on_time: !LATE_FEATURE_ENABLED || diff_min <= 0,
            late_minutes: if !LATE_FEATURE_ENABLED || diff_min <= 0 { 0 } else { diff_min },
            deadline: "06:05".to_string(),
            min_h: 6.0,
            max_h: 14.0,
        };
    }

    if (7.0..13.0).contains(&dec) {
        let diff_min = ((dec - (8.0 + 5.0 / 60.0)) * 60.0).round() as i64;
        return ShiftZoneInfo {
            zone: "PAGI".to_string(),
            shift_label: "Shift Pagi (08.00 - 17.00)".to_string(),
            is_on_time: !LATE_FEATURE_ENABLED || diff_min <= 0,
            late_minutes: if !LATE_FEATURE_ENABLED || diff_min <= 0 { 0 } else { diff_min },
            deadline: "08:05".to_string(),
            min_h: 8.0,
            max_h: 17.0,
        };
    }

    if (13.0..17.0).contains(&dec) {
        let diff_min = ((dec - (15.0 + 5.0 / 60.0)) * 60.0).round() as i64;
        return ShiftZoneInfo {
            zone: "SORE".to_string(),
            shift_label: "Shift Sore (15.00 - 24.00)".to_string(),
            is_on_time: !LATE_FEATURE_ENABLED || diff_min <= 0,
            late_minutes: if !LATE_FEATURE_ENABLED || diff_min <= 0 { 0 } else { diff_min },
            deadline: "15:05".to_string(),
            min_h: 15.0,
            max_h: 24.0,
        };
    }

    let diff_min = ((dec - (18.0 + 5.0 / 60.0)) * 60.0).round() as i64;
    ShiftZoneInfo {
        zone: "LATE".to_string(),
        shift_label: "Shift Late Night (18.00 - 02.00)".to_string(),
        is_on_time: !LATE_FEATURE_ENABLED || diff_min <= 0,
        late_minutes: if !LATE_FEATURE_ENABLED || diff_min <= 0 { 0 } else { diff_min },
        deadline: "18:05".to_string(),
        min_h: 18.0,
        max_h: 26.0,
    }
}

fn compute_dynamic_targets(zone: &str, start_hours: &[f64], active_op_count: usize) -> (bool, usize, usize, usize, usize) {
    let (min_h, max_h) = match zone {
        "KALONG" => (0.0, 9.0),
        "EARLY" => (6.0, 14.0),
        "PAGI" => (8.0, 17.0),
        "SORE" => (15.0, 24.0),
        "LATE" => (18.0, 26.0),
        _ => (0.0, 24.0),
    };
    let zone_count = start_hours.iter().filter(|&&sh| sh >= min_h && sh < max_h).count();
    let has_schedule = !start_hours.is_empty();

    if !has_schedule || zone_count == 0 {
        return (has_schedule, zone_count, 5, 3, 2);
    }

    let ops = active_op_count.max(1);
    let fair_op_target = ((zone_count as f64) / (ops as f64)).ceil().clamp(1.0, 5.0) as usize;
    let patrol_target = if zone_count <= 3 { 1 } else if zone_count <= 8 { 2 } else { 3 };
    let hr_target = if zone_count <= 2 { 1 } else { 2 };

    (true, zone_count, fair_op_target, patrol_target, hr_target)
}

async fn add_user_xp(db: &libsql::Connection, target_name: &str, delta_xp: i64) -> Result<(), libsql::Error> {
    let mut rows = db.query("SELECT id, nama, total_xp FROM users", ()).await?;
    while let Some(row) = rows.next().await? {
        let id: i64 = row.get(0).unwrap_or(0);
        let nama: String = row.get(1).unwrap_or_default();
        let cur_xp: i64 = row.get(2).unwrap_or(0);
        if is_same_person_name(&nama, target_name) {
            let next_xp = (cur_xp + delta_xp).max(0);
            db.execute(
                "UPDATE users SET total_xp = ?1 WHERE id = ?2",
                libsql::params![next_xp, id],
            )
            .await?;
            break;
        }
    }
    Ok(())
}

// ============================================================================
// RESET BULANAN OTOMATIS (MVP & XP KRU KECUALI PIC)
// ============================================================================
async fn perform_monthly_reset_core(db: &libsql::Connection, now_dt: DateTime<chrono_tz::Tz>) -> Result<bool, libsql::Error> {
    let current_month_key = now_dt.format("%Y-%m").to_string();
    let mut meta_rows = db
        .query(
            "SELECT meta_val FROM app_meta WHERE meta_key = 'LAST_AUTO_RESET_MONTH'",
            (),
        )
        .await?;

    let last_reset_month: Option<String> = if let Some(r) = meta_rows.next().await? {
        r.get(0).ok()
    } else {
        None
    };

    let Some(prev_month) = last_reset_month else {
        db.execute(
            "INSERT OR REPLACE INTO app_meta (meta_key, meta_val) VALUES ('LAST_AUTO_RESET_MONTH', ?1)",
            libsql::params![current_month_key],
        )
        .await?;
        return Ok(false);
    };

    if prev_month == current_month_key {
        return Ok(false);
    }

    let bulan_indo = [
        "Januari", "Februari", "Maret", "April", "Mei", "Juni",
        "Juli", "Agustus", "September", "Oktober", "November", "Desember",
    ];
    let prev_date = if now_dt.month() == 1 {
        NaiveDate::from_ymd_opt(now_dt.year() - 1, 12, 1).unwrap()
    } else {
        NaiveDate::from_ymd_opt(now_dt.year(), now_dt.month() - 1, 1).unwrap()
    };
    let prev_month_key = prev_date.format("%Y-%m").to_string();
    let prev_month_label = format!("{} {}", bulan_indo[(prev_date.month() - 1) as usize], prev_date.year());

    let mut run_counts: HashMap<String, i64> = HashMap::new();
    let mut r_rows = db
        .query(
            "SELECT nama FROM database_running_live WHERE tanggal LIKE ?1",
            libsql::params![format!("{}%", prev_month_key)],
        )
        .await?;
    while let Some(r) = r_rows.next().await? {
        let n: String = r.get(0).unwrap_or_default();
        if !n.trim().is_empty() {
            *run_counts.entry(n.trim().to_string()).or_insert(0) += 1;
        }
    }

    let mut mod_counts: HashMap<String, i64> = HashMap::new();
    let mut m_rows = db
        .query(
            "SELECT nama_mod FROM mod_log WHERE tanggal LIKE ?1",
            libsql::params![format!("{}%", prev_month_key)],
        )
        .await?;
    while let Some(r) = m_rows.next().await? {
        let n: String = r.get(0).unwrap_or_default();
        if !n.trim().is_empty() {
            *mod_counts.entry(n.trim().to_string()).or_insert(0) += 1;
        }
    }

    let mut mon_counts: HashMap<String, i64> = HashMap::new();
    let mut mon_rows = db
        .query(
            "SELECT nama_monitoring FROM monitoring_log WHERE tanggal LIKE ?1",
            libsql::params![format!("{}%", prev_month_key)],
        )
        .await?;
    while let Some(r) = mon_rows.next().await? {
        let n: String = r.get(0).unwrap_or_default();
        if !n.trim().is_empty() {
            *mon_counts.entry(n.trim().to_string()).or_insert(0) += 1;
        }
    }

    #[derive(Serialize)]
    struct SnapshotEntry {
        name: String,
        role: String,
        xp: i64,
        #[serde(rename = "photoUrl")]
        photo_url: String,
        #[serde(rename = "bannerUrl")]
        banner_url: String,
        #[serde(rename = "activityCount")]
        activity_count: i64,
        #[serde(rename = "activityLabel")]
        activity_label: String,
    }

    let mut snapshot_list: Vec<SnapshotEntry> = Vec::new();
    let mut reset_count = 0_i64;
    let mut u_rows = db
        .query("SELECT id, nama, role, total_xp, photo_url, banner_url FROM users", ())
        .await?;
    while let Some(r) = u_rows.next().await? {
        let uid: i64 = r.get(0).unwrap_or(0);
        let uname: String = r.get(1).unwrap_or_default();
        let urole: String = r.get::<String>(2).unwrap_or_else(|_| "OPERATOR".to_string()).to_uppercase();
        let uxp: i64 = r.get(3).unwrap_or(0);
        let uphoto: String = r.get(4).unwrap_or_default();
        let ubanner: String = r.get(5).unwrap_or_default();
        if uname.trim().is_empty() || urole == "PIC" {
            continue;
        }
        let (act_count, act_label) = match urole.as_str() {
            "MOD" => (*mod_counts.get(&uname).unwrap_or(&0), "Shift Report"),
            "MONITORING" => (*mon_counts.get(&uname).unwrap_or(&0), "QC/Archive"),
            _ => (*run_counts.get(&uname).unwrap_or(&0), "Running"),
        };
        snapshot_list.push(SnapshotEntry {
            name: uname,
            role: urole,
            xp: uxp,
            photo_url: uphoto,
            banner_url: ubanner,
            activity_count: act_count,
            activity_label: act_label.to_string(),
        });
        db.execute("UPDATE users SET total_xp = 0 WHERE id = ?1", libsql::params![uid])
            .await?;
        reset_count += 1;
    }

    snapshot_list.sort_by(|a, b| b.xp.cmp(&a.xp));
    let snapshot_str = snapshot_list
        .iter()
        .enumerate()
        .map(|(idx, u)| {
            format!(
                "#{} {} ({}): {} XP [{} {}]",
                idx + 1,
                u.name,
                u.role,
                u.xp,
                u.activity_count,
                u.activity_label
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");

    let top3: Vec<&SnapshotEntry> = snapshot_list.iter().filter(|u| u.xp > 0).take(3).collect();
    let mvp_json = serde_json::to_string(&json!({
        "period": prev_month_label,
        "winners": top3
    }))
    .unwrap_or_default();

    let ts_str = now_dt.format("%Y-%m-%d %H:%M:%S").to_string();
    db.execute(
        "INSERT INTO season_archive (timestamp_iso, reset_by, target_reset, jumlah_kru, ranking_snapshot, top3_json)
         VALUES (?1, 'SYSTEM (Auto Monthly)', ?2, ?3, ?4, ?5)",
        libsql::params![
            ts_str,
            format!("MVP {}", prev_month_label),
            reset_count,
            if snapshot_str.is_empty() { "Nihil poin".to_string() } else { snapshot_str },
            mvp_json
        ],
    )
    .await?;

    db.execute(
        "INSERT OR REPLACE INTO app_meta (meta_key, meta_val) VALUES ('LAST_AUTO_RESET_MONTH', ?1)",
        libsql::params![current_month_key],
    )
    .await?;

    Ok(true)
}

// ============================================================================
// HANDLER LOGIN & PROFIL
// ============================================================================
async fn handle_login(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let uname_in = req.username.unwrap_or_default().trim().to_lowercase();
    let pass_in = req.password.unwrap_or_default().trim().to_string();
    let fail = json!({ "success": false, "message": "Username atau password salah!" });
    if uname_in.is_empty() || pass_in.is_empty() {
        return Ok(fail);
    }

    let found = {
        let mut rows = db
            .query(
                "SELECT id, nama, username, password, role, total_xp, photo_url, banner_url
                 FROM users WHERE lower(trim(username)) = ?1 LIMIT 1",
                libsql::params![uname_in.clone()],
            )
            .await?;
        match rows.next().await? {
            Some(r) => Some((
                r.get::<i64>(0).unwrap_or(0),
                r.get::<String>(1).unwrap_or_default(),
                r.get::<String>(2).unwrap_or_default().to_lowercase(),
                r.get::<String>(3).unwrap_or_default().trim().to_string(),
                r.get::<String>(4).unwrap_or_else(|_| "OPERATOR".to_string()).to_uppercase(),
                r.get::<i64>(5).unwrap_or(0),
                r.get::<String>(6).unwrap_or_default(),
                r.get::<String>(7).unwrap_or_default(),
            )),
            None => None,
        }
    };

    let Some((uid, nama, username, stored, role, total_xp, photo_url, banner_url)) = found else {
        warn!("login gagal: username '{}' tidak ditemukan di database", uname_in);
        return Ok(fail);
    };

    let is_hashed = stored.starts_with("$argon2");
    let ok = if is_hashed {
        match PasswordHash::new(&stored) {
            Ok(parsed) => Argon2::default().verify_password(pass_in.as_bytes(), &parsed).is_ok(),
            Err(_) => false,
        }
    } else {
        // Password lama (teks biasa): bandingkan lalu upgrade otomatis ke hash.
        let a = stored.as_bytes();
        let b = pass_in.as_bytes();
        a.len() == b.len() && a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
    };
    if !ok {
        warn!(
            "login gagal: username '{}' ditemukan tetapi password tidak cocok (tersimpan: {}, panjang input: {})",
            uname_in,
            if is_hashed { "hash" } else { "teks biasa" },
            pass_in.chars().count()
        );
        return Ok(fail);
    }

    if !is_hashed {
        let salt = SaltString::generate(&mut OsRng);
        if let Ok(h) = Argon2::default().hash_password(pass_in.as_bytes(), &salt) {
            if let Err(e) = db
                .execute("UPDATE users SET password = ?1 WHERE id = ?2", libsql::params![h.to_string(), uid])
                .await
            {
                error!("Gagal upgrade hash password user {}: {}", uid, e);
            }
        }
    }

    Ok(json!({
        "success": true,
        "name": nama,
        "username": username,
        "role": role,
        "totalXP": total_xp,
        "photoUrl": photo_url,
        "bannerUrl": banner_url
    }))
}

async fn handle_register_account(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let nama = req.nama.or(req.name).unwrap_or_default().trim().to_string();
    let username = req.username.unwrap_or_default().trim().to_lowercase();
    let password = req.password.unwrap_or_default().trim().to_string();
    let recovery_code = req.recovery_code.unwrap_or_default().trim().to_string();
    let raw_role = req.role.unwrap_or_else(|| "OPERATOR".to_string()).trim().to_uppercase();
    let role = match raw_role.as_str() {
        "MOD" | "MONITORING" => raw_role,
        _ => "OPERATOR".to_string(),
    };

    if nama.is_empty() || username.len() < 3 || password.len() < 4 || recovery_code.len() < 3 {
        return Ok(json!({
            "success": false,
            "message": "Lengkapi nama, username (min 3 karakter), password (min 4), dan kode pemulihan (min 3)."
        }));
    }

    let mut existing = db
        .query(
            "SELECT id FROM users WHERE lower(trim(username)) = ?1 LIMIT 1",
            libsql::params![username.clone()],
        )
        .await?;
    if existing.next().await?.is_some() {
        return Ok(json!({ "success": false, "message": "Username sudah terdaftar." }));
    }

    let salt = SaltString::generate(&mut OsRng);
    let Ok(hashed) = Argon2::default().hash_password(password.as_bytes(), &salt) else {
        return Ok(json!({ "success": false, "message": "Gagal mengenkripsi password." }));
    };

    db.execute(
        "INSERT INTO users (nama, username, password, role, total_xp, recovery_code)
         VALUES (?1, ?2, ?3, ?4, 0, ?5)",
        libsql::params![nama.clone(), username.clone(), hashed.to_string(), role.clone(), recovery_code],
    )
    .await?;

    Ok(json!({
        "success": true,
        "message": format!("Akun {} ({}) berhasil dibuat! Silakan login.", nama, role)
    }))
}

async fn handle_recover_password(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let username = req.username.unwrap_or_default().trim().to_lowercase();
    let recovery_in = req.recovery_code.unwrap_or_default().trim().to_string();
    let new_pass = req.new_password.or(req.password).unwrap_or_default().trim().to_string();

    if username.is_empty() || recovery_in.is_empty() || new_pass.len() < 4 {
        return Ok(json!({
            "success": false,
            "message": "Masukkan username, kode pemulihan, dan password baru (min 4 karakter)."
        }));
    }

    let mut rows = db
        .query(
            "SELECT id, nama, recovery_code FROM users WHERE lower(trim(username)) = ?1 LIMIT 1",
            libsql::params![username],
        )
        .await?;
    let Some(r) = rows.next().await? else {
        return Ok(json!({ "success": false, "message": "Username tidak ditemukan." }));
    };

    let uid: i64 = r.get(0).unwrap_or(0);
    let stored_nama: String = r.get(1).unwrap_or_default();
    let stored_code: String = r.get(2).unwrap_or_default();

    let verified = if !stored_code.trim().is_empty() {
        stored_code.trim() == recovery_in
    } else {
        is_same_person_name(&stored_nama, &recovery_in)
    };
    if !verified {
        return Ok(json!({ "success": false, "message": "Kode pemulihan atau nama verifikasi tidak cocok." }));
    }

    let salt = SaltString::generate(&mut OsRng);
    let Ok(hashed) = Argon2::default().hash_password(new_pass.as_bytes(), &salt) else {
        return Ok(json!({ "success": false, "message": "Gagal mengenkripsi password baru." }));
    };
    db.execute(
        "UPDATE users SET password = ?1 WHERE id = ?2",
        libsql::params![hashed.to_string(), uid],
    )
    .await?;

    Ok(json!({ "success": true, "message": "Password berhasil diperbarui. Silakan login." }))
}

async fn handle_upload_profile_photo(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let user_name = req.name.or(req.nama).unwrap_or_default().trim().to_string();
    let base64_str = req.photo_base64.unwrap_or_default();
    let is_banner = req.media_type.unwrap_or_default().trim().to_lowercase() == "banner";

    if user_name.is_empty() || !base64_str.starts_with("http") {
        return Ok(json!({ "success": false, "message": "Data foto tidak valid." }));
    }

    let direct_url = base64_str.clone();

    let mut updated = false;
    let mut rows = db.query("SELECT id, nama FROM users", ()).await?;
    while let Some(r) = rows.next().await? {
        let uid: i64 = r.get(0).unwrap_or(0);
        let unama: String = r.get(1).unwrap_or_default();
        if is_same_person_name(&unama, &user_name) {
            if is_banner {
                db.execute("UPDATE users SET banner_url = ?1 WHERE id = ?2", libsql::params![direct_url.clone(), uid])
                    .await?;
            } else {
                db.execute("UPDATE users SET photo_url = ?1 WHERE id = ?2", libsql::params![direct_url.clone(), uid])
                    .await?;
            }
            updated = true;
            break;
        }
    }

    if !updated {
        return Ok(json!({
            "success": false,
            "message": "Akun kru tidak ditemukan di sheet Users."
        }));
    }

    Ok(json!({
        "success": true,
        "message": if is_banner { "Banner profil berhasil diperbarui!" } else { "Foto profil berhasil diperbarui!" },
        "photoUrl": if is_banner { "" } else { direct_url.as_str() },
        "bannerUrl": if is_banner { direct_url.as_str() } else { "" }
    }))
}

// ============================================================================
// HANDLER KPI DASHBOARD & ANALYTICS BULANAN (GMT+7)
// ============================================================================
async fn handle_get_kpi_dashboard(state: &AppState, db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    // Pengecekan ganti bulan hanya perlu ke database sekali per bulan per proses (hasilnya diingat di memori),
    // bukan di setiap dashboard. Bila marker diubah manual di database, cukup restart backend.
    {
        let month_key = now.format("%Y-%m").to_string();
        let confirmed = MONTH_CHECKED.lock().map(|g| *g == month_key).unwrap_or(false);
        if !confirmed {
            perform_monthly_reset_core(db, now).await?;
            if let Ok(mut g) = MONTH_CHECKED.lock() {
                *g = month_key;
            }
        }
    }

    let today_str = now.format("%Y-%m-%d").to_string();
    let current_month_key = now.format("%Y-%m").to_string();
    let tomorrow_str = (now + chrono::Duration::days(1)).format("%Y-%m-%d").to_string();
    let now_time_str = now.format("%H:%M:%S").to_string();
    let now_dec_hour = (now.hour() as f64) + (now.minute() as f64) / 60.0;

    // Semua query bacaan dashboard saling lepas (hanya bergantung pada tanggal/bulan), jadi dikirim
    // dalam SATU permintaan HTTP ke Turso: sekitar satu perjalanan jaringan, bukan belasan.
    let month_like = format!("{}%", current_month_key);
    let mut batch = select_batch(
        state,
        db,
        vec![
            ("SELECT nama, username, role, total_xp, photo_url, banner_url FROM users", vec![]),
            (
                "SELECT tanggal, nama, audio_output, visual_output, sesi, host, issue, backup_host FROM database_running_live WHERE tanggal LIKE ?1",
                vec![month_like.clone()],
            ),
            ("SELECT tanggal, nama_mod FROM mod_log WHERE tanggal LIKE ?1", vec![month_like.clone()]),
            ("SELECT tanggal, nama_monitoring FROM monitoring_log WHERE tanggal LIKE ?1", vec![month_like.clone()]),
            (
                "SELECT reset_by, top3_json FROM season_archive WHERE reset_by LIKE '%Auto Monthly%' ORDER BY id DESC LIMIT 1",
                vec![],
            ),
            (
                "SELECT id_jadwal, tanggal, ls_time, start_hour, end_hour, brand, platform, host, studio, checked_in_by FROM jadwal_live WHERE tanggal >= ?1",
                vec![today_str.clone()],
            ),
            (
                "SELECT id, tanggal, nama, jam_masuk, foto_masuk, jam_keluar, foto_keluar, overtime_status FROM absen ORDER BY id ASC",
                vec![],
            ),
            ("SELECT nama_mod, tanggal_sesi FROM gmv_ownership_log WHERE tanggal_sesi LIKE ?1", vec![month_like.clone()]),
            (
                "SELECT id, timestamp_iso, tanggal, nama_monitoring, alerts_json FROM qc_patrol WHERE tanggal LIKE ?1 ORDER BY id ASC",
                vec![month_like.clone()],
            ),
            (SQL_FETCH_GMV_LOGS_CURRENT_MONTH, vec![]),
            (SQL_FETCH_HANDOVER_ARCHIVES_CURRENT_MONTH, vec![]),
            (SQL_FETCH_SKU_ARCHIVES_CURRENT_MONTH, vec![]),
        ],
    )
    .await?
    .into_iter();
    let mut take = || batch.next().expect("hasil batch kurang");
    let pre_users = take();
    let pre_running = take();
    let pre_mod = take();
    let pre_mon = take();
    let pre_arch = take();
    let pre_jad = take();
    let pre_abs = take();
    let pre_gmv = take();
    let pre_qc = take();
    let gmv_logs_pre = fetch_gmv_logs_current_month_from_rows(take(), &current_month_key).await?;
    let handover_pre = fetch_handover_archives_current_month_from_rows(take(), &current_month_key).await?;
    let sku_pre = fetch_sku_archives_current_month_from_rows(take(), &current_month_key).await?;

    let mut user_rows = pre_users;
    let mut users_all: Vec<(String, String, String, i64, String, String)> = Vec::new();
    while let Some(r) = user_rows.next().await? {
        users_all.push((
            r.get::<String>(0).unwrap_or_default().trim().to_string(),
            r.get::<String>(1).unwrap_or_default().trim().to_lowercase(),
            r.get::<String>(2).unwrap_or_else(|_| "OPERATOR".to_string()).trim().to_uppercase(),
            r.get::<i64>(3).unwrap_or(0),
            r.get::<String>(4).unwrap_or_default().trim().to_string(),
            r.get::<String>(5).unwrap_or_default().trim().to_string(),
        ));
    }

    let search_key = req
        .name
        .or(req.nama)
        .or(req.username)
        .or(req.user_id)
        .unwrap_or_default()
        .trim()
        .to_string();

    let mut operator_name = String::new();
    if !search_key.is_empty() {
        for (nama, username, _, _, _, _) in &users_all {
            if username == &search_key.to_lowercase() || is_same_person_name(nama, &search_key) {
                operator_name = nama.clone();
                break;
            }
        }
    }
    if operator_name.is_empty() {
        operator_name = "Keyla Seftiyani Hadiansyah".to_string();
    }

    let mut run_map: HashMap<String, i64> = HashMap::new();
    let mut clean_map: HashMap<String, i64> = HashMap::new();
    let mut mod_map: HashMap<String, i64> = HashMap::new();
    let mut mon_map: HashMap<String, i64> = HashMap::new();

    let mut run_q = pre_running;
    let mut sessions_today = 0_usize;
    let mut clean_sessions_today = 0_usize;
    let mut backup_host_today = 0_usize;
    let mut today_session_list = Vec::new();
    let mut run_by_date: HashMap<String, i64> = HashMap::new();
    let mut clean_by_date: HashMap<String, i64> = HashMap::new();
    let mut backup_by_date: HashMap<String, i64> = HashMap::new();

    while let Some(r) = run_q.next().await? {
        let d: String = r.get(0).unwrap_or_default();
        let nama: String = r.get::<String>(1).unwrap_or_default().trim().to_string();
        let audio: String = r.get(2).unwrap_or_default();
        let visual: String = r.get(3).unwrap_or_default();
        let sesi: String = r.get(4).unwrap_or_default();
        let issue: String = r.get(6).unwrap_or_default();
        let bk: String = r.get(7).unwrap_or_default();

        if nama.is_empty() {
            continue;
        }
        *run_map.entry(nama.clone()).or_insert(0) += 1;
        let is_clean = audio.contains("Aman") && visual.contains("Aman");
        if is_clean {
            *clean_map.entry(nama.clone()).or_insert(0) += 1;
        }

        if is_same_person_name(&nama, &operator_name) {
            *run_by_date.entry(d.clone()).or_insert(0) += 1;
            if is_clean {
                *clean_by_date.entry(d.clone()).or_insert(0) += 1;
            }
            if !bk.trim().is_empty() && bk.trim() != "-" {
                *backup_by_date.entry(d.clone()).or_insert(0) += 1;
            }
            if d == today_str {
                sessions_today += 1;
                let is_full_bk = bk.contains("[FULL]");
                if is_clean {
                    clean_sessions_today += 1;
                }
                if is_full_bk {
                    backup_host_today += 1;
                }
                today_session_list.push(json!({
                    "brand": r.get::<String>(3).unwrap_or_default(),
                    "sesi": sesi,
                    "clean": is_clean,
                    "isBackup": is_full_bk,
                    "issue": issue
                }));
            }
        }
    }

    let mut mod_q = pre_mod;
    let mut mod_submitted = false;
    let mut mod_by_date: HashMap<String, i64> = HashMap::new();
    while let Some(r) = mod_q.next().await? {
        let d: String = r.get(0).unwrap_or_default();
        let n: String = r.get::<String>(1).unwrap_or_default().trim().to_string();
        if !n.is_empty() {
            *mod_map.entry(n.clone()).or_insert(0) += 1;
        }
        if is_same_person_name(&n, &operator_name) {
            *mod_by_date.entry(d.clone()).or_insert(0) += 1;
            if d == today_str {
                mod_submitted = true;
            }
        }
    }

    let mut mon_q = pre_mon;
    let mut mon_submitted = false;
    let mut mon_by_date: HashMap<String, i64> = HashMap::new();
    while let Some(r) = mon_q.next().await? {
        let d: String = r.get(0).unwrap_or_default();
        let n: String = r.get::<String>(1).unwrap_or_default().trim().to_string();
        if !n.is_empty() {
            *mon_map.entry(n.clone()).or_insert(0) += 1;
        }
        if is_same_person_name(&n, &operator_name) {
            *mon_by_date.entry(d.clone()).or_insert(0) += 1;
            if d == today_str {
                mon_submitted = true;
            }
        }
    }

    let mut user_role_map: HashMap<String, String> = HashMap::new();
    let mut user_photo_map: HashMap<String, String> = HashMap::new();
    let mut user_banner_map: HashMap<String, String> = HashMap::new();
    let mut current_xp = 0_i64;
    let mut current_photo = String::new();
    let mut current_banner = String::new();
    let mut leaderboard = Vec::new();
    let mut all_users = Vec::new();

    for (nama, _, role, xp, photo, banner) in &users_all {
        if nama.is_empty() {
            continue;
        }
        let (act_count, act_label) = match role.as_str() {
            "MOD" => (*mod_map.get(nama).unwrap_or(&0), "Report"),
            "MONITORING" => (*mon_map.get(nama).unwrap_or(&0), "QC/Arsip"),
            _ => (*run_map.get(nama).unwrap_or(&0), "Running"),
        };
        user_role_map.insert(nama.clone(), role.clone());
        user_photo_map.insert(nama.clone(), photo.clone());
        user_banner_map.insert(nama.clone(), banner.clone());

        if is_same_person_name(nama, &operator_name) {
            current_xp = *xp;
            current_photo = photo.clone();
            current_banner = banner.clone();
        }

        let item = json!({
            "name": nama,
            "role": role,
            "xp": xp,
            "photoUrl": photo,
            "bannerUrl": banner,
            "activityCount": act_count,
            "activityLabel": act_label
        });
        all_users.push(item.clone());
        if role != "PIC" {
            leaderboard.push((*xp, item));
        }
    }
    leaderboard.sort_by(|a, b| b.0.cmp(&a.0));
    let leaderboard_json: Vec<Value> = leaderboard.into_iter().map(|(_, v)| v).collect();
    all_users.sort_by(|a, b| {
        a["name"]
            .as_str()
            .unwrap_or("")
            .cmp(b["name"].as_str().unwrap_or(""))
    });

    let mut monthly_mvp = Value::Null;
    let mut arch_q = pre_arch;
    if let Some(r) = arch_q.next().await? {
        let top3_raw: String = r.get(1).unwrap_or_default();
        if let Ok(mut parsed) = serde_json::from_str::<Value>(&top3_raw) {
            if let Some(winners) = parsed.get_mut("winners").and_then(|w| w.as_array_mut()) {
                for w in winners.iter_mut() {
                    if let Some(wname) = w.get("name").and_then(|s| s.as_str()).map(|s| s.to_string()) {
                        if let Some(p) = user_photo_map.get(&wname) {
                            w["photoUrl"] = json!(p);
                        }
                        if let Some(b) = user_banner_map.get(&wname) {
                            w["bannerUrl"] = json!(b);
                        }
                    }
                }
            }
            monthly_mvp = parsed;
        }
    }

    let mut jad_q = pre_jad;
    let mut today_schedules = Vec::new();
    let mut schedule_start_hours = Vec::new();
    let mut schedule_summary_map: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut has_tomorrow_schedule = false;
    let mut host_set: HashSet<String> = HashSet::new();
    let invalid_hosts = ["-", "host", "host 1", "host 2", "tba", "tbd", "none", "kosong", "n/a"];

    while let Some(r) = jad_q.next().await? {
        let id_j: String = r.get(0).unwrap_or_default();
        let j_date: String = format_date_clean(&r.get::<String>(1).unwrap_or_default());
        let ls_time: String = r.get::<String>(2).unwrap_or_default().trim().to_string();
        let (start_h, end_h) = parse_slot_hours(&ls_time).unwrap_or_else(|| {
            let sh = r.get::<f64>(3).unwrap_or(0.0);
            let mut eh = r.get::<f64>(4).unwrap_or(24.0);
            if eh == 0.0 {
                eh = 24.0;
            }
            (sh, eh)
        });
        let brand: String = r.get(5).unwrap_or_default();
        let platform: String = r.get(6).unwrap_or_default();
        let host: String = r.get::<String>(7).unwrap_or_default().trim().to_string();
        let studio: String = r.get(8).unwrap_or_default();
        let checked_by: String = r.get::<String>(9).unwrap_or_default().trim().to_string();

        if j_date == tomorrow_str {
            has_tomorrow_schedule = true;
        }
        if j_date == today_str {
            schedule_start_hours.push(start_h);
            today_schedules.push(json!({
                "id": id_j,
                "lsTime": ls_time,
                "startHour": start_h,
                "endHour": end_h,
                "brand": brand,
                "platform": platform,
                "host": host,
                "studio": studio,
                "checkedInBy": checked_by
            }));
        }
        if !j_date.is_empty() && j_date >= today_str {
            let entry = schedule_summary_map.entry(j_date).or_insert((0, 0));
            entry.0 += 1;
            if !checked_by.is_empty() {
                entry.1 += 1;
            }
        }
        if !host.is_empty() {
            for part in host.split(&[',', '/', '&'][..]) {
                let clean_h = part.trim();
                if !clean_h.is_empty() && !invalid_hosts.contains(&clean_h.to_lowercase().as_str()) {
                    host_set.insert(clean_h.to_uppercase());
                }
            }
        }
    }

    let mut unique_hosts: Vec<String> = host_set.into_iter().collect();
    unique_hosts.sort();

    let schedule_summary: Vec<Value> = schedule_summary_map
        .into_iter()
        .map(|(tanggal, (total, checked_in))| {
            json!({
                "tanggal": tanggal,
                "total": total,
                "checkedIn": checked_in
            })
        })
        .collect();

    let mut abs_q = pre_abs;
    let mut matched_today_absen: Option<Value> = None;
    let mut latest_user_prev_row: Option<(String, bool, u32, String, Value)> = None;
    let mut pending_overtime: Vec<Value> = Vec::new();
    let mut active_ops_by_zone: HashMap<String, HashSet<String>> = HashMap::new();
    let mut recent_map: HashMap<String, Value> = HashMap::new();
    let mut absen_month_map: HashMap<String, (bool, bool)> = HashMap::new();

    let today_naive = NaiveDate::parse_from_str(&today_str, "%Y-%m-%d").unwrap_or_else(|_| now.date_naive());

    while let Some(r) = abs_q.next().await? {
        let row_id: usize = r.get::<i64>(0).unwrap_or(0) as usize;
        let r_date = format_date_clean(&r.get::<String>(1).unwrap_or_default());
        let r_name: String = r.get::<String>(2).unwrap_or_default().trim().to_string();
        let r_in_full = format_time_clean(&r.get::<String>(3).unwrap_or_default());
        let r_in_hm = format_short_time_hm(&r_in_full);
        let r_in_photo: String = r.get(4).unwrap_or_default();
        let r_out_full = format_time_clean(&r.get::<String>(5).unwrap_or_default());
        let r_out_hm = format_short_time_hm(&r_out_full);
        let r_out_photo: String = r.get(6).unwrap_or_default();
        let r_ot_status: String = r.get::<String>(7).unwrap_or_default().trim().to_string();

        let mut durasi_raw = 0.0_f64;
        let p_in = parse_time_hms(&r_in_full);
        let p_out = parse_time_hms(&r_out_full);
        if let (Some((ih, im, isec)), Some((oh, om, osec))) = (p_in, p_out) {
            let in_min = (ih as f64) * 60.0 + (im as f64) + (isec as f64) / 60.0;
            let mut out_min = (oh as f64) * 60.0 + (om as f64) + (osec as f64) / 60.0;
            if out_min < in_min {
                out_min += 24.0 * 60.0;
            }
            durasi_raw = ((out_min - in_min) / 60.0).max(0.0);
            durasi_raw = (durasi_raw * 100.0).round() / 100.0;
        }

        if r_date == today_str && !r_name.is_empty() && !r_in_full.is_empty() {
            let z_info = detect_shift_zone(&r_in_full, &schedule_start_hours);
            let role_for_user = user_role_map.get(&r_name).cloned().unwrap_or_else(|| "OPERATOR".to_string());
            if role_for_user == "OPERATOR" {
                active_ops_by_zone.entry(z_info.zone).or_default().insert(r_name.clone());
            }
        }

        if is_same_person_name(&r_name, &operator_name) {
            if r_date.starts_with(&current_month_key) && (!r_in_hm.is_empty() || !r_out_hm.is_empty()) {
                absen_month_map.insert(r_date.clone(), (!r_in_hm.is_empty(), !r_out_hm.is_empty()));
            }
            if !r_in_hm.is_empty() || !r_out_hm.is_empty() {
                recent_map.insert(
                    r_date.clone(),
                    json!({
                        "tanggal": r_date,
                        "checkIn": r_in_hm,
                        "checkOut": r_out_hm,
                        "checkInPhoto": r_in_photo,
                        "checkOutPhoto": r_out_photo
                    }),
                );
            }
            if !r_in_hm.is_empty() || !r_out_hm.is_empty() {
                let eff_time = if !r_in_full.is_empty() { r_in_full.clone() } else { r_out_full.clone() };
                let z_info = detect_shift_zone(&eff_time, &schedule_start_hours);
                let cand = json!({
                    "tanggal": r_date,
                    "checkIn": r_in_hm,
                    "checkInPhoto": r_in_photo,
                    "fotoCheckIn": r_in_photo,
                    "checkOut": r_out_hm,
                    "checkOutPhoto": r_out_photo,
                    "fotoCheckOut": r_out_photo,
                    "durasiValid": durasi_raw.min(8.0),
                    "isOnTime": z_info.is_on_time,
                    "lateMinutes": z_info.late_minutes,
                    "shiftZone": z_info.zone,
                    "shiftLabel": z_info.shift_label,
                    "deadline": z_info.deadline
                });
                if r_date == today_str {
                    matched_today_absen = Some(cand);
                } else if !r_date.is_empty() && r_date < today_str {
                    latest_user_prev_row = Some((
                        r_date.clone(),
                        !r_out_hm.is_empty(),
                        p_in.map(|x| x.0).unwrap_or(0),
                        z_info.zone,
                        cand,
                    ));
                }
            }
        }

        if durasi_raw > 8.0 && r_ot_status != "APPROVED" && r_ot_status != "REJECTED" {
            pending_overtime.push(json!({
                "rowIdx": row_id,
                "nama": r_name,
                "tanggal": r_date,
                "durasiRaw": durasi_raw
            }));
        }
    }

    let today_absen = if let Some(m_today) = matched_today_absen {
        Some(m_today)
    } else if let Some((prev_date_str, has_out, in_hour, prev_zone, prev_cand)) = latest_user_prev_row {
        if let Ok(prev_nd) = NaiveDate::parse_from_str(&prev_date_str, "%Y-%m-%d") {
            let diff_days = (today_naive - prev_nd).num_days();
            let is_night_crossover = diff_days == 1
                && now_dec_hour < 5.0
                && (prev_zone == "LATE" || prev_zone == "KALONG" || in_hour >= 18);
            if !has_out && is_night_crossover {
                Some(prev_cand)
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let mut recent_absen = Vec::new();
    for d_off in 1..=3 {
        let key = (today_naive - chrono::Duration::days(d_off))
            .format("%Y-%m-%d")
            .to_string();
        recent_absen.push(recent_map.remove(&key).unwrap_or_else(|| {
            json!({
                "tanggal": key,
                "checkIn": "",
                "checkOut": "",
                "checkInPhoto": "",
                "checkOutPhoto": ""
            })
        }));
    }

    let effective_checkin_date = today_absen
        .as_ref()
        .and_then(|v| v.get("tanggal").and_then(|s| s.as_str()))
        .unwrap_or(&today_str)
        .to_string();

    let active_zone = today_absen
        .as_ref()
        .and_then(|v| v.get("shiftZone").and_then(|s| s.as_str()))
        .map(|s| s.to_string())
        .unwrap_or_else(|| detect_shift_zone(&now_time_str, &schedule_start_hours).zone);

    let active_ops_count = active_ops_by_zone
        .get(&active_zone)
        .map(|set| set.len())
        .unwrap_or(1)
        .max(1);

    let (_, zone_session_count, op_target_sessions, mon_patrol_target, _mon_host_report_target) =
        compute_dynamic_targets(&active_zone, &schedule_start_hours, active_ops_count);

    let shift_session_counts = json!({
        "KALONG": schedule_start_hours.iter().filter(|&&sh| (0.0..9.0).contains(&sh)).count(),
        "EARLY": schedule_start_hours.iter().filter(|&&sh| (6.0..14.0).contains(&sh)).count(),
        "PAGI": schedule_start_hours.iter().filter(|&&sh| (8.0..17.0).contains(&sh)).count(),
        "SORE": schedule_start_hours.iter().filter(|&&sh| (15.0..24.0).contains(&sh)).count(),
        "LATE": schedule_start_hours.iter().filter(|&&sh| (18.0..26.0).contains(&sh)).count()
    });

    let mut gmv_submitted_today = false;
    let mut gmv_by_date: HashMap<String, i64> = HashMap::new();
    let mut g_q = pre_gmv;
    while let Some(r) = g_q.next().await? {
        let n_mod: String = r.get::<String>(0).unwrap_or_default().trim().to_string();
        let t_sesi = format_date_clean(&r.get::<String>(1).unwrap_or_default());
        if is_same_person_name(&n_mod, &operator_name) {
            *gmv_by_date.entry(t_sesi.clone()).or_insert(0) += 1;
            if t_sesi == today_str {
                gmv_submitted_today = true;
            }
        }
    }

    let mut patrols_today = 0_i64;
    let mut last_patrol_epoch = 0_i64;
    let mut active_qc_alerts = Vec::new();
    let mut patrol_by_date: HashMap<String, i64> = HashMap::new();
    let mut p_q = pre_qc;
    while let Some(r) = p_q.next().await? {
        let row_id: usize = r.get::<i64>(0).unwrap_or(0) as usize;
        let ts_iso: String = r.get(1).unwrap_or_default();
        let p_date = format_date_clean(&r.get::<String>(2).unwrap_or_default());
        let p_name: String = r.get::<String>(3).unwrap_or_default().trim().to_string();
        let alerts_raw: String = r.get(4).unwrap_or_default();

        if is_same_person_name(&p_name, &operator_name) {
            *patrol_by_date.entry(p_date.clone()).or_insert(0) += 1;
        }
        if p_date == today_str {
            if is_same_person_name(&p_name, &operator_name) {
                patrols_today += 1;
                if let Ok(dt) = DateTime::parse_from_rfc3339(&ts_iso) {
                    let ms = dt.timestamp_millis();
                    if ms > last_patrol_epoch {
                        last_patrol_epoch = ms;
                    }
                }
            }
            if let Ok(arr) = serde_json::from_str::<Vec<Value>>(&alerts_raw) {
                for (idx, al) in arr.into_iter().enumerate() {
                    let resolved = al.get("resolved").and_then(|v| v.as_bool()).unwrap_or(false);
                    if !resolved {
                        active_qc_alerts.push(json!({
                            "rowIdx": row_id,
                            "alertIdx": idx,
                            "time": format_short_time_hm(&ts_iso),
                            "brand": al.get("brand").cloned().unwrap_or(json!("")),
                            "sesi": al.get("sesi").cloned().unwrap_or(json!("")),
                            "issue": al.get("issue").cloned().unwrap_or(json!("")),
                            "reporter": p_name
                        }));
                    }
                }
            }
        }
    }

    let year = now.year();
    let month = now.month();
    let days_in_month = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
            .unwrap()
            .pred_opt()
            .unwrap()
            .day()
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
            .unwrap()
            .pred_opt()
            .unwrap()
            .day()
    };
    let active_role = user_role_map
        .get(&operator_name)
        .cloned()
        .unwrap_or_else(|| "OPERATOR".to_string());
    let mut series = Vec::new();
    for day in 1..=days_in_month {
        let date_str = format!("{}-{:02}-{:02}", current_month_key, month, day);
        let is_future = date_str > today_str;
        if is_future {
            series.push(json!({
                "day": day,
                "date": date_str,
                "activityPct": 0,
                "running": 0,
                "backup": 0,
                "hasAbsen": false,
                "isFuture": true
            }));
            continue;
        }
        let abs = absen_month_map.get(&date_str).copied();
        let r_cnt = *run_by_date.get(&date_str).unwrap_or(&0);
        let c_cnt = *clean_by_date.get(&date_str).unwrap_or(&0);
        let b_cnt = *backup_by_date.get(&date_str).unwrap_or(&0);
        let m_cnt = *mod_by_date.get(&date_str).unwrap_or(&0);
        let g_cnt = *gmv_by_date.get(&date_str).unwrap_or(&0);
        let mon_cnt = *mon_by_date.get(&date_str).unwrap_or(&0);
        let p_cnt = *patrol_by_date.get(&date_str).unwrap_or(&0);

        let abs_score = match abs {
            Some((true, true)) => 25,
            Some(_) => 15,
            None => 0,
        };
        let pct = if active_role == "MOD" {
            let mod_score = if m_cnt > 0 { 50 } else { 0 };
            let gmv_score = if g_cnt > 0 { 25 } else { 0 };
            abs_score + mod_score + gmv_score
        } else if active_role == "MONITORING" {
            let patrol_score = ((p_cnt.min(3) as f64 / 3.0) * 35.0).round() as i64;
            let mon_score = if mon_cnt > 0 { 40 } else { 0 };
            abs_score + patrol_score + mon_score
        } else {
            let run_score = ((r_cnt.min(5) as f64 / 5.0) * 55.0).round() as i64;
            let tech_score = if r_cnt > 0 {
                (((c_cnt + b_cnt).min(5) as f64 / 5.0) * 20.0).round() as i64
            } else {
                0
            };
            abs_score + run_score + tech_score
        };

        series.push(json!({
            "day": day,
            "date": date_str,
            "activityPct": pct.clamp(0, 100),
            "running": r_cnt,
            "backup": b_cnt,
            "hasAbsen": abs.is_some(),
            "isFuture": false
        }));
    }

    let gmv_ownership_logs = gmv_logs_pre;
    let handover_archives = handover_pre;
    let sku_archives = sku_pre;

    let daily_analytics_val = json!({
        "daysInMonth": days_in_month,
        "todayDay": now.day(),
        "series": series
    });

    let progress_val = json!({
        "shiftZone": active_zone,
        "activeOpsInZone": active_ops_count,
        "zoneSessionCount": zone_session_count,
        "opTargetSessions": op_target_sessions,
        "sessionsToday": sessions_today,
        "cleanSessionsToday": clean_sessions_today,
        "backupHostToday": backup_host_today,
        "todaySessionList": today_session_list,
        "modSubmitted": mod_submitted,
        "gmvSubmittedToday": gmv_submitted_today,
        "monSubmitted": mon_submitted,
        "patrolsToday": patrols_today,
        "patrolTarget": mon_patrol_target,
        "lastPatrolEpoch": last_patrol_epoch,
        "monthRunningCount": *run_map.get(&operator_name).unwrap_or(&0),
        "monthCleanCount": *clean_map.get(&operator_name).unwrap_or(&0),
        "monthModCount": *mod_map.get(&operator_name).unwrap_or(&0),
        "monthMonCount": *mon_map.get(&operator_name).unwrap_or(&0)
    });

    // Personal Notes (tanpa batas harian, +10 XP per catatan/aktivitas ekstra)
    let mut personal_notes = Vec::new();
    let mut total_personal_notes: i64 = 0;
    if let Ok(mut nrows) = db
        .query(
            "SELECT id, tanggal, nama, role, category, title, note, points_awarded, created_at
             FROM personal_notes ORDER BY id DESC LIMIT 60",
            (),
        )
        .await
    {
        while let Some(r) = nrows.next().await? {
            let n_nama: String = r.get(2).unwrap_or_default();
            if is_same_person_name(&n_nama, &operator_name) {
                total_personal_notes += 1;
                if personal_notes.len() < 15 {
                    personal_notes.push(json!({
                        "id": r.get::<i64>(0).unwrap_or(0),
                        "tanggal": r.get::<String>(1).unwrap_or_default(),
                        "nama": n_nama,
                        "role": r.get::<String>(3).unwrap_or_default(),
                        "category": r.get::<String>(4).unwrap_or_default(),
                        "title": r.get::<String>(5).unwrap_or_default(),
                        "note": r.get::<String>(6).unwrap_or_default(),
                        "pointsAwarded": r.get::<i64>(7).unwrap_or(10),
                        "createdAt": r.get::<String>(8).unwrap_or_default()
                    }));
                }
            }
        }
    }

    // Milestone Badges (komputasi dari progres nyata kru)
    let total_absen_user: i64 = absen_dates_for_user.len() as i64;
    let total_live_user: i64 = *run_map.get(&operator_name).unwrap_or(&0);
    let earned_badges = vec![
        json!({ "id": "first_step", "label": "First Step", "desc": "Raih 10+ Poin", "earned": current_xp >= 10 }),
        json!({ "id": "consistent_crew", "label": "Consistent Crew", "desc": "3+ Hari Presensi", "earned": total_absen_user >= 3 }),
        json!({ "id": "live_striker", "label": "Live Striker", "desc": "5+ Sesi Running Live", "earned": total_live_user >= 5 }),
        json!({ "id": "note_keeper", "label": "Note Keeper", "desc": "3+ Catatan/Aktivitas", "earned": total_personal_notes >= 3 }),
        json!({ "id": "century_club", "label": "Century Club", "desc": "Raih 100+ Poin", "earned": current_xp >= 100 }),
        json!({ "id": "legend_500", "label": "Legend 500", "desc": "Raih 500+ Poin", "earned": current_xp >= 500 }),
    ];

    // 1v1 Rival Challenges (auto-announce setiap 3 hari saat end_date tercapai)
    let mut rival_challenges = Vec::new();
    let mut xp_lookup: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    for u in &all_users {
        if let (Some(n), Some(x)) = (u.get("name").and_then(|v| v.as_str()), u.get("totalXP").and_then(|v| v.as_i64())) {
            xp_lookup.insert(normalize_person_name(n), x);
        }
    }
    if let Ok(mut crows) = db
        .query(
            "SELECT id, challenger, opponent, metric, start_date, end_date, status, winner, created_by
             FROM rival_challenges ORDER BY id DESC LIMIT 12",
            (),
        )
        .await
    {
        while let Some(r) = crows.next().await? {
            let cid: i64 = r.get(0).unwrap_or(0);
            let ch: String = r.get(1).unwrap_or_default();
            let op: String = r.get(2).unwrap_or_default();
            let metric: String = r.get(3).unwrap_or_else(|_| "XP".to_string());
            let start_d: String = r.get(4).unwrap_or_default();
            let end_d: String = r.get(5).unwrap_or_default();
            let mut status: String = r.get(6).unwrap_or_else(|_| "ACTIVE".to_string());
            let mut winner: String = r.get(7).unwrap_or_default();
            let created_by: String = r.get(8).unwrap_or_default();

            let ch_score = if metric == "LIVE" {
                *run_map.get(&ch).unwrap_or(&0)
            } else {
                *xp_lookup.get(&normalize_person_name(&ch)).unwrap_or(&0)
            };
            let op_score = if metric == "LIVE" {
                *run_map.get(&op).unwrap_or(&0)
            } else {
                *xp_lookup.get(&normalize_person_name(&op)).unwrap_or(&0)
            };

            if status == "ACTIVE" && today_str >= end_d {
                winner = if ch_score > op_score {
                    ch.clone()
                } else if op_score > ch_score {
                    op.clone()
                } else {
                    "SERI".to_string()
                };
                status = "ANNOUNCED".to_string();
                let _ = db
                    .execute(
                        "UPDATE rival_challenges SET status = 'ANNOUNCED', winner = ?1 WHERE id = ?2",
                        libsql::params![winner.clone(), cid],
                    )
                    .await;
            }

            rival_challenges.push(json!({
                "id": cid,
                "challenger": ch,
                "opponent": op,
                "challengerScore": ch_score,
                "opponentScore": op_score,
                "metric": metric,
                "startDate": start_d,
                "endDate": end_d,
                "status": status,
                "winner": winner,
                "createdBy": created_by
            }));
        }
    }

    Ok(json!({
        "success": true,
        "todayDate": today_str,
        "checkInDate": effective_checkin_date,
        "totalXP": current_xp,
        "photoUrl": current_photo,
        "bannerUrl": current_banner,
        "leaderboard": leaderboard_json,
        "allUsers": all_users,
        "monthlyMvp": monthly_mvp,
        "dailyAnalytics": daily_analytics_val,
        "todayAbsen": today_absen,
        "recentAbsen": recent_absen,
        "schedules": today_schedules,
        "scheduleSummary": schedule_summary,
        "shiftSessionCounts": shift_session_counts,
        "hasTodaySchedule": !today_schedules.is_empty(),
        "hasTomorrowSchedule": has_tomorrow_schedule,
        "activeQcAlerts": active_qc_alerts,
        "hosts": unique_hosts,
        "gmvOwnershipLogs": gmv_ownership_logs,
        "handoverArchives": handover_archives,
        "skuArchives": sku_archives,
        "personalNotes": personal_notes,
        "earnedBadges": earned_badges,
        "rivalChallenges": rival_challenges,
        "progress": progress_val,
        "pendingOvertime": pending_overtime
    }))
}

async fn handle_save_personal_note(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let nama = req.nama.or(req.name).unwrap_or_default().trim().to_string();
    let role = req.role.unwrap_or_else(|| "OPERATOR".to_string()).trim().to_uppercase();
    let category = req.category.unwrap_or_else(|| "PERSONAL_NOTE".to_string()).trim().to_uppercase();
    let title = req.title.unwrap_or_default().trim().to_string();
    let note = req.note.or(req.catatan).unwrap_or_default().trim().to_string();

    if nama.is_empty() || (title.is_empty() && note.is_empty()) {
        return Ok(json!({ "success": false, "message": "Judul atau isi catatan/aktivitas wajib diisi." }));
    }

    let now = now_jakarta();
    let tanggal = today_jakarta_str();
    let created_at = now.to_rfc3339();
    let final_title = if title.is_empty() { category.clone() } else { title };
    let pts: i64 = 10;

    db.execute(
        "INSERT INTO personal_notes (tanggal, nama, role, category, title, note, points_awarded, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        libsql::params![tanggal, nama.clone(), role, category, final_title, note, pts, created_at],
    )
    .await?;

    let mut urows = db.query("SELECT id, nama FROM users", ()).await?;
    while let Some(r) = urows.next().await? {
        let uid: i64 = r.get(0).unwrap_or(0);
        let unama: String = r.get(1).unwrap_or_default();
        if is_same_person_name(&unama, &nama) {
            db.execute(
                "UPDATE users SET total_xp = total_xp + ?1 WHERE id = ?2",
                libsql::params![pts, uid],
            )
            .await?;
            break;
        }
    }

    Ok(json!({
        "success": true,
        "message": "Catatan / aktivitas ekstra tersimpan (+10 POIN).",
        "pointsAwarded": pts
    }))
}

async fn handle_create_rival_challenge(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let challenger = req.challenger.unwrap_or_default().trim().to_string();
    let opponent = req.opponent.unwrap_or_default().trim().to_string();
    let metric = req.metric.unwrap_or_else(|| "XP".to_string()).trim().to_uppercase();
    let pic_name = req.pic_name.or(req.nama).unwrap_or_default().trim().to_string();

    if challenger.is_empty() || opponent.is_empty() || is_same_person_name(&challenger, &opponent) {
        return Ok(json!({ "success": false, "message": "Pilih 2 kru yang berbeda untuk duel 1v1." }));
    }

    let now = now_jakarta();
    let start_date = now.format("%Y-%m-%d").to_string();
    let end_date = (now + chrono::Duration::days(3)).format("%Y-%m-%d").to_string();
    let created_at = now.to_rfc3339();
    let clean_metric = if metric == "LIVE" { "LIVE".to_string() } else { "XP".to_string() };

    db.execute(
        "INSERT INTO rival_challenges (challenger, opponent, metric, start_date, end_date, status, winner, created_by, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'ACTIVE', '', ?6, ?7)",
        libsql::params![
            challenger.clone(),
            opponent.clone(),
            clean_metric,
            start_date,
            end_date.clone(),
            pic_name,
            created_at
        ],
    )
    .await?;

    Ok(json!({
        "success": true,
        "message": format!("Duel 1v1 {} vs {} dimulai! Pengumuman otomatis pada {}.", challenger, opponent, end_date)
    }))
}

// ============================================================================
// RUNNING LIVE & BACKUP HOST
// ============================================================================
async fn handle_save_running_live(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let tanggal = now.format("%Y-%m-%d").to_string();
    let waktu_check_in = now.format("%H:%M:%S").to_string();
    let current_dec_hour = (now.hour() as f64) + (now.minute() as f64) / 60.0;

    let actor_name = req.nama.or(req.name).unwrap_or_default().trim().to_string();
    let brand = req.brand.unwrap_or_default().trim().to_string();
    let platform = req.platform.unwrap_or_default().trim().to_string();
    let sesi = req.sesi.unwrap_or_default().trim().to_string();
    let host = req.host.unwrap_or_default().trim().to_string();
    let audio = req.audio.unwrap_or_else(|| "Aman / Normal".to_string());
    let visual = req.visual.unwrap_or_else(|| "Aman / Normal".to_string());
    let issue = req.issue.unwrap_or_else(|| "Tidak ada".to_string());

    let mut switch_host_info = "-".to_string();

    if let Some(id_j) = req.id_jadwal.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let mut q = db
            .query(
                "SELECT ls_time, start_hour, end_hour, host, checked_in_by FROM jadwal_live WHERE id_jadwal = ?1",
                libsql::params![id_j],
            )
            .await?;
        if let Some(r) = q.next().await? {
            let ls_time: String = r.get(0).unwrap_or_default();
            let (start_h, end_h) = parse_slot_hours(&ls_time).unwrap_or_else(|| {
                let sh = r.get::<f64>(1).unwrap_or(0.0);
                let mut eh = r.get::<f64>(2).unwrap_or(24.0);
                if eh == 0.0 {
                    eh = 24.0;
                }
                (sh, eh)
            });
            let sched_host: String = r.get::<String>(3).unwrap_or_default().trim().to_string();
            let already_by: String = r.get::<String>(4).unwrap_or_default().trim().to_string();

            if !already_by.is_empty() {
                return Ok(json!({
                    "success": false,
                    "message": format!("Sesi ini sudah di-Check-In oleh {}!", already_by)
                }));
            }
            if current_dec_hour < (start_h - EARLY_OPEN_HOURS) {
                return Ok(json!({
                    "success": false,
                    "message": "Sesi belum dimulai! Check-In dibuka 15 menit sebelum jadwal."
                }));
            }
            if current_dec_hour >= end_h {
                return Ok(json!({
                    "success": false,
                    "message": "TERKUNCI! Sesi sudah berakhir, tidak bisa Check-In lagi."
                }));
            }
            if !sched_host.is_empty() && sched_host != "-" && sched_host.to_lowercase() != host.to_lowercase() {
                switch_host_info = format!("Jadwal: {} -> Aktual: {}", sched_host, host);
            }
            db.execute(
                "UPDATE jadwal_live SET checked_in_by = ?1 WHERE id_jadwal = ?2",
                libsql::params![actor_name.clone(), id_j],
            )
            .await?;
        }
    } else if sesi.contains('-') {
        if let Some((s_dec, e_dec)) = parse_slot_hours(&sesi) {
            if current_dec_hour < (s_dec - EARLY_OPEN_HOURS) {
                return Ok(json!({
                    "success": false,
                    "message": format!("Sesi {} belum dimulai! Check-In dibuka 15 menit sebelum jadwal.", sesi)
                }));
            }
            if current_dec_hour >= e_dec {
                return Ok(json!({
                    "success": false,
                    "message": format!("TERKUNCI! Sesi {} sudah berakhir.", sesi)
                }));
            }
        }
    }

    if let Some(sh) = req.switch_host.as_deref().map(str::trim).filter(|s| !s.is_empty() && *s != "-") {
        switch_host_info = sh.to_string();
    }

    db.execute(
        "INSERT INTO database_running_live
         (tanggal, waktu_check_in, nama, brand, platform, sesi, host, audio_output, visual_output, issue, switch_host, backup_host)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, '-')",
        libsql::params![
            tanggal.clone(),
            waktu_check_in.clone(),
            actor_name.clone(),
            brand,
            platform,
            sesi,
            host,
            audio.clone(),
            visual.clone(),
            if issue.trim().is_empty() { "Tidak ada".to_string() } else { issue },
            switch_host_info
        ],
    )
    .await?;

    let mut count_today = 0_i64;
    let mut clean_count_today = 0_i64;
    let mut q = db
        .query(
            "SELECT nama, audio_output, visual_output FROM database_running_live WHERE tanggal = ?1",
            libsql::params![tanggal.clone()],
        )
        .await?;
    while let Some(r) = q.next().await? {
        let n: String = r.get(0).unwrap_or_default();
        let a: String = r.get(1).unwrap_or_default();
        let v: String = r.get(2).unwrap_or_default();
        if is_same_person_name(&n, &actor_name) {
            count_today += 1;
            if a.contains("Aman") && v.contains("Aman") {
                clean_count_today += 1;
            }
        }
    }

    let z_info = detect_shift_zone(&waktu_check_in, &[]);
    let (_, _, target_std, _, _) = compute_dynamic_targets(&z_info.zone, &[], 1);
    let target_std_i64 = target_std as i64;
    let is_clean_now = audio.contains("Aman") && visual.contains("Aman");

    let mut xp_gain = 0_i64;
    if count_today <= target_std_i64 {
        let std_kawal = (150_f64 / target_std_i64.max(1) as f64).round() as i64;
        let std_clean = if is_clean_now {
            (50_f64 / target_std_i64.max(1) as f64).round() as i64
        } else {
            0
        };
        xp_gain = std_kawal + std_clean;
        if target_std_i64 <= 3 && count_today == target_std_i64 && clean_count_today == target_std_i64 {
            xp_gain += 50;
        }
    } else if count_today <= target_std_i64 + 2 {
        xp_gain = 25;
    }

    if xp_gain > 0 {
        add_user_xp(db, &actor_name, xp_gain).await?;
    }

    Ok(json!({
        "success": true,
        "message": format!(
            "Check-In Running Live tersimpan! {}",
            if xp_gain > 0 { format!("(+{} XP)", xp_gain) } else { "(Cap bonus harian tercapai)".to_string() }
        )
    }))
}

async fn handle_log_backup_host(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let today_str = now.format("%Y-%m-%d").to_string();
    let time_now = now.format("%H:%M:%S").to_string();
    let operator_name = req.nama.or(req.name).unwrap_or_default().trim().to_string();
    let target_brand = req.brand.unwrap_or_default().trim().to_string();
    let target_sesi = req.sesi.unwrap_or_default().trim().to_string();
    let jenis_backup = req.jenis_backup.unwrap_or_else(|| "BREAK".to_string()).trim().to_uppercase();
    let alasan = req.alasan.unwrap_or_else(|| "Keperluan Mendadak".to_string()).trim().to_string();

    let mut target_row_id: Option<i64> = None;
    let mut current_backup_val = String::new();
    let mut full_backup_count_today = 0_i64;

    let mut q = db
        .query(
            "SELECT id, nama, brand, sesi, backup_host FROM database_running_live WHERE tanggal = ?1",
            libsql::params![today_str],
        )
        .await?;
    while let Some(r) = q.next().await? {
        let rid: i64 = r.get(0).unwrap_or(0);
        let r_nama: String = r.get(1).unwrap_or_default();
        let r_brand: String = r.get::<String>(2).unwrap_or_default().trim().to_string();
        let r_sesi: String = r.get::<String>(3).unwrap_or_default().trim().to_string();
        let r_bk: String = r.get::<String>(4).unwrap_or_default().trim().to_string();

        if is_same_person_name(&r_nama, &operator_name) {
            if r_bk.contains("[FULL]") {
                full_backup_count_today += 1;
            }
            if r_brand == target_brand && r_sesi == target_sesi {
                target_row_id = Some(rid);
                current_backup_val = r_bk;
            }
        }
    }

    let Some(rid) = target_row_id else {
        return Ok(json!({
            "success": false,
            "message": "Sesi belum ditemukan! Isi Check-In Running Live terlebih dahulu."
        }));
    };

    if jenis_backup == "FULL" {
        if current_backup_val.contains("[FULL]") {
            return Ok(json!({
                "success": false,
                "message": "Sesi ini sudah tercatat sebagai Backup Full Host!"
            }));
        }
        let entry = format!("[FULL {}] {} ({})", time_now, operator_name, alasan);
        let updated = if !current_backup_val.is_empty() && current_backup_val != "-" {
            format!("{} | {}", current_backup_val, entry)
        } else {
            entry
        };
        db.execute(
            "UPDATE database_running_live SET backup_host = ?1 WHERE id = ?2",
            libsql::params![updated, rid],
        )
        .await?;

        let bonus_xp = if full_backup_count_today < 2 { 35 } else { 0 };
        if bonus_xp > 0 {
            add_user_xp(db, &operator_name, bonus_xp).await?;
        }
        Ok(json!({
            "success": true,
            "message": format!(
                "Backup Full Host tercatat di kolom Backup Host ({})! {}",
                target_brand,
                if bonus_xp > 0 { "(+35 XP Bonus!)" } else { "(Cap bonus harian tercapai)" }
            )
        }))
    } else {
        let entry = format!("[BREAK {}] {} ({})", time_now, operator_name, alasan);
        let updated = if !current_backup_val.is_empty() && current_backup_val != "-" {
            format!("{} | {}", current_backup_val, entry)
        } else {
            entry
        };
        db.execute(
            "UPDATE database_running_live SET backup_host = ?1 WHERE id = ?2",
            libsql::params![updated, rid],
        )
        .await?;
        Ok(json!({
            "success": true,
            "message": format!("Catatan Backup Break ({}) masuk ke kolom Backup Host ({})!", alasan, target_brand)
        }))
    }
}

// ============================================================================
// PRESENSI & KOREKSI ABSEN (PIC-ONLY ACCEPT/REJECT, GMT+7)
// ============================================================================
async fn handle_process_absen(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let raw_user = req
        .nama
        .or(req.user_id)
        .or(req.name)
        .unwrap_or_default()
        .replace('_', " ")
        .trim()
        .to_string();
    let role = req.role.unwrap_or_else(|| "OPERATOR".to_string()).trim().to_uppercase();
    let is_pic = role == "PIC";

    let full_loc = req.lokasi.unwrap_or_else(|| "On Site - Dalam Kantor".to_string());
    let (status_text, maps_link) = if full_loc.contains("http") {
        let parts: Vec<&str> = full_loc.split(" - ").collect();
        (
            parts.first().copied().unwrap_or("On Site").to_string(),
            parts.last().copied().unwrap_or("").to_string(),
        )
    } else {
        (full_loc, String::new())
    };

    let loc_lower = status_text.to_lowercase();
    let is_on_site = loc_lower.contains("on site") && !loc_lower.contains("luar") && !loc_lower.contains("out of range");
    if !is_pic && !is_on_site {
        return Ok(json!({
            "success": false,
            "message": "Absen ditolak: Anda berada di luar area kantor."
        }));
    }

    let now = now_jakarta();
    let date_str = now.format("%Y-%m-%d").to_string();
    let time_str = now.format("%H:%M:%S").to_string();
    let hm_str = format_short_time_hm(&time_str);
    let att_type = if req
        .status_absen
        .as_deref()
        .unwrap_or("")
        .to_lowercase()
        .contains("check out")
    {
        "Check Out"
    } else {
        "Check In"
    };

    let img_data = req.foto.or(req.image).unwrap_or_default();
    let photo_ref = if img_data.contains("base64,") {
        format!(
            "https://lh3.googleusercontent.com/d/Presensi_{}_{}_{}_{}=s360",
            raw_user.replace(' ', "_"),
            att_type.replace(' ', "_"),
            date_str,
            time_str.replace(':', "-")
        )
    } else {
        img_data
    };

    let z_info = detect_shift_zone(&time_str, &[]);

    if att_type == "Check In" {
        let mut existing_id: Option<i64> = None;
        let mut q = db
            .query(
                "SELECT id, nama FROM absen WHERE tanggal = ?1 ORDER BY id ASC",
                libsql::params![date_str.clone()],
            )
            .await?;
        while let Some(r) = q.next().await? {
            let rid: i64 = r.get(0).unwrap_or(0);
            let rnama: String = r.get(1).unwrap_or_default();
            if is_same_person_name(&rnama, &raw_user) {
                existing_id = Some(rid);
                break;
            }
        }

        if let Some(rid) = existing_id {
            db.execute(
                "UPDATE absen SET jam_masuk = ?1, foto_masuk = ?2, maps_link = ?3, lokasi_status = ?4 WHERE id = ?5",
                libsql::params![time_str.clone(), photo_ref.clone(), maps_link, status_text.clone(), rid],
            )
            .await?;
        } else {
            db.execute(
                "INSERT INTO absen (tanggal, nama, jam_masuk, foto_masuk, maps_link, lokasi_status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                libsql::params![date_str.clone(), raw_user.clone(), time_str.clone(), photo_ref.clone(), maps_link, status_text.clone()],
            )
            .await?;
        }

        let mut xp_note = String::new();
        if !is_pic {
            if !LATE_FEATURE_ENABLED || z_info.is_on_time {
                add_user_xp(db, &raw_user, 50).await?;
                xp_note = if LATE_FEATURE_ENABLED {
                    format!(" ({} • On Time +50 XP!)", z_info.shift_label)
                } else {
                    format!(" ({} • +50 XP)", z_info.shift_label)
                };
            } else {
                xp_note = format!(
                    " ({} • Telat {} menit dari batas {})",
                    z_info.shift_label, z_info.late_minutes, z_info.deadline
                );
            }
        }

        return Ok(json!({
            "success": true,
            "message": format!("Check In Berhasil ({}){}", status_text, xp_note),
            "todayAbsen": {
                "tanggal": date_str,
                "checkIn": hm_str,
                "checkInPhoto": photo_ref,
                "fotoCheckIn": photo_ref,
                "checkOut": "",
                "checkOutPhoto": "",
                "fotoCheckOut": "",
                "durasiValid": 0.0,
                "isOnTime": z_info.is_on_time,
                "lateMinutes": z_info.late_minutes,
                "shiftZone": z_info.zone,
                "shiftLabel": z_info.shift_label,
                "deadline": z_info.deadline
            }
        }));
    } else {
        let mut target_id: Option<i64> = None;
        let mut target_date = date_str.clone();
        let mut jam_masuk_prev = String::new();
        let mut foto_masuk_prev = String::new();

        let mut q = db
            .query("SELECT id, tanggal, nama, jam_masuk, foto_masuk, jam_keluar FROM absen ORDER BY id DESC", ())
            .await?;
        while let Some(r) = q.next().await? {
            let rid: i64 = r.get(0).unwrap_or(0);
            let rdate: String = r.get(1).unwrap_or_default();
            let rnama: String = r.get(2).unwrap_or_default();
            let rin: String = r.get(3).unwrap_or_default();
            let fin: String = r.get(4).unwrap_or_default();
            let rout: String = r.get(5).unwrap_or_default();
            if is_same_person_name(&rnama, &raw_user) && !rin.trim().is_empty() && rout.trim().is_empty() {
                target_id = Some(rid);
                target_date = rdate;
                jam_masuk_prev = rin;
                foto_masuk_prev = fin;
                break;
            }
        }

        let mut raw_hours = 0.0_f64;
        if let (Some((ih, im, isec)), Some((oh, om, osec))) = (parse_time_hms(&jam_masuk_prev), parse_time_hms(&time_str)) {
            let in_min = (ih as f64) * 60.0 + (im as f64) + (isec as f64) / 60.0;
            let mut out_min = (oh as f64) * 60.0 + (om as f64) + (osec as f64) / 60.0;
            if target_date != date_str || out_min < in_min {
                out_min += 24.0 * 60.0;
            }
            raw_hours = (((out_min - in_min) / 60.0).max(0.0) * 100.0).round() / 100.0;
        }
        let valid_hours = raw_hours.min(8.0);
        let dur_label = format!("{:.2}j (Raw: {:.2}j)", valid_hours, raw_hours);

        if let Some(rid) = target_id {
            db.execute(
                "UPDATE absen SET jam_keluar = ?1, foto_keluar = ?2, durasi_label = ?3, maps_link = ?4, lokasi_status = ?5 WHERE id = ?6",
                libsql::params![time_str.clone(), photo_ref.clone(), dur_label.clone(), maps_link, status_text, rid],
            )
            .await?;
        } else {
            db.execute(
                "INSERT INTO absen (tanggal, nama, jam_keluar, foto_keluar, durasi_label, maps_link, lokasi_status)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                libsql::params![date_str.clone(), raw_user, time_str.clone(), photo_ref.clone(), dur_label.clone(), maps_link, status_text],
            )
            .await?;
        }

        return Ok(json!({
            "success": true,
            "message": format!("Check Out Berhasil! {}", dur_label),
            "todayAbsen": {
                "tanggal": target_date,
                "checkIn": format_short_time_hm(&jam_masuk_prev),
                "checkInPhoto": foto_masuk_prev,
                "fotoCheckIn": foto_masuk_prev,
                "checkOut": hm_str,
                "checkOutPhoto": photo_ref,
                "fotoCheckOut": photo_ref,
                "durasiValid": valid_hours,
                "isOnTime": z_info.is_on_time,
                "lateMinutes": z_info.late_minutes,
                "shiftZone": z_info.zone,
                "shiftLabel": z_info.shift_label,
                "deadline": z_info.deadline
            }
        }));
    }
}

async fn handle_submit_correction(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let ts_iso = now.to_rfc3339();
    let nama = req.nama.or(req.user_name).unwrap_or_default().replace('_', " ").trim().to_string();
    let tgl = format_date_clean(
        req.tanggal_request
            .as_deref()
            .or(req.tanggal.as_deref())
            .unwrap_or(""),
    );
    let tgl = if tgl.is_empty() { now.format("%Y-%m-%d").to_string() } else { tgl };
    let jenis = req.jenis_koreksi.or(req.jenis).unwrap_or_default().trim().to_string();
    let jam = format_time_clean(
        req.jam_request
            .as_deref()
            .or(req.jam.as_deref())
            .unwrap_or(""),
    );
    let alasan = req.alasan.unwrap_or_default().trim().to_string();
    let foto_raw = req
        .foto
        .or(req.foto_bukti)
        .or(req.bukti_url)
        .or(req.image)
        .unwrap_or_default();
    let foto = if foto_raw.contains("base64,") {
        format!("https://lh3.googleusercontent.com/d/Koreksi_{}_{}=s360", nama.replace(' ', "_"), now.timestamp_millis())
    } else {
        foto_raw
    };
    let id_corr = req
        .id_correction
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("COR-{}", now.timestamp_millis()));

    db.execute(
        "INSERT INTO attendance_correction
         (id_correction, timestamp_iso, nama, tanggal_request, jenis_koreksi, jam_request, alasan, foto_bukti, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'Pending')",
        libsql::params![id_corr.clone(), ts_iso, nama, tgl, jenis, jam, alasan, foto],
    )
    .await?;

    Ok(json!({
        "success": true,
        "message": "Pengajuan koreksi absen terkirim ke PIC!",
        "idCorrection": id_corr
    }))
}

async fn handle_get_pending_corrections(db: &libsql::Connection) -> Result<Value, libsql::Error> {
    let mut rows = db
        .query(
            "SELECT id, id_correction, nama, tanggal_request, jenis_koreksi, jam_request, alasan, foto_bukti, status
             FROM attendance_correction WHERE status = 'Pending' ORDER BY id ASC",
            (),
        )
        .await?;
    let mut list = Vec::new();
    while let Some(r) = rows.next().await? {
        list.push(json!({
            "rowIdx": r.get::<i64>(0).unwrap_or(0),
            "idCorrection": r.get::<String>(1).unwrap_or_default(),
            "nama": r.get::<String>(2).unwrap_or_default(),
            "tanggal": r.get::<String>(3).unwrap_or_default(),
            "jenis": r.get::<String>(4).unwrap_or_default(),
            "jam": r.get::<String>(5).unwrap_or_default(),
            "alasan": r.get::<String>(6).unwrap_or_default(),
            "foto": r.get::<String>(7).unwrap_or_default(),
            "status": r.get::<String>(8).unwrap_or_default()
        }));
    }
    Ok(json!({ "success": true, "list": list }))
}

async fn handle_approve_correction(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let row_id = req.row_idx.unwrap_or(0) as i64;
    let mut q = db
        .query(
            "SELECT nama, tanggal_request, jenis_koreksi, jam_request, foto_bukti FROM attendance_correction WHERE id = ?1",
            libsql::params![row_id],
        )
        .await?;
    if let Some(r) = q.next().await? {
        let nama: String = r.get(0).unwrap_or_default();
        let tgl: String = format_date_clean(&r.get::<String>(1).unwrap_or_default());
        let jenis: String = r.get(2).unwrap_or_default();
        let jam: String = format_time_clean(&r.get::<String>(3).unwrap_or_default());
        let foto: String = r.get(4).unwrap_or_default();

        let mut abs_id: Option<i64> = None;
        let mut aq = db
            .query("SELECT id, nama FROM absen WHERE tanggal = ?1", libsql::params![tgl.clone()])
            .await?;
        while let Some(ar) = aq.next().await? {
            let aid: i64 = ar.get(0).unwrap_or(0);
            let anama: String = ar.get(1).unwrap_or_default();
            if is_same_person_name(&anama, &nama) {
                abs_id = Some(aid);
                break;
            }
        }

        if let Some(aid) = abs_id {
            if jenis == "Lupa Check-In" {
                db.execute("UPDATE absen SET jam_masuk = ?1, foto_masuk = ?2 WHERE id = ?3", libsql::params![jam, foto, aid])
                    .await?;
            } else {
                db.execute("UPDATE absen SET jam_keluar = ?1, foto_keluar = ?2 WHERE id = ?3", libsql::params![jam, foto, aid])
                    .await?;
            }
        } else if jenis == "Lupa Check-In" {
            db.execute(
                "INSERT INTO absen (tanggal, nama, jam_masuk, foto_masuk) VALUES (?1, ?2, ?3, ?4)",
                libsql::params![tgl, nama, jam, foto],
            )
            .await?;
        } else {
            db.execute(
                "INSERT INTO absen (tanggal, nama, jam_keluar, foto_keluar) VALUES (?1, ?2, ?3, ?4)",
                libsql::params![tgl, nama, jam, foto],
            )
            .await?;
        }

        db.execute(
            "UPDATE attendance_correction SET status = 'Approved' WHERE id = ?1",
            libsql::params![row_id],
        )
        .await?;
    }

    Ok(json!({
        "success": true,
        "message": "Koreksi di-approve dan masuk ke sheet Absen!"
    }))
}

async fn handle_reject_correction(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let row_id = req.row_idx.unwrap_or(0) as i64;
    db.execute(
        "UPDATE attendance_correction SET status = 'Rejected' WHERE id = ?1",
        libsql::params![row_id],
    )
    .await?;
    Ok(json!({ "success": true, "message": "Koreksi ditolak." }))
}

// ============================================================================
// MOD REPORT, LIVE READINESS, GMV OWNERSHIP LOG, HANDOVER & SKU REPORT
// ============================================================================
async fn handle_save_live_readiness(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let ts_iso = now.to_rfc3339();
    let today_str = now.format("%Y-%m-%d").to_string();
    let tanggal = {
        let c = format_date_clean(req.tanggal.as_deref().unwrap_or(""));
        if c.is_empty() { today_str } else { c }
    };
    let shift_bertugas = req
        .shift_bertugas
        .or(req.shift)
        .unwrap_or_else(|| "Shift Pagi (08.00 - 17.00)".to_string())
        .trim()
        .to_string();
    let nama_mod = req.nama.or(req.name).unwrap_or_else(|| "MOD".to_string()).trim().to_string();
    let total_sesi = req.total_sesi_live.or(req.total_sesi).unwrap_or(0.0).round() as i64;
    let status_studio = req
        .status_studio
        .unwrap_or_else(|| "Aman - Seluruh Studio dan Akun Aman".to_string())
        .trim()
        .to_string();
    let detail_kendala = req
        .detail_kendala_studio
        .or(req.detail_studio)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "-".to_string());

    db.execute(
        "INSERT INTO live_readiness
         (timestamp_iso, tanggal, shift_bertugas, nama_mod, total_sesi_live, status_studio, detail_kendala_studio)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        libsql::params![ts_iso, tanggal, shift_bertugas.clone(), nama_mod, total_sesi, status_studio, detail_kendala],
    )
    .await?;

    Ok(json!({
        "success": true,
        "message": format!("Live Readiness ({}) tersimpan ke sheet {}.", shift_bertugas, SHEET_LIVE_READINESS)
    }))
}

async fn handle_submit_mod_report(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let ts_iso = now.to_rfc3339();
    let today_str = now.format("%Y-%m-%d").to_string();
    let month_key = now.format("%Y-%m").to_string();
    let nama_mod = req.nama.or(req.name).unwrap_or_else(|| "MOD".to_string()).trim().to_string();

    let mut existing = db
        .query("SELECT nama_mod FROM mod_log WHERE tanggal = ?1", libsql::params![today_str.clone()])
        .await?;
    while let Some(r) = existing.next().await? {
        let n: String = r.get(0).unwrap_or_default();
        if is_same_person_name(&n, &nama_mod) {
            return Ok(json!({
                "success": false,
                "message": "Kamu sudah mengisi MOD Shift Report hari ini!"
            }));
        }
    }

    let shift_bertugas = req
        .shift
        .or(req.shift_bertugas)
        .unwrap_or_else(|| "Shift Pagi (08.00 - 17.00)".to_string())
        .trim()
        .to_string();
    let total_sesi = req.total_sesi.unwrap_or(0.0).round() as i64;
    let kondisi_sku = req.kondisi_sku.unwrap_or_else(|| "-".to_string());
    let detail_sku = req.detail_sku.unwrap_or_else(|| "-".to_string());
    let status_studio = req
        .status_studio
        .or(req.status_host)
        .unwrap_or_else(|| "Aman - Seluruh Studio dan Akun Aman".to_string());
    let detail_studio = req.detail_studio.or(req.detail_host).unwrap_or_default();

    let mut bonus_mod = 0_i64;
    if req.set_etalase_bonus.unwrap_or(false) {
        bonus_mod += 25;
    }
    if kondisi_sku == "Ada Temuan SKU OOS / Error" && !detail_sku.trim().is_empty() {
        bonus_mod += 25;
    }
    if status_studio == "Terjadi Kendala" && !detail_studio.trim().is_empty() {
        bonus_mod += 25;
    }
    if req.smooth_night_ops.unwrap_or(false) {
        bonus_mod += 25;
    }
    let total_mod_xp = 25 + bonus_mod.min(50);

    db.execute(
        "INSERT INTO mod_log
         (timestamp_iso, tanggal, shift, nama_mod, total_sesi, kondisi_sku, detail_sku, status_host, detail_report_host, xp_earned)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        libsql::params![
            ts_iso.clone(),
            today_str.clone(),
            shift_bertugas.clone(),
            nama_mod.clone(),
            total_sesi,
            kondisi_sku,
            detail_sku,
            status_studio,
            if detail_studio.trim().is_empty() { "-".to_string() } else { detail_studio },
            total_mod_xp
        ],
    )
    .await?;

    let pending_text = req.pending_task.unwrap_or_default().trim().to_string();
    if !pending_text.is_empty() && pending_text != "Nihil" && pending_text != "-" {
        let entry_id = format!("ho_{}_{}", now.timestamp_millis(), now.nanosecond() % 10000);
        let target_penerima = req
            .target_penerima
            .or(req.target)
            .unwrap_or_else(|| "Shift Berikutnya / Semua MOD".to_string());
        db.execute(
            "INSERT INTO handover_archive
             (entry_id, timestamp_iso, tanggal, shift, nama_mod, target_penerima, pending_task, status_handover, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'Belum Selesai', ?8)",
            libsql::params![
                entry_id,
                ts_iso,
                today_str,
                shift_bertugas,
                nama_mod.clone(),
                target_penerima,
                pending_text,
                now.timestamp_millis()
            ],
        )
        .await?;
    }

    add_user_xp(db, &nama_mod, total_mod_xp).await?;

    let handover_archives = fetch_handover_archives_current_month(db, &month_key).await?;
    let sku_archives = fetch_sku_archives_current_month(db, &month_key).await?;

    Ok(json!({
        "success": true,
        "message": format!("MOD Shift Report tersimpan! (+{} XP)", total_mod_xp),
        "handoverArchives": handover_archives,
        "skuArchives": sku_archives
    }))
}

async fn handle_save_gmv_ownership_log(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let ts_iso = now.to_rfc3339();
    let today_str = now.format("%Y-%m-%d").to_string();
    let month_key = now.format("%Y-%m").to_string();
    let actor_name = req.nama.or(req.name).unwrap_or_else(|| "MOD".to_string()).trim().to_string();

    let mut valid_items: Vec<(String, String, String, String)> = Vec::new();
    if let Some(items) = req.items {
        for it in items {
            let brand = it.brand.unwrap_or_default().trim().to_string();
            if brand.is_empty() {
                continue;
            }
            let tgl = {
                let c = format_date_clean(
                    it.tanggal_sesi
                        .as_deref()
                        .or(it.tanggal.as_deref())
                        .or(req.tanggal_sesi.as_deref())
                        .or(req.tanggal.as_deref())
                        .unwrap_or(""),
                );
                if c.is_empty() { today_str.clone() } else { c }
            };
            let plat = if it.platform.unwrap_or_else(|| "TikTok".to_string()).trim().eq_ignore_ascii_case("shopee") {
                "Shopee".to_string()
            } else {
                "TikTok".to_string()
            };
            let sesi = it.sesi.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "-".to_string());
            valid_items.push((tgl, brand, plat, sesi));
        }
    } else if let Some(b) = req.brand.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let tgl = {
            let c = format_date_clean(req.tanggal_sesi.as_deref().or(req.tanggal.as_deref()).unwrap_or(""));
            if c.is_empty() { today_str.clone() } else { c }
        };
        let plat = if req.platform.unwrap_or_else(|| "TikTok".to_string()).trim().eq_ignore_ascii_case("shopee") {
            "Shopee".to_string()
        } else {
            "TikTok".to_string()
        };
        let sesi = req.sesi.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "-".to_string());
        valid_items.push((tgl, b.to_string(), plat, sesi));
    }

    if valid_items.is_empty() {
        let logs = fetch_gmv_logs_current_month(db, &month_key).await?;
        return Ok(json!({
            "success": false,
            "message": "Isi nama brand terlebih dahulu sebelum menyimpan.",
            "gmvOwnershipLogs": logs
        }));
    }

    let mut summary_parts = Vec::new();
    for (tgl, brand, plat, sesi) in &valid_items {
        db.execute(
            "INSERT INTO gmv_ownership_log (timestamp_iso, tanggal_sesi, nama_mod, brand, platform, sesi, status_klaim)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'Claimed')",
            libsql::params![ts_iso.clone(), tgl.clone(), actor_name.clone(), brand.clone(), plat.clone(), sesi.clone()],
        )
        .await?;
        summary_parts.push(format!("{} ({})", brand, plat));
    }

    let xp_gain = 125_i64 * (valid_items.len() as i64);
    add_user_xp(db, &actor_name, xp_gain).await?;

    let logs = fetch_gmv_logs_current_month(db, &month_key).await?;
    Ok(json!({
        "success": true,
        "message": format!("Brand GMV Ownership Log ({}) tersimpan ke sheet! (+{} XP)", summary_parts.join(", "), xp_gain),
        "gmvOwnershipLogs": logs
    }))
}

const SQL_FETCH_GMV_LOGS_CURRENT_MONTH: &str = "SELECT id, timestamp_iso, tanggal_sesi, nama_mod, brand, platform, sesi, status_klaim
             FROM gmv_ownership_log ORDER BY id DESC";

async fn fetch_gmv_logs_current_month(db: &libsql::Connection, active_month: &str) -> Result<Vec<Value>, libsql::Error> {
    let rows = mem_query(db, SQL_FETCH_GMV_LOGS_CURRENT_MONTH, vec![]).await?;
    fetch_gmv_logs_current_month_from_rows(rows, active_month).await
}

async fn fetch_gmv_logs_current_month_from_rows(mut rows: MemRows, active_month: &str) -> Result<Vec<Value>, libsql::Error> {
    let mut list = Vec::new();
    while let Some(r) = rows.next().await? {
        let rid: i64 = r.get(0).unwrap_or(0);
        let ts_iso: String = r.get(1).unwrap_or_default();
        let tgl_sesi: String = r.get(2).unwrap_or_default();
        let nama_mod: String = r.get(3).unwrap_or_default();
        let brand: String = r.get::<String>(4).unwrap_or_default().trim().to_string();
        let platform: String = r.get(5).unwrap_or_else(|_| "TikTok".to_string());
        let sesi: String = r.get(6).unwrap_or_else(|_| "-".to_string());
        let status_klaim: String = r.get(7).unwrap_or_else(|_| "Claimed".to_string());

        if brand.is_empty() {
            continue;
        }
        let row_month = if ts_iso.len() >= 7 {
            ts_iso[..7].to_string()
        } else if tgl_sesi.len() >= 7 {
            tgl_sesi[..7].to_string()
        } else {
            active_month.to_string()
        };
        if row_month != active_month {
            continue;
        }
        list.push(json!({
            "id": format!("gmv_row_{}", rid),
            "timestamp": ts_iso,
            "tanggalSesi": tgl_sesi,
            "namaMod": nama_mod.trim(),
            "brand": brand,
            "platform": platform.trim(),
            "sesi": sesi.trim(),
            "statusKlaim": status_klaim.trim()
        }));
    }
    Ok(list)
}

// ============================================================================
// HANDOVER ARCHIVE (RESET BULANAN OTOMATIS)
// ============================================================================
const SQL_FETCH_HANDOVER_ARCHIVES_CURRENT_MONTH: &str = "SELECT id, entry_id, timestamp_iso, tanggal, shift, nama_mod, target_penerima, pending_task, status_handover, created_at_ms
             FROM handover_archive ORDER BY created_at_ms DESC, id DESC";

async fn fetch_handover_archives_current_month(db: &libsql::Connection, active_month: &str) -> Result<Vec<Value>, libsql::Error> {
    let rows = mem_query(db, SQL_FETCH_HANDOVER_ARCHIVES_CURRENT_MONTH, vec![]).await?;
    fetch_handover_archives_current_month_from_rows(rows, active_month).await
}

async fn fetch_handover_archives_current_month_from_rows(mut rows: MemRows, active_month: &str) -> Result<Vec<Value>, libsql::Error> {
    let mut list = Vec::new();
    while let Some(r) = rows.next().await? {
        let rid: i64 = r.get(0).unwrap_or(0);
        let entry_id: String = r.get(1).unwrap_or_default();
        let ts_iso: String = r.get(2).unwrap_or_default();
        let tanggal: String = format_date_clean(&r.get::<String>(3).unwrap_or_default());
        let shift: String = r.get(4).unwrap_or_default();
        let author: String = r.get(5).unwrap_or_else(|_| "MOD / PIC".to_string());
        let target: String = r.get(6).unwrap_or_default();
        let task: String = r.get::<String>(7).unwrap_or_default().trim().to_string();
        let status_raw: String = r.get(8).unwrap_or_else(|_| "Belum Selesai".to_string());
        let created_ms: i64 = r.get(9).unwrap_or(0);

        let eff_task = if task.is_empty() || task == "-" { "" } else { task.as_str() };
        if eff_task.is_empty() && target.trim().is_empty() {
            continue;
        }
        let display_note = if !eff_task.is_empty() {
            eff_task.to_string()
        } else {
            format!("Handover ke {}", target.trim())
        };
        if display_note == "Nihil" {
            continue;
        }

        let derived_date = if !tanggal.is_empty() {
            tanggal
        } else if ts_iso.len() >= 10 {
            ts_iso[..10].to_string()
        } else {
            format!("{}-01", active_month)
        };
        let row_month = if derived_date.len() >= 7 {
            derived_date[..7].to_string()
        } else {
            active_month.to_string()
        };
        if row_month != active_month {
            continue;
        }

        let is_done = matches!(
            status_raw.trim().to_lowercase().as_str(),
            "done" | "selesai" | "closed" | "resolved"
        );
        list.push(json!({
            "id": if entry_id.trim().is_empty() { format!("ho_row_{}", rid) } else { entry_id },
            "rowIdx": rid,
            "monthKey": row_month,
            "tanggal": derived_date,
            "shift": shift,
            "author": author.trim(),
            "nama": author.trim(),
            "target": target.trim(),
            "targetPenerima": target.trim(),
            "note": display_note,
            "pendingTask": display_note,
            "done": is_done,
            "status": if is_done { "Selesai" } else { "Belum Selesai" },
            "createdAt": created_ms
        }));
    }
    Ok(list)
}

async fn handle_save_handover(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let ts_iso = now.to_rfc3339();
    let month_key = req.month_key.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| now.format("%Y-%m").to_string());
    let today_str = now.format("%Y-%m-%d").to_string();

    let note_text = req
        .pending_task
        .or(req.note)
        .or(req.catatan)
        .unwrap_or_default()
        .trim()
        .to_string();
    if note_text.is_empty() {
        return Ok(json!({ "success": false, "message": "Catatan handover tidak boleh kosong." }));
    }

    let is_done = req.done.unwrap_or(false)
        || matches!(
            req.status.as_deref().unwrap_or("").trim().to_lowercase().as_str(),
            "done" | "selesai" | "closed"
        );
    let status_text = if is_done { "Selesai" } else { "Belum Selesai" };
    let author_name = req
        .nama
        .or(req.name)
        .or(req.user_name)
        .unwrap_or_else(|| "MOD / PIC".to_string())
        .trim()
        .to_string();
    let target_name = req.target_penerima.or(req.target).unwrap_or_default().trim().to_string();
    let shift_label = req.shift.or(req.shift_aktif).unwrap_or_else(|| "-".to_string()).trim().to_string();
    let tanggal_val = {
        let c = format_date_clean(req.tanggal.as_deref().unwrap_or(""));
        if c.is_empty() { today_str } else { c }
    };
    let entry_id = req
        .id
        .or(req.handover_id)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("ho_{}_{}", now.timestamp_millis(), now.nanosecond() % 10000));
    let created_ms = req.created_at.filter(|&ms| ms > 0).unwrap_or_else(|| now.timestamp_millis());

    let mut matched_id: Option<i64> = None;
    let mut q = db
        .query("SELECT id, entry_id FROM handover_archive WHERE entry_id = ?1", libsql::params![entry_id.clone()])
        .await?;
    if let Some(r) = q.next().await? {
        matched_id = Some(r.get::<i64>(0).unwrap_or(0));
    } else if let Some(r_idx) = req.row_idx {
        matched_id = Some(r_idx as i64);
    }

    if let Some(mid) = matched_id {
        db.execute(
            "UPDATE handover_archive
             SET timestamp_iso = ?1, tanggal = ?2, shift = ?3, target_penerima = ?4, pending_task = ?5, status_handover = ?6, entry_id = ?7
             WHERE id = ?8",
            libsql::params![ts_iso, tanggal_val, shift_label, target_name, note_text, status_text, entry_id, mid],
        )
        .await?;
    } else {
        db.execute(
            "INSERT INTO handover_archive
             (entry_id, timestamp_iso, tanggal, shift, nama_mod, target_penerima, pending_task, status_handover, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            libsql::params![entry_id, ts_iso, tanggal_val, shift_label, author_name, target_name, note_text, status_text, created_ms],
        )
        .await?;
    }

    let archives = fetch_handover_archives_current_month(db, &month_key).await?;
    Ok(json!({
        "success": true,
        "message": if matched_id.is_some() { "Catatan handover diperbarui di sheet." } else { "Catatan handover tersimpan ke sheet." },
        "handoverArchives": archives
    }))
}

async fn handle_toggle_handover(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let month_key = req.month_key.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| now.format("%Y-%m").to_string());
    let target_id = req.id.or(req.handover_id).unwrap_or_default().trim().to_string();

    let mut found: Option<(i64, String)> = None;
    let mut q = db
        .query("SELECT id, entry_id, status_handover FROM handover_archive ORDER BY id DESC", ())
        .await?;
    while let Some(r) = q.next().await? {
        let rid: i64 = r.get(0).unwrap_or(0);
        let eid: String = r.get(1).unwrap_or_default();
        let st: String = r.get(2).unwrap_or_default();
        if (!target_id.is_empty() && (eid == target_id || format!("ho_row_{}", rid) == target_id))
            || req.row_idx == Some(rid as usize)
        {
            found = Some((rid, st));
            break;
        }
    }

    let Some((rid, cur_st)) = found else {
        let archives = fetch_handover_archives_current_month(db, &month_key).await?;
        return Ok(json!({
            "success": false,
            "message": "Catatan handover tidak ditemukan di sheet.",
            "handoverArchives": archives
        }));
    };

    let cur_done = matches!(cur_st.trim().to_lowercase().as_str(), "done" | "selesai" | "closed");
    let next_done = req.done.unwrap_or(!cur_done);
    let next_text = if next_done { "Selesai" } else { "Belum Selesai" };

    db.execute(
        "UPDATE handover_archive SET status_handover = ?1, timestamp_iso = ?2 WHERE id = ?3",
        libsql::params![next_text, now.to_rfc3339(), rid],
    )
    .await?;

    let archives = fetch_handover_archives_current_month(db, &month_key).await?;
    Ok(json!({
        "success": true,
        "message": if next_done { "Handover ditandai Selesai." } else { "Handover ditandai Belum Selesai." },
        "handoverArchives": archives
    }))
}

async fn handle_delete_handover(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let month_key = req.month_key.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| now.format("%Y-%m").to_string());
    let target_id = req.id.or(req.handover_id).unwrap_or_default().trim().to_string();

    if !target_id.is_empty() {
        db.execute("DELETE FROM handover_archive WHERE entry_id = ?1", libsql::params![target_id.clone()])
            .await?;
        if let Some(num_part) = target_id.strip_prefix("ho_row_") {
            if let Ok(rid) = num_part.parse::<i64>() {
                db.execute("DELETE FROM handover_archive WHERE id = ?1", libsql::params![rid])
                    .await?;
            }
        }
    } else if let Some(r_idx) = req.row_idx {
        db.execute("DELETE FROM handover_archive WHERE id = ?1", libsql::params![r_idx as i64])
            .await?;
    }

    let archives = fetch_handover_archives_current_month(db, &month_key).await?;
    Ok(json!({
        "success": true,
        "message": "Catatan handover dihapus dari sheet.",
        "handoverArchives": archives
    }))
}

// ============================================================================
// SKU REPORT (RESET BULANAN OTOMATIS)
// ============================================================================
const SQL_FETCH_SKU_ARCHIVES_CURRENT_MONTH: &str = "SELECT id, entry_id, timestamp_iso, tanggal, shift, nama_pelapor, role, brand, status_sku, catatan, status_penyelesaian, created_at_ms
             FROM sku_report ORDER BY created_at_ms DESC, id DESC";

async fn fetch_sku_archives_current_month(db: &libsql::Connection, active_month: &str) -> Result<Vec<Value>, libsql::Error> {
    let rows = mem_query(db, SQL_FETCH_SKU_ARCHIVES_CURRENT_MONTH, vec![]).await?;
    fetch_sku_archives_current_month_from_rows(rows, active_month).await
}

async fn fetch_sku_archives_current_month_from_rows(mut rows: MemRows, active_month: &str) -> Result<Vec<Value>, libsql::Error> {
    let mut list = Vec::new();
    while let Some(r) = rows.next().await? {
        let rid: i64 = r.get(0).unwrap_or(0);
        let entry_id: String = r.get(1).unwrap_or_default();
        let ts_iso: String = r.get(2).unwrap_or_default();
        let tanggal: String = format_date_clean(&r.get::<String>(3).unwrap_or_default());
        let shift: String = r.get(4).unwrap_or_else(|_| "-".to_string());
        let author: String = r.get(5).unwrap_or_else(|_| "Kru".to_string());
        let role: String = r.get::<String>(6).unwrap_or_else(|_| "OPERATOR".to_string()).to_uppercase();
        let brand: String = r.get::<String>(7).unwrap_or_default().trim().to_string();
        let status_sku: String = r.get(8).unwrap_or_else(|_| "Aman".to_string());
        let catatan: String = r.get::<String>(9).unwrap_or_default().trim().to_string();
        let status_raw: String = r.get(10).unwrap_or_else(|_| "Belum Selesai".to_string());
        let created_ms: i64 = r.get(11).unwrap_or(0);

        let eff_catatan = if catatan.is_empty() || catatan == "-" { "" } else { catatan.as_str() };
        if brand.is_empty() && eff_catatan.is_empty() {
            continue;
        }

        let derived_date = if !tanggal.is_empty() {
            tanggal
        } else if ts_iso.len() >= 10 {
            ts_iso[..10].to_string()
        } else {
            format!("{}-01", active_month)
        };
        let row_month = if derived_date.len() >= 7 {
            derived_date[..7].to_string()
        } else {
            active_month.to_string()
        };
        if row_month != active_month {
            continue;
        }

        let is_done = matches!(
            status_raw.trim().to_lowercase().as_str(),
            "done" | "selesai" | "closed" | "resolved" | "aman" | "reported" | "sudah reported"
        );
        let summary_text: String = [brand.as_str(), status_sku.trim(), eff_catatan]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" • ");

        list.push(json!({
            "id": if entry_id.trim().is_empty() { format!("sku_row_{}", rid) } else { entry_id },
            "rowIdx": rid,
            "monthKey": row_month,
            "tanggal": derived_date,
            "shift": shift,
            "author": author.trim(),
            "nama": author.trim(),
            "role": role,
            "brand": brand,
            "statusSku": status_sku.trim(),
            "catatan": eff_catatan,
            "note": summary_text,
            "done": is_done,
            "status": if is_done { "Selesai" } else { "Belum Selesai" },
            "createdAt": created_ms
        }));
    }
    Ok(list)
}

async fn handle_sku_report_action(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let ts_iso = now.to_rfc3339();
    let month_key = req.month_key.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| now.format("%Y-%m").to_string());
    let today_str = now.format("%Y-%m-%d").to_string();

    if req.action == "saveSkuReport" {
        let brand_val = req
            .brand
            .or(req.brand_name)
            .or(req.claim_brand)
            .unwrap_or_default()
            .trim()
            .to_string();
        let catatan_val = req
            .catatan
            .or(req.detail_sku)
            .or(req.note)
            .unwrap_or_default()
            .trim()
            .to_string();

        if brand_val.is_empty() && catatan_val.is_empty() {
            let archives = fetch_sku_archives_current_month(db, &month_key).await?;
            return Ok(json!({
                "success": false,
                "message": "Data laporan SKU tidak boleh kosong.",
                "skuArchives": archives
            }));
        }

        let status_sku_val = req
            .status_sku
            .or(req.kondisi_sku)
            .unwrap_or_else(|| "Aman".to_string())
            .trim()
            .to_string();
        let is_done = req.done.unwrap_or(false)
            || req.reported.unwrap_or(false)
            || req.sudah_reported.unwrap_or(false)
            || matches!(
                req.status
                    .or(req.status_penyelesaian)
                    .unwrap_or_default()
                    .trim()
                    .to_lowercase()
                    .as_str(),
                "done" | "selesai" | "closed" | "resolved" | "reported" | "sudah reported"
            );
        let status_text = if is_done { "Selesai" } else { "Belum Selesai" };
        let author_name = req
            .nama
            .or(req.name)
            .or(req.user_name)
            .unwrap_or_else(|| "Kru".to_string())
            .trim()
            .to_string();
        let role_val = req.role.unwrap_or_else(|| "OPERATOR".to_string()).trim().to_uppercase();
        let shift_label = req.shift.or(req.shift_aktif).unwrap_or_else(|| "-".to_string()).trim().to_string();
        let tanggal_val = {
            let c = format_date_clean(req.tanggal.as_deref().unwrap_or(""));
            if c.is_empty() { today_str } else { c }
        };
        let entry_id = req
            .id
            .or(req.sku_id)
            .or(req.entry_id)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| format!("sku_{}_{}", now.timestamp_millis(), now.nanosecond() % 10000));
        let created_ms = req.created_at.filter(|&ms| ms > 0).unwrap_or_else(|| now.timestamp_millis());

        let mut matched_id: Option<i64> = None;
        let mut q = db
            .query("SELECT id FROM sku_report WHERE entry_id = ?1", libsql::params![entry_id.clone()])
            .await?;
        if let Some(r) = q.next().await? {
            matched_id = Some(r.get::<i64>(0).unwrap_or(0));
        } else if let Some(r_idx) = req.row_idx {
            matched_id = Some(r_idx as i64);
        }

        let catatan_store = if catatan_val.is_empty() { "-".to_string() } else { catatan_val };
        if let Some(mid) = matched_id {
            db.execute(
                "UPDATE sku_report
                 SET timestamp_iso = ?1, tanggal = ?2, shift = ?3, brand = ?4, status_sku = ?5, catatan = ?6, status_penyelesaian = ?7, entry_id = ?8
                 WHERE id = ?9",
                libsql::params![ts_iso, tanggal_val, shift_label, brand_val, status_sku_val, catatan_store, status_text, entry_id, mid],
            )
            .await?;
        } else {
            db.execute(
                "INSERT INTO sku_report
                 (entry_id, timestamp_iso, tanggal, shift, nama_pelapor, role, brand, status_sku, catatan, status_penyelesaian, created_at_ms)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                libsql::params![
                    entry_id,
                    ts_iso,
                    tanggal_val,
                    shift_label,
                    author_name,
                    role_val,
                    brand_val,
                    status_sku_val,
                    catatan_store,
                    status_text,
                    created_ms
                ],
            )
            .await?;
        }

        let archives = fetch_sku_archives_current_month(db, &month_key).await?;
        return Ok(json!({
            "success": true,
            "message": if matched_id.is_some() { "Laporan SKU diperbarui." } else { "Laporan SKU tersimpan." },
            "skuArchives": archives
        }));
    }

    if req.action == "toggleSkuReport" {
        let target_id = req.id.or(req.sku_id).or(req.entry_id).unwrap_or_default().trim().to_string();
        let mut found: Option<(i64, String)> = None;
        let mut q = db
            .query("SELECT id, entry_id, status_penyelesaian FROM sku_report ORDER BY id DESC", ())
            .await?;
        while let Some(r) = q.next().await? {
            let rid: i64 = r.get(0).unwrap_or(0);
            let eid: String = r.get(1).unwrap_or_default();
            let st: String = r.get(2).unwrap_or_default();
            if (!target_id.is_empty() && (eid == target_id || format!("sku_row_{}", rid) == target_id))
                || req.row_idx == Some(rid as usize)
            {
                found = Some((rid, st));
                break;
            }
        }

        let Some((rid, cur_st)) = found else {
            let archives = fetch_sku_archives_current_month(db, &month_key).await?;
            return Ok(json!({
                "success": false,
                "message": "Data laporan SKU tidak ditemukan.",
                "skuArchives": archives
            }));
        };

        let cur_done = matches!(cur_st.trim().to_lowercase().as_str(), "done" | "selesai" | "closed" | "resolved");
        let next_done = req.done.unwrap_or(!cur_done);
        let next_text = if next_done { "Selesai" } else { "Belum Selesai" };

        db.execute(
            "UPDATE sku_report SET status_penyelesaian = ?1, timestamp_iso = ?2 WHERE id = ?3",
            libsql::params![next_text, ts_iso, rid],
        )
        .await?;

        let archives = fetch_sku_archives_current_month(db, &month_key).await?;
        return Ok(json!({
            "success": true,
            "message": if next_done { "Laporan SKU ditandai Selesai." } else { "Laporan SKU ditandai Belum Selesai." },
            "skuArchives": archives
        }));
    }

    let target_id = req.id.or(req.sku_id).or(req.entry_id).unwrap_or_default().trim().to_string();
    if !target_id.is_empty() {
        db.execute("DELETE FROM sku_report WHERE entry_id = ?1", libsql::params![target_id.clone()])
            .await?;
        if let Some(num_part) = target_id.strip_prefix("sku_row_") {
            if let Ok(rid) = num_part.parse::<i64>() {
                db.execute("DELETE FROM sku_report WHERE id = ?1", libsql::params![rid])
                    .await?;
            }
        }
    } else if let Some(r_idx) = req.row_idx {
        db.execute("DELETE FROM sku_report WHERE id = ?1", libsql::params![r_idx as i64])
            .await?;
    }

    let archives = fetch_sku_archives_current_month(db, &month_key).await?;
    Ok(json!({
        "success": true,
        "message": "Laporan SKU dihapus.",
        "skuArchives": archives
    }))
}

// ============================================================================
// MONITORING QC PATROL, ARCHIVE LOG, JADWAL & PIC
// ============================================================================
async fn handle_submit_qc_patrol(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let ts_iso = now.to_rfc3339();
    let today_str = now.format("%Y-%m-%d").to_string();
    let nama = req.nama.or(req.name).unwrap_or_default().trim().to_string();

    let mut count_today = 0_i64;
    let mut last_epoch_ms = 0_i64;
    let mut q = db
        .query(
            "SELECT timestamp_iso, nama_monitoring FROM qc_patrol WHERE tanggal = ?1",
            libsql::params![today_str.clone()],
        )
        .await?;
    while let Some(r) = q.next().await? {
        let r_ts: String = r.get(0).unwrap_or_default();
        let r_name: String = r.get(1).unwrap_or_default();
        if is_same_person_name(&r_name, &nama) {
            count_today += 1;
            if let Ok(dt) = DateTime::parse_from_rfc3339(&r_ts) {
                let ms = dt.timestamp_millis();
                if ms > last_epoch_ms {
                    last_epoch_ms = ms;
                }
            }
        }
    }

    let target = req.patrol_target.unwrap_or(3).max(1);
    if count_today >= target {
        return Ok(json!({
            "success": false,
            "message": format!("Target patroli QC hari ini ({}/{}) sudah terpenuhi!", target, target)
        }));
    }

    if target > 1 && last_epoch_ms > 0 {
        let diff_mins = (now.timestamp_millis() - last_epoch_ms) / 60_000;
        if diff_mins < 45 {
            return Ok(json!({
                "success": false,
                "message": format!("Jeda patroli minimal 45 menit. Tunggu {} menit lagi untuk putaran berikutnya.", 45 - diff_mins)
            }));
        }
    }

    let putaran_ke = count_today + 1;
    let alerts = req.alerts.unwrap_or_default();
    let summary_text = if alerts.is_empty() {
        "Semua studio LIVE terpantau AMAN".to_string()
    } else {
        let details: Vec<String> = alerts
            .iter()
            .map(|a| {
                format!(
                    "{}: {}",
                    a.get("brand").and_then(|v| v.as_str()).unwrap_or("-"),
                    a.get("issue").and_then(|v| v.as_str()).unwrap_or("-")
                )
            })
            .collect();
        format!("{} kendala ditemukan ({})", alerts.len(), details.join("; "))
    };
    let alerts_json = serde_json::to_string(&alerts).unwrap_or_else(|_| "[]".to_string());

    db.execute(
        "INSERT INTO qc_patrol (timestamp_iso, tanggal, nama_monitoring, putaran, summary, alerts_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        libsql::params![ts_iso, today_str, nama.clone(), putaran_ke, summary_text, alerts_json],
    )
    .await?;

    let xp_gain = (60_f64 / target as f64).round() as i64;
    add_user_xp(db, &nama, xp_gain).await?;

    Ok(json!({
        "success": true,
        "message": format!(
            "QC Patrol Putaran {}/{} tercatat! (+{} XP){}",
            putaran_ke,
            target,
            xp_gain,
            if !alerts.is_empty() { " • Alert dikirim ke Operator & MOD!" } else { "" }
        )
    }))
}

async fn handle_resolve_qc_alert(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let row_id = req.row_idx.unwrap_or(0) as i64;
    let alert_idx = req.alert_idx.unwrap_or(0);
    let resolver = req.resolver_name.unwrap_or_else(|| "Operator".to_string()).trim().to_string();
    let resolved_at = now_jakarta().format("%H:%M").to_string();

    let mut q = db
        .query("SELECT alerts_json FROM qc_patrol WHERE id = ?1", libsql::params![row_id])
        .await?;
    let Some(r) = q.next().await? else {
        return Ok(json!({ "success": false, "message": "Sheet QC_Patrol tidak ditemukan." }));
    };
    let raw_json: String = r.get(0).unwrap_or_else(|_| "[]".to_string());
    let mut alerts: Vec<Value> = serde_json::from_str(&raw_json).unwrap_or_default();
    let Some(al) = alerts.get_mut(alert_idx) else {
        return Ok(json!({ "success": false, "message": "Alert tidak ditemukan." }));
    };

    let brand_name = al.get("brand").and_then(|v| v.as_str()).unwrap_or("-").to_string();
    if let Some(obj) = al.as_object_mut() {
        obj.insert("resolved".to_string(), json!(true));
        obj.insert("resolvedBy".to_string(), json!(resolver));
        obj.insert("resolvedAt".to_string(), json!(resolved_at));
    }

    db.execute(
        "UPDATE qc_patrol SET alerts_json = ?1 WHERE id = ?2",
        libsql::params![serde_json::to_string(&alerts).unwrap_or_default(), row_id],
    )
    .await?;

    Ok(json!({
        "success": true,
        "message": format!("Kendala {} ditandai SUDAH DIPERBAIKI oleh {}!", brand_name, resolver)
    }))
}

async fn handle_submit_monitoring_report(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let ts_iso = now.to_rfc3339();
    let today_str = now.format("%Y-%m-%d").to_string();
    let nama = req.nama.or(req.name).unwrap_or_default().trim().to_string();

    let mut existing = db
        .query(
            "SELECT nama_monitoring FROM monitoring_log WHERE tanggal = ?1",
            libsql::params![today_str.clone()],
        )
        .await?;
    while let Some(r) = existing.next().await? {
        let n: String = r.get(0).unwrap_or_default();
        if is_same_person_name(&n, &nama) {
            return Ok(json!({
                "success": false,
                "message": "Kamu sudah mengisi Archive Shift Log hari ini!"
            }));
        }
    }

    let sesi_jalan = req.sesi_berjalan.unwrap_or(0);
    let sesi_rekam = req.sesi_terekam.unwrap_or(0);
    let arsip_verified = req.arsip_verified.unwrap_or(false);
    let local_path = req.local_pc_path.unwrap_or_default().trim().to_string();

    let mut xp = 0_i64;
    if sesi_rekam >= sesi_jalan && sesi_jalan > 0 {
        xp += 75;
    }
    if arsip_verified && !local_path.is_empty() {
        xp += 65;
    }

    db.execute(
        "INSERT INTO monitoring_log
         (timestamp_iso, tanggal, shift, nama_monitoring, sesi_berjalan, sesi_terekam, status_record, arsip_verified, local_pc_path, handover_note, detail_temuan, xp_earned)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        libsql::params![
            ts_iso,
            today_str,
            req.shift.unwrap_or_else(|| "Shift Pagi (08.00 - 17.00)".to_string()),
            nama.clone(),
            sesi_jalan,
            sesi_rekam,
            req.status_record.unwrap_or_else(|| "100% Complete & Tidak Corrupt".to_string()),
            if arsip_verified { "YES" } else { "NO" },
            if local_path.is_empty() { "-".to_string() } else { local_path },
            req.handover_note.map(|s| if s.trim().is_empty() { "-".to_string() } else { s }).unwrap_or_else(|| "-".to_string()),
            req.detail_temuan.map(|s| if s.trim().is_empty() { "-".to_string() } else { s }).unwrap_or_else(|| "-".to_string()),
            xp
        ],
    )
    .await?;

    add_user_xp(db, &nama, xp).await?;

    Ok(json!({
        "success": true,
        "message": format!("Archive Shift Log tersimpan di PC Lokal! (+{} XP)", xp)
    }))
}

async fn handle_import_jadwal_batch(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let today_str = today_jakarta_str();
    db.execute("DELETE FROM jadwal_live WHERE tanggal < ?1", libsql::params![today_str.clone()])
        .await?;

    if req.replace_all.unwrap_or(false) {
        db.execute("DELETE FROM jadwal_live", ()).await?;
    }

    let mut existing_keys: HashSet<String> = HashSet::new();
    let mut eq = db
        .query("SELECT tanggal, ls_time, brand, studio FROM jadwal_live", ())
        .await?;
    while let Some(r) = eq.next().await? {
        let key = format!(
            "{}|{}|{}|{}",
            format_date_clean(&r.get::<String>(0).unwrap_or_default()),
            r.get::<String>(1).unwrap_or_default().trim(),
            r.get::<String>(2).unwrap_or_default().trim().to_uppercase(),
            r.get::<String>(3).unwrap_or_default().trim().to_uppercase()
        );
        existing_keys.insert(key);
    }

    let input_rows = req.rows.unwrap_or_default();
    let mut added = 0_usize;
    let mut skipped = 0_usize;
    let mut per_date: BTreeMap<String, usize> = BTreeMap::new();
    let base_ms = Utc::now().timestamp_millis();

    for (idx, r) in input_rows.into_iter().enumerate() {
        let clean_time = r.ls_time.unwrap_or_default().trim().to_string();
        let clean_brand = r.brand.unwrap_or_default().trim().to_string();
        if clean_time.is_empty() || clean_brand.is_empty() {
            continue;
        }
        let clean_tgl = format_date_clean(r.tanggal.as_deref().unwrap_or(&today_str));
        let clean_studio = r.studio.unwrap_or_default().trim().to_string();
        let dup_key = format!(
            "{}|{}|{}|{}",
            clean_tgl,
            clean_time,
            clean_brand.to_uppercase(),
            clean_studio.to_uppercase()
        );
        if existing_keys.contains(&dup_key) {
            skipped += 1;
            continue;
        }

        let (start_h, end_h) = parse_slot_hours(&clean_time).unwrap_or((0.0, 24.0));
        let id_jadwal = format!("SES-{}-{}", base_ms, idx);

        db.execute(
            "INSERT INTO jadwal_live
             (id_jadwal, tanggal, day_name, ls_time, start_hour, end_hour, duration, brand, platform, host, dresscode, studio, checked_in_by)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, '')",
            libsql::params![
                id_jadwal,
                clean_tgl.clone(),
                r.day.unwrap_or_default(),
                clean_time,
                start_h,
                end_h,
                r.duration.unwrap_or_default(),
                clean_brand,
                r.platform.unwrap_or_default(),
                r.host.unwrap_or_default(),
                r.dresscode.unwrap_or_default(),
                clean_studio
            ],
        )
        .await?;

        existing_keys.insert(dup_key);
        added += 1;
        *per_date.entry(clean_tgl).or_insert(0) += 1;
    }

    let detail_str = per_date
        .into_iter()
        .map(|(d, cnt)| format!("{} ({} sesi)", d, cnt))
        .collect::<Vec<_>>()
        .join(", ");
    let skip_note = if skipped > 0 {
        format!(" • {} duplikat dilewati", skipped)
    } else {
        String::new()
    };

    Ok(json!({
        "success": true,
        "message": if added > 0 {
            format!("Berhasil impor {} sesi live: {}{}", added, detail_str, skip_note)
        } else {
            format!("Tidak ada sesi baru yang diimpor ({} sesi sudah ada di database).", skipped)
        }
    }))
}

async fn handle_clear_active_jadwal(db: &libsql::Connection) -> Result<Value, libsql::Error> {
    let mut q = db.query("SELECT COUNT(*) FROM jadwal_live", ()).await?;
    let cnt: i64 = if let Some(r) = q.next().await? { r.get(0).unwrap_or(0) } else { 0 };
    if cnt == 0 {
        return Ok(json!({ "success": true, "message": "Jadwal sudah kosong." }));
    }
    db.execute("DELETE FROM jadwal_live", ()).await?;
    Ok(json!({
        "success": true,
        "message": format!("Berhasil menghapus {} sesi jadwal yang ter-import. Silakan upload file jadwal yang baru.", cnt)
    }))
}

async fn handle_submit_audit_glitch(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let now = now_jakarta();
    let ts_iso = now.to_rfc3339();
    let today_str = now.format("%Y-%m-%d").to_string();
    let brand = req.brand.unwrap_or_default().trim().to_string();
    let sesi = req.sesi.unwrap_or_default().trim().to_string();
    let op_terkait = req.operator.unwrap_or_default().trim().to_string();
    let kategori = req.kategori.unwrap_or_else(|| "Human Error".to_string()).trim().to_string();
    let keterangan = req.keterangan.unwrap_or_default().trim().to_string();
    let pic_name = req.pic_name.or(req.nama).unwrap_or_else(|| "PIC".to_string()).trim().to_string();

    db.execute(
        "INSERT INTO audit_glitch
         (timestamp_iso, tanggal, brand, sesi, operator_terkait, kategori_error, keterangan, dicatat_oleh)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        libsql::params![ts_iso, today_str, brand, sesi, op_terkait.clone(), kategori.clone(), keterangan, pic_name],
    )
    .await?;

    if kategori == "Human Error" && !op_terkait.is_empty() {
        add_user_xp(db, &op_terkait, -50).await?;
    }

    Ok(json!({
        "success": true,
        "message": format!("Audit Glitch ({}) tersimpan di Database Running Live!", kategori)
    }))
}

async fn handle_reset_role_points(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let target_value = req.target_role.unwrap_or_default().trim().to_string();
    let pic_name = req.pic_name.or(req.nama).unwrap_or_else(|| "PIC".to_string()).trim().to_string();

    if target_value.is_empty() {
        return Ok(json!({
            "success": false,
            "message": "Pilih nama kru atau target reset terlebih dahulu."
        }));
    }

    let is_bulk_role = matches!(
        target_value.to_uppercase().as_str(),
        "ALL" | "OPERATOR" | "MOD" | "MONITORING"
    );

    let mut rows = db.query("SELECT id, nama, role, total_xp FROM users", ()).await?;
    let mut snapshot: Vec<(String, String, i64)> = Vec::new();
    let mut reset_count = 0_i64;
    let mut reset_label = target_value.clone();

    while let Some(r) = rows.next().await? {
        let uid: i64 = r.get(0).unwrap_or(0);
        let uname: String = r.get::<String>(1).unwrap_or_default().trim().to_string();
        let urole: String = r.get::<String>(2).unwrap_or_else(|_| "OPERATOR".to_string()).trim().to_uppercase();
        let uxp: i64 = r.get(3).unwrap_or(0);
        if uname.is_empty() {
            continue;
        }

        let should_reset = if is_bulk_role {
            let role_upper = target_value.to_uppercase();
            urole != "PIC" && (role_upper == "ALL" || urole == role_upper)
        } else if is_same_person_name(&uname, &target_value) {
            reset_label = format!("{} ({})", uname, urole);
            true
        } else {
            false
        };

        if should_reset {
            snapshot.push((uname, urole, uxp));
            db.execute("UPDATE users SET total_xp = 0 WHERE id = ?1", libsql::params![uid])
                .await?;
            reset_count += 1;
        }
    }

    if reset_count == 0 {
        return Ok(json!({
            "success": false,
            "message": format!("Data kru \"{}\" tidak ditemukan.", target_value)
        }));
    }

    snapshot.sort_by(|a, b| b.2.cmp(&a.2));
    let snapshot_str = snapshot
        .iter()
        .enumerate()
        .map(|(idx, (n, r, xp))| format!("#{} {} ({}): {} XP", idx + 1, n, r, xp))
        .collect::<Vec<_>>()
        .join(" | ");

    let ts_str = now_jakarta().format("%Y-%m-%d %H:%M:%S").to_string();
    db.execute(
        "INSERT INTO season_archive (timestamp_iso, reset_by, target_reset, jumlah_kru, ranking_snapshot, top3_json)
         VALUES (?1, ?2, ?3, ?4, ?5, '')",
        libsql::params![
            ts_str,
            pic_name,
            reset_label.clone(),
            reset_count,
            if snapshot_str.is_empty() { "Nihil poin".to_string() } else { snapshot_str }
        ],
    )
    .await?;

    Ok(json!({
        "success": true,
        "message": if is_bulk_role {
            format!(
                "Berhasil me-reset {} kru ({}) menjadi 0 XP!",
                reset_count,
                if target_value.eq_ignore_ascii_case("ALL") {
                    "Semua Role".to_string()
                } else {
                    format!("Role {}", target_value.to_uppercase())
                }
            )
        } else {
            format!("Berhasil me-reset poin {} menjadi 0 XP!", reset_label)
        }
    }))
}

async fn handle_approve_overtime(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let row_id = req.row_idx.unwrap_or(0) as i64;
    let decision = req.decision.unwrap_or_else(|| "APPROVED".to_string()).trim().to_uppercase();
    if decision == "APPROVED" {
        db.execute(
            "UPDATE absen SET overtime_status = 'APPROVED' WHERE id = ?1",
            libsql::params![row_id],
        )
        .await?;
    } else {
        db.execute(
            "UPDATE absen SET durasi_label = '8j (Overtime Ditolak)', overtime_status = 'REJECTED' WHERE id = ?1",
            libsql::params![row_id],
        )
        .await?;
    }
    Ok(json!({
        "success": true,
        "message": format!("Status Jam Over diperbarui menjadi {}", decision)
    }))
}

async fn handle_get_logbook(db: &libsql::Connection, req: ApiRequest) -> Result<Value, libsql::Error> {
    let target_name = req.name.or(req.nama).unwrap_or_default().trim().to_string();
    let mut rows = db
        .query("SELECT tanggal, nama, tugas, jam, durasi FROM logbook ORDER BY id DESC LIMIT 60", ())
        .await?;
    let mut list = Vec::new();
    while let Some(r) = rows.next().await? {
        let tgl: String = format_date_clean(&r.get::<String>(0).unwrap_or_default());
        let nama: String = r.get(1).unwrap_or_default();
        let tugas: String = r.get(2).unwrap_or_default();
        let jam: String = r.get(3).unwrap_or_default();
        let durasi: String = r.get(4).unwrap_or_default();
        if target_name.is_empty() || is_same_person_name(&nama, &target_name) {
            list.push(json!({
                "tanggal": tgl,
                "tugas": tugas,
                "jam": jam,
                "durasi": durasi
            }));
            if list.len() >= 30 {
                break;
            }
        }
    }
    Ok(json!({ "success": true, "logbook": list }))
}
// ============================================================================
// MIRROR TURSO -> GOOGLE SHEETS (ANTREAN + HASH PER BARIS) & UPLOAD FOTO
// ----------------------------------------------------------------------------
// Alur: handler sukses -> mark_dirty(tabel) -> sync_worker membaca tabel,
// membandingkan hash tiap baris dengan sync_hash, lalu mengirim HANYA baris
// yang berubah/terhapus ke bridge.gs. Jika bridge gagal, tabel tetap 'dirty'
// dan dicoba lagi otomatis. Semua tabel juga direkonsiliasi tiap 15 menit.
// ============================================================================
const SYNC_TABLES: [&str; 14] = [
    "users",
    "absen",
    "attendance_correction",
    "jadwal_live",
    "database_running_live",
    "live_readiness",
    "mod_log",
    "gmv_ownership_log",
    "handover_archive",
    "sku_report",
    "monitoring_log",
    "qc_patrol",
    "audit_glitch",
    "season_archive",
];

fn tables_for_action(action: &str) -> &'static [&'static str] {
    match action {
        "saveRunningLive" => &["database_running_live", "jadwal_live", "users"],
        "logBackupHost" => &["database_running_live", "users"],
        "submitAttendance" | "processAbsen" => &["absen", "users"],
        "submitCorrection" | "rejectCorrection" => &["attendance_correction"],
        "approveCorrection" => &["attendance_correction", "absen"],
        "saveLiveReadiness" => &["live_readiness", "users"],
        "submitModReport" => &["mod_log", "users", "gmv_ownership_log", "handover_archive"],
        "saveGmvOwnershipLog" | "submitGmvOwnership" => &["gmv_ownership_log", "users"],
        "saveHandover" | "toggleHandover" | "deleteHandover" => &["handover_archive", "users"],
        "saveSkuReport" | "toggleSkuReport" | "deleteSkuReport" => &["sku_report", "users"],
        "submitMonitoringReport" => &["monitoring_log", "handover_archive", "users"],
        "submitQcPatrol" | "resolveQcAlert" => &["qc_patrol", "users"],
        "importJadwalBatch" | "clearActiveJadwal" => &["jadwal_live"],
        "submitAuditGlitch" => &["audit_glitch", "users"],
        "approveOvertime" => &["absen"],
        "resetRolePoints" => &["users", "season_archive"],
        "uploadProfilePhoto" => &["users"],
        _ => &[],
    }
}

async fn mark_dirty(db: &libsql::Connection, tables: &[&str]) -> Result<(), libsql::Error> {
    let stamp = Utc::now().timestamp_nanos_opt().unwrap_or(0).to_string();
    for t in tables {
        db.execute(
            "INSERT INTO sync_dirty (table_name, marked_at) VALUES (?1, ?2)
             ON CONFLICT(table_name) DO UPDATE SET marked_at = excluded.marked_at",
            libsql::params![t.to_string(), stamp.clone()],
        )
        .await?;
    }
    Ok(())
}

fn fnv1a_hex(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

fn sql_quote(s: &str) -> String {
    s.replace('\'', "''")
}

/// Kirim satu perintah ke bridge Apps Script dan pastikan balasannya {ok:true}.
async fn bridge_post(state: &AppState, mut body: Value) -> Result<Value, String> {
    let url = state.sheets_bridge_url.as_ref().ok_or("GOOGLE_SHEETS_BRIDGE_URL belum diatur")?;
    if let Some(obj) = body.as_object_mut() {
        obj.insert("token".to_string(), json!(state.sheets_bridge_token.clone().unwrap_or_default()));
    }
    let resp = state
        .http
        .post(url)
        .header("Content-Type", "text/plain;charset=utf-8")
        .body(body.to_string())
        .send()
        .await
        .map_err(|e| format!("koneksi bridge gagal: {}", e))?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| format!("baca balasan bridge gagal: {}", e))?;
    if !status.is_success() {
        return Err(format!("bridge HTTP {}: {}", status, text.chars().take(300).collect::<String>()));
    }
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| format!("balasan bridge bukan JSON: {}", text.chars().take(200).collect::<String>()))?;
    if v.get("ok").and_then(|x| x.as_bool()) != Some(true) {
        return Err(format!(
            "bridge menolak: {}",
            v.get("error").and_then(|x| x.as_str()).unwrap_or("tanpa pesan")
        ));
    }
    Ok(v)
}

async fn sync_table(state: &AppState, table: &str, send: bool) -> Result<(), String> {
    let pk = if table == "jadwal_live" { "id_jadwal" } else { "id" };
    let dbh = open_db(state).await;
    let db = &*dbh;

    let mut rows = db
        .query(&format!("SELECT * FROM {} ORDER BY {}", table, pk), ())
        .await
        .map_err(|e| e.to_string())?;
    let ncols = rows.column_count();
    let mut names: Vec<String> = Vec::new();
    for i in 0..ncols {
        names.push(rows.column_name(i).unwrap_or("").to_string());
    }

    let mut current: Vec<(String, String, Value)> = Vec::new();
    while let Some(r) = rows.next().await.map_err(|e| e.to_string())? {
        let mut obj = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            if table == "users" && name == "password" {
                continue;
            }
            let v = match r.get_value(i as i32).map_err(|e| e.to_string())? {
                libsql::Value::Null => Value::Null,
                libsql::Value::Integer(n) => json!(n),
                libsql::Value::Real(f) => json!(f),
                libsql::Value::Text(t) => Value::String(t),
                libsql::Value::Blob(_) => Value::Null,
            };
            obj.insert(name.clone(), v);
        }
        let id = match obj.get(pk) {
            Some(Value::String(t)) => t.clone(),
            Some(other) => other.to_string(),
            None => continue,
        };
        let row = Value::Object(obj);
        let hash = fnv1a_hex(&row.to_string());
        current.push((id, hash, row));
    }
    drop(rows);

    let mut known: HashMap<String, String> = HashMap::new();
    {
        let mut kq = db
            .query(
                "SELECT row_id, hash FROM sync_hash WHERE table_name = ?1",
                libsql::params![table.to_string()],
            )
            .await
            .map_err(|e| e.to_string())?;
        while let Some(r) = kq.next().await.map_err(|e| e.to_string())? {
            known.insert(r.get::<String>(0).unwrap_or_default(), r.get::<String>(1).unwrap_or_default());
        }
    }

    let current_ids: HashSet<&String> = current.iter().map(|(id, _, _)| id).collect();
    let deleted: Vec<String> = known.keys().filter(|k| !current_ids.contains(k)).cloned().collect();
    let changed: Vec<&(String, String, Value)> =
        current.iter().filter(|(id, h, _)| known.get(id) != Some(h)).collect();

    if changed.is_empty() && deleted.is_empty() {
        return Ok(());
    }
    info!("sync {}: {} berubah, {} terhapus (kirim={})", table, changed.len(), deleted.len(), send);

    for chunk in changed.chunks(50) {
        if send {
            let payload_rows: Vec<Value> = chunk.iter().map(|(_, _, v)| v.clone()).collect();
            bridge_post(state, json!({ "op": "upsert", "table": table, "rows": payload_rows })).await?;
        }
        let values: Vec<String> = chunk
            .iter()
            .map(|(id, h, _)| format!("('{}','{}','{}')", sql_quote(table), sql_quote(id), h))
            .collect();
        exec_retry(
            state,
            &format!("INSERT OR REPLACE INTO sync_hash (table_name, row_id, hash) VALUES {}", values.join(",")),
        )
        .await?;
    }

    if !deleted.is_empty() {
        for chunk in deleted.chunks(100) {
            if send {
                bridge_post(state, json!({ "op": "delete", "table": table, "ids": chunk })).await?;
            }
            let quoted: Vec<String> = chunk.iter().map(|id| format!("'{}'", sql_quote(id))).collect();
            exec_retry(
                state,
                &format!(
                    "DELETE FROM sync_hash WHERE table_name = '{}' AND row_id IN ({})",
                    sql_quote(table),
                    quoted.join(",")
                ),
            )
            .await?;
        }
    }
    Ok(())
}

async fn sync_worker(state: Arc<AppState>) {
    info!("Sync worker Turso -> Sheets aktif");
    let mut last_full = std::time::Instant::now();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        let db = open_db(&state).await;

        if last_full.elapsed() > std::time::Duration::from_secs(900) {
            if let Err(e) = mark_dirty(&db, &SYNC_TABLES).await {
                error!("Gagal menjadwalkan rekonsiliasi: {}", e);
            }
            last_full = std::time::Instant::now();
        }

        let mut dirty: Vec<(String, String)> = Vec::new();
        match db.query("SELECT table_name, marked_at FROM sync_dirty", ()).await {
            Ok(mut q) => {
                while let Ok(Some(r)) = q.next().await {
                    dirty.push((r.get::<String>(0).unwrap_or_default(), r.get::<String>(1).unwrap_or_default()));
                }
            }
            Err(e) => {
                error!("Gagal membaca antrean sync: {}", e);
                continue;
            }
        }

        for (table, marked_at) in dirty {
            if !SYNC_TABLES.contains(&table.as_str()) {
                let _ = state
                    .db
                    .execute("DELETE FROM sync_dirty WHERE table_name = ?1", libsql::params![table.clone()])
                    .await;
                continue;
            }
            match sync_table(&state, &table, true).await {
                Ok(()) => {
                    // Hapus tanda hanya jika tidak ada penulisan baru selama sync berjalan.
                    let _ = state
                        .db
                        .execute(
                            "DELETE FROM sync_dirty WHERE table_name = ?1 AND marked_at = ?2",
                            libsql::params![table.clone(), marked_at],
                        )
                        .await;
                }
                Err(e) => error!("Sync '{}' gagal (akan dicoba lagi): {}", table, e),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// UPLOAD FOTO: base64 dari frontend -> Google Drive (via bridge) -> URL asli
// ---------------------------------------------------------------------------
fn is_data_url(v: &Option<String>) -> bool {
    v.as_deref().map(|s| s.contains("base64,")).unwrap_or(false)
}

async fn upload_field(
    state: &AppState,
    field: &mut Option<String>,
    file_name: String,
    size: &str,
) -> Result<(), String> {
    if !is_data_url(field) {
        return Ok(());
    }
    let data_url = field.take().unwrap_or_default();
    let resp = bridge_post(
        state,
        json!({ "op": "uploadPhoto", "fileName": file_name, "dataUrl": data_url }),
    )
    .await?;
    let id = resp.get("id").and_then(|v| v.as_str()).unwrap_or("");
    if id.is_empty() {
        return Err("bridge tidak mengembalikan id file".to_string());
    }
    *field = Some(format!("https://lh3.googleusercontent.com/d/{}={}", id, size));
    Ok(())
}

async fn offload_photos(state: &AppState, action: &str, req: &mut ApiRequest) -> Result<(), String> {
    let safe = |s: &str| -> String {
        s.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect()
    };
    let stamp = now_jakarta().format("%Y%m%d_%H%M%S").to_string();
    let who = safe(
        req.nama
            .as_deref()
            .or(req.name.as_deref())
            .or(req.user_id.as_deref())
            .or(req.monitoring_name.as_deref())
            .unwrap_or("anon"),
    );

    match action {
        "submitAttendance" | "processAbsen" => {
            let kind = safe(req.status_absen.as_deref().unwrap_or("absen"));
            upload_field(state, &mut req.foto, format!("Presensi_{}_{}_{}.jpg", who, kind, stamp), "s360").await?;
            upload_field(state, &mut req.image, format!("Presensi_{}_{}_{}.jpg", who, kind, stamp), "s360").await?;
        }
        "submitCorrection" => {
            let name = format!("Koreksi_{}_{}.jpg", who, stamp);
            upload_field(state, &mut req.foto, name.clone(), "s720").await?;
            upload_field(state, &mut req.foto_bukti, name.clone(), "s720").await?;
            upload_field(state, &mut req.bukti_url, name.clone(), "s720").await?;
            upload_field(state, &mut req.image, name, "s720").await?;
        }
        "uploadProfilePhoto" => {
            let is_banner = req.media_type.as_deref().unwrap_or("").trim().eq_ignore_ascii_case("banner");
            let prefix = if is_banner { "Banner" } else { "Avatar" };
            let size = if is_banner { "s960" } else { "s360" };
            upload_field(state, &mut req.photo_base64, format!("{}_{}_{}.jpg", prefix, who, stamp), size).await?;
        }
        _ => {}
    }
    Ok(())
}