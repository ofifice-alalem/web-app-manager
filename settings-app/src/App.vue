<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import companyLogo from './assets/logo.ico';

const osLabel = navigator.userAgent.includes('Windows') ? 'Windows x64' : 'Linux x64';

type Tab = 'setup' | 'cron' | 'cron-detail' | 'backups' | 'logs';
type SimpleErrorKind = 'connection_refused' | 'http_status' | 'timeout';

interface CommandStepForm {
  commandText: string;
  waitSeconds: number;
}

interface SimpleRuleForm {
  errorKind: SimpleErrorKind;
  httpCodesText: string;
  steps: CommandStepForm[];
}

interface LogEvent {
  id: number;
  eventType: string;
  ruleId: string | null;
  serviceId: string | null;
  triggerType: string;
  triggerDetails: string;
  status: string;
  attemptCount: number;
  webviewReloaded: boolean;
  startedAt: string;
  finishedAt: string | null;
}

interface CommandExecution {
  id: number;
  executable: string;
  arguments: string;
  stdout: string;
  stderr: string;
  exitCode: number | null;
  status: string;
  durationMs: number;
  executedAt: string;
}

interface CronJob {
  id: string;
  name: string;
  kind: 'backup' | 'command';
  enabled: boolean;
  scheduleTime: string;
  recurrence: 'daily' | 'weekly' | 'every6h' | 'hourly' | string;
  runIfMissedToday: boolean;
  containerName: string | null;
  backupDir: string | null;
  maxBackups: number;
  command: string;
  lastRunAt: string | null;
  lastScheduledAt: string | null;
  lastStatus: string | null;
}

interface CronRunResult {
  success: boolean;
  stdout: string;
  stderr: string;
  exitCode: number | null;
  durationMs: number;
  backupFile: string | null;
}

interface BackupFile {
  filename: string;
  fullPath: string;
  containerName: string;
  sizeBytes: number;
  modifiedAt: string;
}

const activeTab = ref<Tab>('setup');
const isDarkMode = ref(true);
const configDir = ref('');
const feedback = ref<{ type: 'ok' | 'err'; text: string } | null>(null);
const isSaving = ref(false);

const targetUrl = ref('http://127.0.0.1:8000');
const startupTimeoutSeconds = ref(5);
const rules = ref<SimpleRuleForm[]>([
  {
    errorKind: 'connection_refused',
    httpCodesText: '500',
    steps: [
      { commandText: 'docker restart webapp_container', waitSeconds: 3 },
    ],
  },
]);

const logs = ref<LogEvent[]>([]);
const ruleMetaById = ref<Record<string, { name: string; statusCodes: number[] }>>({});
const selectedEventId = ref<number | null>(null);
const executions = ref<CommandExecution[]>([]);

// Cron state
const cronJobs = ref<CronJob[]>([]);
const editingJob = ref<CronJob | null>(null);
const isRunningCron = ref(false);
const lastCronRunOutput = ref<CronRunResult | null>(null);

// Backups state
const backups = ref<BackupFile[]>([]);
const restoreTarget = ref<BackupFile | null>(null);
const restoreDbName = ref('perfumes');
const isRestoring = ref(false);
const externalFileInput = ref<HTMLInputElement | null>(null);
const settingsImportInput = ref<HTMLInputElement | null>(null);

const totalBackupSizeMb = computed(() => {
  const total = backups.value.reduce((acc, b) => acc + b.sizeBytes, 0);
  return (total / (1024 * 1024)).toFixed(2);
});

function setTheme(dark: boolean) {
  isDarkMode.value = dark;
  window.localStorage.setItem('settings_theme', dark ? 'dark' : 'light');
}

function parseCommandLine(cmdLine: string): { executable: string; args: string[] } | null {
  const parts = cmdLine.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return null;
  let executable = parts[0];
  if (executable.toLowerCase() === 'docker') {
    executable = 'docker.exe';
  }
  return {
    executable,
    args: parts.slice(1),
  };
}

function addRule() {
  rules.value.push({
    errorKind: 'http_status',
    httpCodesText: '500, 502, 503',
    steps: [{ commandText: 'docker restart webapp_container', waitSeconds: 3 }],
  });
}

function removeRule(idx: number) {
  if (rules.value.length > 1) {
    rules.value.splice(idx, 1);
  }
}

function addStep(rule: SimpleRuleForm) {
  rule.steps.push({ commandText: '', waitSeconds: 3 });
}

function removeStep(rule: SimpleRuleForm, idx: number) {
  if (rule.steps.length > 1) {
    rule.steps.splice(idx, 1);
  }
}

async function loadAll() {
  feedback.value = null;
  try {
    const bundle = await invoke<{
      configDir: string;
      appJson: string;
      servicesJson: string;
      rulesJson: string;
    }>('load_settings_bundle');
    configDir.value = bundle.configDir;

    const parsedApp = JSON.parse(bundle.appJson);
    if (parsedApp.application?.url) {
      targetUrl.value = parsedApp.application.url;
    }
    if (parsedApp.application?.startup_timeout_seconds) {
      startupTimeoutSeconds.value = Number(parsedApp.application.startup_timeout_seconds) || 5;
    }

    const parsedRules = JSON.parse(bundle.rulesJson);
    if (Array.isArray(parsedRules.rules) && parsedRules.rules.length > 0) {
      const nextMeta: Record<string, { name: string; statusCodes: number[] }> = {};
      for (const r of parsedRules.rules) {
        if (r && typeof r.id === 'string' && r.id.trim()) {
          const codes = Array.isArray(r.trigger?.status_codes)
            ? r.trigger.status_codes.map((n: unknown) => Number(n)).filter((n: number) => !Number.isNaN(n))
            : [];
          nextMeta[r.id] = {
            name: typeof r.name === 'string' && r.name.trim() ? r.name.trim() : r.id,
            statusCodes: codes,
          };
        }
      }
      ruleMetaById.value = nextMeta;

      rules.value = parsedRules.rules.map((r: any): SimpleRuleForm => {
        const tr = r.trigger || {};
        let errorKind: SimpleErrorKind = 'connection_refused';
        let httpCodesText = '500';
        if (tr.type === 'http_status') {
          errorKind = 'http_status';
          httpCodesText = Array.isArray(tr.status_codes) ? tr.status_codes.join(', ') : '500';
        } else if (tr.type === 'service_status' && tr.value === 'timeout') {
          errorKind = 'timeout';
        }

        const steps: CommandStepForm[] = [];
        const actions = Array.isArray(r.actions) ? r.actions : [];
        for (let i = 0; i < actions.length; i++) {
          const act = actions[i];
          if (act.type === 'command') {
            const exe = act.platform_commands?.linux?.executable || act.platform_commands?.windows?.executable || act.executable || '';
            const args = act.platform_commands?.linux?.args || act.platform_commands?.windows?.args || act.args || [];
            const nextAct = actions[i + 1];
            const waitSeconds = nextAct?.type === 'wait' ? Number(nextAct.seconds) || 3 : 3;
            steps.push({
              commandText: [exe.replace(/\.exe$/i, ''), ...args].filter(Boolean).join(' '),
              waitSeconds,
            });
          }
        }

        if (steps.length === 0) {
          steps.push({ commandText: 'docker restart webapp_container', waitSeconds: 3 });
        }

        return { errorKind, httpCodesText, steps };
      });
    }
  } catch (err) {
    feedback.value = {
      type: 'err',
      text: `فشل قراءة ملفات الإعدادات: ${String(err)}`,
    };
  }
}

async function loadCronJobs() {
  try {
    cronJobs.value = await invoke<CronJob[]>('load_cron_jobs');
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل تحميل المهام المجدولة: ${String(err)}` };
  }
}

function openJobDetail(job: CronJob) {
  editingJob.value = JSON.parse(JSON.stringify(job));
  lastCronRunOutput.value = null;
  activeTab.value = 'cron-detail';
}

function createNewCronJob() {
  editingJob.value = {
    id: `cron-${Date.now()}`,
    name: 'مهمة مجدولة جديدة',
    kind: 'command',
    enabled: true,
    scheduleTime: '10:00',
    recurrence: 'daily',
    runIfMissedToday: false,
    containerName: 'perfumes_app',
    backupDir: null,
    maxBackups: 10,
    command: 'docker exec perfumes_app php artisan optimize:clear',
    lastRunAt: null,
    lastScheduledAt: null,
    lastStatus: null,
  };
  lastCronRunOutput.value = null;
  activeTab.value = 'cron-detail';
}

function applyCronTemplate(template: 'backup' | 'artisan') {
  if (!editingJob.value) return;
  if (template === 'backup') {
    editingJob.value.kind = 'backup';
    editingJob.value.containerName = 'perfumes_db';
    if (!editingJob.value.backupDir) {
      editingJob.value.backupDir = '/home/taqniya/backups/perfumes_db';
    }
    editingJob.value.maxBackups = editingJob.value.maxBackups || 10;
    editingJob.value.command =
      'docker exec perfumes_db sh -c \'mysqldump -u root -p"$MYSQL_ROOT_PASSWORD" perfumes\' > "{BACKUP_FILE}"';
  } else {
    editingJob.value.kind = 'command';
    editingJob.value.containerName = 'perfumes_app';
    editingJob.value.command =
      'docker exec perfumes_app php artisan optimize:clear\ndocker exec perfumes_app php artisan view:clear';
  }
}

async function saveEditingJob() {
  if (!editingJob.value) return;
  feedback.value = null;
  try {
    const job = editingJob.value;
    if (!job.name.trim()) throw new Error('يرجى كتابة اسم المهمة.');
    if (!job.command.trim()) throw new Error('يرجى كتابة الأمر المراد تنفيذه.');

    const idx = cronJobs.value.findIndex((j) => j.id === job.id);
    if (idx >= 0) {
      const prev = cronJobs.value[idx];
      if (prev.scheduleTime !== job.scheduleTime || prev.recurrence !== job.recurrence) {
        job.lastScheduledAt = null;
      }
      cronJobs.value[idx] = JSON.parse(JSON.stringify(job));
    } else {
      job.lastScheduledAt = null;
      cronJobs.value.push(JSON.parse(JSON.stringify(job)));
    }
    const msg = await invoke<string>('save_cron_jobs', { jobs: cronJobs.value });
    feedback.value = { type: 'ok', text: msg };
    activeTab.value = 'cron';
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل حفظ المهمة: ${String(err)}` };
  }
}

async function deleteCronJob(jobId: string) {
  cronJobs.value = cronJobs.value.filter((j) => j.id !== jobId);
  try {
    await invoke<string>('save_cron_jobs', { jobs: cronJobs.value });
    feedback.value = { type: 'ok', text: 'تم حذف المهمة المجدولة.' };
    activeTab.value = 'cron';
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل الحذف: ${String(err)}` };
  }
}

async function runCronNow(job: CronJob) {
  feedback.value = null;
  isRunningCron.value = true;
  lastCronRunOutput.value = null;
  try {
    const res = await invoke<CronRunResult>('run_cron_job_now', { job });
    lastCronRunOutput.value = res;
    await loadCronJobs();
    if (res.success) {
      feedback.value = {
        type: 'ok',
        text: `تم تنفيذ "${job.name}" لحظياً بنجاح في ${res.durationMs}ms.`,
      };
    } else {
      feedback.value = {
        type: 'err',
        text: `فشل تنفيذ "${job.name}" (Exit: ${res.exitCode ?? 'N/A'}). راجع المخرجات.`,
      };
    }
  } catch (err) {
    feedback.value = { type: 'err', text: `خطأ أثناء التنفيذ: ${String(err)}` };
  } finally {
    isRunningCron.value = false;
  }
}

async function refreshBackups() {
  try {
    backups.value = await invoke<BackupFile[]>('list_backups');
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل تحميل النسخ الاحتياطية: ${String(err)}` };
  }
}

async function runInstantBackupNow() {
  const backupJob = cronJobs.value.find((j) => j.kind === 'backup');
  if (!backupJob) {
    feedback.value = { type: 'err', text: 'لا توجد مهمة نسخ احتياطي مهيأة في المهام المجدولة.' };
    return;
  }
  await runCronNow(backupJob);
  await refreshBackups();
}

async function deleteBackup(b: BackupFile) {
  try {
    const msg = await invoke<string>('delete_backup_file', { fullPath: b.fullPath });
    feedback.value = { type: 'ok', text: msg };
    await refreshBackups();
  } catch (err) {
    feedback.value = { type: 'err', text: String(err) };
  }
}

async function confirmImportBackup() {
  if (!restoreTarget.value) return;
  isRestoring.value = true;
  feedback.value = null;
  try {
    const res = await invoke<CronRunResult>('import_backup_to_container', {
      fullPath: restoreTarget.value.fullPath,
      containerName: restoreTarget.value.containerName || 'perfumes_db',
      databaseName: restoreDbName.value.trim() || 'perfumes',
    });
    if (res.success) {
      feedback.value = {
        type: 'ok',
        text: `تم استيراد النسخة "${restoreTarget.value.filename}" إلى الحاوية بنجاح (${res.durationMs}ms).`,
      };
    } else {
      feedback.value = {
        type: 'err',
        text: `فشل الاستيراد: ${res.stderr || res.stdout}`,
      };
    }
    restoreTarget.value = null;
  } catch (err) {
    feedback.value = { type: 'err', text: `خطأ في الاستيراد: ${String(err)}` };
  } finally {
    isRestoring.value = false;
  }
}

function triggerExternalFilePicker() {
  externalFileInput.value?.click();
}

async function handleExternalFileSelected(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;
  isRestoring.value = true;
  feedback.value = null;
  try {
    const buffer = await file.arrayBuffer();
    const bytes = Array.from(new Uint8Array(buffer));
    const res = await invoke<CronRunResult>('import_external_backup_bytes', {
      filename: file.name,
      bytes,
      containerName: 'perfumes_db',
      databaseName: restoreDbName.value.trim() || 'perfumes',
    });
    if (res.success) {
      feedback.value = {
        type: 'ok',
        text: `تم رفع واستيراد "${file.name}" إلى الحاوية perfumes_db بنجاح (${res.durationMs}ms).`,
      };
      await refreshBackups();
    } else {
      feedback.value = {
        type: 'err',
        text: `فشل استيراد الملف: ${res.stderr || res.stdout}`,
      };
    }
  } catch (err) {
    feedback.value = { type: 'err', text: `خطأ أثناء رفع الملف: ${String(err)}` };
  } finally {
    isRestoring.value = false;
    input.value = '';
  }
}

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

function recurrenceLabel(r: string): string {
  if (r === 'daily') return 'يومياً';
  if (r === 'weekly') return 'أسبوعياً';
  if (r === 'every6h') return 'كل 6 ساعات';
  if (r === 'hourly') return 'كل ساعة';
  return r;
}

async function refreshLogs() {
  try {
    const raw = await invoke<LogEvent[]>('load_recent_logs', { limit: 40 });
    logs.value = raw;
    if (raw.length > 0 && selectedEventId.value === null) {
      selectLog(raw[0].id);
    }
  } catch (err) {
    feedback.value = {
      type: 'err',
      text: `فشل تحميل السجلات: ${String(err)}`,
    };
  }
}

const selectedEvent = computed(() =>
  logs.value.find((ev) => ev.id === selectedEventId.value) ?? null
);

function getLogRuleName(ev: LogEvent): string | null {
  if (!ev.ruleId) return null;
  const meta = ruleMetaById.value[ev.ruleId];
  if (meta?.name) return meta.name;
  if (ev.eventType === 'cron') {
    const job = cronJobs.value.find((j) => j.id === ev.ruleId);
    if (job?.name) return job.name;
  }
  return ev.ruleId;
}

function getLogErrorCode(ev: LogEvent): string | null {
  const details = ev.triggerDetails || '';
  const explicitMatch = details.match(/\b(?:HTTP|status|code|err(?:or)?)[:=\s#]+([1-5]\d{2})\b/i);
  if (explicitMatch?.[1]) return explicitMatch[1];

  const statusMatch = details.match(/\b([45]\d{2})\b/);
  if (statusMatch?.[1]) return statusMatch[1];

  if (ev.triggerType === 'http_status' && ev.ruleId) {
    const codes = ruleMetaById.value[ev.ruleId]?.statusCodes;
    if (codes && codes.length > 0) return codes.join(', ');
  }
  return null;
}

async function selectLog(eventId: number) {
  selectedEventId.value = eventId;
  try {
    executions.value = await invoke<CommandExecution[]>('load_event_executions', { eventId });
  } catch {
    executions.value = [];
  }
}

async function saveAllConfigs() {
  feedback.value = null;
  isSaving.value = true;
  try {
    const cleanUrl = targetUrl.value.trim();
    if (!cleanUrl.startsWith('http://') && !cleanUrl.startsWith('https://')) {
      throw new Error('يجب أن يبدأ الرابط بـ http:// أو https://');
    }

    const appPayload = {
      application: {
        id: 'web-sales-app',
        name: 'نظام المبيعات',
        url: cleanUrl,
        startup_timeout_seconds: Number(startupTimeoutSeconds.value) || 5,
        reload_after_recovery: true,
      },
    };

    const servicesPayload = {
      services: [
        {
          id: 'main-app',
          name: 'الخدمة الأساسية',
          required: true,
          check: {
            type: 'http',
            url: cleanUrl,
            expected_status: [200, 301, 302],
            timeout_seconds: 5,
          },
          commands: {
            start: null,
            stop: null,
            restart: null,
          },
        },
      ],
    };

    const generatedRules = rules.value.map((rule, idx) => {
      let trigger: Record<string, unknown>;
      if (rule.errorKind === 'http_status') {
        const codes = rule.httpCodesText
          .split(',')
          .map((n) => Number(n.trim()))
          .filter((n) => !Number.isNaN(n) && n >= 100 && n <= 599);
        trigger = {
          type: 'http_status',
          service_id: 'main-app',
          status_codes: codes.length ? codes : [500],
        };
      } else if (rule.errorKind === 'timeout') {
        trigger = {
          type: 'service_status',
          service_id: 'main-app',
          value: 'timeout',
        };
      } else {
        trigger = {
          type: 'connection_refused',
          service_id: 'main-app',
        };
      }

      const actions: Record<string, unknown>[] = [];
      const validSteps = rule.steps.filter((s) => s.commandText.trim().length > 0);
      validSteps.forEach((step, sIdx) => {
        const parsed = parseCommandLine(step.commandText);
        if (!parsed) return;
        const winExe = parsed.executable;
        const linuxExe = winExe.replace(/\.exe$/i, '');
        actions.push({
          type: 'command',
          platform_commands: {
            windows: { executable: winExe, args: parsed.args, timeout_seconds: 60 },
            linux: { executable: linuxExe, args: parsed.args, timeout_seconds: 60 },
          },
          timeout_seconds: 60,
          continue_on_failure: sIdx < validSteps.length - 1,
        });
        if (step.waitSeconds > 0) {
          actions.push({
            type: 'wait',
            seconds: Number(step.waitSeconds),
          });
        }
      });

      actions.push({
        type: 'reload_application',
        enabled: true,
      });

      return {
        id: `auto-rule-${idx + 1}-${rule.errorKind}`,
        name: `إصلاح تلقائي: ${rule.errorKind}`,
        enabled: true,
        trigger,
        actions,
        retry: {
          max_attempts: 3,
          delay_seconds: 3,
        },
        cooldown_seconds: 30,
      };
    });

    const rulesPayload = {
      rules: generatedRules,
    };

    const nextMeta: Record<string, { name: string; statusCodes: number[] }> = {};
    for (const r of generatedRules) {
      const tr = r.trigger as { status_codes?: number[] };
      nextMeta[r.id] = {
        name: r.name,
        statusCodes: Array.isArray(tr?.status_codes) ? tr.status_codes : [],
      };
    }
    ruleMetaById.value = nextMeta;

    await invoke('save_config_file', {
      filename: 'app.json',
      content: JSON.stringify(appPayload, null, 2),
    });
    await invoke('save_config_file', {
      filename: 'services.json',
      content: JSON.stringify(servicesPayload, null, 2),
    });
    await invoke('save_config_file', {
      filename: 'recovery-rules.json',
      content: JSON.stringify(rulesPayload, null, 2),
    });

    feedback.value = {
      type: 'ok',
      text: 'تم حفظ كافة الإعدادات بنجاح في ملفات النظام.',
    };
  } catch (err) {
    feedback.value = {
      type: 'err',
      text: `فشل الحفظ: ${String(err)}`,
    };
  } finally {
    isSaving.value = false;
  }
}

async function exportAllSettings() {
  feedback.value = null;
  try {
    const res = await invoke<{ filePath: string; jsonContent: string }>('export_settings_bundle');
    feedback.value = {
      type: 'ok',
      text: `تم تصدير جميع الإعدادات بنجاح إلى: ${res.filePath}`,
    };
  } catch (err) {
    feedback.value = {
      type: 'err',
      text: `فشل تصدير الإعدادات: ${String(err)}`,
    };
  }
}

function triggerImportSettingsPicker() {
  settingsImportInput.value?.click();
}

async function handleImportSettingsFile(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;
  feedback.value = null;
  try {
    const jsonContent = await file.text();
    const msg = await invoke<string>('import_settings_bundle', { jsonContent });
    await loadAll();
    await loadCronJobs();
    feedback.value = { type: 'ok', text: msg };
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل استيراد الإعدادات: ${String(err)}` };
  } finally {
    input.value = '';
  }
}

onMounted(() => {
  const saved = window.localStorage.getItem('settings_theme');
  if (saved) {
    isDarkMode.value = saved === 'dark';
  }
  loadAll();
  loadCronJobs();
});
</script>

<template>
  <div
    dir="rtl"
    class="steam-client flex h-screen flex-col overflow-hidden select-none font-sans"
    :class="isDarkMode ? 'dark-theme' : 'light-theme'"
  >
    <!-- Steam Top Window Header -->
    <header class="steam-top-bar flex h-11 shrink-0 items-center justify-between px-4 z-20">
      <div class="flex items-center gap-3">
        <img :src="companyLogo" alt="Logo" class="h-6 w-6 object-contain" />
        <span class="text-xs font-bold uppercase tracking-wider title-text">
          Taqniya Settings // إعدادات تقنية
        </span>
      </div>

      <div class="flex items-center gap-4 text-xs">
        <div class="theme-switch-container flex items-center gap-1 p-0.5 rounded-full border border-subtle">
          <button
            type="button"
            class="theme-pill-btn flex items-center gap-1.5 px-3 py-1 rounded-full text-xs font-bold transition"
            :class="!isDarkMode ? 'theme-pill-active' : 'theme-pill-idle'"
            @click="setTheme(false)"
          >
            <svg class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2">
              <circle cx="12" cy="12" r="5"></circle>
              <line x1="12" y1="1" x2="12" y2="3"></line>
              <line x1="12" y1="21" x2="12" y2="23"></line>
              <line x1="4.22" y1="4.22" x2="5.64" y2="5.64"></line>
              <line x1="18.36" y1="18.36" x2="19.78" y2="19.78"></line>
              <line x1="1" y1="12" x2="3" y2="12"></line>
              <line x1="21" y1="12" x2="23" y2="12"></line>
              <line x1="4.22" y1="19.78" x2="5.64" y2="18.36"></line>
              <line x1="18.36" y1="5.64" x2="19.78" y2="4.22"></line>
            </svg>
            <span>فاتح</span>
          </button>

          <button
            type="button"
            class="theme-pill-btn flex items-center gap-1.5 px-3 py-1 rounded-full text-xs font-bold transition"
            :class="isDarkMode ? 'theme-pill-active' : 'theme-pill-idle'"
            @click="setTheme(true)"
          >
            <svg class="h-3.5 w-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2">
              <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"></path>
            </svg>
            <span>داكن</span>
          </button>
        </div>

        <span class="muted-text font-mono">v1.0.0 ({{ osLabel }})</span>
      </div>
    </header>

    <!-- App Body -->
    <div class="flex flex-1 overflow-hidden">
      <!-- Steam Left Sidebar -->
      <aside class="steam-sidebar flex w-64 flex-col justify-between shrink-0 p-3 z-10">
        <div class="space-y-4">
          <div class="profile-badge flex items-center gap-3 rounded-lg p-3">
            <div class="relative">
              <img :src="companyLogo" alt="Logo" class="h-9 w-9 p-1 rounded-md shadow-sm" />
              <span class="absolute bottom-0 left-0 h-2 w-2 rounded-full bg-emerald-500"></span>
            </div>
            <div>
              <div class="text-xs font-extrabold text-main">منظومة المبيعات</div>
              <div class="text-[10px] font-mono accent-blue">DOCKER // ACTIVE</div>
            </div>
          </div>

          <nav class="space-y-1 text-xs font-bold">
            <button
              type="button"
              class="nav-link flex w-full items-center gap-3 px-3.5 py-2.5 rounded transition"
              :class="activeTab === 'setup' ? 'nav-active' : 'nav-idle'"
              @click="activeTab = 'setup'"
            >
              <svg class="h-4 w-4" fill="currentColor" viewBox="0 0 20 20">
                <path fill-rule="evenodd" d="M11.49 3.17c-.38-1.56-2.6-1.56-2.98 0a1.532 1.532 0 01-2.286.948c-1.372-.836-2.942.734-2.106 2.106.54.886.061 2.042-.947 2.287-1.561.379-1.561 2.6 0 2.978a1.532 1.532 0 01.947 2.287c-.836 1.372.734 2.942 2.106 2.106a1.532 1.532 0 012.287.947c.379 1.561 2.6 1.561 2.978 0a1.533 1.533 0 012.287-.947c1.372.836 2.942-.734 2.106-2.106a1.533 1.533 0 01.947-2.287c1.561-.379 1.561-2.6 0-2.978a1.532 1.532 0 01-.947-2.287c.836-1.372-.734-2.942-2.106-2.106a1.532 1.532 0 01-2.287-.947zM10 13a3 3 0 100-6 3 3 0 000 6z" clip-rule="evenodd"/>
              </svg>
              <span>قواعد الاستعادة والربط</span>
            </button>

            <button
              type="button"
              class="nav-link flex w-full items-center gap-3 px-3.5 py-2.5 rounded transition"
              :class="activeTab === 'cron' || activeTab === 'cron-detail' ? 'nav-active' : 'nav-idle'"
              @click="activeTab = 'cron'; loadCronJobs()"
            >
              <svg class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                <circle cx="12" cy="12" r="10"></circle>
                <polyline points="12 6 12 12 16 14"></polyline>
              </svg>
              <span>المهام المجدولة (Cron)</span>
            </button>

            <button
              type="button"
              class="nav-link flex w-full items-center gap-3 px-3.5 py-2.5 rounded transition"
              :class="activeTab === 'backups' ? 'nav-active' : 'nav-idle'"
              @click="activeTab = 'backups'; refreshBackups()"
            >
              <svg class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                <ellipse cx="12" cy="5" rx="9" ry="3"></ellipse>
                <path d="M21 12c0 1.66-4 3-9 3s-9-1.34-9-3"></path>
                <path d="M3 5v14c0 1.66 4 3 9 3s9-1.34 9-3V5"></path>
              </svg>
              <span>النسخ الاحتياطي والاستيراد</span>
            </button>

            <button
              type="button"
              class="nav-link flex w-full items-center gap-3 px-3.5 py-2.5 rounded transition"
              :class="activeTab === 'logs' ? 'nav-active' : 'nav-idle'"
              @click="activeTab = 'logs'; refreshLogs()"
            >
              <svg class="h-4 w-4" fill="currentColor" viewBox="0 0 20 20">
                <path d="M9 2a1 1 0 000 2h2a1 1 0 100-2H9z"/>
                <path fill-rule="evenodd" d="M4 5a2 2 0 012-2 3 3 0 003 3h2a3 3 0 003-3 2 2 0 012 2v11a2 2 0 01-2 2H6a2 2 0 01-2-2V5zm3 4a1 1 0 000 2h.01a1 1 0 100-2H7zm3 0a1 1 0 000 2h3a1 1 0 100-2h-3zm-3 4a1 1 0 100 2h.01a1 1 0 100-2H7zm3 0a1 1 0 100 2h3a1 1 0 100-2h-3z" clip-rule="evenodd"/>
              </svg>
              <span>سجل الأحداث والعمليات</span>
            </button>
          </nav>
        </div>

        <div class="sidebar-status rounded-lg p-3 text-[11px] space-y-1">
          <div class="flex items-center gap-2">
            <span class="h-2 w-2 rounded-full bg-emerald-500"></span>
            <span class="font-bold text-main">المهام المجدولة: {{ cronJobs.filter(j => j.enabled).length }} نشطة</span>
          </div>
          <div class="muted-text font-mono truncate" dir="ltr">{{ configDir || '~/.config' }}</div>
        </div>
      </aside>

      <!-- Steam Main Content -->
      <main class="steam-main flex-1 overflow-y-auto p-8">
        <div class="mx-auto max-w-5xl space-y-6">
          <!-- Feedback Alert -->
          <div
            v-if="feedback"
            class="feedback-alert flex items-center justify-between rounded-lg px-4 py-3 text-xs font-semibold"
            :class="feedback.type === 'ok' ? 'feedback-ok' : 'feedback-err'"
          >
            <div class="flex items-center gap-2">
              <span>{{ feedback.type === 'ok' ? '✓' : '✕' }}</span>
              <span>{{ feedback.text }}</span>
            </div>
            <button class="opacity-70 hover:opacity-100" @click="feedback = null">✕</button>
          </div>

          <!-- TAB 1: SETUP -->
          <div v-if="activeTab === 'setup'" class="space-y-6">
            <div class="flex flex-wrap items-center justify-between gap-4 pb-4 border-b border-subtle">
              <div>
                <h2 class="text-2xl font-black text-main tracking-wide">الربط واستعادة الخدمات</h2>
                <p class="text-xs muted-text mt-1">تحديد رابط الخادم وقواعد الإنعاش التلقائي عند تعطل الخدمات</p>
              </div>

              <div class="flex flex-wrap items-center gap-2.5">
                <button
                  type="button"
                  class="steam-btn-secondary px-4 py-2.5 rounded text-xs font-bold transition flex items-center gap-1.5"
                  @click="exportAllSettings"
                >
                  <span>↓ تصدير الإعدادات</span>
                </button>
                <button
                  type="button"
                  class="steam-btn-secondary px-4 py-2.5 rounded text-xs font-bold transition flex items-center gap-1.5"
                  @click="triggerImportSettingsPicker"
                >
                  <span>↑ استيراد إعدادات</span>
                </button>
                <input
                  ref="settingsImportInput"
                  type="file"
                  accept=".json"
                  class="hidden"
                  @change="handleImportSettingsFile"
                />

                <button
                  :disabled="isSaving"
                  class="steam-btn-green flex items-center gap-2 px-6 py-2.5 rounded text-xs font-black text-white uppercase tracking-wider transition disabled:opacity-50"
                  @click="saveAllConfigs"
                >
                  <svg v-if="!isSaving" class="h-4 w-4" fill="none" stroke="currentColor" viewBox="0 0 24 24">
                    <path stroke-linecap="round" stroke-linejoin="round" stroke-width="2.5" d="M5 13l4 4L19 7"></path>
                  </svg>
                  <span>{{ isSaving ? 'جارٍ الحفظ...' : 'حفظ الإعدادات' }}</span>
                </button>
              </div>
            </div>

            <div class="steam-box rounded-lg p-6 space-y-4 shadow-sm">
              <div class="flex items-center justify-between">
                <h3 class="text-sm font-extrabold uppercase tracking-wider accent-blue flex items-center gap-2">
                  <span class="h-2 w-2 rounded-full bg-sky-500"></span>
                  <span>الهدف الأساسي للمنظومة</span>
                </h3>
                <span class="text-[11px] font-mono muted-text">TARGET CONFIG</span>
              </div>

              <div class="grid grid-cols-1 md:grid-cols-4 gap-4">
                <div class="md:col-span-3 space-y-1.5">
                  <label class="block text-xs font-bold text-main">رابط المنظومة (URL)</label>
                  <input
                    v-model="targetUrl"
                    type="url"
                    dir="ltr"
                    placeholder="http://127.0.0.1:8000"
                    class="steam-input w-full rounded px-4 py-2.5 text-xs font-mono focus:outline-none transition"
                  />
                  <p class="text-[11px] muted-text">الرابط المحلي الذي يستضيف تطبيق المبيعات</p>
                </div>

                <div class="space-y-1.5">
                  <label class="block text-xs font-bold text-main">مهلة الفحص</label>
                  <div class="flex items-center gap-2">
                    <input
                      v-model.number="startupTimeoutSeconds"
                      type="number"
                      min="1"
                      max="120"
                      class="steam-input w-full rounded px-3 py-2 text-xs font-mono text-center focus:outline-none"
                    />
                    <span class="text-xs muted-text font-bold">ثوانٍ</span>
                  </div>
                </div>
              </div>
            </div>

            <div class="steam-box rounded-lg p-6 space-y-5 shadow-sm">
              <div class="flex items-center justify-between">
                <div>
                  <h3 class="text-sm font-extrabold uppercase tracking-wider accent-blue flex items-center gap-2">
                    <span class="h-2 w-2 rounded-full bg-sky-500"></span>
                    <span>قواعد وأوامر الإنعاش التلقائي</span>
                  </h3>
                  <p class="text-[11px] muted-text mt-0.5">عند رصد الخطأ يتم تشغيل الأوامر بالترتيب</p>
                </div>
                <button
                  type="button"
                  class="steam-btn-secondary px-4 py-1.5 rounded text-xs font-bold transition flex items-center gap-1"
                  @click="addRule"
                >
                  <span>+ إضافة قاعدة</span>
                </button>
              </div>

              <div class="space-y-4">
                <div
                  v-for="(rule, rIdx) in rules"
                  :key="rIdx"
                  class="rule-card rounded-lg p-5 space-y-4 border border-subtle"
                >
                  <div class="flex flex-wrap items-center justify-between gap-3 pb-3 border-b border-subtle">
                    <div class="flex items-center gap-2 flex-1 min-w-[260px]">
                      <span class="rule-badge px-2 py-0.5 rounded text-[10px] font-mono font-bold">
                        RULE #{{ rIdx + 1 }}
                      </span>
                      <select
                        v-model="rule.errorKind"
                        class="steam-input steam-select rounded px-3 py-1.5 text-xs font-bold focus:outline-none flex-1"
                      >
                        <option value="connection_refused">توقف الخدمة / رفض الاتصال (Connection Refused)</option>
                        <option value="http_status">رمز استجابة ويب خاطئ (HTTP 500 / 502 / 503)</option>
                        <option value="timeout">تجاوز مهلة الاستجابة (Connection Timeout)</option>
                      </select>
                    </div>

                    <div v-if="rule.errorKind === 'http_status'" class="w-36">
                      <input
                        v-model="rule.httpCodesText"
                        dir="ltr"
                        placeholder="500, 502, 503"
                        class="steam-input w-full rounded px-2.5 py-1 text-xs font-mono text-center"
                      />
                    </div>

                    <button
                      v-if="rules.length > 1"
                      type="button"
                      class="text-xs font-bold text-rose-500 hover:underline px-2 py-1"
                      @click="removeRule(rIdx)"
                    >
                      حذف القاعدة
                    </button>
                  </div>

                  <div class="space-y-2">
                    <div class="flex items-center justify-between text-xs">
                      <span class="font-bold text-main">خطوات الإصلاح التسلسلية:</span>
                      <button
                        type="button"
                        class="accent-blue hover:underline text-xs font-bold"
                        @click="addStep(rule)"
                      >
                        + أمر إضافي
                      </button>
                    </div>

                    <div
                      v-for="(step, sIdx) in rule.steps"
                      :key="sIdx"
                      class="step-item flex items-center gap-3 rounded p-2.5 border border-subtle"
                    >
                      <span class="text-xs font-mono font-bold muted-text">{{ sIdx + 1 }}.</span>
                      <input
                        v-model="step.commandText"
                        dir="ltr"
                        placeholder="docker restart webapp_container"
                        class="steam-input flex-1 rounded px-3 py-1.5 text-xs font-mono cmd-text focus:outline-none"
                      />
                      <div class="flex items-center gap-1.5 text-xs muted-text">
                        <span>انتظار:</span>
                        <input
                          v-model.number="step.waitSeconds"
                          type="number"
                          min="0"
                          class="steam-input w-12 rounded px-1.5 py-1 text-center text-xs font-mono"
                        />
                        <span>ثوانٍ</span>
                      </div>
                      <button
                        v-if="rule.steps.length > 1"
                        type="button"
                        class="text-rose-500 hover:text-rose-400 p-1"
                        @click="removeStep(rule, sIdx)"
                      >
                        ✕
                      </button>
                    </div>
                  </div>
                </div>
              </div>
            </div>
          </div>

          <!-- TAB 2: CRON JOBS LIST -->
          <div v-else-if="activeTab === 'cron'" class="space-y-6">
            <div class="flex flex-wrap items-center justify-between gap-4 pb-4 border-b border-subtle">
              <div>
                <h2 class="text-2xl font-black text-main tracking-wide">المهام المجدولة (Cron Jobs)</h2>
                <p class="text-xs muted-text mt-1">قائمة المهام وأوقات تنفيذها — اضغط على أي مهمة لفتح التفاصيل وتعديل الأوامر</p>
              </div>
              <button
                type="button"
                class="steam-btn-primary px-5 py-2.5 rounded text-xs font-black text-white uppercase tracking-wider transition"
                @click="createNewCronJob"
              >
                + إنشاء مهمة Cron جديدة
              </button>
            </div>

            <div class="steam-box rounded-lg overflow-hidden shadow-sm">
              <div class="p-4 border-b border-subtle flex items-center justify-between">
                <h3 class="text-sm font-extrabold accent-blue flex items-center gap-2">
                  <span class="h-2 w-2 rounded-full bg-sky-500"></span>
                  <span>المهام المسجلة ({{ cronJobs.length }})</span>
                </h3>
                <span class="text-[11px] font-mono muted-text">SCHEDULE OVERVIEW</span>
              </div>

              <div v-if="cronJobs.length === 0" class="p-10 text-center text-xs muted-text">
                لا توجد مهام مجدولة حالياً. اضغط "+ إنشاء مهمة Cron جديدة" للبدء.
              </div>

              <div v-else class="divide-y divide-subtle">
                <div
                  v-for="job in cronJobs"
                  :key="job.id"
                  class="p-5 flex flex-wrap items-center justify-between gap-4 log-row transition"
                  :class="!job.enabled ? 'opacity-70' : ''"
                >
                  <div class="flex items-center gap-4 min-w-[260px]">
                    <div class="h-11 w-11 rounded-lg rule-badge flex items-center justify-center shrink-0">
                      <svg v-if="job.kind === 'backup'" class="w-5 h-5" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                        <ellipse cx="12" cy="5" rx="9" ry="3"></ellipse>
                        <path d="M21 12c0 1.66-4 3-9 3s-9-1.34-9-3"></path>
                        <path d="M3 5v14c0 1.66 4 3 9 3s9-1.34 9-3V5"></path>
                      </svg>
                      <svg v-else class="w-5 h-5" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                        <polyline points="4 17 10 11 4 5"></polyline>
                        <line x1="12" y1="19" x2="20" y2="19"></line>
                      </svg>
                    </div>

                    <div>
                      <div class="flex items-center gap-2">
                        <button
                          type="button"
                          class="text-sm font-extrabold text-main hover:underline text-right"
                          @click="openJobDetail(job)"
                        >
                          {{ job.name }}
                        </button>
                        <span
                          class="px-2 py-0.5 rounded text-[10px] font-bold"
                          :class="job.enabled ? 'badge-success' : 'badge-error'"
                        >
                          {{ job.enabled ? 'مفعل' : 'متوقف' }}
                        </span>
                      </div>
                      <div class="text-xs muted-text mt-1 flex flex-wrap items-center gap-3">
                        <span class="font-mono accent-blue font-bold" dir="ltr">
                          {{ recurrenceLabel(job.recurrence) }} • {{ job.scheduleTime }}
                        </span>
                        <span v-if="job.kind === 'backup'">• الحد الأقصى: {{ job.maxBackups }} نسخ</span>
                        <span v-if="job.runIfMissedToday">• تعويض الفائت: مفعل</span>
                      </div>
                    </div>
                  </div>

                  <div class="flex items-center gap-2.5">
                    <button
                      type="button"
                      :disabled="isRunningCron"
                      class="steam-btn-secondary px-3.5 py-2 rounded text-xs font-bold transition flex items-center gap-1.5 disabled:opacity-50"
                      @click="runCronNow(job)"
                    >
                      <span>▶ تنفيذ لحظي</span>
                    </button>
                    <button
                      type="button"
                      class="steam-btn-secondary px-4 py-2 rounded text-xs font-bold transition"
                      @click="openJobDetail(job)"
                    >
                      التفاصيل وتعديل الأمر ←
                    </button>
                  </div>
                </div>
              </div>
            </div>

            <!-- Last Instant Run Output -->
            <div v-if="lastCronRunOutput" class="steam-box rounded-lg p-5 space-y-3">
              <div class="text-xs font-bold text-main flex justify-between">
                <span>نتيجة التنفيذ اللحظي الأخيرة</span>
                <span class="font-mono accent-blue">{{ lastCronRunOutput.durationMs }}ms</span>
              </div>
              <pre v-if="lastCronRunOutput.stdout" class="terminal-output p-3 rounded text-xs font-mono overflow-x-auto" dir="ltr">{{ lastCronRunOutput.stdout }}</pre>
              <pre v-if="lastCronRunOutput.stderr" class="terminal-error p-3 rounded text-xs font-mono overflow-x-auto" dir="ltr">{{ lastCronRunOutput.stderr }}</pre>
            </div>
          </div>

          <!-- TAB 2B: CRON JOB DETAIL & LARGE COMMAND EDITOR -->
          <div v-else-if="activeTab === 'cron-detail' && editingJob" class="space-y-6">
            <div class="flex flex-wrap items-center justify-between gap-4 pb-4 border-b border-subtle">
              <div class="flex items-center gap-3">
                <button
                  type="button"
                  class="steam-btn-secondary p-2 rounded-lg"
                  title="العودة لقائمة المهام"
                  @click="activeTab = 'cron'"
                >
                  <svg class="w-4 h-4" fill="none" stroke="currentColor" stroke-width="2.5" viewBox="0 0 24 24">
                    <polyline points="9 18 15 12 9 6"></polyline>
                  </svg>
                </button>
                <div>
                  <h2 class="text-2xl font-black text-main tracking-wide">تفاصيل المهمة المجدولة</h2>
                  <p class="text-xs muted-text mt-0.5">إعداد التوقيت، خصائص النسخ الاحتياطي، وكتابة الأوامر المخصصة</p>
                </div>
              </div>

              <div class="flex items-center gap-3">
                <button
                  type="button"
                  :disabled="isRunningCron"
                  class="steam-btn-primary px-5 py-2.5 rounded text-xs font-black text-white uppercase tracking-wider transition disabled:opacity-50"
                  @click="runCronNow(editingJob)"
                >
                  {{ isRunningCron ? 'جارٍ التنفيذ...' : '▶ تنفيذ لحظي الآن' }}
                </button>
                <button
                  type="button"
                  class="steam-btn-green px-6 py-2.5 rounded text-xs font-black text-white uppercase tracking-wider transition"
                  @click="saveEditingJob"
                >
                  ✓ حفظ المهمة
                </button>
              </div>
            </div>

            <!-- Basic Info & Schedule -->
            <div class="steam-box rounded-lg p-6 space-y-5 shadow-sm">
              <div class="flex items-center justify-between">
                <h3 class="text-sm font-extrabold uppercase tracking-wider accent-blue">الإعدادات الأساسية والتوقيت</h3>
                <label class="flex items-center gap-2 text-xs font-bold text-main cursor-pointer">
                  <input v-model="editingJob.enabled" type="checkbox" class="accent-sky-500 w-4 h-4" />
                  <span>المهمة مفعلة</span>
                </label>
              </div>

              <div class="grid grid-cols-1 md:grid-cols-4 gap-4">
                <div class="md:col-span-2 space-y-1.5">
                  <label class="block text-xs font-bold text-main">اسم المهمة</label>
                  <input v-model="editingJob.name" type="text" class="steam-input w-full rounded px-3.5 py-2.5 text-xs font-bold focus:outline-none" />
                </div>

                <div class="space-y-1.5">
                  <label class="block text-xs font-bold text-main">نوع المهمة</label>
                  <select v-model="editingJob.kind" class="steam-input steam-select w-full rounded px-3 py-2.5 text-xs font-bold focus:outline-none">
                    <option value="backup">نسخ احتياطي وحفظ (Backup)</option>
                    <option value="command">تنفيذ أمر مخصص (Command)</option>
                  </select>
                </div>

                <div class="space-y-1.5">
                  <label class="block text-xs font-bold text-main">وقت التنفيذ</label>
                  <input v-model="editingJob.scheduleTime" type="time" dir="ltr" class="steam-input w-full rounded px-3 py-2.5 text-xs font-mono focus:outline-none" />
                </div>
              </div>

              <div class="grid grid-cols-1 md:grid-cols-3 gap-4 items-center">
                <div class="space-y-1.5">
                  <label class="block text-xs font-bold text-main">التكرار</label>
                  <select v-model="editingJob.recurrence" class="steam-input steam-select w-full rounded px-3 py-2.5 text-xs font-bold focus:outline-none">
                    <option value="daily">يومياً (كل يوم)</option>
                    <option value="weekly">أسبوعياً (كل جمعة)</option>
                    <option value="every6h">كل 6 ساعات</option>
                    <option value="hourly">كل ساعة</option>
                  </select>
                </div>

                <div class="md:col-span-2 rule-card border border-subtle rounded p-3.5 mt-4 md:mt-5">
                  <label class="flex items-center gap-2.5 cursor-pointer">
                    <input v-model="editingJob.runIfMissedToday" type="checkbox" class="accent-sky-500 w-4 h-4" />
                    <div>
                      <div class="text-xs font-bold text-main">التنفيذ عند فتح التطبيق إذا فات موعد اليوم</div>
                      <div class="text-[11px] muted-text">يعوّض التنفيذ تلقائياً إذا كان الجهاز مغلقاً وقت الجدولة</div>
                    </div>
                  </label>
                </div>
              </div>
            </div>

            <!-- Backup Settings -->
            <div v-if="editingJob.kind === 'backup'" class="steam-box rounded-lg p-6 space-y-5 shadow-sm">
              <div class="flex items-center justify-between">
                <h3 class="text-sm font-extrabold uppercase tracking-wider accent-blue">إعدادات الحاوية ومسار الحفظ والتدوير</h3>
                <span class="text-[11px] font-mono muted-text">RETENTION POLICY</span>
              </div>

              <div class="grid grid-cols-1 md:grid-cols-4 gap-4">
                <div class="space-y-1.5">
                  <label class="block text-xs font-bold text-main">اسم الحاوية المستهدفة</label>
                  <input v-model="editingJob.containerName" type="text" dir="ltr" placeholder="perfumes_db" class="steam-input w-full rounded px-3.5 py-2.5 text-xs font-mono focus:outline-none" />
                </div>

                <div class="md:col-span-2 space-y-1.5">
                  <label class="block text-xs font-bold text-main">مسار حفظ النسخ على الجهاز</label>
                  <input v-model="editingJob.backupDir" type="text" dir="ltr" placeholder="/home/taqniya/backups/perfumes_db" class="steam-input w-full rounded px-3.5 py-2.5 text-xs font-mono focus:outline-none" />
                </div>

                <div class="space-y-1.5">
                  <label class="block text-xs font-bold text-main">أقصى عدد للنسخ</label>
                  <div class="flex items-center gap-2">
                    <input v-model.number="editingJob.maxBackups" type="number" min="1" max="365" class="steam-input w-full rounded px-3 py-2.5 text-xs font-mono text-center focus:outline-none" />
                    <span class="text-xs muted-text font-bold shrink-0">نسخ</span>
                  </div>
                </div>
              </div>
            </div>

            <!-- LARGE Command Editor -->
            <div class="steam-box rounded-lg p-6 space-y-4 shadow-sm">
              <div class="flex flex-wrap items-center justify-between gap-2">
                <div>
                  <h3 class="text-sm font-extrabold uppercase tracking-wider accent-blue">محرر الأوامر المخصصة (Command / Script Editor)</h3>
                  <p class="text-[11px] muted-text mt-1">
                    اكتب أمراً أو عدة أوامر متتالية. يدعم <span class="font-mono accent-blue" dir="ltr">{BACKUP_FILE}</span> و <span class="font-mono accent-blue" dir="ltr">{DATE}</span>.
                  </p>
                </div>
                <div class="flex items-center gap-2">
                  <button type="button" class="steam-btn-secondary px-3 py-1.5 rounded text-[11px] font-bold" @click="applyCronTemplate('backup')">
                    قالب نسخ perfumes_db
                  </button>
                  <button type="button" class="steam-btn-secondary px-3 py-1.5 rounded text-[11px] font-bold" @click="applyCronTemplate('artisan')">
                    قالب optimize:clear
                  </button>
                </div>
              </div>

              <div>
                <div class="flex items-center justify-between px-4 py-2 bg-[#070a0e] border border-b-0 border-subtle rounded-t-lg text-[11px] font-mono text-slate-400">
                  <span>bash / docker-exec script</span>
                  <span>Multi-line Editor</span>
                </div>
                <textarea
                  v-model="editingJob.command"
                  dir="ltr"
                  rows="10"
                  spellcheck="false"
                  class="steam-editor w-full border border-t-0 rounded-b-lg p-5 text-sm font-mono leading-7 focus:outline-none resize-y select-text"
                ></textarea>
              </div>
            </div>

            <!-- Output from Instant Run -->
            <div v-if="lastCronRunOutput" class="steam-box rounded-lg p-5 space-y-3">
              <div class="text-xs font-bold text-main flex justify-between">
                <span>مخرجات التنفيذ اللحظي</span>
                <span class="font-mono accent-blue">exit: {{ lastCronRunOutput.exitCode }} | {{ lastCronRunOutput.durationMs }}ms</span>
              </div>
              <pre v-if="lastCronRunOutput.stdout" class="terminal-output p-3 rounded text-xs font-mono overflow-x-auto" dir="ltr">{{ lastCronRunOutput.stdout }}</pre>
              <pre v-if="lastCronRunOutput.stderr" class="terminal-error p-3 rounded text-xs font-mono overflow-x-auto" dir="ltr">{{ lastCronRunOutput.stderr }}</pre>
            </div>

            <div class="flex items-center justify-between pt-2">
              <span class="text-xs muted-text">آخر تشغيل: {{ editingJob.lastRunAt || 'لم يُنفذ بعد' }}</span>
              <button
                type="button"
                class="px-4 py-2 rounded text-xs font-bold bg-rose-500/15 text-rose-500 hover:bg-rose-500 hover:text-white border border-rose-500/30 transition"
                @click="deleteCronJob(editingJob.id)"
              >
                حذف هذه المهمة نهائياً
              </button>
            </div>
          </div>

          <!-- TAB 3: BACKUPS & IMPORT -->
          <div v-else-if="activeTab === 'backups'" class="space-y-6">
            <div class="flex flex-wrap items-center justify-between gap-4 pb-4 border-b border-subtle">
              <div>
                <h2 class="text-2xl font-black text-main tracking-wide">النسخ الاحتياطي واستعادة البيانات (Import / Restore)</h2>
                <p class="text-xs muted-text mt-1">عرض النسخ المحفوظة من الحاويات، أخذ نسخة فورية، أو استيراد أي نسخة إلى الحاوية</p>
              </div>

              <div class="flex items-center gap-3">
                <button
                  type="button"
                  :disabled="isRunningCron"
                  class="steam-btn-primary px-5 py-2.5 rounded text-xs font-black text-white uppercase tracking-wider transition disabled:opacity-50"
                  @click="runInstantBackupNow"
                >
                  {{ isRunningCron ? 'جارٍ النسخ...' : '↓ أخذ نسخة الآن' }}
                </button>
                <button
                  type="button"
                  :disabled="isRestoring"
                  class="steam-btn-green px-5 py-2.5 rounded text-xs font-black text-white uppercase tracking-wider transition disabled:opacity-50"
                  @click="triggerExternalFilePicker"
                >
                  ↑ استيراد ملف خارجي للحاوية
                </button>
                <input
                  ref="externalFileInput"
                  type="file"
                  accept=".sql,.gz"
                  class="hidden"
                  @change="handleExternalFileSelected"
                />
              </div>
            </div>

            <!-- Stats -->
            <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
              <div class="steam-box rounded-lg p-4 flex items-center justify-between">
                <div>
                  <div class="text-[11px] font-bold muted-text">عدد النسخ المتوفرة</div>
                  <div class="text-xl font-black text-main font-mono mt-1">{{ backups.length }}</div>
                </div>
                <span class="px-2.5 py-1 rounded text-[10px] font-bold badge-success">تدوير تلقائي</span>
              </div>

              <div class="steam-box rounded-lg p-4 flex items-center justify-between">
                <div>
                  <div class="text-[11px] font-bold muted-text">أحدث نسخة محفوظة</div>
                  <div class="text-xs font-black accent-blue font-mono mt-1" dir="ltr">
                    {{ backups[0]?.modifiedAt || 'لا توجد نسخ' }}
                  </div>
                </div>
                <span class="rule-badge px-2.5 py-1 rounded text-[10px] font-bold">perfumes_db</span>
              </div>

              <div class="steam-box rounded-lg p-4 flex items-center justify-between">
                <div>
                  <div class="text-[11px] font-bold muted-text">إجمالي حجم النسخ</div>
                  <div class="text-xl font-black text-main font-mono mt-1">{{ totalBackupSizeMb }} MB</div>
                </div>
                <span class="text-xs font-mono muted-text">.sql</span>
              </div>
            </div>

            <!-- Backups Table -->
            <div class="steam-box rounded-lg overflow-hidden shadow-sm">
              <div class="p-4 border-b border-subtle flex items-center justify-between">
                <h3 class="text-sm font-extrabold accent-blue">سجل النسخ الاحتياطية المحفوظة محلياً</h3>
                <button type="button" class="steam-btn-secondary px-3 py-1.5 rounded text-xs font-bold" @click="refreshBackups">
                  تحديث القائمة
                </button>
              </div>

              <div v-if="backups.length === 0" class="p-10 text-center text-xs muted-text">
                لا توجد ملفات نسخ احتياطي في المجلد حالياً. اضغط "أخذ نسخة الآن" لإنشاء أول نسخة.
              </div>

              <div v-else class="overflow-x-auto">
                <table class="w-full text-right text-xs">
                  <thead class="rule-card border-b border-subtle muted-text">
                    <tr>
                      <th class="py-3 px-4 font-bold">اسم الملف</th>
                      <th class="py-3 px-4 font-bold">الحاوية</th>
                      <th class="py-3 px-4 font-bold">تاريخ الإنشاء</th>
                      <th class="py-3 px-4 font-bold">الحجم</th>
                      <th class="py-3 px-4 font-bold text-center">الإجراءات</th>
                    </tr>
                  </thead>
                  <tbody class="divide-y divide-subtle">
                    <tr v-for="(b, idx) in backups" :key="b.fullPath" class="log-row transition">
                      <td class="py-3.5 px-4 font-mono font-bold text-main" dir="ltr">
                        {{ b.filename }}
                        <span v-if="idx === 0" class="mr-2 px-1.5 py-0.5 rounded text-[9px] badge-success">الأحدث</span>
                      </td>
                      <td class="py-3.5 px-4 font-mono accent-blue">{{ b.containerName }}</td>
                      <td class="py-3.5 px-4 font-mono muted-text" dir="ltr">{{ b.modifiedAt }}</td>
                      <td class="py-3.5 px-4 font-mono">{{ formatBytes(b.sizeBytes) }}</td>
                      <td class="py-3.5 px-4">
                        <div class="flex items-center justify-center gap-2">
                          <button
                            type="button"
                            class="steam-btn-green px-3 py-1.5 rounded text-[11px] font-black text-white transition"
                            @click="restoreTarget = b"
                          >
                            ↑ استيراد للحاوية
                          </button>
                          <button
                            type="button"
                            class="px-2.5 py-1.5 rounded text-[11px] font-bold bg-rose-500/15 text-rose-500 hover:bg-rose-500 hover:text-white transition"
                            @click="deleteBackup(b)"
                          >
                            حذف
                          </button>
                        </div>
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </div>
          </div>

          <!-- TAB 4: LOGS -->
          <div v-else class="space-y-5">
            <div class="flex items-center justify-between pb-3 border-b border-subtle">
              <div>
                <h2 class="text-2xl font-black text-main tracking-wide">سجل الأحداث والعمليات</h2>
                <p class="text-xs muted-text mt-1">مراقبة محاولات الاستعادة التلقائية والمهام المجدولة ومخرجات الأوامر</p>
              </div>
              <button
                type="button"
                class="steam-btn-secondary px-4 py-2 rounded text-xs font-bold transition"
                @click="refreshLogs"
              >
                تحديث السجل
              </button>
            </div>

            <div v-if="logs.length === 0" class="steam-box rounded-lg p-12 text-center text-xs muted-text">
              لم يتم تسجيل أي عمليات بعد. النظام يعمل بشكل طبيعي.
            </div>

            <div v-else class="grid grid-cols-1 lg:grid-cols-12 gap-5">
              <div class="lg:col-span-5 steam-box rounded-lg p-3 divide-y divide-subtle max-h-[500px] overflow-y-auto">
                <div
                  v-for="ev in logs"
                  :key="ev.id"
                  class="log-row p-3 rounded cursor-pointer transition text-xs space-y-1.5"
                  :class="selectedEventId === ev.id ? 'log-active' : ''"
                  @click="selectLog(ev.id)"
                >
                  <div class="flex items-center justify-between gap-2">
                    <span class="font-bold text-main">{{ ev.triggerType }} ({{ ev.eventType }})</span>
                    <span
                      class="px-2 py-0.5 rounded text-[10px] font-bold shrink-0"
                      :class="ev.status === 'succeeded' ? 'badge-success' : 'badge-error'"
                    >
                      {{ ev.status }}
                    </span>
                  </div>
                  <div v-if="getLogRuleName(ev) || getLogErrorCode(ev)" class="flex flex-wrap items-center gap-1.5">
                    <span v-if="getLogRuleName(ev)" class="rule-badge px-2 py-0.5 rounded text-[10px] font-bold">
                      القاعدة: {{ getLogRuleName(ev) }}
                    </span>
                    <span v-if="getLogErrorCode(ev)" class="badge-error px-2 py-0.5 rounded text-[10px] font-mono font-bold" dir="ltr">
                      رمز الخطأ: {{ getLogErrorCode(ev) }}
                    </span>
                  </div>
                  <div class="text-[11px] muted-text truncate">{{ ev.triggerDetails }}</div>
                  <div class="text-[11px] font-mono muted-text" dir="ltr">{{ ev.startedAt }}</div>
                </div>
              </div>

              <div class="lg:col-span-7 steam-box rounded-lg p-4 space-y-4 max-h-[500px] overflow-y-auto">
                <div class="text-xs font-bold text-main border-b border-subtle pb-2 space-y-2">
                  <div class="flex justify-between">
                    <span>مخرجات الأوامر المنفذة</span>
                    <span v-if="selectedEventId" class="font-mono accent-blue">حدث #{{ selectedEventId }}</span>
                  </div>
                  <div v-if="selectedEvent && (getLogRuleName(selectedEvent) || getLogErrorCode(selectedEvent))" class="flex flex-wrap items-center gap-2">
                    <span v-if="getLogRuleName(selectedEvent)" class="rule-badge px-2 py-0.5 rounded text-[11px] font-bold">
                      القاعدة المطبّقة: {{ getLogRuleName(selectedEvent) }}
                    </span>
                    <span v-if="getLogErrorCode(selectedEvent)" class="badge-error px-2 py-0.5 rounded text-[11px] font-mono font-bold" dir="ltr">
                      رمز الخطأ: {{ getLogErrorCode(selectedEvent) }}
                    </span>
                  </div>
                </div>

                <div v-if="executions.length === 0" class="text-xs muted-text py-8 text-center">
                  اختر حدثاً من القائمة الجانبية لعرض المخرجات.
                </div>

                <div
                  v-for="ex in executions"
                  :key="ex.id"
                  class="terminal-box rounded p-3 text-xs font-mono space-y-2 border border-subtle"
                  dir="ltr"
                >
                  <div class="terminal-cmd font-bold">$ {{ ex.executable }} {{ ex.arguments }}</div>
                  <div class="text-[11px] muted-text">
                    status: <span class="text-main">{{ ex.status }}</span> | exit: {{ ex.exitCode }} | {{ ex.durationMs }}ms
                  </div>
                  <pre v-if="ex.stdout" class="terminal-output p-2.5 rounded overflow-x-auto text-[11px]">{{ ex.stdout }}</pre>
                  <pre v-if="ex.stderr" class="terminal-error p-2.5 rounded overflow-x-auto text-[11px]">{{ ex.stderr }}</pre>
                </div>
              </div>
            </div>
          </div>
        </div>
      </main>
    </div>

    <!-- Restore Confirmation Modal -->
    <div v-if="restoreTarget" class="fixed inset-0 bg-black/60 backdrop-blur-sm z-50 flex items-center justify-center p-4">
      <div class="steam-box rounded-xl max-w-md w-full p-6 space-y-4 shadow-2xl">
        <div class="flex items-center justify-between pb-3 border-b border-subtle">
          <h3 class="text-base font-black text-amber-500">تأكيد استيراد ورفع النسخة للحاوية</h3>
          <button type="button" class="muted-text hover:text-rose-500" @click="restoreTarget = null">✕</button>
        </div>
        <p class="text-xs leading-relaxed text-main">
          سيتم رفع الملف <span class="font-mono font-bold accent-blue" dir="ltr">{{ restoreTarget.filename }}</span>
          واستيراده إلى الحاوية <span class="font-mono font-bold text-emerald-500">{{ restoreTarget.containerName }}</span>.
        </p>
        <div class="space-y-1.5">
          <label class="block text-xs font-bold text-main">اسم قاعدة البيانات داخل الحاوية</label>
          <input v-model="restoreDbName" type="text" dir="ltr" class="steam-input w-full rounded px-3 py-2 text-xs font-mono" />
        </div>
        <div class="flex justify-end gap-2 pt-2">
          <button type="button" class="steam-btn-secondary px-4 py-2 rounded text-xs font-bold" @click="restoreTarget = null">
            إلغاء
          </button>
          <button
            type="button"
            :disabled="isRestoring"
            class="steam-btn-green px-5 py-2 rounded text-xs font-black text-white disabled:opacity-50"
            @click="confirmImportBackup"
          >
            {{ isRestoring ? 'جارٍ الاستيراد...' : 'تأكيد الاستيراد الآن' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.steam-client {
  transition: background-color 0.25s ease, color 0.25s ease;
}

.dark-theme {
  --bg-client: #171d25;
  --bg-topbar: #171a21;
  --bg-sidebar: #12161c;
  --bg-main: #171d25;
  --bg-box: #1b2838;
  --bg-card: #212b36;
  --bg-input: #0e141b;
  --bg-terminal: #0e141b;
  --border-color: #2e3c4d;
  --text-main: #c6d4df;
  --text-title: #ffffff;
  --text-muted: #8091a2;
  --accent-blue: #66c0f4;
  --accent-green: #5c7e10;
  --cmd-color: #a4d007;
}

.light-theme {
  --bg-client: #f1f5f9;
  --bg-topbar: #ffffff;
  --bg-sidebar: #f8fafc;
  --bg-main: #f1f5f9;
  --bg-box: #ffffff;
  --bg-card: #f8fafc;
  --bg-input: #ffffff;
  --bg-terminal: #0f172a;
  --border-color: #e2e8f0;
  --text-main: #334155;
  --text-title: #0f172a;
  --text-muted: #64748b;
  --accent-blue: #0284c7;
  --accent-green: #16a34a;
  --cmd-color: #4ade80;
}

.steam-top-bar {
  background: var(--bg-topbar);
  border-bottom: 1px solid var(--border-color);
}
.title-text { color: var(--text-title); }
.muted-text { color: var(--text-muted); }
.text-main { color: var(--text-main); }
.accent-blue { color: var(--accent-blue); }

.steam-sidebar {
  background: var(--bg-sidebar);
  border-left: 1px solid var(--border-color);
}
.profile-badge, .sidebar-status {
  background: var(--bg-card);
  border: 1px solid var(--border-color);
}

.nav-idle { color: var(--text-muted); }
.nav-idle:hover {
  background: var(--bg-card);
  color: var(--text-title);
}
.nav-active {
  background: var(--bg-card);
  color: var(--accent-blue);
  border-right: 3px solid var(--accent-blue);
}

.steam-main { background: var(--bg-main); }
.steam-box {
  background: var(--bg-box);
  border: 1px solid var(--border-color);
}
.rule-card { background: var(--bg-card); }
.step-item { background: var(--bg-input); }
.border-subtle { border-color: var(--border-color); }

.steam-input {
  background-color: var(--bg-input) !important;
  border: 1px solid var(--border-color);
  color: var(--text-main) !important;
}
.dark-theme .steam-input {
  color-scheme: dark;
  background-color: #0e141b !important;
  color: #c6d4df !important;
}
.light-theme .steam-input {
  color-scheme: light;
  background-color: #ffffff !important;
  color: #334155 !important;
}
.steam-input:focus { border-color: var(--accent-blue); }

.steam-editor {
  background-color: #0a0f14;
  border-color: var(--border-color);
  color: #a4d007;
}
.light-theme .steam-editor {
  background-color: #0f172a;
  color: #4ade80;
}

.steam-select {
  appearance: none;
  -webkit-appearance: none;
  -moz-appearance: none;
  background-image: url("data:image/svg+xml;charset=UTF-8,%3csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%2366c0f4' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'%3e%3cpolyline points='6 9 12 15 18 9'%3e%3c/polyline%3e%3c/svg%3e");
  background-repeat: no-repeat;
  background-position: left 0.75rem center;
  background-size: 1rem;
  padding-left: 2.25rem !important;
  cursor: pointer;
}
.light-theme .steam-select {
  background-image: url("data:image/svg+xml;charset=UTF-8,%3csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 24 24' fill='none' stroke='%230284c7' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'%3e%3cpolyline points='6 9 12 15 18 9'%3e%3c/polyline%3e%3c/svg%3e");
}
.steam-select option {
  background-color: var(--bg-card) !important;
  color: var(--text-main) !important;
  padding: 6px;
}

.cmd-text { color: var(--cmd-color); }
.rule-badge {
  background: rgba(102, 192, 244, 0.15);
  color: var(--accent-blue);
  border: 1px solid rgba(102, 192, 244, 0.3);
}

.steam-btn-primary {
  background: linear-gradient(90deg, #47bfff 0%, #1a9fff 100%);
  box-shadow: 0 0 12px rgba(71, 191, 255, 0.25);
}
.steam-btn-primary:hover {
  background: linear-gradient(90deg, #66c7ff 0%, #38a9ff 100%);
}
.steam-btn-green {
  background: linear-gradient(90deg, #5c7e10 0%, #75a017 100%);
  box-shadow: 0 0 10px rgba(117, 160, 23, 0.25);
}
.steam-btn-green:hover {
  background: linear-gradient(90deg, #6c9313 0%, #8bc01b 100%);
}
.steam-btn-secondary {
  background: var(--bg-card);
  border: 1px solid var(--border-color);
  color: var(--text-main);
}
.steam-btn-secondary:hover {
  border-color: var(--accent-blue);
  color: var(--accent-blue);
}

.theme-switch-container { background: var(--bg-card); }
.theme-pill-idle { color: var(--text-muted); }
.theme-pill-idle:hover { color: var(--text-title); }
.theme-pill-active {
  background: var(--bg-box);
  color: var(--accent-blue);
  box-shadow: 0 1px 3px rgba(0, 0, 0, 0.2);
}

.feedback-ok {
  background: rgba(34, 197, 94, 0.15);
  color: #16a34a;
  border: 1px solid rgba(34, 197, 94, 0.3);
}
.feedback-err {
  background: rgba(239, 68, 68, 0.15);
  color: #ef4444;
  border: 1px solid rgba(239, 68, 68, 0.3);
}

.terminal-box { background: var(--bg-terminal); }
.terminal-cmd { color: #4ade80; }
.terminal-output {
  background: rgba(0, 0, 0, 0.35);
  color: #93c5fd;
  border: 1px solid rgba(255, 255, 255, 0.08);
}
.terminal-error {
  background: rgba(153, 27, 27, 0.35);
  color: #fca5a5;
  border: 1px solid rgba(239, 68, 68, 0.3);
}

.badge-success {
  background: rgba(34, 197, 94, 0.15);
  color: #16a34a;
  border: 1px solid rgba(34, 197, 94, 0.3);
}
.badge-error {
  background: rgba(239, 68, 68, 0.15);
  color: #ef4444;
  border: 1px solid rgba(239, 68, 68, 0.3);
}
.log-row:hover { background: var(--bg-card); }
.log-active {
  background: var(--bg-card);
  border-right: 3px solid var(--accent-blue);
}
</style>
