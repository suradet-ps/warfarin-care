export type InrClinicalStatus = 'in_range' | 'below' | 'above' | 'critical_low' | 'critical_high';

/** One HOSxP INR lab order (`lab_head` + `lab_order` item code 751). */
export interface InrLabOrder {
  labNo: string;
  vn: string | null;
  hn: string;
  pname: string;
  fname: string;
  lname: string;
  orderDate: string;
  orderTime: string | null;
  reportDate: string | null;
  reportTime: string | null;
  inrResult: string | null;
  reported: boolean;
  doctorCode: string | null;
  department: string | null;
}

/** Enrollment details copied from `wf_patients` for a lab row. */
export interface InrEnrollment {
  status: string;
  indication: string | null;
  targetInrLow: number;
  targetInrHigh: number;
}

/** Local appointment on the same date for the same HN. */
export interface InrAppointmentRef {
  id: number;
  apptType: string | null;
  status: string;
  notes: string | null;
}

/** Lab order plus local context. Mirrors the flattened Rust `InrDayRow`. */
export interface InrDayRow extends InrLabOrder {
  fullName: string;
  inrValue: number | null;
  clinicalStatus: InrClinicalStatus | null;
  enrollment: InrEnrollment | null;
  appointment: InrAppointmentRef | null;
}

/** A patient with a scheduled appointment but no INR order recorded yet. */
export interface InrScheduledWithoutOrder {
  hn: string;
  fullName: string;
  appointmentId: number;
  apptType: string | null;
  notes: string | null;
}

export interface InrDaySummary {
  totalOrders: number;
  reportedOrders: number;
  pendingOrders: number;
  uniquePatients: number;
  enrolledPatients: number;
  scheduledOrders: number;
  unscheduledOrders: number;
  matchedPatients: number;
  unscheduledPatients: number;
  scheduledPatients: number;
  scheduledWithoutOrder: number;
}

export interface InrDayReport {
  date: string;
  rows: InrDayRow[];
  scheduledWithoutOrder: InrScheduledWithoutOrder[];
  summary: InrDaySummary;
}

/** Per-day INR order counts for the daily summary panel. */
export interface InrDailySummary {
  date: string;
  totalOrders: number;
  reported: number;
  pending: number;
}
