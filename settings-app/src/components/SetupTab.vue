<script setup lang="ts">
import { ref } from 'vue';
import type { SimpleRuleForm } from '../types';

const targetUrl = defineModel<string>('targetUrl', { required: true });
const startupTimeoutSeconds = defineModel<number>('startupTimeoutSeconds', { required: true });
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

function addRule() {
  rules.value.push({
    errorKind: 'http_status',
    httpCodesText: '500, 502, 503',
    steps: [{ commandText: 'docker restart app_container', waitSeconds: 3 }],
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
  <div class="space-y-8">
    <div class="flex flex-wrap items-end justify-between gap-4 border-b border-hairline pb-5">
      <div class="space-y-1">
        <div class="text-xs font-numeral text-accent">01 // CONFIGURATION</div>
        <h1 class="text-2xl sm:text-3xl font-black tracking-tight">الربط واستعادة الخدمات</h1>
        <p class="text-xs text-muted">تحديد رابط الخادم وقواعد الإنعاش التلقائي عند تعطل الخدمات</p>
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

    <section class="mirage-card p-6 space-y-5">
      <div class="flex items-center justify-between border-b border-hairline pb-3">
        <h2 class="text-sm font-bold flex items-center gap-2">
          <span class="h-2 w-2 bg-[hsl(var(--primary))]"></span>
          <span>الهدف الأساسي للمنظومة</span>
        </h2>
        <span class="text-xs font-numeral text-muted">TARGET CONFIG</span>
      </div>

      <div class="grid grid-cols-1 md:grid-cols-4 gap-5">
        <div class="md:col-span-3 space-y-2">
          <label class="block text-xs font-bold">رابط المنظومة (URL)</label>
          <input
            v-model="targetUrl"
            type="url"
            dir="ltr"
            placeholder="http://127.0.0.1:8000"
            class="mirage-input w-full font-mono"
          />
          <p class="text-[11px] text-muted">الرابط المحلي الذي يستضيف التطبيق المستهدف</p>
        </div>

        <div class="space-y-2">
          <label class="block text-xs font-bold">مهلة الفحص (ثوانٍ)</label>
          <input
            v-model.number="startupTimeoutSeconds"
            type="number"
            min="1"
            max="120"
            class="mirage-input w-full font-numeral text-center"
          />
        </div>
      </div>
    </section>

    <section class="mirage-card p-6 space-y-5">
      <div class="flex items-center justify-between border-b border-hairline pb-3">
        <div>
          <h2 class="text-sm font-bold flex items-center gap-2">
            <span class="h-2 w-2 bg-[hsl(var(--accent))]"></span>
            <span>قواعد وأوامر الإنعاش التلقائي</span>
          </h2>
          <p class="text-[11px] text-muted mt-0.5">عند رصد الخطأ يتم تشغيل الأوامر بالترتيب</p>
        </div>
        <button type="button" class="btn-outline text-xs py-1.5 px-3" @click="addRule">
          + إضافة قاعدة
        </button>
      </div>

      <div class="space-y-4">
        <div v-for="(rule, rIdx) in rules" :key="rIdx" class="mirage-panel p-5 space-y-4">
          <div class="flex flex-wrap items-center justify-between gap-3 border-b border-hairline pb-3">
            <div class="flex items-center gap-3 flex-1 min-w-[260px]">
              <span class="font-numeral text-xs text-primary font-bold">
                RULE #{{ String(rIdx + 1).padStart(2, '0') }}
              </span>
              <select v-model="rule.errorKind" class="mirage-input flex-1 font-bold">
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

            <button
              v-if="rules.length > 1"
              type="button"
              class="btn-danger-ghost"
              @click="removeRule(rIdx)"
            >
              حذف القاعدة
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
                placeholder="docker restart app_container"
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
  </div>
</template>
