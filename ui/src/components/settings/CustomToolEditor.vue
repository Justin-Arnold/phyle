<script setup vapor lang="ts">
import { computed, ref, watch } from 'vue';
import { parseExtensions, type CustomTool } from '@/model/settings';
import ChoiceSelect from './ChoiceSelect.vue';
import TextField from './TextField.vue';
import ToggleSwitch from './ToggleSwitch.vue';

// One custom tool's fields. Each change is passed up at once; the fields keep
// what was typed, spaces and all, while the settings keep it cleaned up.
const props = defineProps<{ tool: CustomTool; index: number }>();
const emit = defineEmits<{ change: [change: Partial<CustomTool>]; remove: [] }>();

const name = ref('');
const command = ref('');
const extensions = ref('');

watch(
  () => props.tool.id,
  () => {
    name.value = props.tool.name;
    command.value = props.tool.command;
    extensions.value = props.tool.extensions.join(', ');
  },
  { immediate: true },
);

const base = computed(() => `tool-${props.tool.id}`);
const title = computed(() => name.value.trim() || `Tool ${props.index + 1}`);
const nameError = computed(() => (name.value.trim() === '' ? 'Give the tool a name.' : ''));
const commandError = computed(() => (command.value.trim() === '' ? 'Give the tool a command to run.' : ''));

const APPLIES_TO = [
  { value: 'both', label: 'Files and folders' },
  { value: 'files', label: 'Files only' },
  { value: 'folders', label: 'Folders only' },
];

// The placeholders the backend fills in a tool's command.
const COMMAND_HINT =
  '%path% is the first selected item, %paths% all of them, %name% the first one’s name and %parent% the folder it runs from. ' +
  'Without any of them, the paths go at the end.';

function setName(value: string): void {
  name.value = value;
  emit('change', { name: value });
}

function setCommand(value: string): void {
  command.value = value;
  emit('change', { command: value });
}

function setExtensions(value: string): void {
  extensions.value = value;
  emit('change', { extensions: parseExtensions(value) });
}

/** Shows the extensions as the settings keep them once the field is left. */
function tidyExtensions(): void {
  extensions.value = props.tool.extensions.join(', ');
}

function setAppliesTo(value: string): void {
  emit('change', { appliesTo: value === 'files' || value === 'folders' ? value : 'both' });
}
</script>

<template>
  <div
    role="group"
    :aria-labelledby="`${base}-title`"
    class="grid grid-cols-2 gap-x-4 gap-y-3 rounded-md border border-line bg-bg-subtle p-3"
  >
    <div class="col-span-2 flex items-center gap-3">
      <p
        :id="`${base}-title`"
        class="min-w-0 flex-1 truncate text-sm font-medium text-fg"
      >
        {{ title }}
      </p>
      <ToggleSwitch
        :id="`${base}-enabled`"
        :model-value="tool.enabled"
        :aria-labelledby="`${base}-enabled-label`"
        @update:model-value="(value: boolean) => emit('change', { enabled: value })"
      />
      <label
        :id="`${base}-enabled-label`"
        :for="`${base}-enabled`"
        class="text-sm text-fg"
      >Enabled</label>
      <button
        type="button"
        class="ml-2 h-7 rounded-md border border-line px-3 text-sm text-fg outline-none hover:bg-elevated focus-visible:border-accent"
        :aria-label="`Remove ${title}`"
        @click="emit('remove')"
      >
        Remove
      </button>
    </div>
    <TextField
      :id="`${base}-name`"
      label="Name"
      :model-value="name"
      :error="nameError"
      :maxlength="80"
      @update:model-value="setName"
    />
    <div class="flex min-w-0 flex-col gap-1">
      <label
        :id="`${base}-applies-label`"
        :for="`${base}-applies`"
        class="text-sm text-fg"
      >Applies to</label>
      <ChoiceSelect
        :id="`${base}-applies`"
        :model-value="tool.appliesTo"
        :options="APPLIES_TO"
        :labelledby="`${base}-applies-label`"
        @update:model-value="setAppliesTo"
      />
    </div>
    <TextField
      :id="`${base}-command`"
      class="col-span-2"
      label="Command"
      placeholder="magick mogrify -resize 50% %paths%"
      :model-value="command"
      :error="commandError"
      :hint="COMMAND_HINT"
      :maxlength="600"
      mono
      @update:model-value="setCommand"
    />
    <TextField
      v-if="tool.appliesTo !== 'folders'"
      :id="`${base}-extensions`"
      label="Extensions"
      placeholder="jpg, png"
      hint="For files with these extensions only; empty means any file."
      :model-value="extensions"
      @update:model-value="setExtensions"
      @blur="tidyExtensions"
    />
  </div>
</template>
