<script setup lang="ts">
import { computed, ref } from 'vue';
import type { CommandExecution, CronJob, LogEvent } from '../types';

type FilterMode = 'all' | 'succeeded' | 'failed' | 'cron';

const props = defineProps<{
  logs: LogEvent[];
  selectedEventId: number | null;
  executions: CommandExecution[];
  ruleMetaById: Record<string, { name: string; statusCodes: number[] }>;
  cronJobs: CronJob[];
}>();

const emit = defineEmits<{
  refresh: [];
  selectLog: [eventId: number];
  clearLogs: [];
}>();

const filterMode = ref<FilterMode>('all');
const showClearConfirm = ref(false);

const filteredLogs = computed(() => {
  if (filterMode.value === 'all') return props.logs;
  if (filterMode.value === 'cron') return props.logs.filter((l) => l.eventType === 'cron');
  return props.logs.filter((l) => l.status === filterMode.value);
});

function getEventTitle(ev: LogEvent): string {
  if (ev.ruleId) {
    const meta = props.ruleMetaById[ev.ruleId];
    if (meta?.name) return meta.name;
    if (ev.eventType === 'cron') {
      const job = props.cronJobs.find((j) => j.id === ev.ruleId);
      if (job?.name) return job.name;
    }
  }
  return ev.triggerDetails || ev.triggerType;
}

function getLogErrorCode(ev: LogEvent): string | null {
  const details = ev.triggerDetails || '';
  const explicitMatch = details.match(/\b(?:HTTP|status|code|err(?:or)?)[:=\s#]+([1-5]\d{2})\b/i);
  if (explicitMatch?.[1]) return explicitMatch[1];

  const statusMatch = details.match(/\b([45]\d{2})\b/);
  if (statusMatch?.[1]) return statusMatch[1];

  if (ev.triggerType === 'http_status' && ev.ruleId) {
    const codes = props.ruleMetaById[ev.ruleId]?.statusCodes;
    if (codes && codes.length > 0) return codes.join(', ');
  }
  return null;
}

function formatTime(iso: string): string {
  return iso ? iso.slice(0, 16).replace('T', ' ') : '—';
}

function confirmClear() {
  showClearConfirm.value = false;
  emit('clearLogs');
}
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-wrap items-end justify-between gap-4 border-b border-hairline pb-5">
      <div class="space-y-1">
        <div class="text-xs font-numeral text-accent">04 // LOGS</div>
        <h1 class="text-2xl sm:text-3xl font-black tracking-tight">سجل العمليات</h1>
        <p class="text-xs text-muted">اضغط على أي عملية لفتح أو إغلاق تفاصيل الإصلاح أسفلها مباشرة</p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <div class="flex items-center border border-hairline p-0.5 text-xs">
          <button type="button" class="theme-toggle-btn" :class="filterMode === 'all' ? 'active' : ''" @click="filterMode = 'all'">
            الكل
          </button>
          <button type="button" class="theme-toggle-btn" :class="filterMode === 'succeeded' ? 'active' : ''" @click="filterMode = 'succeeded'">
            ناجح
          </button>
          <button type="button" class="theme-toggle-btn" :class="filterMode === 'failed' ? 'active' : ''" @click="filterMode = 'failed'">
            فشل
          </button>
          <button type="button" class="theme-toggle-btn" :class="filterMode === 'cron' ? 'active' : ''" @click="filterMode = 'cron'">
            مهام مجدولة
          </button>
        </div>

        <button type="button" class="btn-outline text-xs py-1.5 px-3" @click="emit('refresh')">تحديث</button>

        <button
          v-if="logs.length > 0"
          type="button"
          class="btn-danger-ghost py-1.5 px-3"
          @click="showClearConfirm = true"
        >
          مسح السجل
        </button>
      </div>
    </div>

    <!-- Inline Clear Confirmation Bar -->
    <div v-if="showClearConfirm" class="mirage-panel p-4 flex flex-wrap items-center justify-between gap-3 border-[hsl(var(--status-error)/0.5)]">
      <span class="text-xs font-bold text-[hsl(var(--status-error))]">
        هل أنت متأكد من مسح جميع سجلات العمليات نهائياً؟
      </span>
      <div class="flex items-center gap-2">
        <button type="button" class="btn-outline py-1 px-3 text-xs" @click="showClearConfirm = false">إلغاء</button>
        <button type="button" class="btn-danger-ghost py-1 px-3 bg-[hsl(var(--destructive))] text-white" @click="confirmClear">
          نعم، امسح الكل
        </button>
      </div>
    </div>

    <!-- Accordion DataTable -->
    <div class="mirage-table-wrap">
      <div v-if="filteredLogs.length === 0" class="p-10 text-center text-xs text-muted">
        لا توجد سجلات مطابقة حالياً.
      </div>
      <table v-else class="mirage-table">
        <thead>
          <tr>
            <th>العملية</th>
            <th>النوع</th>
            <th>الرمز</th>
            <th>الوقت</th>
            <th>الحالة</th>
            <th></th>
          </tr>
        </thead>
        <tbody>
          <template v-for="ev in filteredLogs" :key="ev.id">
            <tr
              class="cursor-pointer"
              :class="selectedEventId === ev.id ? 'mirage-row-selected' : ''"
              @click="emit('selectLog', ev.id)"
            >
              <td class="font-bold text-xs">{{ getEventTitle(ev) }}</td>
              <td class="text-xs text-muted">{{ ev.eventType === 'cron' ? 'مهمة مجدولة' : 'استعادة' }}</td>
              <td class="font-numeral text-xs" :class="getLogErrorCode(ev) ? 'text-[hsl(var(--status-error))]' : 'text-muted'">
                {{ getLogErrorCode(ev) || '—' }}
              </td>
              <td class="font-numeral text-xs text-muted" dir="ltr">{{ formatTime(ev.startedAt) }}</td>
              <td>
                <span class="status-ink" :class="ev.status === 'succeeded' ? 'status-active' : 'status-error'">
                  {{ ev.status === 'succeeded' ? '● نجح' : '✕ فشل' }}
                </span>
              </td>
              <td class="text-xs font-bold text-primary whitespace-nowrap">
                {{ selectedEventId === ev.id ? 'إخفاء ▲' : 'التفاصيل ▼' }}
              </td>
            </tr>

            <!-- Accordion Expanded Row (directly under the clicked operation) -->
            <tr v-if="selectedEventId === ev.id">
              <td colspan="6" class="p-0">
                <div class="border-r-2 border-[hsl(var(--primary))] bg-black/15 px-5 py-4 space-y-3">
                  <div class="flex flex-wrap items-center justify-between gap-2 text-xs">
                    <span class="text-muted font-bold">
                      تفاصيل التنفيذ — <span class="font-numeral text-accent">EVENT #{{ ev.id }}</span>
                      • محاولات: <span class="font-numeral">{{ ev.attemptCount }}</span>
                    </span>
                    <span v-if="ev.triggerDetails" class="text-[11px] text-muted truncate max-w-md">{{ ev.triggerDetails }}</span>
                  </div>

                  <div v-if="executions.length === 0" class="text-xs text-muted py-2">
                    لا توجد مخرجات أوامر مسجلة لهذا الحدث.
                  </div>

                  <div v-for="ex in executions" :key="ex.id" class="mirage-terminal p-4 space-y-2 text-xs font-mono" dir="ltr">
                    <div class="flex flex-wrap items-center justify-between gap-2">
                      <span class="text-[var(--terminal-cmd)] font-bold">$ {{ ex.executable }} {{ ex.arguments }}</span>
                      <span class="text-[11px] text-muted">exit: {{ ex.exitCode ?? 'N/A' }} • {{ ex.durationMs }}ms</span>
                    </div>
                    <pre v-if="ex.stdout" class="p-3 bg-black/35 border border-[var(--terminal-border)] overflow-x-auto text-[11px] m-0">{{ ex.stdout }}</pre>
                    <pre v-if="ex.stderr" class="p-3 bg-black/35 border border-[var(--terminal-border)] overflow-x-auto text-[11px] text-[var(--terminal-err)] m-0">{{ ex.stderr }}</pre>
                  </div>
                </div>
              </td>
            </tr>
          </template>
        </tbody>
      </table>
    </div>
  </div>
</template>
