<script setup vapor lang="ts">
import { computed } from 'vue';
import type { IconNode } from 'lucide';
import { TooltipContent, TooltipPortal, TooltipRoot, TooltipTrigger } from 'reka-ui/vapor';
import { formatChord, parseChord } from '@/model/keymap';
import LucideIcon from './LucideIcon.vue';

// A button that shows only an icon. Pointing at it shows, after a moment,
// what it does and the keys that do the same. It needs a TooltipProvider
// above it, which sets that moment.
const props = withDefaults(
  defineProps<{
    icon: IconNode;
    /** What the button does, such as "Hide the sidebar": its tooltip and its name. */
    label: string;
    /** The chords that do the same, as the command table writes them; the tooltip shows the first. */
    keys?: readonly string[];
    /** For a button that shows or hides something: whether it's showing now. */
    pressed?: boolean;
    /** A 24px button, for a section's header, rather than 28px. */
    small?: boolean;
    disabled?: boolean;
    /** Fills the icon, as for a set star. */
    filled?: boolean;
    /** The icon's colour, a text utility, in place of the usual grey. */
    tone?: string;
  }>(),
  // Unset rather than false, so a button that doesn't show or hide anything isn't a toggle.
  { keys: () => [], pressed: undefined, small: false, disabled: false, filled: false, tone: undefined },
);
const emit = defineEmits<{ press: [] }>();

const chords = computed(() => props.keys.map((key) => formatChord(parseChord(key))));
</script>

<template>
  <TooltipRoot>
    <TooltipTrigger
      type="button"
      class="grid shrink-0 place-items-center rounded-sm outline-none hover:bg-elevated focus-visible:outline-1 focus-visible:outline-accent disabled:text-fg-faint disabled:hover:bg-transparent aria-pressed:bg-elevated"
      :class="[small ? 'size-6' : 'size-7', tone ?? 'text-fg-muted hover:text-fg aria-pressed:text-fg']"
      :disabled="disabled"
      :aria-label="label"
      :aria-pressed="pressed"
      @click="emit('press')"
    >
      <LucideIcon
        :icon="icon"
        :filled="filled"
      />
    </TooltipTrigger>
    <TooltipPortal>
      <TooltipContent
        side="bottom"
        :side-offset="6"
        :collision-padding="8"
        class="z-(--layer-popover) flex items-center gap-2 rounded-sm border border-line bg-elevated px-2 py-1 text-sm text-fg shadow-overlay"
      >
        {{ label }}
        <kbd
          v-if="chords[0]"
          class="rounded-sm border border-line-strong px-1 font-mono text-xs text-fg-muted"
        >{{ chords[0] }}</kbd>
      </TooltipContent>
    </TooltipPortal>
  </TooltipRoot>
</template>
