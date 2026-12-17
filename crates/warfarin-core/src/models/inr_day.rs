//! Models and pure reconciliation for the daily INR lab check.
//!
//! The check starts from the `HOSxP` lab record, not from the appointment
//! book: every INR order (`lab_items_code = 751`) dated that day is a patient
//! who actually came for a blood draw. Local appointments (`wf_appointments`)
//! are the plan, so the two are matched by HN to flag walk-ins (lab order but
//! no appointment) and expected patients who have no INR order recorded yet.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::BuildHasher;

use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::models::{appointment::WfAppointment, patient::WfPatient};

/// Universal critical-low INR threshold shared with the alert engine.
pub const CRITICAL_INR_LOW: f64 = 1.5;
/// Universal critical-high INR threshold shared with the alert engine and the
/// `InrStatusBadge` component.
pub const CRITICAL_INR_HIGH: f64 = 4.0;
/// Maximum inclusive span for the per-day summary range, in days.
pub const MAX_SUMMARY_RANGE_DAYS: i64 = 366;

/// Appointment statuses that still mean "this patient had an appointment
/// today" when matching a lab order.
const ACTIVE_APPOINTMENT_STATUSES: [&str; 2] = ["scheduled", "completed"];

/// Errors returned by the daily INR date helpers.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InrDateError {
  /// The value is not a valid `YYYY-MM-DD` calendar date.
  #[error("invalid {label}: {value}")]
  InvalidDate {
    /// Name of the value shown in the message (for example `report date`).
    label: String,
    /// The rejected input.
    value: String,
  },
  /// The summary range starts after its end date.
  #[error("summary start date must be on or before end date")]
  RangeReversed,
  /// The inclusive summary range is longer than [`MAX_SUMMARY_RANGE_DAYS`].
  #[error("summary range must not exceed {MAX_SUMMARY_RANGE_DAYS} days")]
  RangeTooLong,
}

/// Parses a trimmed `YYYY-MM-DD` calendar date.
fn parse_date(value: &str) -> Option<NaiveDate> {
  NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").ok()
}

/// Parses an ISO calendar date (`YYYY-MM-DD`) and returns it in canonical
/// form. `label` names the value in error messages (for example
/// `"report date"`).
///
/// # Errors
///
/// Returns [`InrDateError::InvalidDate`] when `value` is not a valid
/// `YYYY-MM-DD` date.
///
/// # Examples
///
/// ```rust
/// use warfarin_core::models::inr_day::parse_iso_date;
///
/// assert_eq!(parse_iso_date(" 2026-12-17 ", "report date"), Ok("2026-12-17".to_string()));
/// assert!(parse_iso_date("17/12/2026", "report date").is_err());
/// ```
pub fn parse_iso_date(value: &str, label: &str) -> Result<String, InrDateError> {
  parse_date(value)
    .map(|date| date.format("%Y-%m-%d").to_string())
    .ok_or_else(|| InrDateError::InvalidDate {
      label: label.to_string(),
      value: value.to_string(),
    })
}

/// Validates an inclusive summary date range and returns the canonical
/// `(from, to)` strings.
///
/// The span is the difference in days, so a range of `from == to` has a span
/// of 0 and the largest accepted range is [`MAX_SUMMARY_RANGE_DAYS`] inclusive
/// days.
///
/// # Errors
///
/// Returns [`InrDateError::InvalidDate`] when either bound is not a valid
/// `YYYY-MM-DD` date, [`InrDateError::RangeReversed`] when `from` is after
/// `to`, and [`InrDateError::RangeTooLong`] when the inclusive span exceeds
/// [`MAX_SUMMARY_RANGE_DAYS`].
///
/// # Examples
///
/// ```rust
/// use warfarin_core::models::inr_day::validate_summary_date_range;
///
/// let range = validate_summary_date_range("2026-11-18", "2026-12-17");
/// assert_eq!(range, Ok(("2026-11-18".to_string(), "2026-12-17".to_string())));
/// assert!(validate_summary_date_range("2026-12-18", "2026-12-17").is_err());
/// ```
pub fn validate_summary_date_range(from: &str, to: &str) -> Result<(String, String), InrDateError> {
  let from_date = parse_date(from).ok_or_else(|| InrDateError::InvalidDate {
    label: "summary start date".to_string(),
    value: from.to_string(),
  })?;
  let to_date = parse_date(to).ok_or_else(|| InrDateError::InvalidDate {
    label: "summary end date".to_string(),
    value: to.to_string(),
  })?;
  if from_date > to_date {
    return Err(InrDateError::RangeReversed);
  }
  if (to_date - from_date).num_days() >= MAX_SUMMARY_RANGE_DAYS {
    return Err(InrDateError::RangeTooLong);
  }
  Ok((
    from_date.format("%Y-%m-%d").to_string(),
    to_date.format("%Y-%m-%d").to_string(),
  ))
}

/// Name columns decoded from `HOSxP` (`patient.pname`, `fname`, `lname`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatientName {
  /// Title / prefix (`pname`).
  pub pname: String,
  /// First name (`fname`).
  pub fname: String,
  /// Last name (`lname`).
  pub lname: String,
}

impl PatientName {
  /// Joins the non-empty name parts with single spaces.
  #[must_use]
  pub fn full_name(&self) -> String {
    format_full_name(&self.pname, &self.fname, &self.lname)
  }
}

/// One INR lab order from `HOSxP`: a `lab_head` row joined to its
/// `lab_order` line for item code 751.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InrLabOrder {
  /// `lab_head.lab_order_number`.
  pub lab_no: String,
  /// Visit number (`lab_head.vn`), when present.
  pub vn: Option<String>,
  /// Hospital number (`lab_head.hn`).
  pub hn: String,
  /// Patient title, already converted from TIS-620 to UTF-8.
  pub pname: String,
  /// Patient first name, already converted from TIS-620 to UTF-8.
  pub fname: String,
  /// Patient last name, already converted from TIS-620 to UTF-8.
  pub lname: String,
  /// Order date (`YYYY-MM-DD`).
  pub order_date: String,
  /// Specimen order time as `HH:MM:SS`, when present.
  pub order_time: Option<String>,
  /// Report date (`YYYY-MM-DD`), when the lab has verified the result.
  pub report_date: Option<String>,
  /// Report time as `HH:MM:SS`, when present.
  pub report_time: Option<String>,
  /// Raw `lab_order_result` text (the INR value) when non-empty.
  pub inr_result: Option<String>,
  /// `true` when `lab_head.confirm_report = 'Y'`.
  pub reported: bool,
  /// Ordering doctor code (`lab_head.doctor_code`), when present.
  pub doctor_code: Option<String>,
  /// Ordering department (`lab_head.department`), when present.
  pub department: Option<String>,
}

impl InrLabOrder {
  /// Joins the non-empty name parts with single spaces.
  #[must_use]
  pub fn full_name(&self) -> String {
    format_full_name(&self.pname, &self.fname, &self.lname)
  }
}

/// Position of an INR result relative to the enrolled patient's target range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InrClinicalStatus {
  /// Within `[target_low, target_high]`.
  InRange,
  /// Below the target range but not critically low.
  Below,
  /// Above the target range but not critically high.
  Above,
  /// Below [`CRITICAL_INR_LOW`] regardless of target range.
  CriticalLow,
  /// Above [`CRITICAL_INR_HIGH`] regardless of target range.
  CriticalHigh,
}

/// Enrollment details copied from `wf_patients` for a lab row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InrEnrollment {
  /// `wf_patients.status` (`active`, `inactive`, ...).
  pub status: String,
  /// Indication code, when recorded.
  pub indication: Option<String>,
  /// Lower bound of the target INR range.
  pub target_inr_low: f64,
  /// Upper bound of the target INR range.
  pub target_inr_high: f64,
}

impl From<&WfPatient> for InrEnrollment {
  fn from(patient: &WfPatient) -> Self {
    Self {
      status: patient.status.clone(),
      indication: patient.indication.clone(),
      target_inr_low: patient.target_inr_low,
      target_inr_high: patient.target_inr_high,
    }
  }
}

/// Local appointment summary attached to a lab row when the same HN has an
/// appointment on the same date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InrAppointmentRef {
  /// `wf_appointments.id`.
  pub id: i64,
  /// Appointment type (`inr_check`, `clinic_visit`, `urgent`).
  pub appt_type: Option<String>,
  /// Appointment status (`scheduled` or `completed`).
  pub status: String,
  /// Free-text appointment notes.
  pub notes: Option<String>,
}

impl From<&WfAppointment> for InrAppointmentRef {
  fn from(appointment: &WfAppointment) -> Self {
    Self {
      id: appointment.id,
      appt_type: appointment.appt_type.clone(),
      status: appointment.status.clone(),
      notes: appointment.notes.clone(),
    }
  }
}

/// One row of the daily INR lab report: the lab order plus local context.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InrDayRow {
  /// The underlying lab order, flattened into the row JSON.
  #[serde(flatten)]
  pub order: InrLabOrder,
  /// Display name built from the decoded name parts, or the HN when the
  /// patient lookup returned no name.
  pub full_name: String,
  /// Parsed numeric INR result, when the result text is a positive number.
  pub inr_value: Option<f64>,
  /// Clinical position against the enrolled patient's target range. `None`
  /// when the patient is not enrolled or has no numeric result yet.
  pub clinical_status: Option<InrClinicalStatus>,
  /// Enrollment details from `wf_patients`, when the patient is enrolled.
  pub enrollment: Option<InrEnrollment>,
  /// Matching appointment on the same date, when one exists.
  pub appointment: Option<InrAppointmentRef>,
}

/// A patient with a `scheduled` appointment on the date but no INR order
/// recorded yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InrScheduledWithoutOrder {
  /// Hospital number.
  pub hn: String,
  /// Display name from `HOSxP`, or the HN when the lookup returned nothing.
  pub full_name: String,
  /// `wf_appointments.id` of the first scheduled appointment for the day.
  pub appointment_id: i64,
  /// Appointment type.
  pub appt_type: Option<String>,
  /// Appointment notes.
  pub notes: Option<String>,
}

/// Aggregate numbers for one day, computed from the lab rows and the local
/// appointment book.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InrDaySummary {
  /// Number of INR order lines on the date.
  pub total_orders: usize,
  /// Order lines with `confirm_report = 'Y'`.
  pub reported_orders: usize,
  /// Order lines without a confirmed report.
  pub pending_orders: usize,
  /// Distinct patients among the order lines.
  pub unique_patients: usize,
  /// Distinct lab patients that have a `wf_patients` row.
  pub enrolled_patients: usize,
  /// Order lines matched to an appointment for the same HN and date.
  pub scheduled_orders: usize,
  /// Order lines with no appointment for the same HN and date.
  pub unscheduled_orders: usize,
  /// Distinct patients with an order and a matching appointment.
  pub matched_patients: usize,
  /// Distinct patients with an order and no matching appointment.
  pub unscheduled_patients: usize,
  /// Distinct patients with a `scheduled` or `completed` appointment that day.
  pub scheduled_patients: usize,
  /// Distinct patients with a `scheduled` appointment and no INR order yet.
  pub scheduled_without_order: usize,
}

/// Reconciled daily INR report for one date.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InrDayReport {
  /// Date the report was built for (`YYYY-MM-DD`).
  pub date: String,
  /// INR lab orders for the date, sorted by order time then lab number.
  pub rows: Vec<InrDayRow>,
  /// Scheduled patients with no INR order recorded yet, sorted by HN.
  pub scheduled_without_order: Vec<InrScheduledWithoutOrder>,
  /// Aggregate counts for the date.
  pub summary: InrDaySummary,
}

/// One day of the per-day INR order counts used by the daily summary panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InrDailySummary {
  /// `lab_head.order_date` (`YYYY-MM-DD`).
  pub date: String,
  /// Total INR orders on the date.
  pub total_orders: i64,
  /// Orders with `confirm_report = 'Y'`.
  pub reported: i64,
  /// Orders without a confirmed report (including `confirm_report IS NULL`).
  pub pending: i64,
}

/// Joins name parts, trimming each part and skipping empty ones.
fn format_full_name(pname: &str, fname: &str, lname: &str) -> String {
  [pname, fname, lname]
    .iter()
    .map(|part| part.trim())
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ")
}

/// Parses a positive, finite INR number from lab result text.
fn parse_inr_value(raw: &str) -> Option<f64> {
  let value = raw.trim().parse::<f64>().ok()?;
  (value.is_finite() && value > 0.0).then_some(value)
}

/// Normalizes a clock time to `HH:MM:SS`; non-clock text is kept trimmed.
fn normalize_lab_time(raw: &str) -> String {
  let trimmed = raw.trim();
  let mut parts = trimmed.split(':');
  let (Some(hour_text), Some(minute_text)) = (parts.next(), parts.next()) else {
    return trimmed.to_string();
  };
  let (Ok(hour), Ok(minute)) = (
    hour_text.trim().parse::<u32>(),
    minute_text.trim().parse::<u32>(),
  ) else {
    return trimmed.to_string();
  };
  let second = match parts.next() {
    Some(value) => match value.trim().parse::<u32>() {
      Ok(value) => value,
      Err(_) => return trimmed.to_string(),
    },
    None => 0,
  };
  if parts.next().is_some() || hour > 23 || minute > 59 || second > 59 {
    return trimmed.to_string();
  }
  format!("{hour:02}:{minute:02}:{second:02}")
}

/// Normalizes an optional time string; blank values become `None`.
fn normalize_optional_time(raw: Option<String>) -> Option<String> {
  let trimmed = raw?.trim().to_string();
  if trimmed.is_empty() {
    None
  } else {
    Some(normalize_lab_time(&trimmed))
  }
}

/// Classifies an INR value against the patient's target range.
///
/// Uses the same universal critical thresholds as the alert engine and the
/// `InrStatusBadge` component: values above 4.0 are critical high and values
/// below 1.5 are critical low, regardless of the target range. Values within
/// `[target_low, target_high]` are in range; everything else is below or
/// above.
///
/// # Examples
///
/// ```rust
/// use warfarin_core::models::inr_day::{InrClinicalStatus, classify_inr};
///
/// assert_eq!(classify_inr(2.4, 2.0, 3.0), InrClinicalStatus::InRange);
/// assert_eq!(classify_inr(3.4, 2.0, 3.0), InrClinicalStatus::Above);
/// assert_eq!(classify_inr(4.6, 2.0, 3.0), InrClinicalStatus::CriticalHigh);
/// assert_eq!(classify_inr(1.2, 2.0, 3.0), InrClinicalStatus::CriticalLow);
/// ```
#[must_use]
pub fn classify_inr(value: f64, target_low: f64, target_high: f64) -> InrClinicalStatus {
  if value > CRITICAL_INR_HIGH {
    InrClinicalStatus::CriticalHigh
  } else if value < CRITICAL_INR_LOW {
    InrClinicalStatus::CriticalLow
  } else if value > target_high {
    InrClinicalStatus::Above
  } else if value < target_low {
    InrClinicalStatus::Below
  } else {
    InrClinicalStatus::InRange
  }
}

/// Builds the reconciled daily INR report from `HOSxP` lab orders and local
/// clinic context (`wf_patients`, `wf_appointments`).
///
/// Orders for dates other than `date` are ignored. Only appointments on
/// `date` with status `scheduled` or `completed` count as a match, because a
/// cancelled or missed appointment means the patient was not expected. Orders
/// and appointments are matched by HN, not by lab number or VN: one visit can
/// produce several order lines and local appointments are not linked to
/// `HOSxP` lab headers. When several appointments exist for one HN, the
/// lowest id is used.
///
/// `patient_names` supplies display names for the scheduled-without-order
/// list; missing names fall back to the HN. Lab rows already carry their own
/// name columns, and also fall back to the HN when all three are empty.
///
/// # Examples
///
/// ```rust
/// use std::collections::HashMap;
/// use warfarin_core::models::inr_day::{InrLabOrder, PatientName, build_inr_day_report};
///
/// let order = InrLabOrder {
///   lab_no: "L1".to_string(),
///   vn: None,
///   hn: "HN1".to_string(),
///   pname: "Mr.".to_string(),
///   fname: "A".to_string(),
///   lname: "B".to_string(),
///   order_date: "2026-12-17".to_string(),
///   order_time: Some("08:30".to_string()),
///   report_date: None,
///   report_time: None,
///   inr_result: Some("2.4".to_string()),
///   reported: false,
///   doctor_code: None,
///   department: None,
/// };
///
/// let names: HashMap<String, PatientName> = HashMap::new();
/// let report = build_inr_day_report("2026-12-17", vec![order], &[], &[], &names);
/// assert_eq!(report.summary.total_orders, 1);
/// assert_eq!(report.summary.pending_orders, 1);
/// assert_eq!(report.rows[0].order.order_time.as_deref(), Some("08:30:00"));
/// assert_eq!(report.rows[0].inr_value, Some(2.4));
/// ```
#[must_use]
pub fn build_inr_day_report<S: BuildHasher>(
  date: &str,
  orders: Vec<InrLabOrder>,
  enrolled: &[WfPatient],
  appointments: &[WfAppointment],
  patient_names: &HashMap<String, PatientName, S>,
) -> InrDayReport {
  let enrollment_by_hn: HashMap<&str, &WfPatient> = enrolled
    .iter()
    .map(|patient| (patient.hn.as_str(), patient))
    .collect();
  let appointments_by_hn = active_appointments_by_hn(date, appointments);
  let day_orders = normalize_day_orders(date, orders);

  let mut rows = Vec::with_capacity(day_orders.len());
  let mut order_hns: BTreeSet<String> = BTreeSet::new();
  let mut matched_hns: BTreeSet<String> = BTreeSet::new();
  let mut unscheduled_hns: BTreeSet<String> = BTreeSet::new();
  let mut reported_orders = 0usize;
  let mut scheduled_orders = 0usize;

  for order in day_orders {
    let enrollment = enrollment_by_hn
      .get(order.hn.as_str())
      .map(|patient| InrEnrollment::from(*patient));
    let inr_value = order.inr_result.as_deref().and_then(parse_inr_value);
    let clinical_status = match (inr_value, &enrollment) {
      (Some(value), Some(enrollment)) => Some(classify_inr(
        value,
        enrollment.target_inr_low,
        enrollment.target_inr_high,
      )),
      _ => None,
    };
    let appointment = appointments_by_hn
      .get(order.hn.as_str())
      .and_then(|list| list.first())
      .map(|appointment| InrAppointmentRef::from(*appointment));
    let full_name = display_name(order.full_name(), &order.hn);

    if order.reported {
      reported_orders += 1;
    }
    order_hns.insert(order.hn.clone());
    if appointment.is_some() {
      scheduled_orders += 1;
      matched_hns.insert(order.hn.clone());
    } else {
      unscheduled_hns.insert(order.hn.clone());
    }

    rows.push(InrDayRow {
      order,
      full_name,
      inr_value,
      clinical_status,
      enrollment,
      appointment,
    });
  }

  let scheduled_without_order =
    find_scheduled_without_order(&appointments_by_hn, &order_hns, patient_names);
  let total_orders = rows.len();
  let summary = InrDaySummary {
    total_orders,
    reported_orders,
    pending_orders: total_orders - reported_orders,
    unique_patients: order_hns.len(),
    enrolled_patients: order_hns
      .iter()
      .filter(|hn| enrollment_by_hn.contains_key(hn.as_str()))
      .count(),
    scheduled_orders,
    unscheduled_orders: total_orders - scheduled_orders,
    matched_patients: matched_hns.len(),
    unscheduled_patients: unscheduled_hns.len(),
    scheduled_patients: appointments_by_hn.len(),
    scheduled_without_order: scheduled_without_order.len(),
  };

  InrDayReport {
    date: date.to_string(),
    rows,
    scheduled_without_order,
    summary,
  }
}

/// Returns the display name, falling back to the HN when the name is blank.
fn display_name(name: String, hn: &str) -> String {
  if name.is_empty() {
    hn.to_string()
  } else {
    name
  }
}

/// Keeps only orders for `date`, normalizes volatile text fields, and sorts
/// them chronologically (order time, lab number, HN) so rows are stable
/// regardless of the SQL row order.
fn normalize_day_orders(date: &str, orders: Vec<InrLabOrder>) -> Vec<InrLabOrder> {
  let mut day_orders: Vec<InrLabOrder> = orders
    .into_iter()
    .filter(|order| order.order_date == date)
    .map(|mut order| {
      order.order_time = normalize_optional_time(order.order_time);
      order.report_time = normalize_optional_time(order.report_time);
      order.inr_result = order
        .inr_result
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
      order
    })
    .collect();
  day_orders.sort_by(|a, b| {
    (
      a.order_time.as_deref().unwrap_or(""),
      a.lab_no.as_str(),
      a.hn.as_str(),
    )
      .cmp(&(
        b.order_time.as_deref().unwrap_or(""),
        b.lab_no.as_str(),
        b.hn.as_str(),
      ))
  });
  day_orders
}

/// Returns active appointments on `date` grouped by HN in ascending HN order.
/// Each group is sorted by appointment id. The `BTreeMap` keeps the
/// scheduled-without-order list sorted by HN.
fn active_appointments_by_hn<'a>(
  date: &str,
  appointments: &'a [WfAppointment],
) -> BTreeMap<&'a str, Vec<&'a WfAppointment>> {
  let mut appointments_by_hn: BTreeMap<&str, Vec<&WfAppointment>> = BTreeMap::new();
  for appointment in appointments {
    if appointment.appt_date != date
      || !ACTIVE_APPOINTMENT_STATUSES.contains(&appointment.status.as_str())
    {
      continue;
    }
    appointments_by_hn
      .entry(appointment.hn.as_str())
      .or_default()
      .push(appointment);
  }
  for list in appointments_by_hn.values_mut() {
    list.sort_by_key(|appointment| appointment.id);
  }
  appointments_by_hn
}

/// Lists patients with a `scheduled` appointment and no INR order on the
/// date. Completed appointments without an order are not missing draws.
fn find_scheduled_without_order<S: BuildHasher>(
  appointments_by_hn: &BTreeMap<&str, Vec<&WfAppointment>>,
  order_hns: &BTreeSet<String>,
  patient_names: &HashMap<String, PatientName, S>,
) -> Vec<InrScheduledWithoutOrder> {
  let mut scheduled_without_order = Vec::new();
  for (hn, list) in appointments_by_hn {
    if order_hns.contains(*hn) {
      continue;
    }
    let Some(appointment) = list
      .iter()
      .copied()
      .find(|appointment| appointment.status == "scheduled")
    else {
      continue;
    };
    let full_name = patient_names
      .get(*hn)
      .map(PatientName::full_name)
      .filter(|name| !name.is_empty())
      .unwrap_or_else(|| (*hn).to_string());
    scheduled_without_order.push(InrScheduledWithoutOrder {
      hn: (*hn).to_string(),
      full_name,
      appointment_id: appointment.id,
      appt_type: appointment.appt_type.clone(),
      notes: appointment.notes.clone(),
    });
  }
  scheduled_without_order
}

#[cfg(test)]
mod tests {
  use super::*;

  fn date() -> &'static str {
    "2026-12-17"
  }

  fn order(
    hn: &str,
    lab_no: &str,
    time: &str,
    result: Option<&str>,
    reported: bool,
  ) -> InrLabOrder {
    InrLabOrder {
      lab_no: lab_no.to_string(),
      vn: Some(format!("VN-{hn}")),
      hn: hn.to_string(),
      pname: "นาย".to_string(),
      fname: format!("ชื่อ{hn}"),
      lname: "ทดสอบ".to_string(),
      order_date: date().to_string(),
      order_time: Some(time.to_string()),
      report_date: reported.then(|| date().to_string()),
      report_time: reported.then(|| "09:00:00".to_string()),
      inr_result: result.map(str::to_string),
      reported,
      doctor_code: Some("D1".to_string()),
      department: Some("OPD".to_string()),
    }
  }

  fn patient(hn: &str, low: f64, high: f64, status: &str) -> WfPatient {
    WfPatient {
      id: 1,
      hn: hn.to_string(),
      enrolled_at: "2026-01-01".to_string(),
      enrolled_by: None,
      status: status.to_string(),
      indication: Some("AF".to_string()),
      target_inr_low: low,
      target_inr_high: high,
      notes: None,
      created_at: "2026-01-01T00:00:00Z".to_string(),
      updated_at: "2026-01-01T00:00:00Z".to_string(),
    }
  }

  fn appointment(id: i64, hn: &str, appt_date: &str, status: &str) -> WfAppointment {
    WfAppointment {
      id,
      hn: hn.to_string(),
      appt_date: appt_date.to_string(),
      appt_type: Some("clinic_visit".to_string()),
      status: status.to_string(),
      notes: Some(format!("note-{id}")),
      created_at: "2026-12-01T00:00:00Z".to_string(),
      is_overdue: None,
    }
  }

  #[test]
  fn classify_inr_uses_target_range_and_universal_critical_thresholds() {
    assert_eq!(classify_inr(2.0, 2.0, 3.0), InrClinicalStatus::InRange);
    assert_eq!(classify_inr(3.0, 2.0, 3.0), InrClinicalStatus::InRange);
    assert_eq!(classify_inr(1.9, 2.0, 3.0), InrClinicalStatus::Below);
    assert_eq!(classify_inr(3.1, 2.0, 3.0), InrClinicalStatus::Above);
    assert_eq!(classify_inr(4.0, 2.0, 3.0), InrClinicalStatus::Above);
    assert_eq!(
      classify_inr(4.01, 2.0, 3.0),
      InrClinicalStatus::CriticalHigh
    );
    assert_eq!(classify_inr(1.5, 2.0, 3.0), InrClinicalStatus::Below);
    assert_eq!(classify_inr(1.49, 2.0, 3.0), InrClinicalStatus::CriticalLow);
    // Mechanical mitral valve target 2.5-3.5: 3.4 is in range, 4.1 critical.
    assert_eq!(classify_inr(3.4, 2.5, 3.5), InrClinicalStatus::InRange);
    assert_eq!(classify_inr(3.6, 2.5, 3.5), InrClinicalStatus::Above);
    assert_eq!(classify_inr(4.1, 2.5, 3.5), InrClinicalStatus::CriticalHigh);
  }

  #[test]
  fn empty_lab_orders_return_zero_summary() {
    let report = build_inr_day_report(date(), Vec::new(), &[], &[], &HashMap::new());
    assert!(report.rows.is_empty());
    assert!(report.scheduled_without_order.is_empty());
    assert_eq!(report.summary, InrDaySummary::default());
    assert_eq!(report.date, date());
  }

  #[test]
  fn rows_expose_parsed_value_enrollment_and_clinical_status() {
    let enrolled = vec![
      patient("HN1", 2.0, 3.0, "active"),
      patient("HN2", 2.5, 3.5, "inactive"),
    ];
    let orders = vec![
      order("HN1", "L1", "08:30", Some(" 2.4 "), true),
      order("HN2", "L2", "08:45", Some("4.2"), true),
      order("HN3", "L3", "09:00", Some("3.9"), false),
    ];

    let report = build_inr_day_report(date(), orders, &enrolled, &[], &HashMap::new());

    assert_eq!(report.rows[0].full_name, "นาย ชื่อHN1 ทดสอบ");
    assert_eq!(report.rows[0].inr_value, Some(2.4));
    assert_eq!(
      report.rows[0].clinical_status,
      Some(InrClinicalStatus::InRange)
    );
    assert_eq!(
      report.rows[0]
        .enrollment
        .as_ref()
        .map(|enrollment| enrollment.status.as_str()),
      Some("active")
    );
    assert_eq!(
      report.rows[1].clinical_status,
      Some(InrClinicalStatus::CriticalHigh)
    );
    // Not enrolled: value is kept, but there is no target to classify against.
    assert_eq!(report.rows[2].inr_value, Some(3.9));
    assert!(report.rows[2].enrollment.is_none());
    assert!(report.rows[2].clinical_status.is_none());

    let summary = report.summary;
    assert_eq!(summary.total_orders, 3);
    assert_eq!(summary.reported_orders, 2);
    assert_eq!(summary.pending_orders, 1);
    assert_eq!(summary.unique_patients, 3);
    assert_eq!(summary.enrolled_patients, 2);
    assert_eq!(summary.unscheduled_orders, 3);
    assert_eq!(summary.unscheduled_patients, 3);
    assert_eq!(summary.matched_patients, 0);
    assert_eq!(summary.scheduled_patients, 0);
  }

  #[test]
  fn non_numeric_or_blank_results_are_not_parsed() {
    let enrolled = vec![patient("HN1", 2.0, 3.0, "active")];
    let orders = vec![
      order("HN1", "L1", "08:00", Some("N/A"), false),
      order("HN1", "L2", "08:10", Some("   "), false),
      order("HN1", "L3", "08:20", Some("0"), false),
      order("HN1", "L4", "08:30", None, false),
    ];

    let report = build_inr_day_report(date(), orders, &enrolled, &[], &HashMap::new());

    assert_eq!(report.rows.len(), 4);
    for row in &report.rows {
      assert!(row.inr_value.is_none());
      assert!(row.clinical_status.is_none());
    }
    assert_eq!(report.rows[1].order.inr_result, None);
    assert_eq!(report.summary.total_orders, 4);
    assert_eq!(report.summary.unique_patients, 1);
    assert_eq!(report.summary.pending_orders, 4);
  }

  #[test]
  fn rows_are_limited_to_the_requested_date_and_sorted_by_time() {
    let mut earlier = order("HN1", "L2", "8:05", Some("2.0"), true);
    let later = order("HN2", "L1", "10:00", Some("2.5"), true);
    let mut other_day = order("HN3", "L3", "08:00", Some("2.2"), true);
    other_day.order_date = "2026-12-16".to_string();
    earlier.order_date = date().to_string();

    let report = build_inr_day_report(
      date(),
      vec![later, other_day, earlier],
      &[],
      &[],
      &HashMap::new(),
    );

    assert_eq!(report.rows.len(), 2);
    assert_eq!(report.rows[0].order.lab_no, "L2");
    assert_eq!(report.rows[0].order.order_time.as_deref(), Some("08:05:00"));
    assert_eq!(report.rows[1].order.lab_no, "L1");
    assert_eq!(report.rows[1].order.order_time.as_deref(), Some("10:00:00"));
    assert_eq!(report.summary.total_orders, 2);
  }

  #[test]
  fn appointments_match_orders_by_hn_and_flag_walk_ins() {
    let enrolled = vec![patient("HN1", 2.0, 3.0, "active")];
    let orders = vec![
      order("HN1", "L1", "08:00", Some("2.5"), true),
      order("HN2", "L2", "08:15", Some("2.8"), true),
    ];
    let appointments = vec![
      appointment(7, "HN1", date(), "scheduled"),
      appointment(8, "HN3", date(), "scheduled"),
    ];

    let report = build_inr_day_report(date(), orders, &enrolled, &appointments, &HashMap::new());

    assert_eq!(
      report.rows[0]
        .appointment
        .as_ref()
        .map(|appointment| appointment.id),
      Some(7)
    );
    assert!(report.rows[1].appointment.is_none());

    let summary = report.summary;
    assert_eq!(summary.scheduled_orders, 1);
    assert_eq!(summary.unscheduled_orders, 1);
    assert_eq!(summary.matched_patients, 1);
    assert_eq!(summary.unscheduled_patients, 1);
    assert_eq!(summary.scheduled_patients, 2);
    assert_eq!(summary.scheduled_without_order, 1);
    assert_eq!(report.scheduled_without_order.len(), 1);
    assert_eq!(report.scheduled_without_order[0].hn, "HN3");
    assert_eq!(report.scheduled_without_order[0].appointment_id, 8);
    assert_eq!(report.scheduled_without_order[0].full_name, "HN3");
  }

  #[test]
  fn cancelled_or_missed_appointments_do_not_count_as_scheduled() {
    let orders = vec![
      order("HN1", "L1", "08:00", Some("2.5"), true),
      order("HN2", "L2", "08:15", Some("2.8"), true),
    ];
    let appointments = vec![
      appointment(1, "HN1", date(), "cancelled"),
      appointment(2, "HN2", date(), "missed"),
    ];

    let report = build_inr_day_report(date(), orders, &[], &appointments, &HashMap::new());

    assert!(report.rows[0].appointment.is_none());
    assert!(report.rows[1].appointment.is_none());
    assert_eq!(report.summary.unscheduled_orders, 2);
    assert_eq!(report.summary.scheduled_patients, 0);
    assert!(report.scheduled_without_order.is_empty());
  }

  #[test]
  fn completed_appointment_matches_order_but_is_not_expected_without_order() {
    let orders = vec![order("HN1", "L1", "08:00", Some("2.5"), true)];
    let appointments = vec![
      appointment(1, "HN1", date(), "completed"),
      appointment(2, "HN2", date(), "completed"),
    ];

    let report = build_inr_day_report(date(), orders, &[], &appointments, &HashMap::new());

    assert!(report.rows[0].appointment.is_some());
    assert_eq!(report.summary.matched_patients, 1);
    // Both HN1 (matched) and HN2 (completed, no lab order) had an appointment.
    assert_eq!(report.summary.scheduled_patients, 2);
    assert_eq!(report.summary.scheduled_without_order, 0);
    assert!(report.scheduled_without_order.is_empty());
  }

  #[test]
  fn appointments_on_other_dates_are_ignored() {
    let orders = vec![order("HN1", "L1", "08:00", Some("2.5"), true)];
    let appointments = vec![appointment(1, "HN1", "2026-12-16", "scheduled")];

    let report = build_inr_day_report(date(), orders, &[], &appointments, &HashMap::new());

    assert!(report.rows[0].appointment.is_none());
    assert_eq!(report.summary.scheduled_patients, 0);
    assert_eq!(report.summary.unscheduled_patients, 1);
  }

  #[test]
  fn scheduled_without_order_uses_patient_name_and_first_appointment() {
    let appointments = vec![
      appointment(9, "HN4", date(), "scheduled"),
      appointment(5, "HN4", date(), "scheduled"),
    ];
    let mut names = HashMap::new();
    names.insert(
      "HN4".to_string(),
      PatientName {
        pname: "นาง".to_string(),
        fname: "สมหญิง".to_string(),
        lname: "ใจดี".to_string(),
      },
    );

    let report = build_inr_day_report(date(), Vec::new(), &[], &appointments, &names);

    assert_eq!(report.scheduled_without_order.len(), 1);
    let expected = &report.scheduled_without_order[0];
    assert_eq!(expected.hn, "HN4");
    assert_eq!(expected.full_name, "นาง สมหญิง ใจดี");
    assert_eq!(expected.appointment_id, 5);
    assert_eq!(report.summary.scheduled_without_order, 1);
    assert_eq!(report.summary.scheduled_patients, 1);
  }

  #[test]
  fn same_patient_with_repeat_orders_counts_orders_and_patients_separately() {
    let enrolled = vec![patient("HN1", 2.0, 3.0, "active")];
    let orders = vec![
      order("HN1", "L1", "08:00", Some("2.4"), true),
      order("HN1", "L2", "10:00", None, false),
    ];
    let appointments = vec![appointment(1, "HN1", date(), "scheduled")];

    let report = build_inr_day_report(date(), orders, &enrolled, &appointments, &HashMap::new());

    let summary = report.summary;
    assert_eq!(summary.total_orders, 2);
    assert_eq!(summary.unique_patients, 1);
    assert_eq!(summary.reported_orders, 1);
    assert_eq!(summary.pending_orders, 1);
    assert_eq!(summary.scheduled_orders, 2);
    assert_eq!(summary.matched_patients, 1);
    assert_eq!(summary.unscheduled_patients, 0);
    assert_eq!(summary.scheduled_patients, 1);
    assert_eq!(summary.scheduled_without_order, 0);
    assert!(report.scheduled_without_order.is_empty());
  }

  #[test]
  fn missing_patient_name_falls_back_to_hn() {
    let mut anonymous = order("HN9", "L9", "08:00", Some("2.2"), true);
    anonymous.pname = String::new();
    anonymous.fname = "  ".to_string();
    anonymous.lname = String::new();

    let report = build_inr_day_report(date(), vec![anonymous], &[], &[], &HashMap::new());

    assert_eq!(report.rows[0].full_name, "HN9");
  }

  #[test]
  fn report_serializes_flat_rows_for_the_frontend_contract()
  -> Result<(), Box<dyn std::error::Error>> {
    let enrolled = vec![patient("HN1", 2.0, 3.0, "active")];
    let orders = vec![
      order("HN1", "L1", "08:30", Some("2.4"), true),
      order("HN2", "L2", "08:45", Some("4.2"), false),
    ];
    let appointments = vec![appointment(3, "HN3", date(), "scheduled")];

    let report = build_inr_day_report(date(), orders, &enrolled, &appointments, &HashMap::new());
    let value = serde_json::to_value(&report)?;

    let row = &value["rows"][0];
    assert_eq!(row["labNo"], "L1");
    assert_eq!(row["hn"], "HN1");
    assert_eq!(row["orderDate"], date());
    assert_eq!(row["orderTime"], "08:30:00");
    assert_eq!(row["fullName"], "นาย ชื่อHN1 ทดสอบ");
    assert_eq!(row["inrValue"], 2.4);
    assert_eq!(row["reported"], true);
    assert_eq!(row["clinicalStatus"], "in_range");
    assert_eq!(row["enrollment"]["status"], "active");
    assert_eq!(row["enrollment"]["targetInrLow"], 2.0);
    assert_eq!(row["appointment"], serde_json::Value::Null);
    assert!(row.get("order").is_none());

    assert_eq!(value["rows"][1]["clinicalStatus"], serde_json::Value::Null);
    assert_eq!(value["rows"][1]["inrValue"], 4.2);
    assert_eq!(value["summary"]["totalOrders"], 2);
    assert_eq!(value["summary"]["unscheduledPatients"], 2);
    assert_eq!(value["summary"]["scheduledWithoutOrder"], 1);
    assert_eq!(value["scheduledWithoutOrder"][0]["hn"], "HN3");
    assert_eq!(value["date"], date());
    Ok(())
  }

  #[test]
  fn patient_name_joins_only_non_empty_parts() {
    let name = PatientName {
      pname: " ".to_string(),
      fname: " สมชาย ".to_string(),
      lname: String::new(),
    };
    assert_eq!(name.full_name(), "สมชาย");
    let empty = PatientName {
      pname: String::new(),
      fname: String::new(),
      lname: String::new(),
    };
    assert_eq!(empty.full_name(), "");
  }

  #[test]
  fn parse_iso_date_accepts_trimmed_iso_dates_and_rejects_everything_else() {
    assert_eq!(
      parse_iso_date(" 2026-12-17 ", "report date"),
      Ok("2026-12-17".to_string())
    );
    assert_eq!(
      parse_iso_date("2026-02-30", "report date"),
      Err(InrDateError::InvalidDate {
        label: "report date".to_string(),
        value: "2026-02-30".to_string(),
      })
    );
    assert!(parse_iso_date("17/12/2026", "report date").is_err());
    assert!(parse_iso_date("", "report date").is_err());
  }

  #[test]
  fn validate_summary_date_range_enforces_order_and_inclusive_limit() {
    // 30-day window (29 day difference) is accepted.
    assert_eq!(
      validate_summary_date_range("2026-11-18", "2026-12-17"),
      Ok(("2026-11-18".to_string(), "2026-12-17".to_string()))
    );
    // Same day is a valid one-day range.
    assert_eq!(
      validate_summary_date_range("2026-12-17", "2026-12-17"),
      Ok(("2026-12-17".to_string(), "2026-12-17".to_string()))
    );
    // Largest accepted range: 366 inclusive days (365 day difference).
    assert!(validate_summary_date_range("2025-12-17", "2026-12-17").is_ok());
    // One day more is rejected.
    assert_eq!(
      validate_summary_date_range("2025-12-16", "2026-12-17"),
      Err(InrDateError::RangeTooLong)
    );
    assert_eq!(
      validate_summary_date_range("2026-12-18", "2026-12-17"),
      Err(InrDateError::RangeReversed)
    );
    assert!(validate_summary_date_range("not-a-date", "2026-12-17").is_err());
    assert!(validate_summary_date_range("2026-12-17", "2026-13-01").is_err());
  }
}
