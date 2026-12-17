//! Daily INR lab check commands - who actually had an INR drawn, reconciled
//! against the clinic's local appointment book.
//!
//! The lab list comes from `HOSxP` (`lab_head` + `lab_order` filtered on
//! `lab_items_code = 751`), which is the operational truth on a clinic day.
//! Local `wf_patients` and `wf_appointments` add enrollment context and the
//! scheduled/walk-in comparison. The reconciliation itself is pure and lives
//! in `warfarin_core::models::inr_day`.

use std::collections::{BTreeSet, HashMap};

use chrono::NaiveDate;
use tauri::State;

use warfarin_core::models::inr_day::{InrDailySummary, InrDayReport, build_inr_day_report};
use warfarin_db::{
  mysql::{
    DbConfig, get_inr_daily_summary as db_get_inr_daily_summary, get_inr_lab_orders,
    get_patient_names_by_hns,
  },
  sqlite::{AppState, get_all_patients, get_appointments_for_date},
};

/// Upper bound for the per-day summary range (inclusive days).
const MAX_SUMMARY_DAYS: i64 = 366;

fn parse_iso_date(value: &str, label: &str) -> Result<NaiveDate, String> {
  NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d")
    .map_err(|_| format!("invalid {label}: {value}"))
}

async fn require_mysql_config(state: &AppState) -> Result<DbConfig, String> {
  crate::commands::settings::get_mysql_config_internal(&state.pool)
    .await?
    .ok_or_else(|| "ยังไม่ได้ตั้งค่าการเชื่อมต่อ HOSxP".to_string())
}

/// Returns the reconciled INR day report for one date.
///
/// Fetches the INR lab orders for `date` from `HOSxP`, joins them with local
/// enrollments and appointments, and labels every order as scheduled (has a
/// local appointment that day) or unscheduled (walk-in / appointment never
/// recorded). Scheduled patients without an INR order are listed separately.
#[tauri::command]
pub async fn get_inr_day_report(
  date: String,
  state: State<'_, AppState>,
) -> Result<InrDayReport, String> {
  state.require_auth().await?;
  let day = parse_iso_date(&date, "report date")?;
  let day_text = day.format("%Y-%m-%d").to_string();
  let config = require_mysql_config(&state).await?;

  let orders = get_inr_lab_orders(&config, &day_text, &day_text)
    .await
    .map_err(|e| format!("failed to load HOSxP INR lab orders: {e:#}"))?;
  let enrolled = get_all_patients(&state.pool)
    .await
    .map_err(|e| e.to_string())?;
  let appointments = get_appointments_for_date(&state.pool, &day_text)
    .await
    .map_err(|e| e.to_string())?;

  // Decode names for patients who are scheduled but have no INR order yet.
  // A name lookup failure must not hide the lab list, so fall back to the HN.
  let lab_hns: BTreeSet<&str> = orders.iter().map(|order| order.hn.as_str()).collect();
  let missing_hns: Vec<String> = appointments
    .iter()
    .map(|appointment| appointment.hn.clone())
    .filter(|hn| !lab_hns.contains(hn.as_str()))
    .collect::<BTreeSet<_>>()
    .into_iter()
    .collect();
  let patient_names = if missing_hns.is_empty() {
    HashMap::new()
  } else {
    get_patient_names_by_hns(&config, &missing_hns)
      .await
      .unwrap_or_default()
  };

  Ok(build_inr_day_report(
    &day_text,
    orders,
    &enrolled,
    &appointments,
    &patient_names,
  ))
}

/// Returns per-day INR order counts for `date_from` through `date_to`
/// (inclusive), newest first. Used by the 30-day summary panel.
#[tauri::command]
pub async fn get_inr_daily_summary(
  date_from: String,
  date_to: String,
  state: State<'_, AppState>,
) -> Result<Vec<InrDailySummary>, String> {
  state.require_auth().await?;
  let from = parse_iso_date(&date_from, "summary start date")?;
  let to = parse_iso_date(&date_to, "summary end date")?;
  if from > to {
    return Err("summary start date must be on or before end date".to_string());
  }
  if (to - from).num_days() >= MAX_SUMMARY_DAYS {
    return Err(format!(
      "summary range must not exceed {MAX_SUMMARY_DAYS} days"
    ));
  }
  let config = require_mysql_config(&state).await?;
  db_get_inr_daily_summary(
    &config,
    &from.format("%Y-%m-%d").to_string(),
    &to.format("%Y-%m-%d").to_string(),
  )
  .await
  .map_err(|e| format!("failed to load HOSxP daily INR summary: {e:#}"))
}
