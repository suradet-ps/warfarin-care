<script setup lang="ts">
import { invoke } from '@tauri-apps/api/core';
import {
  CalendarCheck2,
  CalendarDays,
  CalendarX,
  CheckCircle2,
  Clock3,
  Download,
  FilePenLine,
  FileText,
  RefreshCw,
  TestTubes,
} from 'lucide-vue-next';
import { computed, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import CriticalInrBanner, {
  type CriticalInrItem,
} from '#/components/inr-day/CriticalInrBanner.vue';
import InrDayReportSheet, { type InrDayReportRow } from '#/components/inr-day/InrDayReport.vue';
import SearchBox from '#/components/shared/SearchBox.vue';
import VisitFormPanel from '#/components/visit/VisitFormPanel.vue';
import { usePdfExport } from '#/composables/usePdfExport.ts';
import type {
  InrClinicalStatus,
  InrDailySummary,
  InrDayReport,
  InrDayRow,
} from '#/types/inrDay.ts';
import { dateInputToday, formatThaiDate, shiftIsoDate } from '#/utils/clinic.ts';

const router = useRouter();
const DAILY_SUMMARY_WINDOW = 30;
// DESIGN.md: reported INR results above 5.0 or below 1.5 need a persistent
// alert bar, not just a badge in the table.
const CRITICAL_RESULT_HIGH = 5.0;
const CRITICAL_RESULT_LOW = 1.5;
const todayIso = dateInputToday();

const selectedDate = ref(todayIso);
const printedAt = ref(new Date().toISOString());
const report = ref<InrDayReport | null>(null);
const dailySummary = ref<InrDailySummary[]>([]);
const loading = ref(false);
const summaryLoading = ref(false);
const error = ref<string | null>(null);
const summaryError = ref<string | null>(null);
const searchQuery = ref('');
const pendingOnly = ref(false);
const unscheduledOnly = ref(false);
const visitPanelOpen = ref(false);
const selectedHn = ref('');

const CLINICAL_STATUS_META: Record<InrClinicalStatus, { label: string; badgeClass: string }> = {
  in_range: { label: 'อยู่ในเป้าหมาย', badgeClass: 'badge-inr-safe' },
  below: { label: 'ต่ำกว่าเป้าหมาย', badgeClass: 'badge-inr-low' },
  above: { label: 'สูงกว่าเป้าหมาย', badgeClass: 'badge-inr-high' },
  critical_low: { label: 'ต่ำวิกฤต', badgeClass: 'badge-inr-critical' },
  critical_high: { label: 'สูงวิกฤต', badgeClass: 'badge-inr-critical' },
};

const APPOINTMENT_TYPE_LABELS: Record<string, string> = {
  inr_check: 'ตรวจ INR',
  clinic_visit: 'ตรวจคลินิก',
  urgent: 'เร่งด่วน',
};

const THAI_WEEKDAYS = ['อาทิตย์', 'จันทร์', 'อังคาร', 'พุธ', 'พฤหัสบดี', 'ศุกร์', 'เสาร์'];

const summary = computed(() => report.value?.summary ?? null);

function criticalResultLabel(value: number): string {
  return value > CRITICAL_RESULT_HIGH ? 'สูงวิกฤต' : 'ต่ำวิกฤต';
}

// Derived from the unfiltered report rows so table filters can never hide a
// reported critical result.
const criticalResults = computed<CriticalInrItem[]>(() =>
  (report.value?.rows ?? []).flatMap((row) => {
    const value = row.inrValue;
    if (
      !row.reported ||
      value === null ||
      (value <= CRITICAL_RESULT_HIGH && value >= CRITICAL_RESULT_LOW)
    ) {
      return [];
    }
    return [
      {
        key: `${row.labNo}-${row.hn}`,
        hn: row.hn,
        fullName: row.fullName,
        value,
        enrolled: Boolean(row.enrollment),
        label: criticalResultLabel(value),
      },
    ];
  }),
);

const stats = computed(() => {
  const current = summary.value;
  const totalOrders = current?.totalOrders ?? 0;
  const reportedOrders = current?.reportedOrders ?? 0;
  return {
    uniquePatients: current?.uniquePatients ?? 0,
    totalOrders,
    reportedOrders,
    pendingOrders: current?.pendingOrders ?? 0,
    unscheduledPatients: current?.unscheduledPatients ?? 0,
    reportedPercent: totalOrders > 0 ? Math.round((reportedOrders / totalOrders) * 100) : 0,
  };
});

const summaryByDate = computed(() => new Map(dailySummary.value.map((row) => [row.date, row])));

const summaryDays = computed(() =>
  Array.from({ length: DAILY_SUMMARY_WINDOW }, (_, offset) => {
    const date = shiftIsoDate(selectedDate.value, -offset);
    const row = summaryByDate.value.get(date);
    return {
      date,
      totalOrders: row?.totalOrders ?? 0,
      reported: row?.reported ?? 0,
      pending: row?.pending ?? 0,
    };
  }),
);

const summaryRangeLabel = computed(() => {
  const days = summaryDays.value;
  const first = days.at(-1)?.date ?? selectedDate.value;
  const last = days[0]?.date ?? selectedDate.value;
  return `${formatThaiDate(first)} ถึง ${formatThaiDate(last)}`;
});

const filteredRows = computed<InrDayRow[]>(() => {
  const rows = report.value?.rows ?? [];
  const query = searchQuery.value.trim().toLowerCase();
  return rows.filter((row) => {
    if (pendingOnly.value && row.reported) {
      return false;
    }
    if (unscheduledOnly.value && row.appointment) {
      return false;
    }
    if (!query) {
      return true;
    }
    return [row.hn, row.fullName, row.labNo, row.vn ?? ''].join(' ').toLowerCase().includes(query);
  });
});

const hasActiveFilter = computed(
  () => Boolean(searchQuery.value.trim()) || pendingOnly.value || unscheduledOnly.value,
);

const rowsCaption = computed(() => {
  const total = report.value?.rows.length ?? 0;
  if (hasActiveFilter.value && filteredRows.value.length !== total) {
    return `แสดง ${filteredRows.value.length} จาก ${total} รายการ`;
  }
  return `${total} รายการ`;
});

function formatTime(value: string | null): string {
  return value ? value.slice(0, 5) : '-';
}

function clinicalLabel(status: InrClinicalStatus | null): string {
  return status ? CLINICAL_STATUS_META[status].label : 'ไม่ระบุเป้าหมาย';
}

function clinicalBadgeClass(status: InrClinicalStatus | null): string {
  return status ? CLINICAL_STATUS_META[status].badgeClass : 'badge-inr-none';
}

function enrollmentLabel(row: InrDayRow): string {
  if (!row.enrollment) {
    return 'ไม่พบในคลินิก';
  }
  return row.enrollment.status === 'active' ? 'ในคลินิก' : `ในคลินิก (${row.enrollment.status})`;
}

function targetRangeText(row: InrDayRow): string {
  if (!row.enrollment) {
    return '';
  }
  return `เป้า ${row.enrollment.targetInrLow.toFixed(1)}-${row.enrollment.targetInrHigh.toFixed(1)}`;
}

function appointmentTypeLabel(value: string | null): string {
  if (!value) {
    return '-';
  }
  return APPOINTMENT_TYPE_LABELS[value] ?? value;
}

function weekdayLabel(value: string): string {
  const date = new Date(`${value}T00:00:00Z`);
  if (Number.isNaN(date.getTime())) {
    return '';
  }
  return `วัน${THAI_WEEKDAYS[date.getUTCDay()]}`;
}

// Each load carries a request id so a slow response for an older date cannot
// overwrite the report for the date the user has already moved to.
let reportRequestId = 0;
let summaryRequestId = 0;

async function loadDayReport() {
  const requestId = ++reportRequestId;
  loading.value = true;
  error.value = null;
  report.value = null;
  try {
    const result = await invoke<InrDayReport>('get_inr_day_report', {
      date: selectedDate.value,
    });
    if (requestId !== reportRequestId) {
      return;
    }
    report.value = result;
  } catch (invokeError) {
    if (requestId !== reportRequestId) {
      return;
    }
    error.value = String(invokeError);
  } finally {
    if (requestId === reportRequestId) {
      loading.value = false;
    }
  }
}

async function loadDailySummary() {
  const requestId = ++summaryRequestId;
  summaryLoading.value = true;
  summaryError.value = null;
  dailySummary.value = [];
  try {
    const dateFrom = shiftIsoDate(selectedDate.value, -(DAILY_SUMMARY_WINDOW - 1));
    const result = await invoke<InrDailySummary[]>('get_inr_daily_summary', {
      dateFrom,
      dateTo: selectedDate.value,
    });
    if (requestId !== summaryRequestId) {
      return;
    }
    dailySummary.value = result;
  } catch (invokeError) {
    if (requestId !== summaryRequestId) {
      return;
    }
    summaryError.value = String(invokeError);
  } finally {
    if (requestId === summaryRequestId) {
      summaryLoading.value = false;
    }
  }
}

async function refreshAll() {
  await Promise.all([loadDayReport(), loadDailySummary()]);
}

async function selectDate(date: string, force = false) {
  const changed = date !== selectedDate.value;
  selectedDate.value = date;
  if (changed || force) {
    searchQuery.value = '';
    pendingOnly.value = false;
    unscheduledOnly.value = false;
    await refreshAll();
  }
}

function onDateInput(event: Event) {
  const input = event.target as HTMLInputElement;
  if (!input.value) {
    input.value = selectedDate.value;
    return;
  }
  void selectDate(input.value);
}

function goToToday() {
  void selectDate(dateInputToday(), true);
}

function clearFilters() {
  searchQuery.value = '';
  pendingOnly.value = false;
  unscheduledOnly.value = false;
}

function openVisit(hn: string) {
  selectedHn.value = hn;
  visitPanelOpen.value = true;
}

async function handleVisitSaved(visitId: number) {
  visitPanelOpen.value = false;
  await router.push(`/slip/${visitId}`);
}

const reportRows = computed<InrDayReportRow[]>(() =>
  filteredRows.value.map((row) => ({
    time: formatTime(row.orderTime),
    patientName: row.fullName,
    hn: row.hn,
    inrResult: row.inrValue === null ? (row.inrResult ?? '-') : row.inrValue.toFixed(2),
    resultStatus: row.reported ? 'ออกผลแล้ว' : 'รอผล',
    appointmentStatus: row.appointment ? 'มีนัด' : 'ไม่มีนัด',
    enrollmentStatus: row.enrollment ? 'ในคลินิก' : 'ไม่พบในคลินิก',
  })),
);

const exportSelectionKey = computed(() =>
  JSON.stringify({
    date: selectedDate.value,
    rows: reportRows.value,
  }),
);
const reportCapture = ref<HTMLElement | null>(null);
const {
  exporting: exportingPdf,
  error: pdfError,
  exportPdf,
} = usePdfExport(reportCapture, '.report-page', {
  selectionKey: () => exportSelectionKey.value,
});

const canExportPdf = computed(() => reportRows.value.length > 0 && Boolean(reportCapture.value));
const defaultPdfFileName = computed(() => `inr-day-${selectedDate.value}.pdf`);

async function handleExportPdf() {
  // The printed timestamp and the selection key are both stamped for this
  // export; if the date or filters change before the file is written, the
  // exporter aborts instead of saving a different selection.
  printedAt.value = new Date().toISOString();
  await exportPdf(defaultPdfFileName.value);
}

onMounted(() => {
  void refreshAll();
});
</script>

<template>
  <div class="inr-today-view">
    <CriticalInrBanner v-if="criticalResults.length" :items="criticalResults" />

    <div class="page-toolbar">
      <div class="toolbar-group">
        <label class="date-picker">
          <CalendarDays :size="16" class="toolbar-icon" aria-hidden="true" />
          <span class="caption">วันที่เจาะ INR</span>
          <input
            :value="selectedDate"
            type="date"
            class="input date-input"
            aria-label="วันที่เจาะ INR"
            @change="onDateInput"
          />
        </label>
        <button type="button" class="btn btn-secondary" @click="goToToday">
          <CalendarCheck2 :size="16" aria-hidden="true" />
          วันนี้
        </button>
      </div>
      <div class="toolbar-group">
        <button
          type="button"
          class="btn btn-secondary"
          :disabled="loading || summaryLoading"
          @click="refreshAll"
        >
          <RefreshCw :size="16" aria-hidden="true" />
          {{ loading || summaryLoading ? 'กำลังโหลด...' : 'รีเฟรช' }}
        </button>
        <button
          type="button"
          class="btn btn-secondary"
          :disabled="!canExportPdf || exportingPdf"
          @click="handleExportPdf"
        >
          <Download :size="16" aria-hidden="true" />
          {{ exportingPdf ? 'กำลังสร้าง PDF...' : 'ส่งออก PDF' }}
        </button>
      </div>
    </div>

    <section class="stats-grid" aria-label="สรุปผู้มาเจาะ INR">
      <article class="card stat-card">
        <div class="stat-head">
          <TestTubes :size="18" aria-hidden="true" />
          <span class="caption">ผู้มาเจาะ INR</span>
        </div>
        <strong class="stat-value">{{ summary ? stats.uniquePatients : '-' }}</strong>
        <span class="body-sm stat-copy">จากรายการสั่งตรวจ {{ stats.totalOrders }} รายการ</span>
      </article>
      <article class="card stat-card">
        <div class="stat-head stat-head-safe">
          <CheckCircle2 :size="18" aria-hidden="true" />
          <span class="caption">ออกผลแล้ว</span>
        </div>
        <strong class="stat-value">{{ summary ? stats.reportedOrders : '-' }}</strong>
        <span class="body-sm stat-copy">{{ stats.reportedPercent }}% ของรายการในวันนั้น</span>
      </article>
      <article class="card stat-card">
        <div class="stat-head stat-head-warn">
          <Clock3 :size="18" aria-hidden="true" />
          <span class="caption">รอผล</span>
        </div>
        <strong class="stat-value">{{ summary ? stats.pendingOrders : '-' }}</strong>
        <span class="body-sm stat-copy">ยังไม่ยืนยันผลจากห้องแล็บ</span>
      </article>
      <article class="card stat-card unscheduled-card">
        <div class="stat-head stat-head-warn">
          <CalendarX :size="18" aria-hidden="true" />
          <span class="caption">ไม่มีนัดในระบบ</span>
        </div>
        <strong class="stat-value">{{ summary ? stats.unscheduledPatients : '-' }}</strong>
        <span class="body-sm stat-copy">มาเจาะ INR แต่มิได้บันทึกนัดไว้</span>
      </article>
    </section>

    <div v-if="pdfError" class="badge badge-danger error-box" role="alert">{{ pdfError }}</div>

    <div class="page-grid">
      <section class="card summary-panel" aria-label="สรุปการเจาะ INR รายวัน">
        <div class="panel-header">
          <div>
            <h3 class="h5">สรุปการเจาะ INR รายวัน</h3>
            <p class="caption section-meta">
              {{ summaryRangeLabel }} · {{ DAILY_SUMMARY_WINDOW }} วัน
            </p>
          </div>
        </div>

        <div v-if="summaryLoading" class="empty-state body-sm">กำลังโหลด...</div>
        <div v-else-if="summaryError" class="empty-state body-sm" :title="summaryError">
          โหลดสรุปรายวันไม่สำเร็จ
        </div>
        <div v-else class="summary-list">
          <button
            v-for="day in summaryDays"
            :key="day.date"
            type="button"
            class="summary-day"
            :class="{ active: day.date === selectedDate }"
            :aria-pressed="day.date === selectedDate"
            @click="selectDate(day.date)"
          >
            <span class="summary-day-main">
              <span class="body-sm-medium">{{ formatThaiDate(day.date) }}</span>
              <span class="caption section-meta">
                {{ day.date === todayIso ? 'วันนี้' : weekdayLabel(day.date) }}
              </span>
            </span>
            <span class="summary-day-metrics">
              <span v-if="day.totalOrders > 0" class="badge badge-info">
                {{ day.totalOrders }} รายการ
              </span>
              <span v-else class="badge badge-muted">ไม่มีรายการ</span>
              <span v-if="day.totalOrders > 0" class="caption section-meta">
                ออกผล {{ day.reported }} · รอ {{ day.pending }}
              </span>
            </span>
          </button>
        </div>
      </section>

      <div class="main-column">
        <section class="card schedule-panel" aria-label="รายชื่อผู้มาเจาะ INR">
          <div class="panel-header panel-header-inline">
            <div>
              <h3 class="h5">รายชื่อผู้มาเจาะ INR</h3>
              <p class="caption section-meta">
                {{ formatThaiDate(selectedDate) }} · {{ rowsCaption }}
                <template v-if="summary">
                  · นัดในระบบ {{ summary.scheduledPatients }} คน
                </template>
              </p>
            </div>
            <div class="panel-actions">
              <SearchBox
                v-model="searchQuery"
                placeholder="ค้นหา HN, ชื่อ, LAB No."
                aria-label="ค้นหาผู้มาเจาะ INR"
              />
            </div>
          </div>

          <div v-if="loading" class="empty-state body-sm">กำลังโหลดรายชื่อผู้มาเจาะ INR...</div>
          <div v-else-if="error" class="error-state card card-feature-coral" role="alert">
            <p class="body-sm-medium">โหลดรายชื่อผู้มาเจาะ INR ไม่สำเร็จ</p>
            <p class="caption error-detail">{{ error }}</p>
            <button type="button" class="btn btn-secondary" @click="refreshAll">ลองใหม่</button>
          </div>
          <template v-else-if="report">
            <div class="filter-row" role="group" aria-label="ตัวกรองรายชื่อผู้มาเจาะ INR">
              <button
                type="button"
                class="filter-chip"
                :class="{ active: pendingOnly }"
                :aria-pressed="pendingOnly"
                @click="pendingOnly = !pendingOnly"
              >
                รอผลเท่านั้น
              </button>
              <button
                type="button"
                class="filter-chip"
                :class="{ active: unscheduledOnly }"
                :aria-pressed="unscheduledOnly"
                @click="unscheduledOnly = !unscheduledOnly"
              >
                ไม่มีนัดในระบบเท่านั้น
              </button>
              <button
                v-if="hasActiveFilter"
                type="button"
                class="btn btn-ghost clear-filter"
                @click="clearFilters"
              >
                ล้างตัวกรอง
              </button>
            </div>

            <div v-if="report.summary.unscheduledPatients > 0" class="recon-callout" role="status">
              <CalendarX :size="18" class="recon-callout-icon" aria-hidden="true" />
              <p class="body-sm">
                พบผู้มาเจาะ INR ที่ไม่มีนัดในระบบ
                <strong>{{ report.summary.unscheduledPatients }} คน</strong>
                รายชื่อนี้ดึงจากรายการสั่งตรวจ INR ใน HosXP โดยตรง จึงยังครบแม้ลืมบันทึกนัด
              </p>
            </div>

            <div v-if="!report.rows.length" class="empty-state body-sm">
              ไม่พบรายการสั่งตรวจ INR ในวันที่เลือก
            </div>
            <div v-else-if="!filteredRows.length" class="empty-state body-sm">
              ไม่พบผู้ป่วยตามเงื่อนไขที่กรอง
            </div>
            <div v-else class="table-wrap">
              <table class="table" aria-label="รายชื่อผู้มาเจาะ INR">
                <thead>
                  <tr>
                    <th scope="col">เวลาเจาะ</th>
                    <th scope="col">ผู้ป่วย</th>
                    <th scope="col">สถานะคลินิก</th>
                    <th scope="col">ผล INR</th>
                    <th scope="col">สถานะผล</th>
                    <th scope="col">การนัดหมาย</th>
                    <th scope="col"><span class="sr-only">การกระทำ</span></th>
                  </tr>
                </thead>
                <tbody>
                  <tr v-for="row in filteredRows" :key="`${row.labNo}-${row.hn}`">
                    <td>
                      <div class="cell-stack">
                        <span class="body-sm-medium">{{ formatTime(row.orderTime) }}</span>
                        <span class="caption section-meta">LAB {{ row.labNo }}</span>
                      </div>
                    </td>
                    <td>
                      <div class="cell-stack">
                        <span class="body-sm-medium">{{ row.fullName }}</span>
                        <span class="caption section-meta">
                          HN {{ row.hn }}<template v-if="row.vn"> · VN {{ row.vn }}</template>
                        </span>
                      </div>
                    </td>
                    <td>
                      <div class="cell-stack">
                        <span
                          class="badge"
                          :class="row.enrollment ? 'badge-success' : 'badge-muted'"
                        >
                          {{ enrollmentLabel(row) }}
                        </span>
                        <span v-if="row.enrollment" class="caption section-meta">
                          {{ targetRangeText(row) }}
                        </span>
                      </div>
                    </td>
                    <td>
                      <div class="cell-stack">
                        <template v-if="row.inrValue !== null">
                          <span
                            class="badge inr-value-badge"
                            :class="clinicalBadgeClass(row.clinicalStatus)"
                          >
                            {{ row.inrValue.toFixed(2) }}
                          </span>
                          <span class="caption section-meta">
                            {{ clinicalLabel(row.clinicalStatus) }}
                          </span>
                        </template>
                        <span v-else-if="row.inrResult" class="body-sm">
                          {{ row.inrResult }}
                        </span>
                        <span v-else class="caption section-meta">-</span>
                      </div>
                    </td>
                    <td>
                      <span class="badge" :class="row.reported ? 'badge-success' : 'badge-warning'">
                        {{ row.reported ? 'ออกผลแล้ว' : 'รอผล' }}
                      </span>
                    </td>
                    <td>
                      <div class="cell-stack">
                        <span
                          class="badge"
                          :class="row.appointment ? 'badge-info' : 'badge-tag-coral'"
                        >
                          {{ row.appointment ? 'มีนัด' : 'ไม่มีนัด' }}
                        </span>
                        <span v-if="row.appointment?.notes" class="caption section-meta">
                          {{ row.appointment.notes }}
                        </span>
                      </div>
                    </td>
                    <td>
                      <div v-if="row.enrollment" class="row-actions">
                        <RouterLink
                          :to="`/patient/${row.hn}`"
                          class="btn btn-ghost action-button"
                          :aria-label="`ดูข้อมูลผู้ป่วย ${row.fullName}`"
                        >
                          <FileText :size="16" aria-hidden="true" />ดูข้อมูล
                        </RouterLink>
                        <button
                          type="button"
                          class="btn btn-secondary action-button"
                          :aria-label="`บันทึกการทำคลินิก ${row.fullName}`"
                          @click="openVisit(row.hn)"
                        >
                          <FilePenLine :size="16" aria-hidden="true" />บันทึก
                        </button>
                      </div>
                      <span v-else class="caption section-meta">-</span>
                    </td>
                  </tr>
                </tbody>
              </table>
            </div>

            <p class="caption section-meta data-source-note">
              ผู้มาเจาะ INR มาจากรายการสั่งตรวจรหัส 751 ใน HosXP เทียบกับนัดหมายในระบบ
              โดยตรง จึงครอบคลุมผู้ที่ลืมบันทึกนัด
            </p>
          </template>
        </section>

        <section
          v-if="report && report.scheduledWithoutOrder.length"
          class="card expected-panel"
          aria-label="ผู้มีนัดแต่ยังไม่พบรายการเจาะ INR"
        >
          <div class="panel-header">
            <div>
              <h3 class="h5">นัดวันที่เลือกแต่ยังไม่พบรายการเจาะ INR</h3>
              <p class="caption section-meta">
                {{ report.scheduledWithoutOrder.length }} คน · ตรวจสอบว่ายังไม่มา
                หรือบันทึกผล lab คลาดเคลื่อน
              </p>
            </div>
          </div>
          <div class="table-wrap">
            <table class="table" aria-label="ผู้มีนัดแต่ยังไม่พบรายการเจาะ INR">
              <thead>
                <tr>
                  <th scope="col">ผู้ป่วย</th>
                  <th scope="col">ประเภทนัด</th>
                  <th scope="col">หมายเหตุ</th>
                  <th scope="col"><span class="sr-only">การกระทำ</span></th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="item in report.scheduledWithoutOrder" :key="item.hn">
                  <td>
                    <div class="cell-stack">
                      <span class="body-sm-medium">{{ item.fullName }}</span>
                      <span class="caption section-meta">HN {{ item.hn }}</span>
                    </div>
                  </td>
                  <td>
                    <span class="body-sm">{{ appointmentTypeLabel(item.apptType) }}</span>
                  </td>
                  <td>
                    <span class="caption section-meta">{{ item.notes?.trim() || '-' }}</span>
                  </td>
                  <td>
                    <div class="row-actions">
                      <RouterLink
                        :to="`/patient/${item.hn}`"
                        class="btn btn-ghost action-button"
                        :aria-label="`ดูข้อมูลผู้ป่วย HN ${item.hn}`"
                      >
                        <FileText :size="16" aria-hidden="true" />ดูข้อมูล
                      </RouterLink>
                    </div>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </section>
      </div>
    </div>

    <div ref="reportCapture" class="report-capture" aria-hidden="true">
      <InrDayReportSheet
        v-if="report && reportRows.length"
        :date="selectedDate"
        :rows="reportRows"
        :printed-at="printedAt"
      />
    </div>

    <!-- Keyed by HN so switching patients mounts a fresh visit form and one
         patient's draft can never carry over to another patient. Reopening
         the same patient keeps the same instance and draft. -->
    <VisitFormPanel
      v-if="selectedHn"
      :key="selectedHn"
      v-model="visitPanelOpen"
      :hn="selectedHn"
      @saved="handleVisitSaved"
    />
  </div>
</template>

<style scoped>
.inr-today-view {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xl);
}

.page-toolbar {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: var(--spacing-md);
  flex-wrap: wrap;
}

.toolbar-group {
  display: flex;
  align-items: center;
  gap: var(--spacing-sm);
  flex-wrap: wrap;
}

.date-picker {
  display: inline-flex;
  align-items: center;
  gap: var(--spacing-xs);
}

.toolbar-icon {
  color: var(--color-slate);
}

.date-input {
  width: auto;
  min-width: 10rem;
}

.stats-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: var(--spacing-md);
}

.stat-card {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
}

.stat-head {
  display: inline-flex;
  align-items: center;
  gap: var(--spacing-xs);
  color: var(--color-slate);
}

.stat-head-safe {
  color: var(--color-inr-safe);
}

.stat-head-warn {
  color: var(--color-inr-low);
}

.stat-value {
  font-size: var(--typography-heading-3-size);
  font-weight: var(--typography-heading-3-weight);
  line-height: var(--typography-heading-3-line-height);
}

.stat-copy {
  color: var(--color-slate);
}

.unscheduled-card {
  background: var(--color-coral-100);
}

.error-box {
  width: fit-content;
}

.error-state {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--spacing-sm);
}

.error-detail {
  color: var(--color-slate);
  word-break: break-word;
}

/* The printable report is rendered off-screen and captured to PDF via
   html-to-image; it must stay out of the visual layout but keep layout. */
.report-capture {
  position: fixed;
  left: -9999px;
  top: 0;
  pointer-events: none;
  width: 210mm;
}

.page-grid {
  display: grid;
  grid-template-columns: minmax(17rem, 22rem) minmax(0, 1fr);
  gap: var(--spacing-lg);
  align-items: start;
}

.main-column {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
  min-width: 0;
}

.summary-panel,
.schedule-panel,
.expected-panel {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-lg);
}

.panel-header {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: var(--spacing-md);
}

.panel-header-inline {
  align-items: center;
}

.panel-actions {
  display: flex;
  align-items: center;
  gap: var(--spacing-sm);
}

.section-meta {
  color: var(--color-slate);
}

.summary-list {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xs);
  max-height: 34rem;
  overflow-y: auto;
  padding-right: var(--spacing-xxs);
}

.summary-day {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: var(--spacing-sm);
  width: 100%;
  padding: var(--spacing-sm) var(--spacing-md);
  border: 1px solid var(--color-hairline-soft);
  border-radius: var(--rounded-lg);
  background: var(--color-canvas);
  cursor: pointer;
  text-align: left;
  font-family: inherit;
}

.summary-day:hover {
  background: var(--color-surface-soft);
}

.summary-day.active {
  border-color: var(--color-pink-600);
  background: var(--color-pink-50);
  box-shadow: var(--elevation-1);
}

.summary-day-main,
.summary-day-metrics {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.summary-day-metrics {
  align-items: flex-end;
  flex-shrink: 0;
}

.filter-row {
  display: flex;
  align-items: center;
  gap: var(--spacing-xs);
  flex-wrap: wrap;
}

.filter-chip {
  padding: 6px 14px;
  border: 1px solid var(--color-hairline-strong);
  border-radius: var(--rounded-full);
  background: var(--color-canvas);
  color: var(--color-slate);
  font-family: inherit;
  font-size: var(--typography-body-sm-medium-size);
  font-weight: var(--typography-body-sm-medium-weight);
  cursor: pointer;
}

.filter-chip:hover {
  background: var(--color-surface-soft);
  color: var(--color-ink);
}

.filter-chip.active {
  border-color: var(--color-pink-600);
  background: var(--color-pink-50);
  color: var(--color-ink);
}

.clear-filter {
  padding: 6px 12px;
  font-size: var(--typography-caption-size);
}

.recon-callout {
  display: flex;
  align-items: flex-start;
  gap: var(--spacing-sm);
  padding: var(--spacing-sm) var(--spacing-md);
  border-radius: var(--rounded-lg);
  background: var(--color-coral-100);
  color: var(--color-ink);
}

.recon-callout-icon {
  color: var(--color-coral-500);
  flex-shrink: 0;
  margin-top: 2px;
}

.table-wrap {
  overflow-x: auto;
}

.table-wrap .table {
  min-width: 980px;
}

.cell-stack {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: var(--spacing-xxs);
}

.inr-value-badge {
  font-size: var(--typography-body-sm-medium-size);
}

.row-actions {
  display: flex;
  justify-content: flex-end;
  gap: var(--spacing-xs);
  flex-wrap: wrap;
}

.action-button {
  min-width: max-content;
}

.data-source-note {
  margin-top: calc(var(--spacing-lg) * -1);
}

.empty-state {
  display: grid;
  place-items: center;
  min-height: 10rem;
  color: var(--color-slate);
  text-align: center;
}

.sr-only {
  position: absolute;
  width: 1px;
  height: 1px;
  padding: 0;
  margin: -1px;
  overflow: hidden;
  clip: rect(0, 0, 0, 0);
  white-space: nowrap;
  border-width: 0;
}

@media (max-width: 1100px) {
  .stats-grid,
  .page-grid {
    grid-template-columns: 1fr;
  }

  .panel-header-inline {
    flex-direction: column;
    align-items: stretch;
  }

  .panel-actions {
    flex-wrap: wrap;
  }

  .summary-list {
    max-height: 20rem;
  }
}
</style>
