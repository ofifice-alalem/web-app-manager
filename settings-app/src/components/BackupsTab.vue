<script setup lang="ts">
import { computed, ref } from 'vue';
import { invoke } from '@tauri-apps/api/core';
import type { BackupFile } from '../types';

const props = defineProps<{
  backups: BackupFile[];
  defaultContainerName: string;
  isRunningCron: boolean;
  isRestoring: boolean;
}>();

const emit = defineEmits<{
  refresh: [];
  runInstantBackup: [];
  deleteBackup: [backup: BackupFile];
  importBackup: [payload: { backup: BackupFile; containerName: string; databaseName: string }];
  importExternal: [payload: { file: File; containerName: string; databaseName: string }];
}>();

const externalFileInput = ref<HTMLInputElement | null>(null);
const restoreTarget = ref<BackupFile | null>(null);
const restoreContainerName = ref('');
const restoreDbName = ref('');
const isDetectingDb = ref(false);

const externalContainerName = ref(props.defaultContainerName || 'db_container');
const externalDbName = ref('');
const showExternalModal = ref(false);
const pendingExternalFile = ref<File | null>(null);

async function autoDetectDbName(containerName: string): Promise<string> {
  if (!containerName.trim()) return '';
  isDetectingDb.value = true;
  try {
    const detected = await invoke<string | null>('detect_container_db_name', {
      containerName: containerName.trim(),
    });
    return detected?.trim() || '';
  } catch {
    return '';
  } finally {
    isDetectingDb.value = false;
  }
}

const totalBackupSizeMb = computed(() => {
  const total = props.backups.reduce((acc, b) => acc + b.sizeBytes, 0);
  return (total / (1024 * 1024)).toFixed(2);
});

const latestContainerBadge = computed(
  () => props.backups[0]?.containerName || props.defaultContainerName || 'db_container'
);

function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

async function openRestoreModal(b: BackupFile) {
  restoreTarget.value = b;
  const container = b.containerName || props.defaultContainerName || 'db_container';
  restoreContainerName.value = container;
  restoreDbName.value = '';
  const detected = await autoDetectDbName(container);
  if (restoreTarget.value?.fullPath === b.fullPath) {
    restoreDbName.value = detected;
  }
}

function confirmRestore() {
  if (!restoreTarget.value) return;
  emit('importBackup', {
    backup: restoreTarget.value,
    containerName: restoreContainerName.value.trim(),
    databaseName: restoreDbName.value.trim(),
  });
  restoreTarget.value = null;
}

async function onExternalFileSelected(event: Event) {
  const input = event.target as HTMLInputElement;
  const file = input.files?.[0];
  if (file) {
    pendingExternalFile.value = file;
    const container = props.defaultContainerName || 'db_container';
    externalContainerName.value = container;
    externalDbName.value = '';
    showExternalModal.value = true;
    const detected = await autoDetectDbName(container);
    if (showExternalModal.value && pendingExternalFile.value === file) {
      externalDbName.value = detected;
    }
  }
  input.value = '';
}

function confirmExternalImport() {
  if (!pendingExternalFile.value) return;
  emit('importExternal', {
    file: pendingExternalFile.value,
    containerName: externalContainerName.value.trim(),
    databaseName: externalDbName.value.trim(),
  });
  showExternalModal.value = false;
  pendingExternalFile.value = null;
}
</script>

<template>
  <div class="space-y-8">
    <div class="flex flex-wrap items-end justify-between gap-4 border-b border-hairline pb-5">
      <div class="space-y-1">
        <div class="text-xs font-numeral text-accent">03 // BACKUPS & RESTORE</div>
        <h1 class="text-2xl sm:text-3xl font-black tracking-tight">النسخ الاحتياطي واستعادة البيانات</h1>
        <p class="text-xs text-muted">عرض النسخ المحفوظة محلياً، أخذ نسخة فورية، أو استيراد ملف خارجي لأي حاوية</p>
      </div>

      <div class="flex flex-wrap items-center gap-2">
        <button type="button" :disabled="isRunningCron" class="btn-outline text-xs" @click="emit('runInstantBackup')">
          {{ isRunningCron ? 'جارٍ النسخ...' : '↓ أخذ نسخة الآن' }}
        </button>
        <button type="button" :disabled="isRestoring" class="btn-primary text-xs" @click="externalFileInput?.click()">
          ↑ استيراد ملف خارجي
        </button>
        <input
          ref="externalFileInput"
          type="file"
          accept=".sql,.gz"
          class="hidden"
          @change="onExternalFileSelected"
        />
      </div>
    </div>

    <div class="grid grid-cols-1 sm:grid-cols-3 gap-4">
      <div class="mirage-card p-5 flex items-center justify-between">
        <div>
          <div class="text-xs text-muted">عدد النسخ المتوفرة</div>
          <div class="text-3xl font-numeral font-bold mt-1">{{ String(backups.length).padStart(2, '0') }}</div>
        </div>
        <span class="status-ink status-active">● تدوير تلقائي</span>
      </div>
      <div class="mirage-card p-5 flex items-center justify-between">
        <div>
          <div class="text-xs text-muted">أحدث نسخة محفوظة</div>
          <div class="text-sm font-numeral font-bold text-accent mt-2" dir="ltr">
            {{ backups[0]?.modifiedAt || 'لا توجد نسخ' }}
          </div>
        </div>
        <span class="font-mono text-xs text-muted">{{ latestContainerBadge }}</span>
      </div>
      <div class="mirage-card p-5 flex items-center justify-between">
        <div>
          <div class="text-xs text-muted">إجمالي حجم النسخ</div>
          <div class="text-3xl font-numeral font-bold mt-1">
            {{ totalBackupSizeMb }} <span class="text-sm text-muted">MB</span>
          </div>
        </div>
        <span class="font-mono text-xs text-muted">.sql / .gz</span>
      </div>
    </div>

    <div class="mirage-table-wrap">
      <div class="flex items-center justify-between pb-3 mb-1">
        <span class="text-xs font-bold text-muted">سجل النسخ المحفوظة محلياً</span>
        <button type="button" class="btn-outline py-1 px-3 text-xs" @click="emit('refresh')">تحديث</button>
      </div>

      <div v-if="backups.length === 0" class="p-10 text-center text-xs text-muted">
        لا توجد ملفات نسخ احتياطي في المجلد حالياً. اضغط "أخذ نسخة الآن" لإنشاء أول نسخة.
      </div>

      <table v-else class="mirage-table">
        <thead>
          <tr>
            <th>اسم الملف</th>
            <th>الحاوية</th>
            <th>تاريخ الإنشاء</th>
            <th>الحجم</th>
            <th>الحالة</th>
            <th>الإجراءات</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="(b, idx) in backups" :key="b.fullPath">
            <td class="font-mono font-bold text-xs" dir="ltr">{{ b.filename }}</td>
            <td class="font-mono text-accent text-xs">{{ b.containerName }}</td>
            <td class="font-numeral text-muted text-xs" dir="ltr">{{ b.modifiedAt }}</td>
            <td class="font-numeral text-xs">{{ formatBytes(b.sizeBytes) }}</td>
            <td>
              <span class="status-ink" :class="idx === 0 ? 'status-active' : 'status-info'">
                {{ idx === 0 ? '● الأحدث' : '● محفوظ' }}
              </span>
            </td>
            <td>
              <div class="flex items-center gap-2">
                <button
                  type="button"
                  :class="idx === 0 ? 'btn-primary' : 'btn-outline'"
                  class="py-1 px-3 text-xs"
                  @click="openRestoreModal(b)"
                >
                  ↑ استيراد
                </button>
                <button type="button" class="btn-danger-ghost py-1 px-2.5" @click="emit('deleteBackup', b)">
                  حذف
                </button>
              </div>
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <!-- Restore Modal -->
    <div v-if="restoreTarget" class="fixed inset-0 bg-black/60 backdrop-blur-[2px] z-50 flex items-center justify-center p-4">
      <div class="mirage-modal max-w-md w-full p-6 space-y-5">
        <div class="flex items-center justify-between border-b border-hairline pb-3">
          <h3 class="text-base font-black text-[hsl(var(--status-warning))]">تأكيد استيراد النسخة للحاوية</h3>
          <button type="button" class="text-muted hover:text-primary bg-transparent border-0 cursor-pointer" @click="restoreTarget = null">✕</button>
        </div>
        <p class="text-xs text-muted leading-relaxed">
          الملف: <span class="font-mono font-bold text-accent" dir="ltr">{{ restoreTarget.filename }}</span>
        </p>
        <div class="space-y-3">
          <div class="space-y-1.5">
            <label class="block text-xs font-bold">اسم الحاوية المستهدفة</label>
            <input v-model="restoreContainerName" type="text" dir="ltr" class="mirage-input w-full font-mono" />
          </div>
          <div class="space-y-1.5">
            <label class="block text-xs font-bold">
              اسم قاعدة البيانات
              <span v-if="isDetectingDb" class="text-[11px] font-normal text-accent mr-1">(جارٍ القراءة من الحاوية...)</span>
            </label>
            <input v-model="restoreDbName" type="text" dir="ltr" placeholder="مثال: perfumes" class="mirage-input w-full font-mono" />
          </div>
        </div>
        <div class="flex justify-end gap-2 pt-2">
          <button type="button" class="btn-outline text-xs" @click="restoreTarget = null">إلغاء</button>
          <button type="button" :disabled="isRestoring" class="btn-primary text-xs" @click="confirmRestore">
            {{ isRestoring ? 'جارٍ الاستيراد...' : 'تأكيد الاستيراد الآن' }}
          </button>
        </div>
      </div>
    </div>

    <!-- External Import Modal -->
    <div v-if="showExternalModal && pendingExternalFile" class="fixed inset-0 bg-black/60 backdrop-blur-[2px] z-50 flex items-center justify-center p-4">
      <div class="mirage-modal max-w-md w-full p-6 space-y-5">
        <div class="flex items-center justify-between border-b border-hairline pb-3">
          <h3 class="text-base font-black text-[hsl(var(--status-warning))]">استيراد ملف خارجي إلى الحاوية</h3>
          <button type="button" class="text-muted hover:text-primary bg-transparent border-0 cursor-pointer" @click="showExternalModal = false">✕</button>
        </div>
        <p class="text-xs text-muted">
          الملف المختار: <span class="font-mono font-bold text-accent" dir="ltr">{{ pendingExternalFile.name }}</span>
        </p>
        <div class="space-y-3">
          <div class="space-y-1.5">
            <label class="block text-xs font-bold">اسم الحاوية المستهدفة</label>
            <input v-model="externalContainerName" type="text" dir="ltr" class="mirage-input w-full font-mono" />
          </div>
          <div class="space-y-1.5">
            <label class="block text-xs font-bold">
              اسم قاعدة البيانات
              <span v-if="isDetectingDb" class="text-[11px] font-normal text-accent mr-1">(جارٍ القراءة من الحاوية...)</span>
            </label>
            <input v-model="externalDbName" type="text" dir="ltr" placeholder="مثال: perfumes" class="mirage-input w-full font-mono" />
          </div>
        </div>
        <div class="flex justify-end gap-2 pt-2">
          <button type="button" class="btn-outline text-xs" @click="showExternalModal = false">إلغاء</button>
          <button type="button" :disabled="isRestoring" class="btn-primary text-xs" @click="confirmExternalImport">
            {{ isRestoring ? 'جارٍ الاستيراد...' : 'رفع واستيراد الآن' }}
          </button>
        </div>
      </div>
    </div>
  </div>
</template>
