<script lang="ts">
export interface InrDayReportRow {
  time: string;
  patientName: string;
  hn: string;
  inrResult: string;
  resultStatus: string;
  appointmentStatus: string;
  enrollmentStatus: string;
}
</script>

<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import { useSettingsStore } from '#/stores/settings.ts';
import { formatThaiDate } from '#/utils/clinic.ts';

const props = defineProps<{ date: string; rows: InrDayReportRow[]; printedAt: string }>();

const settingsStore = useSettingsStore();
const hospitalName = ref('Warfarin Care');

void settingsStore.loadSettings().then(() => {
  hospitalName.value = settingsStore.hospitalName || hospitalName.value;
});

// The parent stamps `printedAt` right before each export, so the PDF shows the
// actual print time even when the report has been open for a while.
const generatedAt = computed(() =>
  new Date(props.printedAt).toLocaleString('th-TH', {
    day: 'numeric',
    month: 'long',
    year: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  }),
);

const reportedCount = computed(
  () => props.rows.filter((row) => row.resultStatus === 'ออกผลแล้ว').length,
);
const pendingCount = computed(() => props.rows.length - reportedCount.value);
const unscheduledCount = computed(
  () => props.rows.filter((row) => row.appointmentStatus === 'ไม่มีนัด').length,
);

const PAGE_HEIGHT_MM = 297;
const PAGE_PADDING_MM = 8;
const CONTENT_HEIGHT_MM = PAGE_HEIGHT_MM - PAGE_PADDING_MM * 2;

function mmToPx(mm: number): number {
  return (mm * 96) / 25.4;
}

interface ReportPage {
  rows: InrDayReportRow[];
  startIndex: number;
  pageNumber: number;
  isLast: boolean;
}

interface ReportMetrics {
  firstPageHeaderPx: number;
  continuationHeaderPx: number;
  footerPx: number;
  rowHeights: number[];
}

const measured = ref(false);
const measureRoot = ref<HTMLElement | null>(null);
const measureContinuationHeader = ref<HTMLElement | null>(null);
const measureFooter = ref<HTMLElement | null>(null);
const metrics = ref<ReportMetrics | null>(null);

const pages = computed<ReportPage[]>(() => {
  if (!metrics.value || props.rows.length === 0) {
    return [];
  }
  const { firstPageHeaderPx, continuationHeaderPx, footerPx, rowHeights } = metrics.value;
  const total = props.rows.length;
  const contentPx = Math.floor(mmToPx(CONTENT_HEIGHT_MM));

  const rowSum = (start: number, end: number): number => {
    let sum = 0;
    for (let index = start; index < end; index += 1) {
      sum += rowHeights[index] ?? 0;
    }
    return sum;
  };

  const rowsThatFit = (start: number, available: number): number => {
    let used = 0;
    let count = 0;
    while (start + count < total) {
      const height = rowHeights[start + count] ?? 0;
      if (used + height > available) {
        break;
      }
      used += height;
      count += 1;
    }
    return count;
  };

  const result: ReportPage[] = [];
  let start = 0;
  let pageNumber = 1;
  while (start < total) {
    const headerPx = start === 0 ? firstPageHeaderPx : continuationHeaderPx;
    const available = contentPx - headerPx;
    if (rowSum(start, total) + footerPx <= available) {
      result.push({ rows: props.rows.slice(start), startIndex: start, pageNumber, isLast: true });
      break;
    }
    const count = Math.max(rowsThatFit(start, available), 1);
    result.push({
      rows: props.rows.slice(start, start + count),
      startIndex: start,
      pageNumber,
      isLast: false,
    });
    start += count;
    pageNumber += 1;
    if (start >= total) {
      // All remaining rows were consumed by this page without leaving room
      // for the signature footer. Emit a footer-only final page so the
      // preparer and reviewer lines are never dropped from the PDF.
      result.push({ rows: [], startIndex: total, pageNumber, isLast: true });
      break;
    }
  }
  return result;
});

async function runMeasurement() {
  measured.value = false;
  await nextTick();
  await document.fonts.ready;
  const root = measureRoot.value;
  const continuationHeader = measureContinuationHeader.value;
  const footer = measureFooter.value;
  if (!(root && continuationHeader && footer) || props.rows.length === 0) {
    metrics.value = null;
    return;
  }
  const table = root.querySelector('table');
  const rows = Array.from(root.querySelectorAll<HTMLElement>('tbody tr'));
  const firstRow = rows[0];
  if (!(table && firstRow)) {
    metrics.value = null;
    return;
  }
  const contentTop = root.getBoundingClientRect().top + parseFloat(getComputedStyle(root).paddingTop);
  const firstRowTop = firstRow.getBoundingClientRect().top;
  const theadPx = firstRowTop - table.getBoundingClientRect().top;
  const continuationStyle = getComputedStyle(continuationHeader);
  metrics.value = {
    firstPageHeaderPx: firstRowTop - contentTop,
    continuationHeaderPx:
      continuationHeader.offsetHeight + parseFloat(continuationStyle.marginBottom) + theadPx,
    footerPx: footer.offsetHeight,
    rowHeights: rows.map((row) => row.offsetHeight),
  };
  measured.value = true;
}

watch(
  [() => props.rows, hospitalName],
  () => {
    void runMeasurement();
  },
  { immediate: true },
);
</script>

<template>
  <div class="report-pages">
    <div v-if="!measured || !pages.length" ref="measureRoot" class="measure-pass">
      <div class="report-header">
        <div class="report-title">
          <strong>Warfarin Care</strong>
          <span class="report-subtitle">คลินิกวาร์ฟาริน {{ hospitalName }}</span>
        </div>
        <div class="report-kind">รายงานผู้มาเจาะ INR</div>
      </div>

      <div class="report-meta">
        <div class="meta-block">
          <span class="label">วันที่เจาะ INR</span>
          <strong class="meta-value">{{ formatThaiDate(props.date) }}</strong>
        </div>
        <div class="meta-block">
          <span class="label">จำนวนรายการ</span>
          <strong class="meta-value">{{ props.rows.length }} รายการ</strong>
        </div>
        <div class="meta-block meta-block-end">
          <span class="label">พิมพ์เมื่อ</span>
          <span class="meta-value meta-value-muted">{{ generatedAt }}</span>
        </div>
      </div>

      <div class="summary-strip">
        <span>ออกผลแล้ว {{ reportedCount }} รายการ</span>
        <span>รอผล {{ pendingCount }} รายการ</span>
        <span>ไม่มีนัดในระบบ {{ unscheduledCount }} รายการ</span>
      </div>

      <table class="report-table">
        <thead>
          <tr>
            <th class="col-index">ลำดับ</th>
            <th class="col-time">เวลา</th>
            <th>ผู้ป่วย</th>
            <th class="col-result">ผล INR</th>
            <th>สถานะผล</th>
            <th>นัดหมาย</th>
            <th>สถานะคลินิก</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="(row, index) in props.rows" :key="`${row.hn}-${row.time}-${index}`">
            <td class="col-index">{{ index + 1 }}</td>
            <td class="col-time">{{ row.time }}</td>
            <td>
              <div class="patient-cell">
                <span class="patient-name">{{ row.patientName }}</span>
                <span class="patient-hn">HN {{ row.hn }}</span>
              </div>
            </td>
            <td class="col-result">{{ row.inrResult }}</td>
            <td>{{ row.resultStatus }}</td>
            <td>{{ row.appointmentStatus }}</td>
            <td>{{ row.enrollmentStatus }}</td>
          </tr>
        </tbody>
      </table>

      <div ref="measureContinuationHeader" class="continuation-header">
        รายงานผู้มาเจาะ INR · {{ formatThaiDate(props.date) }}
      </div>

      <div ref="measureFooter" class="report-footer">
        <div class="signature-box">
          <span class="label">ผู้จัดทำรายงาน</span>
          <div class="signature-line">
            <span>ลงชื่อ</span>
            <span class="line-space"></span>
          </div>
        </div>
        <div class="signature-box">
          <span class="label">ผู้ตรวจสอบ</span>
          <div class="signature-line">
            <span>ลงชื่อ</span>
            <span class="line-space"></span>
          </div>
        </div>
      </div>
    </div>

    <template v-else>
      <div v-for="page in pages" :key="page.pageNumber" class="report-page">
        <div v-if="page.pageNumber === 1" class="report-header">
          <div class="report-title">
            <strong>Warfarin Care</strong>
            <span class="report-subtitle">คลินิกวาร์ฟาริน {{ hospitalName }}</span>
          </div>
          <div class="report-kind">รายงานผู้มาเจาะ INR</div>
        </div>
        <div v-else class="continuation-header">
          <span>รายงานผู้มาเจาะ INR · {{ formatThaiDate(props.date) }}</span>
          <span>หน้า {{ page.pageNumber }}/{{ pages.length }}</span>
        </div>

        <div v-if="page.pageNumber === 1" class="report-meta">
          <div class="meta-block">
            <span class="label">วันที่เจาะ INR</span>
            <strong class="meta-value">{{ formatThaiDate(props.date) }}</strong>
          </div>
          <div class="meta-block">
            <span class="label">จำนวนรายการ</span>
            <strong class="meta-value">{{ props.rows.length }} รายการ</strong>
          </div>
          <div class="meta-block meta-block-end">
            <span class="label">พิมพ์เมื่อ</span>
            <span class="meta-value meta-value-muted">{{ generatedAt }}</span>
          </div>
        </div>

        <div v-if="page.pageNumber === 1" class="summary-strip">
          <span>ออกผลแล้ว {{ reportedCount }} รายการ</span>
          <span>รอผล {{ pendingCount }} รายการ</span>
          <span>ไม่มีนัดในระบบ {{ unscheduledCount }} รายการ</span>
        </div>

        <table v-if="page.rows.length" class="report-table">
          <thead>
            <tr>
              <th class="col-index">ลำดับ</th>
              <th class="col-time">เวลา</th>
              <th>ผู้ป่วย</th>
              <th class="col-result">ผล INR</th>
              <th>สถานะผล</th>
              <th>นัดหมาย</th>
              <th>สถานะคลินิก</th>
            </tr>
          </thead>
          <tbody>
            <tr
              v-for="(row, index) in page.rows"
              :key="`${row.hn}-${row.time}-${page.startIndex + index}`"
            >
              <td class="col-index">{{ page.startIndex + index + 1 }}</td>
              <td class="col-time">{{ row.time }}</td>
              <td>
                <div class="patient-cell">
                  <span class="patient-name">{{ row.patientName }}</span>
                  <span class="patient-hn">HN {{ row.hn }}</span>
                </div>
              </td>
              <td class="col-result">{{ row.inrResult }}</td>
              <td>{{ row.resultStatus }}</td>
              <td>{{ row.appointmentStatus }}</td>
              <td>{{ row.enrollmentStatus }}</td>
            </tr>
          </tbody>
        </table>
        <p v-else class="footer-only-note body-sm">
          รายการทั้งหมด {{ props.rows.length }} รายการ
        </p>

        <div v-if="page.isLast" class="report-footer">
          <div class="signature-box">
            <span class="label">ผู้จัดทำรายงาน</span>
            <div class="signature-line">
              <span>ลงชื่อ</span>
              <span class="line-space"></span>
            </div>
          </div>
          <div class="signature-box">
            <span class="label">ผู้ตรวจสอบ</span>
            <div class="signature-line">
              <span>ลงชื่อ</span>
              <span class="line-space"></span>
            </div>
          </div>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.measure-pass,
.report-page {
  width: 210mm;
  max-width: 210mm;
  padding: 8mm;
  box-sizing: border-box;
  background: var(--color-canvas);
  font-family: var(--font-family-primary);
  color: var(--color-ink);
  -webkit-print-color-adjust: exact;
  print-color-adjust: exact;
}

.report-page {
  height: 297mm;
  overflow: hidden;
  position: relative;
}

.report-header {
  display: flex;
  justify-content: space-between;
  align-items: flex-end;
  gap: var(--spacing-md);
  padding-bottom: var(--spacing-sm);
  border-bottom: 3px solid var(--color-primary);
  margin-bottom: var(--spacing-md);
}

.report-title {
  display: flex;
  flex-direction: column;
}

.report-title strong {
  font-size: var(--typography-heading-4-size);
  font-weight: 700;
  color: var(--color-primary);
  line-height: 1.2;
}

.report-subtitle {
  font-size: var(--typography-body-md-size);
  color: var(--color-slate);
}

.report-kind {
  font-size: var(--typography-subtitle-size);
  font-weight: 600;
  color: var(--color-ink);
  white-space: nowrap;
}

.continuation-header {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: var(--spacing-md);
  padding-bottom: var(--spacing-xs);
  border-bottom: 2px solid var(--color-primary);
  margin-bottom: var(--spacing-sm);
  font-size: var(--typography-body-md-medium-size);
  font-weight: var(--typography-body-md-medium-weight);
  color: var(--color-primary);
}

.report-meta {
  display: flex;
  align-items: stretch;
  gap: var(--spacing-md);
  margin-bottom: var(--spacing-sm);
}

.meta-block {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 9rem;
  padding: var(--spacing-sm) var(--spacing-md);
  border: 1px solid var(--color-hairline);
  border-radius: var(--rounded-md);
  background: var(--color-surface);
}

.meta-block-end {
  margin-left: auto;
  min-width: 12rem;
}

.meta-block .label {
  font-size: var(--typography-caption-size);
  color: var(--color-slate);
  font-weight: var(--typography-caption-bold-weight);
}

.meta-value {
  font-size: var(--typography-body-md-medium-size);
  font-weight: var(--typography-body-md-medium-weight);
}

.meta-value-muted {
  font-weight: var(--typography-body-md-weight);
  color: var(--color-slate);
}

.summary-strip {
  display: flex;
  gap: var(--spacing-lg);
  padding: var(--spacing-xs) var(--spacing-sm);
  margin-bottom: var(--spacing-sm);
  border-radius: var(--rounded-md);
  background: var(--color-pink-50);
  font-size: var(--typography-caption-size);
  color: var(--color-charcoal);
}

.report-table {
  width: 100%;
  border-collapse: collapse;
}

.report-table th,
.report-table td {
  padding: 6px var(--spacing-xs);
  border: 1px solid var(--color-hairline);
  font-size: var(--typography-body-sm-size);
  line-height: var(--typography-body-sm-line-height);
  text-align: left;
  vertical-align: top;
}

.report-table th {
  background: var(--color-pink-100);
  color: var(--color-pink-900);
  font-weight: var(--typography-caption-bold-weight);
  font-size: var(--typography-caption-size);
  white-space: nowrap;
}

.report-table .col-index {
  text-align: center;
  width: 2.5rem;
}

.report-table .col-time {
  white-space: nowrap;
  width: 3.5rem;
}

.report-table .col-result {
  text-align: center;
  width: 4rem;
  font-weight: var(--typography-body-sm-medium-weight);
}

.patient-cell {
  display: flex;
  flex-direction: column;
}

.patient-name {
  font-weight: var(--typography-body-sm-medium-weight);
}

.patient-hn {
  font-size: var(--typography-caption-size);
  color: var(--color-slate);
}

.footer-only-note {
  padding: var(--spacing-sm) 0;
  color: var(--color-slate);
}

.report-footer {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: var(--spacing-xl);
  padding-top: var(--spacing-md);
  margin-top: var(--spacing-lg);
}

.signature-box {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-sm);
}

.signature-box .label {
  font-size: var(--typography-caption-size);
  color: var(--color-slate);
  font-weight: var(--typography-caption-bold-weight);
}

.signature-line {
  display: flex;
  align-items: center;
  gap: var(--spacing-sm);
  font-size: var(--typography-body-sm-size);
  color: var(--color-slate);
}

.line-space {
  flex: 1;
  border-bottom: 1px solid var(--color-ink);
}

@media print {
  .measure-pass,
  .report-page {
    width: auto;
    max-width: none;
    padding: 0;
    background: white;
  }
}
</style>
