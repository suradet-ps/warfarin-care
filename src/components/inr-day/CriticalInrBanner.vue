<script lang="ts">
export interface CriticalInrItem {
  key: string;
  hn: string;
  fullName: string;
  value: number;
  enrolled: boolean;
  label: string;
}
</script>

<script setup lang="ts">
import { AlertTriangle } from 'lucide-vue-next';

defineProps<{ items: CriticalInrItem[] }>();
</script>

<template>
  <div class="critical-alert-banner" role="alert" aria-live="assertive">
    <div class="critical-alert-inner">
      <AlertTriangle :size="20" class="critical-alert-icon" aria-hidden="true" />
      <div class="critical-alert-content">
        <h2 class="body-sm-medium">
          ผล INR วิกฤต {{ items.length }} รายการ (มากกว่า 5.0 หรือน้อยกว่า 1.5)
        </h2>
        <p v-for="item in items" :key="item.key" class="caption">
          <RouterLink
            v-if="item.enrolled"
            :to="`/patient/${item.hn}`"
            class="critical-alert-link"
            :aria-label="`ดูข้อมูลผู้ป่วย HN ${item.hn}`"
          >
            HN {{ item.hn }}
          </RouterLink>
          <template v-else>HN {{ item.hn }}</template>
          : {{ item.fullName }} · INR {{ item.value.toFixed(2) }} ({{ item.label }})
        </p>
      </div>
    </div>
  </div>
</template>

<style scoped>
.critical-alert-banner {
  background: var(--color-inr-high-bg);
  border: 2px solid var(--color-inr-high);
  border-radius: var(--rounded-xl);
  padding: var(--spacing-md) var(--spacing-lg);
  animation: pulse-border 2s ease-in-out infinite;
}

@keyframes pulse-border {
  0%,
  100% {
    border-color: var(--color-inr-high);
  }
  50% {
    border-color: var(--color-inr-critical);
  }
}

.critical-alert-inner {
  display: flex;
  align-items: flex-start;
  gap: var(--spacing-md);
}

.critical-alert-icon {
  color: var(--color-inr-high);
  flex-shrink: 0;
  margin-top: 2px;
}

.critical-alert-content {
  display: flex;
  flex-direction: column;
  gap: var(--spacing-xxs);
  color: var(--color-inr-critical);
}

.critical-alert-link {
  color: var(--color-inr-critical);
  font-weight: 600;
  text-decoration: underline;
}
</style>
