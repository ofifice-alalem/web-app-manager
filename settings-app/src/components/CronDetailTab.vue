<script setup lang="ts">
import type { CronJob, CronRunResult } from '../types';

const editingJob = defineModel<CronJob>({ required: true });

defineProps<{
  isRunningCron: boolean;
  lastCronRunOutput: CronRunResult | null;
}>();

const emit = defineEmits<{
  back: [];
  save: [];
  runNow: [job: CronJob];
  delete: [jobId: string];
}>();

function applyTemplate(template: 'backup' | 'artisan') {
  const job = editingJob.value;
  if (template === 'backup') {
    const container = job.containerName?.trim() || 'db_container';
    job.kind = 'backup';
    job.containerName = container;
    if (!job.backupDir) {
      job.backupDir = `~/backups/${container}`;
    }
    job.maxBackups = job.maxBackups || 10;
    job.command =
      `docker exec ${container} sh -c 'mysqldump -u root -p"$MYSQL_ROOT_PASSWORD" app_db' > "{BACKUP_FILE}"`;
  } else {
    const container = job.containerName?.trim() || 'app_container';
    job.kind = 'command';
    job.containerName = container;
    job.command =
      `docker exec ${container} php artisan optimize:clear\ndocker exec ${container} php artisan view:clear`;
  }
}
</script>

<template>
  <div class="space-y-6">
    <div class="flex flex-wrap items-end justify-between gap-4 border-b border-hairline pb-5">
      <div class="space-y-1">
        <div class="text-xs font-numeral text-accent">02 // JOB EDITOR</div>
        <h1 class="text-2xl sm:text-3xl font-black tracking-tight">تفاصيل ومحرّر المهمة المجدولة</h1>
        <p class="text-xs text-muted">إعداد التوقيت، سياسة التدوير، وكتابة الأوامر المخصصة</p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <button type="button" class="btn-outline text-xs" @click="emit('back')">← رجوع</button>
        <button
          type="button"
          :disabled="isRunningCron"
          class="btn-outline text-xs"
          @click="emit('runNow', editingJob)"
        >
          {{ isRunningCron ? 'جارٍ التنفيذ...' : '▶ تنفيذ لحظي' }}
        </button>
        <button type="button" class="btn-primary text-xs" @click="emit('save')">
          ✓ حفظ المهمة
        </button>
      </div>
    </div>

    <section class="mirage-card p-6 space-y-5">
      <div class="flex items-center justify-between border-b border-hairline pb-3">
        <h2 class="text-sm font-bold">الإعدادات الأساسية والتوقيت</h2>
        <label class="flex items-center gap-2 text-xs font-bold cursor-pointer">
          <input v-model="editingJob.enabled" type="checkbox" class="accent-[hsl(var(--primary))] w-4 h-4" />
          <span>المهمة مفعلة</span>
        </label>
      </div>

      <div class="grid grid-cols-1 md:grid-cols-4 gap-4">
        <div class="md:col-span-2 space-y-2">
          <label class="block text-xs font-bold">اسم المهمة</label>
          <input v-model="editingJob.name" type="text" class="mirage-input w-full" />
        </div>
        <div class="space-y-2">
          <label class="block text-xs font-bold">نوع المهمة</label>
          <select v-model="editingJob.kind" class="mirage-input w-full">
            <option value="backup">نسخ احتياطي (Backup)</option>
            <option value="command">أمر مخصص (Command)</option>
          </select>
        </div>
        <div class="space-y-2">
          <label class="block text-xs font-bold">وقت التنفيذ</label>
          <input v-model="editingJob.scheduleTime" type="time" dir="ltr" class="mirage-input w-full font-numeral" />
        </div>
      </div>

      <div class="grid grid-cols-1 md:grid-cols-3 gap-4 items-center">
        <div class="space-y-2">
          <label class="block text-xs font-bold">التكرار</label>
          <select v-model="editingJob.recurrence" class="mirage-input w-full">
            <option value="daily">يومياً (كل يوم)</option>
            <option value="weekly">أسبوعياً (كل جمعة)</option>
            <option value="every6h">كل 6 ساعات</option>
            <option value="hourly">كل ساعة</option>
          </select>
        </div>

        <div class="md:col-span-2 mirage-panel p-3.5 mt-2 md:mt-5">
          <label class="flex items-center gap-2.5 cursor-pointer">
            <input v-model="editingJob.runIfMissedToday" type="checkbox" class="accent-[hsl(var(--primary))] w-4 h-4" />
            <div>
              <div class="text-xs font-bold">التنفيذ عند فتح التطبيق إذا فات موعد اليوم</div>
              <div class="text-[11px] text-muted">يعوّض التنفيذ تلقائياً إذا كان الجهاز مغلقاً وقت الجدولة</div>
            </div>
          </label>
        </div>
      </div>
    </section>

    <section v-if="editingJob.kind === 'backup'" class="mirage-card p-6 space-y-5">
      <div class="flex items-center justify-between border-b border-hairline pb-3">
        <h2 class="text-sm font-bold">إعدادات الحاوية ومسار الحفظ والتدوير</h2>
        <span class="text-xs font-numeral text-muted">RETENTION POLICY</span>
      </div>
      <div class="grid grid-cols-1 md:grid-cols-4 gap-4">
        <div class="space-y-2">
          <label class="block text-xs font-bold">اسم الحاوية المستهدفة</label>
          <input v-model="editingJob.containerName" type="text" dir="ltr" placeholder="db_container" class="mirage-input w-full font-mono" />
        </div>
        <div class="md:col-span-2 space-y-2">
          <label class="block text-xs font-bold">مسار حفظ النسخ على الجهاز</label>
          <input v-model="editingJob.backupDir" type="text" dir="ltr" placeholder="/path/to/backups" class="mirage-input w-full font-mono" />
        </div>
        <div class="space-y-2">
          <label class="block text-xs font-bold">أقصى عدد للنسخ</label>
          <input v-model.number="editingJob.maxBackups" type="number" min="1" max="365" class="mirage-input w-full font-numeral text-center" />
        </div>
      </div>
    </section>

    <section class="mirage-card p-6 space-y-4">
      <div class="flex flex-wrap items-center justify-between gap-2 border-b border-hairline pb-3">
        <div>
          <h2 class="text-sm font-bold">محرر الأوامر المخصصة (Command Editor)</h2>
          <p class="text-[11px] text-muted mt-0.5">
            يدعم <span class="font-mono text-accent" dir="ltr">{BACKUP_FILE}</span> و <span class="font-mono text-accent" dir="ltr">{DATE}</span>.
          </p>
        </div>
        <div class="flex items-center gap-2">
          <button type="button" class="btn-outline py-1 px-3 text-xs" @click="applyTemplate('backup')">
            قالب Backup
          </button>
          <button type="button" class="btn-outline py-1 px-3 text-xs" @click="applyTemplate('artisan')">
            قالب optimize:clear
          </button>
        </div>
      </div>

      <div class="mirage-terminal">
        <div class="flex items-center justify-between px-4 py-2 border-b border-[var(--terminal-border)] text-[11px] font-numeral text-muted">
          <span>BASH // DOCKER-EXEC</span>
          <span>MULTI-LINE SCRIPT</span>
        </div>
        <textarea
          v-model="editingJob.command"
          dir="ltr"
          rows="9"
          spellcheck="false"
          class="w-full bg-transparent p-4 text-sm font-mono text-[var(--terminal-cmd)] outline-none resize-y leading-7 select-text"
        ></textarea>
      </div>
    </section>

    <div v-if="lastCronRunOutput" class="mirage-card p-5 space-y-3">
      <div class="text-xs font-bold flex justify-between border-b border-hairline pb-2">
        <span>مخرجات التنفيذ اللحظي</span>
        <span class="font-numeral text-accent">exit: {{ lastCronRunOutput.exitCode }} | {{ lastCronRunOutput.durationMs }}ms</span>
      </div>
      <pre v-if="lastCronRunOutput.stdout" class="mirage-terminal p-3 text-xs font-mono overflow-x-auto text-[var(--terminal-cmd)] m-0" dir="ltr">{{ lastCronRunOutput.stdout }}</pre>
      <pre v-if="lastCronRunOutput.stderr" class="mirage-terminal p-3 text-xs font-mono overflow-x-auto text-[var(--terminal-err)] m-0" dir="ltr">{{ lastCronRunOutput.stderr }}</pre>
    </div>

    <div class="flex items-center justify-between pt-2">
      <span class="text-xs text-muted font-numeral">LAST RUN: {{ editingJob.lastRunAt || 'NEVER' }}</span>
      <button type="button" class="btn-danger-ghost" @click="emit('delete', editingJob.id)">
        حذف هذه المهمة نهائياً
      </button>
    </div>
  </div>
</template>
