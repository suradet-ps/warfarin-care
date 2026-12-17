# Daily INR Lab Check (`/inr-today`)

## Why this exists

Before a clinic session, staff work from the appointment list in Warfarin Care
(`wf_appointments`). That list is only as complete as the appointments that
were entered. When a patient is not scheduled in the system, the appointment
count for the day does not match the number of patients who actually arrive
for an INR draw.

The daily INR check flips the question: instead of asking "who is booked for
today", it asks "who had an INR lab order today". On a clinic day that is the
operational truth, because a patient cannot have an INR result without an
order in `HOSxP`. The appointment book is then compared against that truth so
the gaps are visible instead of silent.

## Data sources

| Source | Role |
|---|---|
| `HOSxP` `lab_head` + `lab_order` (`lab_items_code = 751`) | Actual INR orders and results for the date |
| `HOSxP` `patient` | Decoded patient names |
| Local `wf_patients` | Enrollment status and target INR range |
| Local `wf_appointments` | Planned appointments on the same date |

### Lab orders

The roster query is the clinic's validated report query, parameterised by
date range:

```sql
SELECT l.lab_order_number AS lab_no,
       l.vn,
       l.hn,
       CONVERT(CONVERT(IFNULL(p.pname,'') USING tis620) USING utf8) AS pname,
       CONVERT(CONVERT(IFNULL(p.fname,'') USING tis620) USING utf8) AS fname,
       CONVERT(CONVERT(IFNULL(p.lname,'') USING tis620) USING utf8) AS lname,
       l.order_date,
       CAST(l.order_time AS CHAR) AS order_time,
       l.report_date,
       CAST(l.report_time AS CHAR) AS report_time,
       CAST(o.lab_order_result AS CHAR) AS inr_result,
       CASE WHEN l.confirm_report = 'Y' THEN 1 ELSE 0 END AS reported,
       l.doctor_code,
       l.department
FROM lab_head l
LEFT JOIN patient p ON p.hn = l.hn
JOIN lab_order o ON o.lab_order_number = l.lab_order_number
WHERE o.lab_items_code = '751'
  AND l.order_date BETWEEN ? AND ?
ORDER BY l.order_date ASC, l.order_time ASC, l.lab_order_number ASC
```

Rules that must not be relaxed:

- `lab_order` is joined and filtered on `lab_items_code = 751`. INR lives on
  the order line, not on `lab_head`; skipping the join pulls in patients who
  only had other labs ordered.
- Patient names are stored in TIS-620. Each column is converted separately
  (`CONVERT(CONVERT(... USING tis620) USING utf8)`) before it reaches Rust.
  Concatenating in SQL before converting keeps the bytes garbled, so the full
  name is assembled in `warfarin-core` (or by the UI) instead.
- Result status comes from `lab_head.confirm_report = 'Y'`. Every other value,
  including `NULL`, is pending. The INR value is `lab_order.lab_order_result`
  and may still be empty while the result is pending.
- Zero dates (`0000-00-00`) and blank result text are normalised to absent
  values in the data layer.

### Daily summary

The 30-day panel on the left uses the aggregate form of the same filter:

```sql
SELECT l.order_date,
       COUNT(*) AS total_orders,
       COUNT(CASE WHEN l.confirm_report = 'Y' THEN 1 END) AS reported,
       COUNT(CASE WHEN l.confirm_report = 'Y' THEN NULL ELSE 1 END) AS pending
FROM lab_head l
JOIN lab_order o ON o.lab_order_number = l.lab_order_number
WHERE o.lab_items_code = '751'
  AND l.order_date BETWEEN ? AND ?
GROUP BY l.order_date
ORDER BY l.order_date DESC
```

`pending` is counted with a NULL-safe `CASE`. The original
`confirm_report <> 'Y'` form drops rows where `confirm_report IS NULL`, which
would make `total_orders` differ from `reported + pending`.

The UI asks for a 30-day window ending on the selected date and renders every
calendar day in that window, including days with zero orders, so clinic-day
patterns stay visible. The command caps the range at 366 days.

### Why only the in-house lab tables

Per-patient INR history merges `lab_order` and `lab_app_order` (business rule
2 in `AGENTS.md`) so trend charts and TTR see every result. The daily check is
different: it answers who came for a draw at this hospital's lab on this day.
The clinic's verified count comes from `lab_head` + `lab_order`, so the daily
worklist uses only those tables. App/external orders still appear in the
patient's INR history; they do not inflate the day's draw count.

## Reconciliation rules

The pure function `warfarin_core::models::inr_day::build_inr_day_report` joins
the lab rows with local appointments by HN on the same date.

| Lab order on the date | Local appointment on the date | Result |
|---|---|---|
| Yes | `scheduled` or `completed` | Matched. Row shows "มีนัด" (scheduled). |
| Yes | None, or only `cancelled` / `missed` | Walk-in / forgotten appointment. Row shows "ไม่มีนัด" (no appointment) and is counted in "ไม่มีนัดในระบบ". |
| No | `scheduled` | Listed under "นัดวันที่เลือกแต่ยังไม่พบรายการเจาะ INR" (expected, no order yet). |
| No | `completed` only | Not listed as missing; a completed visit without an order is not an outstanding draw. |

Matching is by HN, never by lab number or VN: one visit can produce several
order lines, and local appointments are not linked to `HOSxP` lab headers.
When a patient has several active appointments on the same date, the lowest
appointment id is used for the badge and for the expected list.

Soft-deleted appointments (`deleted_at IS NOT NULL`) are ignored. An
appointment still marked `scheduled` is what "expected" means, because the
scheduling flow does not mark appointments completed automatically.

## Definitions used in the summary

- `total_orders`: INR order lines on the date (one row per `lab_order` line).
- `reported_orders` / `pending_orders`: split by `confirm_report = 'Y'`.
- `unique_patients`: distinct HNs among the order lines. This is the headline
  "ผู้มาเจาะ INR" number; a patient with a repeat draw counts once here and
  twice in `total_orders`.
- `enrolled_patients`: distinct lab patients that have a `wf_patients` row.
- `matched_patients`: distinct patients with an order and a matching
  appointment.
- `unscheduled_patients`: distinct patients with an order and no matching
  appointment (the number that explains the mismatch with the appointment
  book).
- `scheduled_orders`: order lines with a matching appointment.
- `unscheduled_orders`: `total_orders - scheduled_orders`.
- `scheduled_patients`: distinct patients with a `scheduled` or `completed`
  appointment on the date.
- `scheduled_without_order`: distinct patients with a `scheduled` appointment
  and no INR order, i.e. the length of the expected list.

### Result classification

When a row has a numeric result and the patient is enrolled, the result is
classified against the patient's target range. The thresholds mirror the alert
engine and `InrStatusBadge`:

| Condition | Status |
|---|---|
| `value > 4.0` | `critical_high` |
| `value < 1.5` | `critical_low` |
| `value > target_high` | `above` |
| `value < target_low` | `below` |
| otherwise | `in_range` |

Rows for patients who are not in `wf_patients` keep their numeric result but
have no clinical status, because there is no target range to compare against.
Non-numeric or blank results parse to `None`.

## Backend API

| Command | Arguments | Returns |
|---|---|---|
| `get_inr_day_report` | `date` (`YYYY-MM-DD`) | `InrDayReport { date, rows, scheduledWithoutOrder, summary }` |
| `get_inr_daily_summary` | `dateFrom`, `dateTo` (`YYYY-MM-DD`, inclusive) | `InrDailySummary[] { date, totalOrders, reported, pending }` |

Both commands require an authenticated session. They return an error when
`HOSxP` is not configured or unreachable, because the lab list cannot be faked
from local data. If only the name lookup for the expected list fails, the
report still renders and those rows fall back to showing the HN.

Date parsing and summary range validation are pure core helpers
(`warfarin_core::models::inr_day::{parse_iso_date, validate_summary_date_range}`),
so both the commands and non-Tauri tests share the same rules. The summary
accepts at most 366 inclusive days.

Data access lives in `warfarin-db`:

- `mysql::get_inr_lab_orders` and `mysql::get_inr_daily_summary`
- `mysql::get_patient_names_by_hns` (same TIS-620 conversion rules)
- `sqlite::get_appointments_for_date` (`scheduled` and `completed`, not deleted)

Each of the three new `HOSxP` queries runs under a 15 second deadline
(`tokio::time::timeout`) after the pooled connection is acquired. The two
mandatory queries (lab orders and daily summary) fail with a timeout error
that the UI shows; a timed-out name lookup falls back to HN labels without
hiding the lab rows.

The command in `src-tauri/src/commands/inr_day.rs` only wires those calls
together and hands the data to `build_inr_day_report`.

## UI (`/inr-today`)

Sidebar entry "ตรวจ INR วันนี้" between "การนัดหมาย" and "ตรวจสอบ".

- **Toolbar**: date picker (default today, local date), "วันนี้" button,
  refresh, and PDF export.
- **Stat cards**: unique patients (with order-line count), reported orders
  with percentage, pending orders, and patients with no appointment in the
  system (coral card).
- **Left panel**: 30-day daily summary ending on the selected date. Clicking a
  day selects it. Days with zero orders are shown as "ไม่มีรายการ".
- **Main table**: one row per INR order line, sorted by order time. Columns:
  order time and lab number, patient and HN/VN, clinic status and target
  range, INR value with clinical status, result status, appointment match, and
  actions. Enrolled patients get "ดูข้อมูล" and "บันทึก" (opens the visit form
  panel; saving continues to the slip like the active dashboard). Search
  filters by HN, name, lab number, or VN.
- **Quick filters**: "รอผลเท่านั้น" (pending results only) and
  "ไม่มีนัดในระบบเท่านั้น" (no appointment only), combining with the search
  box. The PDF export follows the filtered view.
- **Walk-in callout**: shown above the table when one or more patients with
  an INR order have no appointment on that date.
- **Expected list**: below the table, listing scheduled patients without an
  INR order yet, with a link to their detail page.
- **Critical-result banner**: reported results above 5.0 or below 1.5 show a
  persistent top-of-screen alert bar (`CriticalInrBanner.vue`) with the HN,
  patient name, value, and a direct link to the patient record for enrolled
  patients. It is derived from the unfiltered report rows, so table filters
  cannot hide it.
- **Patient-bound visit form**: the visit panel is keyed by HN, so switching
  patients mounts a fresh form and one patient's draft can never carry over
  to another patient. Reopening the panel for the same patient keeps the
  draft. The active dashboard uses the same key.
- **PDF export**: A4 report with the day's rows, status strip, page breaks,
  and signature lines, following the same print pattern as the appointment
  day report. The print timestamp is stamped at export time, and if the
  remaining rows fill a page without room for the signature footer, a
  footer-only final page is added so the signature lines are never dropped.
- **Export selection guard**: `usePdfExport` snapshots a selection key when
  export starts and aborts with an error if the date, filters, or rows change
  before the file is written. It also rejects capture targets with zero width
  or height, so a report re-rendered during capture cannot produce a page with
  invalid geometry. The appointment day report passes the same selection key.

Date-only strings (`YYYY-MM-DD`) are formatted as calendar dates in
`formatThaiDate` without timezone conversion, so the displayed day always
matches the selected date; timestamp strings keep local-time formatting.

## Limitations and deliberate choices

- The report reflects `HOSxP` at the moment it is loaded. There is no
  background polling; use "รีเฟรช" to pull new orders or confirmed results.
- An INR order dated the day before but verified today appears on the order
  date, not on today's list. The date filter is `lab_head.order_date`.
- Appointments are not created or modified by this view. Recording a missing
  appointment after spotting a walk-in stays a manual step (via the patient
  page or the visit form).
- The expected list only includes patients with status `scheduled`.
  Completed, cancelled, and missed appointments are intentionally excluded.
- Multiple `lab_order` lines with item code 751 for the same order number
  would each appear as their own row, which matches the validated SQL count.
