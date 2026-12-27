<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import type { ServiceEndpointForm, SimpleRuleForm } from '../types';

const targetUrl = defineModel<string>('targetUrl', { required: true });
const startupTimeoutSeconds = defineModel<number>('startupTimeoutSeconds', { required: true });
const services = defineModel<ServiceEndpointForm[]>('services', { required: true });
const rules = defineModel<SimpleRuleForm[]>('rules', { required: true });

defineProps<{
  isSaving: boolean;
}>();

const emit = defineEmits<{
  save: [];
  exportSettings: [];
  importSettings: [file: File];
}>();

const settingsImportInput = ref<HTMLInputElement | null>(null);
const activeServiceIdx = ref(0);

watch(
  () => services.value.length,
  (len) => {
    if (activeServiceIdx.value >= len) {
      activeServiceIdx.value = Math.max(0, len - 1);
    }
  }
);

const activeService = computed(() => services.value[activeServiceIdx.value] ?? null);
const isPrimaryTab = computed(() => activeServiceIdx.value === 0);

// Rules belonging ONLY to the currently open tab
const activeRulesWithIndex = computed(() => {
  const svcId = activeService.value?.id;
  if (!svcId) return [];
  return rules.value
    .map((rule, globalIndex) => ({ rule, globalIndex }))
    .filter((entry) => entry.rule.serviceId === svcId);
});

function addService(preset?: 'print' | 'ai') {
  if (preset === 'print') {
    const existing = services.value.findIndex(
      (s) => s.id === 'print-server' || s.id.startsWith('print-') || s.id.includes('print')
    );
    if (existing >= 0) {
      activeServiceIdx.value = existing;
      return;
    }
    services.value.push({
      id: 'print-server',
      name: 'خادم الطباعة',
      url: 'http://127.0.0.1:9124/health',
      required: true,
      timeoutSeconds: 5,
      startCommand: '',
      restartCommand: '',
      stopCommand: '',
    });
    activeServiceIdx.value = services.value.length - 1;
    return;
  }
  if (preset === 'ai') {
    const existing = services.value.findIndex(
      (s) => s.id === 'ai-assistant' || s.id.startsWith('ai-') || s.id.includes('assistant')
    );
    if (existing >= 0) {
      activeServiceIdx.value = existing;
      return;
    }
    services.value.push({
      id: 'ai-assistant',
      name: 'المساعد الذكي',
      url: 'http://127.0.0.1:8001/health',
      required: false,
      timeoutSeconds: 5,
      startCommand: '',
      restartCommand: '',
      stopCommand: '',
    });
    activeServiceIdx.value = services.value.length - 1;
    return;
  }
  services.value.push({
    id: `service-${services.value.length + 1}`,
    name: `خدمة ${services.value.length + 1}`,
    url: 'http://127.0.0.1:9000/health',
    required: false,
    timeoutSeconds: 5,
    startCommand: '',
    restartCommand: '',
    stopCommand: '',
  });
  activeServiceIdx.value = services.value.length - 1;
}

function removeService(idx: number) {
  if (idx === 0 || services.value.length <= 1) return;
  const removedId = services.value[idx].id;
  services.value.splice(idx, 1);
  rules.value = rules.value.filter((r) => r.serviceId !== removedId);
  activeServiceIdx.value = Math.max(0, Math.min(activeServiceIdx.value, services.value.length - 1));
}

function addRuleForActive() {
  const svc = activeService.value;
  const svcId = svc?.id || 'main-app';
  rules.value.push({
    serviceId: svcId,
    errorKind: 'connection_refused',
    httpCodesText: '500, 502, 503',
    steps: [{ commandText: svc?.restartCommand?.trim() || '', waitSeconds: 3 }],
  });
}

function placeholderFor(field: 'url' | 'start' | 'restart' | 'stop' | 'step'): string {
  const id = activeService.value?.id || '';
  if (id === 'ai-assistant' || id.startsWith('ai-') || id.includes('assistant')) {
    if (field === 'url') return 'http://127.0.0.1:8001/health';
    if (field === 'start') return 'docker start ai_assistant';
    if (field === 'restart') return 'docker restart ai_assistant';
    if (field === 'stop') return 'docker stop ai_assistant';
    return 'docker restart ai_assistant';
  }
  if (id === 'print-server' || id.startsWith('print-') || id.includes('print')) {
    if (field === 'url') return 'http://127.0.0.1:9124/health';
    if (field === 'start') return 'systemctl start print-server';
    if (field === 'restart') return 'systemctl restart print-server';
    if (field === 'stop') return 'systemctl stop print-server';
    return 'systemctl restart print-server';
  }
  if (field === 'url') return 'http://127.0.0.1:8000';
  if (field === 'start') return 'docker compose up -d';
  if (field === 'restart') return 'docker restart app_container';
  if (field === 'stop') return 'docker stop app_container';
  return 'docker restart app_container';
}

function removeRuleByGlobalIndex(globalIdx: number) {
  rules.value.splice(globalIdx, 1);
}

function addStep(rule: SimpleRuleForm) {
  rule.steps.push({ commandText: '', waitSeconds: 3 });
}

function removeStep(rule: SimpleRuleForm, idx: number) {
  if (rule.steps.length > 1) {
    rule.steps.splice(idx, 1);
  }
}

function onFileChange(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (file) {
    emit('importSettings', file);
  }
  input.value = '';
}
</script>

<template>
  <div class="space-y-6">
    <!-- Page Header -->
    <div class="flex flex-wrap items-end justify-between gap-4 border-b border-hairline pb-5">
      <div class="space-y-1">
        <div class="text-xs font-numeral text-accent">01 // CONFIGURATION</div>
        <h1 class="text-2xl sm:text-3xl font-black tracking-tight">الربط واستعادة الخدمات</h1>
        <p class="text-xs text-muted">اختر الخدمة لعرض وتعديل إعداداتها وقواعد الاستعادة الخاصة بها فقط</p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <button type="button" class="btn-outline text-xs" @click="emit('exportSettings')">
          ↓ تصدير الإعدادات
        </button>
        <button type="button" class="btn-outline text-xs" @click="settingsImportInput?.click()">
          ↑ استيراد إعدادات
        </button>
        <input
          ref="settingsImportInput"
          type="file"
          accept=".json"
          class="hidden"
          @change="onFileChange"
        />
        <button :disabled="isSaving" class="btn-primary text-xs" @click="emit('save')">
          <span>{{ isSaving ? 'جارٍ الحفظ...' : '✓ حفظ الإعدادات' }}</span>
        </button>
      </div>
    </div>

    <!-- Single Top-Level Tabs Bar (Primary + Print + AI + Custom) -->
    <div class="flex flex-wrap items-center justify-between gap-3 border-b border-hairline">
      <div class="flex items-stretch gap-1 overflow-x-auto">
        <button
          v-for="(svc, idx) in services"
          :key="idx"
          type="button"
          class="relative px-4 py-3 text-xs whitespace-nowrap bg-transparent border-0 cursor-pointer transition flex items-center gap-2"
          :class="
            activeServiceIdx === idx
              ? 'font-bold text-[hsl(var(--foreground))]'
              : 'font-medium text-muted hover:text-[hsl(var(--foreground))]'
          "
          @click="activeServiceIdx = idx"
        >
          <span
            class="h-1.5 w-1.5"
            :class="idx === 0 ? 'bg-[hsl(var(--primary))]' : svc.required ? 'bg-[hsl(var(--status-active))]' : 'bg-[hsl(var(--accent))]'"
          ></span>
          <span>{{ idx === 0 ? 'المنظومة الأساسية' : (svc.name || svc.id) }}</span>
          <span
            v-if="activeServiceIdx === idx"
            aria-hidden="true"
            class="absolute inset-x-0 bottom-0 h-[2px] bg-[hsl(var(--primary))]"
          ></span>
        </button>
      </div>

      <div class="flex items-center gap-2 pb-2">
        <button type="button" class="btn-outline text-xs py-1 px-2.5" @click="addService('print')">
          + الطباعة
        </button>
        <button type="button" class="btn-outline text-xs py-1 px-2.5" @click="addService('ai')">
          + المساعد الذكي
        </button>
        <button type="button" class="btn-outline text-xs py-1 px-2.5" @click="addService()">
          + أخرى
        </button>
      </div>
    </div>

    <!-- ONLY THE ACTIVE TAB'S CONTENT -->
    <template v-if="activeService">
      <!-- Tab Settings Card -->
      <section :key="`svc-card-${activeServiceIdx}-${activeService.id}`" class="mirage-card p-6 space-y-5">
        <div class="flex flex-wrap items-center justify-between gap-3 border-b border-hairline pb-3">
          <div class="flex items-center gap-3">
            <span class="h-2 w-2" :class="isPrimaryTab ? 'bg-[hsl(var(--primary))]' : 'bg-[hsl(var(--accent))]'"></span>
            <h2 class="text-sm font-bold">
              {{ isPrimaryTab ? 'إعدادات المنظومة الأساسية' : (activeService.name || activeService.id) }}
            </h2>
            <label v-if="!isPrimaryTab" class="flex items-center gap-1.5 text-[11px] text-muted cursor-pointer mr-2">
              <input v-model="activeService.required" type="checkbox" class="accent-[hsl(var(--primary))] w-3.5 h-3.5" />
              <span>إلزامية للجاهزية</span>
            </label>
          </div>
          <button
            v-if="!isPrimaryTab"
            type="button"
            class="btn-danger-ghost"
            @click="removeService(activeServiceIdx)"
          >
            حذف الخدمة
          </button>
        </div>

        <!-- Primary Tab Fields -->
        <div v-if="isPrimaryTab" class="grid grid-cols-1 md:grid-cols-12 gap-4">
          <div class="md:col-span-6 space-y-1.5">
            <label class="block text-xs font-bold text-muted">رابط المنظومة (URL)</label>
            <input
              v-model="targetUrl"
              type="url"
              dir="ltr"
              placeholder="http://127.0.0.1:8000"
              class="mirage-input w-full font-mono"
              @input="activeService.url = targetUrl"
            />
          </div>
          <div class="md:col-span-3 space-y-1.5">
            <label class="block text-xs font-bold text-muted">المعرّف (ID)</label>
            <input v-model="activeService.id" type="text" dir="ltr" class="mirage-input w-full font-mono" />
          </div>
          <div class="md:col-span-3 space-y-1.5">
            <label class="block text-xs font-bold text-muted">مهلة التشغيل (ثوانٍ)</label>
            <input
              v-model.number="startupTimeoutSeconds"
              type="number"
              min="1"
              max="300"
              class="mirage-input w-full font-numeral text-center"
            />
          </div>
        </div>

        <!-- Other Service Tab Fields -->
        <div v-else class="grid grid-cols-1 md:grid-cols-12 gap-4">
          <div class="md:col-span-3 space-y-1.5">
            <label class="block text-xs font-bold text-muted">المعرّف (ID)</label>
            <input v-model="activeService.id" type="text" dir="ltr" class="mirage-input w-full font-mono" />
          </div>
          <div class="md:col-span-3 space-y-1.5">
            <label class="block text-xs font-bold text-muted">اسم الخدمة</label>
            <input v-model="activeService.name" type="text" class="mirage-input w-full" />
          </div>
          <div class="md:col-span-4 space-y-1.5">
            <label class="block text-xs font-bold text-muted">رابط الفحص والمنفذ (URL)</label>
            <input v-model="activeService.url" type="url" dir="ltr" :placeholder="placeholderFor('url')" class="mirage-input w-full font-mono" />
          </div>
          <div class="md:col-span-2 space-y-1.5">
            <label class="block text-xs font-bold text-muted">المهلة (ثوانٍ)</label>
            <input v-model.number="activeService.timeoutSeconds" type="number" min="1" max="60" class="mirage-input w-full font-numeral text-center" />
          </div>
        </div>

        <!-- Service Commands -->
        <div class="grid grid-cols-1 md:grid-cols-3 gap-4 pt-1">
          <div class="space-y-1.5">
            <label class="block text-xs font-bold text-muted">أمر التشغيل (Start)</label>
            <input
              v-model="activeService.startCommand"
              type="text"
              dir="ltr"
              :placeholder="placeholderFor('start')"
              class="mirage-input w-full font-mono text-[hsl(var(--status-info))]"
            />
          </div>
          <div class="space-y-1.5">
            <label class="block text-xs font-bold text-muted">أمر إعادة التشغيل (Restart)</label>
            <input
              v-model="activeService.restartCommand"
              type="text"
              dir="ltr"
              :placeholder="placeholderFor('restart')"
              class="mirage-input w-full font-mono text-[hsl(var(--status-info))]"
            />
          </div>
          <div class="space-y-1.5">
            <label class="block text-xs font-bold text-muted">أمر الإيقاف (Stop — اختياري)</label>
            <input
              v-model="activeService.stopCommand"
              type="text"
              dir="ltr"
              :placeholder="placeholderFor('stop')"
              class="mirage-input w-full font-mono text-[hsl(var(--status-info))]"
            />
          </div>
        </div>
      </section>

      <!-- Recovery Rules ONLY for Active Tab -->
      <section class="mirage-card p-6 space-y-4">
        <div class="flex items-center justify-between border-b border-hairline pb-3">
          <h2 class="text-sm font-bold">
            قواعد الاستعادة الخاصة بـ ({{ isPrimaryTab ? 'المنظومة الأساسية' : (activeService.name || activeService.id) }})
          </h2>
          <button type="button" class="btn-outline text-xs py-1.5 px-3" @click="addRuleForActive">
            + إضافة قاعدة
          </button>
        </div>

        <div v-if="activeRulesWithIndex.length === 0" class="py-8 text-center text-xs text-muted">
          لا توجد قواعد استعادة لهذه الخدمة حالياً.
        </div>

        <div v-else class="space-y-4">
          <div v-for="({ rule, globalIndex }, localIdx) in activeRulesWithIndex" :key="globalIndex" class="mirage-panel p-5 space-y-4">
            <div class="flex flex-wrap items-center justify-between gap-3 border-b border-hairline pb-3">
              <div class="flex flex-wrap items-center gap-3 flex-1 min-w-[260px]">
                <span class="font-numeral text-xs text-primary font-bold">
                  RULE #{{ String(localIdx + 1).padStart(2, '0') }}
                </span>
                <select v-model="rule.errorKind" class="mirage-input flex-1 font-bold min-w-[220px]">
                  <option value="connection_refused">توقف الخدمة / رفض الاتصال (Connection Refused)</option>
                  <option value="http_status">رمز استجابة ويب خاطئ (HTTP 500 / 502 / 503)</option>
                  <option value="timeout">تجاوز مهلة الاستجابة (Connection Timeout)</option>
                </select>
              </div>

              <input
                v-if="rule.errorKind === 'http_status'"
                v-model="rule.httpCodesText"
                dir="ltr"
                placeholder="500, 502, 503"
                class="mirage-input w-36 text-center font-numeral"
              />

              <button type="button" class="btn-danger-ghost" @click="removeRuleByGlobalIndex(globalIndex)">
                حذف
              </button>
            </div>

            <div class="space-y-2">
              <div class="flex items-center justify-between text-xs">
                <span class="font-bold text-muted">خطوات الإصلاح التسلسلية:</span>
                <button
                  type="button"
                  class="text-primary font-bold hover:underline bg-transparent border-0 cursor-pointer"
                  @click="addStep(rule)"
                >
                  + أمر إضافي
                </button>
              </div>

              <div
                v-for="(step, sIdx) in rule.steps"
                :key="sIdx"
                class="flex flex-wrap items-center gap-3 border border-hairline p-3"
              >
                <span class="font-numeral text-xs text-muted">{{ String(sIdx + 1).padStart(2, '0') }}</span>
                <input
                  v-model="step.commandText"
                  dir="ltr"
                  :placeholder="placeholderFor('step')"
                  class="mirage-input flex-1 font-mono text-[hsl(var(--status-info))]"
                />
                <div class="flex items-center gap-2 text-xs text-muted">
                  <span>انتظار:</span>
                  <input
                    v-model.number="step.waitSeconds"
                    type="number"
                    min="0"
                    class="mirage-input w-16 text-center font-numeral"
                  />
                  <span>ثوانٍ</span>
                </div>
                <button
                  v-if="rule.steps.length > 1"
                  type="button"
                  class="btn-danger-ghost py-1 px-2"
                  @click="removeStep(rule, sIdx)"
                >
                  ✕
                </button>
              </div>
            </div>
          </div>
        </div>
      </section>
    </template>
  </div>
</template>
