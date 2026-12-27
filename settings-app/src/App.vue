<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import companyLogo from './assets/logo.ico';
import SetupTab from './components/SetupTab.vue';
import CronListTab from './components/CronListTab.vue';
import CronDetailTab from './components/CronDetailTab.vue';
import BackupsTab from './components/BackupsTab.vue';
import LogsTab from './components/LogsTab.vue';
import type {
  BackupFile,
  CommandExecution,
  CommandStepForm,
  CronJob,
  CronRunResult,
  FeedbackMessage,
  LogEvent,
  ServiceEndpointForm,
  SimpleErrorKind,
  SimpleRuleForm,
  Tab,
} from './types';

const osLabel = navigator.userAgent.includes('Windows') ? 'Windows x64' : 'Linux x64';

const activeTab = ref<Tab>('setup');
const isDarkMode = ref(true);
const configDir = ref('');
const feedback = ref<FeedbackMessage | null>(null);
const isSaving = ref(false);

const targetUrl = ref('http://127.0.0.1:8000');
const startupTimeoutSeconds = ref(60);
const services = ref<ServiceEndpointForm[]>([
  {
    id: 'main-app',
    name: 'الخدمة الأساسية',
    url: 'http://127.0.0.1:8000',
    required: true,
    timeoutSeconds: 5,
    startCommand: '',
    restartCommand: '',
    stopCommand: '',
  },
]);
const rules = ref<SimpleRuleForm[]>([
  {
    serviceId: 'main-app',
    errorKind: 'connection_refused',
    httpCodesText: '500',
    steps: [{ commandText: 'docker restart app_container', waitSeconds: 3 }],
  },
]);

const logs = ref<LogEvent[]>([]);
const ruleMetaById = ref<Record<string, { name: string; statusCodes: number[] }>>({});
const selectedEventId = ref<number | null>(null);
const executions = ref<CommandExecution[]>([]);

const cronJobs = ref<CronJob[]>([]);
const editingJob = ref<CronJob | null>(null);
const isRunningCron = ref(false);
const lastCronRunOutput = ref<CronRunResult | null>(null);

const backups = ref<BackupFile[]>([]);
const isRestoring = ref(false);

const defaultBackupContainer = computed(
  () =>
    cronJobs.value.find((j) => j.kind === 'backup' && j.containerName?.trim())?.containerName?.trim() ||
    'db_container'
);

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
  return { executable, args: parts.slice(1) };
}

function commandToText(cmdObj: any): string {
  if (!cmdObj) return '';
  const platform = cmdObj.platform_commands?.linux || cmdObj.platform_commands?.windows || cmdObj;
  const exe = typeof platform?.executable === 'string' ? platform.executable.replace(/\.exe$/i, '') : '';
  const args = Array.isArray(platform?.args) ? platform.args : [];
  return [exe, ...args].filter(Boolean).join(' ');
}

function textToPlatformCommand(cmdLine: string, timeoutSeconds = 60): Record<string, unknown> | null {
  const parsed = parseCommandLine(cmdLine);
  if (!parsed) return null;
  const winExe = parsed.executable;
  const linuxExe = winExe.replace(/\.exe$/i, '');
  return {
    platform_commands: {
      windows: { executable: winExe, args: parsed.args, timeout_seconds: timeoutSeconds },
      linux: { executable: linuxExe, args: parsed.args, timeout_seconds: timeoutSeconds },
    },
  };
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
      startupTimeoutSeconds.value = Number(parsedApp.application.startup_timeout_seconds) || 60;
    }

    const parsedServices = JSON.parse(bundle.servicesJson);
    if (Array.isArray(parsedServices.services) && parsedServices.services.length > 0) {
      services.value = parsedServices.services.map((s: any): ServiceEndpointForm => ({
        id: String(s.id || 'service'),
        name: String(s.name || s.id || 'خدمة'),
        url: String(s.check?.url || 'http://127.0.0.1:8000'),
        required: s.required !== false,
        timeoutSeconds: Number(s.check?.timeout_seconds) || 5,
        startCommand: commandToText(s.commands?.start),
        restartCommand: commandToText(s.commands?.restart),
        stopCommand: commandToText(s.commands?.stop),
      }));
    }

    const defaultServiceId = services.value[0]?.id || 'main-app';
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
        const serviceId =
          typeof tr.service_id === 'string' && tr.service_id.trim()
            ? tr.service_id.trim()
            : defaultServiceId;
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
            const cmdText = commandToText(act);
            const nextAct = actions[i + 1];
            const waitSeconds = nextAct?.type === 'wait' ? Number(nextAct.seconds) || 3 : 3;
            steps.push({ commandText: cmdText, waitSeconds });
          }
        }

        if (steps.length === 0) {
          steps.push({ commandText: 'docker restart app_container', waitSeconds: 3 });
        }

        return { serviceId, errorKind, httpCodesText, steps };
      });
    }
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل قراءة ملفات الإعدادات: ${String(err)}` };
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
      services: services.value.map((svc, idx) => {
        const cleanSvcId = svc.id.trim() || `service-${idx + 1}`;
        const cleanSvcUrl = svc.url.trim() || cleanUrl;
        return {
          id: cleanSvcId,
          name: svc.name.trim() || cleanSvcId,
          required: Boolean(svc.required),
          check: {
            type: 'http',
            url: cleanSvcUrl,
            expected_status: [200, 301, 302],
            timeout_seconds: Number(svc.timeoutSeconds) || 5,
          },
          commands: {
            start: textToPlatformCommand(svc.startCommand, 60),
            stop: textToPlatformCommand(svc.stopCommand, 30),
            restart: textToPlatformCommand(svc.restartCommand, 45),
          },
        };
      }),
    };

    const generatedRules = rules.value.map((rule, idx) => {
      const targetSvcId = rule.serviceId?.trim() || services.value[0]?.id || 'main-app';
      let trigger: Record<string, unknown>;
      if (rule.errorKind === 'http_status') {
        const codes = rule.httpCodesText
          .split(',')
          .map((n) => Number(n.trim()))
          .filter((n) => !Number.isNaN(n) && n >= 100 && n <= 599);
        trigger = {
          type: 'http_status',
          service_id: targetSvcId,
          status_codes: codes.length ? codes : [500],
        };
      } else if (rule.errorKind === 'timeout') {
        trigger = { type: 'service_status', service_id: targetSvcId, value: 'timeout' };
      } else {
        trigger = { type: 'connection_refused', service_id: targetSvcId };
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
          actions.push({ type: 'wait', seconds: Number(step.waitSeconds) });
        }
      });

      actions.push({ type: 'reload_application', enabled: true });

      return {
        id: `auto-rule-${idx + 1}-${rule.errorKind}`,
        name: `إصلاح تلقائي: ${rule.errorKind}`,
        enabled: true,
        trigger,
        actions,
        retry: { max_attempts: 3, delay_seconds: 3 },
        cooldown_seconds: 30,
      };
    });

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
      content: JSON.stringify({ rules: generatedRules }, null, 2),
    });

    feedback.value = { type: 'ok', text: 'تم حفظ كافة الإعدادات بنجاح في ملفات النظام.' };
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل الحفظ: ${String(err)}` };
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
    feedback.value = { type: 'err', text: `فشل تصدير الإعدادات: ${String(err)}` };
  }
}

async function importSettingsFile(file: File) {
  feedback.value = null;
  try {
    const jsonContent = await file.text();
    const msg = await invoke<string>('import_settings_bundle', { jsonContent });
    await loadAll();
    await loadCronJobs();
    feedback.value = { type: 'ok', text: msg };
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل استيراد الإعدادات: ${String(err)}` };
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
    containerName: 'app_container',
    backupDir: null,
    maxBackups: 10,
    command: 'docker exec app_container php artisan optimize:clear',
    lastRunAt: null,
    lastScheduledAt: null,
    lastStatus: null,
  };
  lastCronRunOutput.value = null;
  activeTab.value = 'cron-detail';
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
    feedback.value = res.success
      ? { type: 'ok', text: `تم تنفيذ "${job.name}" لحظياً بنجاح في ${res.durationMs}ms.` }
      : {
          type: 'err',
          text: `فشل تنفيذ "${job.name}" (Exit: ${res.exitCode ?? 'N/A'}). راجع المخرجات.`,
        };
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

async function importBackup(payload: {
  backup: BackupFile;
  containerName: string;
  databaseName: string;
}) {
  isRestoring.value = true;
  feedback.value = null;
  try {
    const res = await invoke<CronRunResult>('import_backup_to_container', {
      fullPath: payload.backup.fullPath,
      containerName: payload.containerName,
      databaseName: payload.databaseName,
    });
    feedback.value = res.success
      ? {
          type: 'ok',
          text: `تم استيراد النسخة "${payload.backup.filename}" إلى الحاوية ${payload.containerName} بنجاح (${res.durationMs}ms).`,
        }
      : { type: 'err', text: `فشل الاستيراد: ${res.stderr || res.stdout}` };
  } catch (err) {
    feedback.value = { type: 'err', text: `خطأ في الاستيراد: ${String(err)}` };
  } finally {
    isRestoring.value = false;
  }
}

async function importExternalBackup(payload: {
  file: File;
  containerName: string;
  databaseName: string;
}) {
  isRestoring.value = true;
  feedback.value = null;
  try {
    const buffer = await payload.file.arrayBuffer();
    const bytes = Array.from(new Uint8Array(buffer));
    const res = await invoke<CronRunResult>('import_external_backup_bytes', {
      filename: payload.file.name,
      bytes,
      containerName: payload.containerName,
      databaseName: payload.databaseName,
    });
    if (res.success) {
      feedback.value = {
        type: 'ok',
        text: `تم رفع واستيراد "${payload.file.name}" إلى الحاوية ${payload.containerName} بنجاح (${res.durationMs}ms).`,
      };
      await refreshBackups();
    } else {
      feedback.value = { type: 'err', text: `فشل استيراد الملف: ${res.stderr || res.stdout}` };
    }
  } catch (err) {
    feedback.value = { type: 'err', text: `خطأ أثناء رفع الملف: ${String(err)}` };
  } finally {
    isRestoring.value = false;
  }
}

async function refreshLogs() {
  try {
    const raw = await invoke<LogEvent[]>('load_recent_logs', { limit: 40 });
    logs.value = raw;
    if (selectedEventId.value !== null && !raw.some((l) => l.id === selectedEventId.value)) {
      selectedEventId.value = null;
      executions.value = [];
    }
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل تحميل السجلات: ${String(err)}` };
  }
}

async function selectLog(eventId: number) {
  if (selectedEventId.value === eventId) {
    selectedEventId.value = null;
    executions.value = [];
    return;
  }
  selectedEventId.value = eventId;
  try {
    executions.value = await invoke<CommandExecution[]>('load_event_executions', { eventId });
  } catch {
    executions.value = [];
  }
}

async function clearAllLogs() {
  feedback.value = null;
  try {
    const msg = await invoke<string>('clear_all_logs');
    logs.value = [];
    selectedEventId.value = null;
    executions.value = [];
    feedback.value = { type: 'ok', text: msg };
  } catch (err) {
    feedback.value = { type: 'err', text: `فشل مسح السجل: ${String(err)}` };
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
    class="mirage-app flex min-h-screen flex-col select-none font-sans"
    :class="isDarkMode ? 'dark-theme' : 'light-theme'"
  >
    <!-- Frosted Glass Horizontal Header (64px) -->
    <header class="mirage-header sticky top-0 z-30">
      <div class="mirage-container h-full flex items-center justify-between gap-4">
        <div class="flex items-center gap-6 h-full min-w-0">
          <div class="flex items-center gap-2.5 shrink-0">
            <img :src="companyLogo" alt="Logo" class="h-8 w-8 object-contain" />
            <span class="text-sm font-bold whitespace-nowrap">إعدادات تقنية</span>
          </div>

          <span class="hidden md:block h-5 w-px bg-[hsl(var(--border))]"></span>

          <nav class="flex items-stretch h-full gap-1 overflow-x-auto">
            <button
              type="button"
              class="mirage-nav-link"
              :class="activeTab === 'setup' ? 'active' : ''"
              @click="activeTab = 'setup'"
            >
              <svg class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                <circle cx="12" cy="12" r="3"></circle>
                <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"></path>
              </svg>
              <span>الربط والاستعادة</span>
            </button>

            <button
              type="button"
              class="mirage-nav-link"
              :class="activeTab === 'cron' || activeTab === 'cron-detail' ? 'active' : ''"
              @click="activeTab = 'cron'; loadCronJobs()"
            >
              <svg class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                <circle cx="12" cy="12" r="10"></circle>
                <polyline points="12 6 12 12 16 14"></polyline>
              </svg>
              <span>المهام المجدولة</span>
            </button>

            <button
              type="button"
              class="mirage-nav-link"
              :class="activeTab === 'backups' ? 'active' : ''"
              @click="activeTab = 'backups'; refreshBackups()"
            >
              <svg class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                <ellipse cx="12" cy="5" rx="9" ry="3"></ellipse>
                <path d="M21 12c0 1.66-4 3-9 3s-9-1.34-9-3"></path>
                <path d="M3 5v14c0 1.66 4 3 9 3s9-1.34 9-3V5"></path>
              </svg>
              <span>النسخ الاحتياطي</span>
            </button>

            <button
              type="button"
              class="mirage-nav-link"
              :class="activeTab === 'logs' ? 'active' : ''"
              @click="activeTab = 'logs'; refreshLogs()"
            >
              <svg class="h-4 w-4" fill="none" stroke="currentColor" stroke-width="2" viewBox="0 0 24 24">
                <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"></path>
                <polyline points="14 2 14 8 20 8"></polyline>
              </svg>
              <span>سجل العمليات</span>
            </button>
          </nav>
        </div>

        <div class="flex items-center gap-3 shrink-0">
          <div class="flex items-center gap-1 border border-hairline p-0.5">
            <button
              type="button"
              class="theme-toggle-btn"
              :class="!isDarkMode ? 'active' : ''"
              @click="setTheme(false)"
            >
              فاتح
            </button>
            <button
              type="button"
              class="theme-toggle-btn"
              :class="isDarkMode ? 'active' : ''"
              @click="setTheme(true)"
            >
              داكن
            </button>
          </div>
          <span class="hidden lg:inline-block text-xs font-numeral text-muted">{{ osLabel }}</span>
        </div>
      </div>
    </header>

    <!-- Main Content -->
    <main class="mirage-container flex-1 py-8 space-y-6">
      <div
        v-if="feedback"
        class="flex items-center justify-between px-4 py-3 text-xs font-bold"
        :class="feedback.type === 'ok' ? 'feedback-ok' : 'feedback-err'"
      >
        <div class="flex items-center gap-2">
          <span>{{ feedback.type === 'ok' ? '✓' : '✕' }}</span>
          <span>{{ feedback.text }}</span>
        </div>
        <button class="bg-transparent border-0 text-inherit cursor-pointer opacity-80 hover:opacity-100" @click="feedback = null">✕</button>
      </div>

      <SetupTab
        v-if="activeTab === 'setup'"
        v-model:target-url="targetUrl"
        v-model:startup-timeout-seconds="startupTimeoutSeconds"
        v-model:services="services"
        v-model:rules="rules"
        :is-saving="isSaving"
        @save="saveAllConfigs"
        @export-settings="exportAllSettings"
        @import-settings="importSettingsFile"
      />

      <CronListTab
        v-else-if="activeTab === 'cron'"
        :cron-jobs="cronJobs"
        :is-running-cron="isRunningCron"
        :last-cron-run-output="lastCronRunOutput"
        @create="createNewCronJob"
        @open-detail="openJobDetail"
        @run-now="runCronNow"
      />

      <CronDetailTab
        v-else-if="activeTab === 'cron-detail' && editingJob"
        v-model="editingJob"
        :is-running-cron="isRunningCron"
        :last-cron-run-output="lastCronRunOutput"
        @back="activeTab = 'cron'"
        @save="saveEditingJob"
        @run-now="runCronNow"
        @delete="deleteCronJob"
      />

      <BackupsTab
        v-else-if="activeTab === 'backups'"
        :backups="backups"
        :default-container-name="defaultBackupContainer"
        :is-running-cron="isRunningCron"
        :is-restoring="isRestoring"
        @refresh="refreshBackups"
        @run-instant-backup="runInstantBackupNow"
        @delete-backup="deleteBackup"
        @import-backup="importBackup"
        @import-external="importExternalBackup"
      />

      <LogsTab
        v-else
        :logs="logs"
        :selected-event-id="selectedEventId"
        :executions="executions"
        :rule-meta-by-id="ruleMetaById"
        :cron-jobs="cronJobs"
        @refresh="refreshLogs"
        @select-log="selectLog"
        @clear-logs="clearAllLogs"
      />
    </main>

    <!-- Subtle Footer Status Strip -->
    <footer class="border-t border-hairline py-3">
      <div class="mirage-container flex flex-wrap items-center justify-between gap-2 text-[11px] text-muted">
        <span class="status-ink status-active">● المهام النشطة: {{ cronJobs.filter(j => j.enabled).length }}</span>
        <span class="font-mono truncate" dir="ltr">{{ configDir || '~/.config/desktop-application-host' }}</span>
      </div>
    </footer>
  </div>
</template>
