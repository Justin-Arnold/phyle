<script setup vapor lang="ts">
import { onMounted, ref, shallowRef } from 'vue';
import { commands, type BackupSettings_Serialize } from '@/api/bindings';
import { call } from '@/api/call';
import { inDesktopApp } from '@/api/window';
import ChoiceSelect from './ChoiceSelect.vue';
import SettingRow from './SettingRow.vue';

const saved = shallowRef<BackupSettings_Serialize | null>(null);
const busy = ref(false);
const error = ref('');
const button = 'h-7 rounded-sm border border-line bg-bg px-2 text-sm hover:border-line-strong focus-visible:outline-accent';
const choices = [
  { value: '1', label: 'Latest only' },
  { value: '3', label: 'Last 3' },
  { value: '5', label: 'Last 5' },
  { value: '10', label: 'Last 10' },
  { value: '0', label: 'Keep all' },
];

async function update(action: 'load' | 'choose' | 'reset' | 'limit', limit?: number): Promise<void> {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  try {
    if (action === 'load') {
      saved.value = await call(commands.backupSettings());
    } else if (saved.value) {
      let folder = saved.value.folder;
      if (action === 'choose') {
        folder = await call(commands.backupFolderChoose());
        if (!folder) return;
      }
      saved.value = await call(commands.backupSettingsSave(action === 'reset' ? null : folder, limit ?? saved.value.keep));
    }
  } catch (failure) {
    error.value = failure instanceof Error ? failure.message : 'Couldn’t change database backup settings.';
  } finally {
    busy.value = false;
  }
}

onMounted(() => {
  if (inDesktopApp()) void update('load');
});
</script>

<template>
  <template v-if="saved">
    <SettingRow
      id="settings-backup-folder"
      label="Database backup folder"
      hint="Phyle saves a backup before changing the database version. Earlier backups stay in their original folder."
      stacked
    >
      <div class="flex items-center gap-2">
        <span
          class="min-w-0 flex-1 truncate font-mono text-xs"
          :title="saved.folder ?? saved.localFolder"
        >{{ saved.folder ?? saved.localFolder }}</span>
        <button
          v-if="saved.folder"
          type="button"
          :disabled="busy"
          :class="button"
          @click="update('reset')"
        >
          Use default
        </button>
        <button
          id="settings-backup-folder"
          type="button"
          :disabled="busy"
          :class="button"
          @click="update('choose')"
        >
          Choose folder…
        </button>
      </div>
    </SettingRow>
    <SettingRow
      id="settings-backup-keep"
      label="Migration backups to keep"
      hint="Older backups are removed after a successful migration. The rollback copy is separate."
    >
      <ChoiceSelect
        id="settings-backup-keep"
        :model-value="String(saved.keep)"
        :options="choices"
        labelledby="settings-backup-keep-label"
        describedby="settings-backup-keep-hint"
        @update:model-value="(value: string) => update('limit', Number(value))"
      />
    </SettingRow>
  </template>
  <p
    v-if="error"
    role="alert"
    class="py-2 text-sm text-danger"
  >
    {{ error }}
  </p>
</template>
