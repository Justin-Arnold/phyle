<script setup vapor lang="ts">
import { useSettings } from '@/stores/settings';
import TextField from './TextField.vue';

// The backend replaces {dir} with the folder in each word of the command and
// starts it in that folder. Without a command, or when it won't start, it
// tries xdg-terminal-exec, then $TERMINAL, then the usual terminals.
const settings = useSettings();

const HINT =
  '{dir} is the folder. The terminal starts in that folder too, so {dir} can be left out. ' +
  'Empty, or if the command won’t start, Phyle tries xdg-terminal-exec, then $TERMINAL, then Alacritty, kitty, foot, WezTerm, Ghostty, Konsole, GNOME Terminal and xterm.';
</script>

<template>
  <div class="py-3">
    <TextField
      id="settings-terminal-command"
      label="Terminal command"
      placeholder="alacritty --working-directory {dir}"
      :model-value="settings.settings.terminalCommand"
      :hint="HINT"
      :maxlength="600"
      mono
      @update:model-value="(value: string) => settings.update({ terminalCommand: value })"
    />
  </div>
</template>
