<script setup vapor lang="ts">
import { computed, nextTick } from 'vue';
import { MAX_CUSTOM_TOOLS, type CustomTool } from '@/model/settings';
import { diskBuild } from '@/stores/surface';
import { useSettings } from '@/stores/settings';
import CustomToolEditor from './CustomToolEditor.vue';

const settings = useSettings();
const tools = computed(() => settings.settings.customTools);
const full = computed(() => tools.value.length >= MAX_CUSTOM_TOOLS);

/** An id no tool has, made of the letters the settings keep in ids. */
function newId(): string {
  const taken = new Set(tools.value.map((tool) => tool.id));
  let id = '';
  do {
    id = `tool-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
  } while (taken.has(id));
  return id;
}

/** Adds an empty tool at the end and puts the cursor in its name. */
async function add(): Promise<void> {
  if (full.value) {
    return;
  }
  const tool: CustomTool = { id: newId(), name: '', command: '', enabled: true, appliesTo: 'both', extensions: [] };
  settings.update({ customTools: [...tools.value, tool] });
  await nextTick();
  document.getElementById(`tool-${tool.id}-name`)?.focus();
}

function change(id: string, edit: Partial<CustomTool>): void {
  settings.update({ customTools: tools.value.map((tool) => (tool.id === id ? { ...tool, ...edit } : tool)) });
}

/** Removes a tool; focus goes to Add Tool, as the tool's own buttons are gone. */
async function remove(id: string): Promise<void> {
  settings.update({ customTools: tools.value.filter((tool) => tool.id !== id) });
  await nextTick();
  document.getElementById('settings-add-tool')?.focus();
}
</script>

<template>
  <section
    aria-labelledby="settings-custom-tools"
    class="flex flex-col gap-3"
  >
    <div class="flex items-center justify-between gap-6">
      <div class="min-w-0">
        <h4
          id="settings-custom-tools"
          class="text-sm text-fg"
        >
          Custom tools
        </h4>
        <p class="mt-0.5 text-xs text-fg-muted">
          {{ diskBuild ? 'Commands available in Files from the Tools sidebar and applicable menus.' : 'Commands to run on the selection from the file menu.' }} Up to {{ MAX_CUSTOM_TOOLS }}.
        </p>
      </div>
      <button
        id="settings-add-tool"
        type="button"
        :disabled="full"
        class="h-7 shrink-0 rounded-md border border-line px-3 text-sm text-fg outline-none hover:bg-elevated focus-visible:border-accent disabled:opacity-50"
        @click="add"
      >
        Add Tool
      </button>
    </div>
    <p
      v-if="tools.length === 0"
      class="text-sm text-fg-faint"
    >
      No custom tools yet.
    </p>
    <CustomToolEditor
      v-for="(tool, index) in tools"
      :key="tool.id"
      :tool="tool"
      :index="index"
      @change="(each: Partial<CustomTool>) => change(tool.id, each)"
      @remove="remove(tool.id)"
    />
  </section>
</template>
