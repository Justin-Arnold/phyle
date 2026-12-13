<script setup vapor lang="ts">
import { ref } from 'vue';
import { getName, getVersion } from '@tauri-apps/api/app';
import { inDesktopApp } from '@/api/window';

// The app's name and version as the backend gives them; in a browser, the
// name only.
const name = ref('Phyle');
const version = ref<string | null>(null);

async function load(): Promise<void> {
  if (!inDesktopApp()) {
    return;
  }
  try {
    const [appName, appVersion] = await Promise.all([getName(), getVersion()]);
    name.value = appName;
    version.value = appVersion;
  } catch {
    // Without them the name stays as it is and the version isn't shown.
  }
}

void load();
</script>

<template>
  <div class="flex flex-col gap-1 py-3">
    <p class="text-xl font-semibold text-fg">
      {{ name }}
    </p>
    <p
      v-if="version"
      class="text-sm text-fg-muted"
    >
      Version {{ version }}
    </p>
    <p class="mt-4 text-sm text-fg-muted">
      Settings take effect as they’re changed, and are saved on their own.
    </p>
  </div>
</template>
