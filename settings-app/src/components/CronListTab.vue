<script setup lang="ts">
import { computed } from 'vue';
import type { CronJob, CronRunResult } from '../types';

const props = defineProps<{
  cronJobs: CronJob[];
  isRunningCron: boolean;
  lastCronRunOutput: CronRunResult | null;
}>();

const emit = defineEmits<{
  create: [];
  openDetail: [job: CronJob];
  runNow: [job: CronJob];
}>();

const activeCount = computed(() => props.cronJobs.filter((j) => j.enabled).length);
const catchupCount = computed(() => props.cronJobs.filter((j) => j.runIfMissedToday).length);

function recurrenceLabel(r: string): string {
  if (r === 'daily') return 'DAILY';
  if (r === 'weekly') return 'WEEKLY';
  if (r === 'every6h') return 'EVERY6H';
  if (r === 'hourly') return 'HOURLY';
  return r.toUpperCase();
}
</script>

<template>
  <div class="space-y-8">
    <div class="flex flex-wrap items-end justify-between gap-4 border-b border-hairline pb-5">
      <div class="space-y-1">
        <div class="text-xs font-numeral text-accent">02 // SCHEDULER</div>
        <h1 class="text-2xl sm:text-3xl font-black tracking-tight">المهام المجدولة (Cron Jobs)</h1>
        <p class="text-xs text-muted">قائمة المهام وأوقات تنفيذها — اضغط على تعديل لضبط الأوامر والجدولة</p>
      </div>
      <button type="button" class="btn-primary text-xs" @click="emit('create')">
        + إنشاء مهمة جديدة
      </button>
    </div>

    <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
      <div class="mirage-card p-5 space-y-1">
        <div class="text-xs text-muted">إجمالي المهام</div>
        <div class="text-3xl font-numeral font-bold">{{ String(cronJobs.length).padStart(2, '0') }}</div>
      </div>
      <div class="mirage-card p-5 space-y-1">
        <div class="text-xs text-muted">المهام النشطة</div>
        <div class="text-3xl font-numeral font-bold text-[hsl(var(--status-active))]">
          {{ String(activeCount).padStart(2, '0') }}
        </div>
      </div>
      <div class="mirage-card p-5 space-y-1">
        <div class="text-xs text-muted">تعويض الفائت اليوم</div>
        <div class="text-3xl font-numeral font-bold text-[hsl(var(--status-info))]">
          {{ String(catchupCount).padStart(2, '0') }}
        </div>
      </div>
    </div>

    <div class="mirage-table-wrap">
      <div v-if="cronJobs.length === 0" class="p-10 text-center text-xs text-muted">
        لا توجد مهام مجدولة حالياً. اضغط "+ إنشاء مهمة جديدة" للبدء.
      </div>
      <table v-else class="mirage-table">
        <thead>
          <tr>
            <th>اسم المهمة</th>
            <th>النوع</th>
            <th>الجدولة</th>
            <th>الحاوية</th>
            <th>الحالة</th>
            <th>آخر تشغيل</th>
            <th>الإجراءات</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="job in cronJobs" :key="job.id" :class="!job.enabled ? 'opacity-65' : ''">
            <td>
              <button
                type="button"
                class="font-bold bg-transparent border-0 text-inherit cursor-pointer hover:text-primary text-start"
                @click="emit('openDetail', job)"
              >
                {{ job.name }}
              </button>
            </td>
            <td class="font-numeral text-xs text-muted">{{ job.kind.toUpperCase() }}</td>
            <td class="font-numeral text-accent" dir="ltr">
              {{ recurrenceLabel(job.recurrence) }} • {{ job.scheduleTime }}
            </td>
            <td class="font-mono text-xs">{{ job.containerName || '—' }}</td>
            <td>
              <span class="status-ink" :class="job.enabled ? 'status-active' : 'status-muted'">
                {{ job.enabled ? '● مفعل' : '○ متوقف' }}
              </span>
            </td>
            <td class="font-numeral text-xs text-muted" dir="ltr">
              {{ job.lastRunAt ? job.lastRunAt.slice(0, 16).replace('T', ' ') : '—' }}
            </td>
            <td>
              <div class="flex items-center gap-2">
                <button
                  type="button"
                  :disabled="isRunningCron"
                  class="btn-outline py-1 px-2.5 text-xs"
                  @click="emit('runNow', job)"
                >
                  ▶ تشغيل
                </button>
                <button
                  type="button"
                  class="btn-outline py-1 px-2.5 text-xs"
                  @click="emit('openDetail', job)"
                >
                  تعديل
                </button>
              </div>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <div v-if="lastCronRunOutput" class="mirage-card p-5 space-y-3">
      <div class="text-xs font-bold flex justify-between border-b border-hairline pb-2">
        <span>نتيجة التنفيذ اللحظي الأخيرة</span>
        <span class="font-numeral text-accent">{{ lastCronRunOutput.durationMs }}ms</span>
      </div>
      <pre v-if="lastCronRunOutput.stdout" class="mirage-terminal p-3 text-xs font-mono overflow-x-auto text-[var(--terminal-cmd)] m-0" dir="ltr">{{ lastCronRunOutput.stdout }}</pre>
      <pre v-if="lastCronRunOutput.stderr" class="mirage-terminal p-3 text-xs font-mono overflow-x-auto text-[var(--terminal-err)] m-0" dir="ltr">{{ lastCronRunOutput.stderr }}</pre>
    </div>
  </div>
</template>
